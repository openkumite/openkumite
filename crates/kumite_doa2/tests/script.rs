//! The script interpreter against the game's own (`ee` running SLUS_200.71, doa2core re/utrace.py at 0x28FD38 /
//! 0x28E218 + 0x28FCB8 + 0x293620, every call): VERSUS Kasumi vs Ayane, both pads random (re/randpad.py seeds 21 / 22,
//! idle 0.2 / 0.4); per call the RAM it read and what it changed. Needs the pack's gameplay (OK_DOA2_ASSETS).
#![allow(clippy::unwrap_used, clippy::panic)] // tests: a failure stops them

use kumite_doa2::chooser::{Common, Fighter};
use kumite_doa2::commands::Fight;
use kumite_doa2::mot::{Curve, Limb, Play, Pose};
use kumite_doa2::motion;
use kumite_doa2::script::{self, At, Trail};
use kumite_doa2::skeleton::{self, Limb as Ik};
use kumite_doa2::vmath::Mat;
use serde_json::Value;

mod fields;

/// The script tables of this trace's bins ((the player whose bin, or 2: common), address; peeked at bin + 0x54:
/// player 0's bin in slot 0 at 0xB40000, player 1's in slot 1 at 0xEA8000) and bin/anime_cm.bin's at 0xB30008.
const TABLES: [(u8, u32); 3] = [(0, 0xB46AC8), (1, 0xEAEF88), (2, 0xB30008)];

#[test]
fn the_interpreter_does_what_the_game_does() {
    let (run, changed) = lockstep(include_str!("script_vs_kasumi_ayane.json"), script::run);
    assert!(run > 100 && changed > 100, "{run} calls checked, {changed} changed");
}

/// The wait step 0x2933C0 (re/utrace.py at 0x2933C0 / 0x2931B0; seeds as above).
#[test]
fn the_wait_step_does_what_the_game_does() {
    let (run, changed) = lockstep(include_str!("step_vs_kasumi_ayane.json"), script::step);
    assert!(run > 100 && changed > 100, "{run} calls checked, {changed} changed");
}

/// The script start 0x28E168 (re/utrace.py at 0x28E168 / 0x29ACE8; seeds as above).
#[test]
fn the_script_start_does_what_the_game_does() {
    let (run, changed) = lockstep(include_str!("start_vs_kasumi_ayane.json"), script::start);
    assert!(run > 100 && changed > 100, "{run} calls checked, {changed} changed");
}

/// The motion set 0x28D820 (re/utrace.py at 0x28D820 / 0x29AAC0; seeds as above; 2 calls kept per (state, state
/// before); seeds 31 / 41 / 51 equal too, 934 calls in all).
#[test]
fn the_motion_set_does_what_the_game_does() {
    let (run, changed) = lockstep(include_str!("set_vs_kasumi_ayane.json"), motion::set);
    assert!(run > 70 && changed > 70, "{run} calls checked, {changed} changed");
}

/// The motion steps 0x2930B8 with its pose blend 0x2931E8 (re/utrace.py at 0x2930B8 / 0x29ADDC; seeds as above, the
/// first 34 calls before step 2700, with the pose RAM; all 86 equal, and seeds 31 / 41 / 51).
#[test]
fn the_motion_steps_do_what_the_game_does() {
    let (run, changed) = lockstep(include_str!("steps_vs_kasumi_ayane.json"), motion::steps);
    assert!(run > 30 && changed > 30, "{run} calls checked, {changed} changed");
}

/// The motion task 0x29AA40 (re/utrace.py at 0x29AA40 / 0x29A624 + 0x29A62C + 0x29B23C; seeds as above; re/chain.py
/// calls 3260..3324 (pose blends), 250..322 (op 0x4D's target pose) and 1480..1492 (the head's look kept); the whole runs of seeds 21, 31, 41 equal: 13498
/// calls; DOA2_TRACE=<utrace file> checks another): the clock, the script, the motion's start and frames, the curves,
/// the pose cache, blends and turns, the root's steps, the fixed stances, op 0x4D's target pose, the head's look kept.
/// Calls that reach the unported between-frame poses (0x297D90) are skipped.
#[test]
fn the_motion_task_does_what_the_game_does() {
    let skip = ["297d90"];
    if let Ok(f) = std::env::var("DOA2_TRACE") {
        let (run, _) = lockstep_skipping(&std::fs::read_to_string(f).unwrap(), motion::frame, &skip);
        eprintln!("{run} calls checked");
        return;
    }
    for t in [include_str!("frame_vs_kasumi_ayane.json"), include_str!("frame_target_vs_kasumi_ayane.json")] {
        let (run, changed) = lockstep_skipping(t, motion::frame, &skip);
        assert!(run > 50 && changed > 50, "{run} calls checked, {changed} changed");
    }
}

/// The skeleton task 0x2995E8 (re/utrace.py at 0x2995E8 / 0x29A6D8 + 0x29A6E0 + 0x29B270; seeds as above; re/chain.py
/// calls 600, 2606 (into [64E4E1] 3), 3210 (into 4), 3876 (out of it); the whole runs of seeds 21 and 31 equal: 10000
/// calls; DOA2_TRACE=<utrace file> checks another): the position jump, the
/// body's matrix, the limbs' ends on the ground, the pelvis and chest, the limbs' roots and IK bones, hit shape 15.
/// The head 0x295A90 too.
#[test]
fn the_skeleton_task_does_what_the_game_does() {
    let Some(root) = std::env::var_os("OK_DOA2_ASSETS") else { return };
    let root = std::path::PathBuf::from(root);
    let index: Value = serde_json::from_slice(&std::fs::read(root.join("stage_data/index.json")).unwrap()).unwrap();
    let ground = |r: &fields::Ram| {
        let st = &index[format!("stage{:02}", r.u8(0x64E2E0 + u32::from(r.u8(0x64E34E))))];
        let data = std::fs::read(root.join("stage_data").join(st["file"].as_str().unwrap())).unwrap();
        kumite_doa2::ground::Ground::new(&st["ground"][usize::from(r.u8(0x64E313))], &data).unwrap()
    };
    let step = |f: &mut Fight, d: [&Fighter; 2], c: &Common, r: &fields::Ram, p: usize| skeleton::frame(f, d, c, &ground(r), p);
    if let Ok(f) = std::env::var("DOA2_TRACE") {
        let (run, _) = lockstep_with(&std::fs::read_to_string(f).unwrap(), &step, &[]);
        eprintln!("{run} calls checked");
        return;
    }
    let (run, changed) = lockstep_with(include_str!("skeleton_vs_kasumi_ayane.json"), &step, &[]);
    assert!(run > 25 && changed > 25, "{run} calls checked, {changed} changed");
}

/// Runs `step` on each unit of trace `t`; (units run, units that changed something).
fn lockstep(t: &str, step: fn(&mut Fight, [&Fighter; 2], &Common, usize)) -> (usize, usize) {
    lockstep_skipping(t, step, &[])
}

/// As lockstep, the units that reached any of the functions `skip` left out.
fn lockstep_skipping(t: &str, step: fn(&mut Fight, [&Fighter; 2], &Common, usize), skip: &[&str]) -> (usize, usize) {
    lockstep_with(t, &|f: &mut Fight, d: [&Fighter; 2], c: &Common, _: &fields::Ram, p: usize| step(f, d, c, p), skip)
}

/// As lockstep_skipping, `step` given the unit's RAM too.
type Step<'a> = dyn Fn(&mut Fight, [&Fighter; 2], &Common, &fields::Ram, usize) + 'a;
fn lockstep_with(t: &str, step: &Step, skip: &[&str]) -> (usize, usize) {
    let Some(root) = std::env::var_os("OK_DOA2_ASSETS") else { return (usize::MAX, usize::MAX) };
    let root = std::path::PathBuf::from(root);
    let json = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(root.join(format!("gameplay/{name}.json"))).unwrap()).unwrap();
    let index: Value = serde_json::from_slice(&std::fs::read(root.join("motion/index.json")).unwrap()).unwrap();
    let mot = |name: &str| kumite_doa2::mot::Mot(std::fs::read(root.join("motion").join(index[name].as_str().unwrap())).unwrap());
    let mut d = [Fighter::from_json(&json("kasumi")).unwrap(), Fighter::from_json(&json("ayane")).unwrap()];
    (d[0].mot, d[1].mot) = (mot("kasumi"), mot("ayane"));
    let mut common = Common::from_json(&json("common")).unwrap();
    common.mot = mot("common");
    let t: Value = serde_json::from_str(t).unwrap();
    let mut ram = fields::Ram(Default::default());
    let (mut run, mut changed, mut before) = (0, 0, None);
    for u in t["units"].as_array().unwrap() {
        // (re/chain.py's fixtures code each input against the unit before's input with its output applied)
        if let Some(out) = before.filter(|_| t["chained"] == true) {
            ram.put(out);
        }
        before = Some(&u["out"]);
        ram.put(&u["in"]);
        if u["callees"].as_array().is_some_and(|c| c.iter().any(|c| skip.contains(&c.as_str().unwrap_or("")))) {
            continue;
        }
        let code = d.each_ref().map(|d| d.look_code.len() as u32);
        let mut f = fight(&ram, code);
        let mut out = fields::Ram(ram.0.clone());
        out.put(&u["out"]);
        let want = fight(&out, code);
        changed += usize::from(f != want);
        step(&mut f, [&d[0], &d[1]], &common, &ram, u["a0"].as_u64().unwrap() as usize);
        if let Some(file) = std::env::var_os("DOA2_STILL") {
            // our bones after each step, one JSON line ({"step", "p", "bones": 23 row-major 4x4}), for app --ee stills
            let p = u["a0"].as_u64().unwrap() as usize;
            let bones: Vec<Vec<f32>> = f.sides[p].sk.bones.iter().map(|m| m.0.concat()).collect();
            let line = serde_json::json!({"step": u["step"], "p": p, "bones": bones}).to_string() + "\n";
            std::io::Write::write_all(&mut std::fs::OpenOptions::new().create(true).append(true).open(file).unwrap(), line.as_bytes()).unwrap();
        }
        if f != want {
            if let Some(dir) = std::env::var_os("DOA2_DUMP") {
                let dir = std::path::PathBuf::from(dir);
                std::fs::write(dir.join("ours.txt"), format!("{f:#?}")).unwrap();
                std::fs::write(dir.join("game.txt"), format!("{want:#?}")).unwrap();
            }
            let (a, b) = (format!("{f:?}"), format!("{want:?}"));
            let diff: Vec<String> = a.split(", ").zip(b.split(", ")).filter(|(x, y)| x != y).map(|(x, y)| format!("{x} (game: {y})")).collect();
            panic!("step {} player {}: {}", u["step"], u["a0"], diff.join("; "));
        }
        run += 1;
    }
    eprintln!("{run} calls checked ({changed} changed something)");
    (run, changed)
}

/// commands::Fight with the script state the RAM holds (`code`: the players' look_code lengths).
fn fight(r: &fields::Ram, code: [u32; 2]) -> Fight {
    let mut f = r.fight();
    (f.lang, f.f314, f.f35a, f.f35b) = (r.u8(0x491158), r.u8(0x64F314), r.u8(0x64F35A), r.u8(0x64F35B));
    (f.f0d2, f.e3c8, f.e4e2, f.e4e4) = (r.u8(0x64F0D2), r.u8(0x64E3C8), r.u8(0x64E4E2), r.u8(0x64E4E4));
    f.e3cc = f32::from_bits(r.u32(0x64E3CC));
    for (i, t) in f.trails.iter_mut().enumerate() {
        let a = 0x52FE60 + 0x20 * i as u32;
        *t = Trail { w: [r.u32(a), r.u32(a + 4), r.u32(a + 8)], h10: r.u16(a + 0x10), b12: r.u8(a + 0x12) };
    }
    for i in 0..4 {
        (f.e258[i], f.e260[i]) = (r.u8(0x64E258 + i as u32), r.u8(0x64E260 + i as u32));
    }
    for p in 0..2u32 {
        let (b, h, w, q) = (|a: u32| r.u8(a + p), |a: u32| r.u16(a + 2 * p), |a: u32| r.u32(a + 4 * p), |a: u32| r.u8(a + 2 * p));
        let wf = |a: u32| f32::from_bits(w(a));
        let s = &mut f.sides[p as usize];
        let ps = 0x48C310 + 0x68 * p;
        (s.b36, s.b49, s.b55, s.b56, s.b63, s.b65) = (r.u8(ps + 0x36), r.u8(ps + 0x49), r.u8(ps + 0x55), r.u8(ps + 0x56), r.u8(ps + 0x63), r.u8(ps + 0x65));
        let c = &mut s.sc;
        c.at = at(r, w(0x64F150));
        c.f110 = b(0x64F110);
        (c.f0f8, c.f100, c.f108, c.f128, c.f138, c.f160, c.f168, c.f178) = (h(0x64F0F8), b(0x64F100), b(0x64F108), b(0x64F128), b(0x64F138), b(0x64F160), h(0x64F168), b(0x64F178));
        c.f170 = h(0x64F170);
        (c.f188, c.f190, c.f1a0, c.f1c8, c.f1d0, c.f1d8, c.f1f0, c.f200) = (wf(0x64F188), wf(0x64F190), h(0x64F1A0), b(0x64F1C8), wf(0x64F1D0), b(0x64F1D8), h(0x64F1F0), h(0x64F200));
        (c.f208, c.f210, c.f218, c.f240, c.f250, c.f258, c.f260, c.f268) = (h(0x64F208) as i16, h(0x64F210) as i16, h(0x64F218), b(0x64F240), b(0x64F250), b(0x64F258), h(0x64F260), b(0x64F268));
        (c.f270, c.f278, c.f280, c.f290, c.f298, c.f2a0, c.f2a8, c.f2b0) = (b(0x64F270), b(0x64F278), b(0x64F280), w(0x64F290) as i32, w(0x64F298) as i32, wf(0x64F2A0), h(0x64F2A8), b(0x64F2B0));
        (c.f2b8, c.f2c0, c.f2c8, c.f2d0, c.f2d8, c.f2f0, c.f2f8) = (b(0x64F2B8), b(0x64F2C0), wf(0x64F2C8), wf(0x64F2D0), b(0x64F2D8), b(0x64F2F0), b(0x64F2F8));
        (c.f300, c.f310, c.f340, c.f350, c.f358, c.f360, c.f368, c.f370) = ([q(0x64F300), q(0x64F301)], h(0x64F310), h(0x64F340), h(0x64F350), b(0x64F358), h(0x64F360), b(0x64F368), b(0x64F370));
        (c.f130, c.f220, c.f230, c.f318, c.f320, c.f328, c.f330, c.f338) = (h(0x64F130), b(0x64F220), h(0x64F230), b(0x64F318), wf(0x64F320), h(0x64F328), h(0x64F330), h(0x64F338));
        (c.f380, c.f388, c.f390, c.f398, c.f3a0, c.f3a8) = (h(0x64F380), h(0x64F388) as i16, b(0x64F390), b(0x64F398), b(0x64F3A0), b(0x64F3A8));
        c.f3e0 = [0, 1, 2].map(|i| r.u8(0x64F3E0 + 4 * p + i) as i8);
        (c.f3e8, c.f3f0) = ([q(0x64F3E8), q(0x64F3E9)], [q(0x64F3F0), q(0x64F3F1)]);
        let m = 0x530CE0 + 0x34 * p;
        let mf = |o: u32| f32::from_bits(r.u32(m + o));
        (c.m0, c.m4, c.mc, c.m22, c.m24) = (mf(0), mf(4), r.u32(m + 0xC) as i32, r.u16(m + 0x22) as i16, mf(0x24));
        (c.m14, c.m18, c.m1c, c.m2c, c.m30) = (r.u32(m + 0x14) as i32, r.u32(m + 0x18) as i32, r.u32(m + 0x1C) as i32, r.u32(m + 0x2C), r.u32(m + 0x30));
        let pair = |a: u32| [r.u8(a), r.u8(a + 1)];
        c.hp19 = std::array::from_fn(|i| pair(0x48C250 + 0x1E * p + 2 * i as u32));
        c.hp20 = std::array::from_fn(|i| pair(0x48C290 + 0x20 * p + 2 * i as u32));
        c.hp34 = std::array::from_fn(|i| pair(0x48B5E0 + 8 * p + 2 * i as u32));
        let sq = 0x531870 + 0x28 * p;
        (c.sn, c.sounds, c.s20, c.s22, c.s24) = (r.u32(sq), std::array::from_fn(|i| r.u32(sq + 8 + 4 * i as u32)), r.u16(sq + 0x20), r.u16(sq + 0x22), r.u8(sq + 0x24));
        (c.e440, c.e590, c.e438, c.fcb0, c.fb10, c.x0818) = (h(0x64E440) as i16, h(0x64E590), b(0x64E438), b(0x64FCB0), b(0x64FB10), b(0x650818));
        (c.x2fe38, c.x2fe3a) = (r.u8(0x52FE38 + 0x1C * p), r.u8(0x52FE3A + 0x1C * p));
        (c.f0d8, c.f140, c.f148, c.f228, c.f238, c.f288, c.f2e0, c.f2e8) = (b(0x64F0D8), b(0x64F140), h(0x64F148), b(0x64F228), wf(0x64F238), b(0x64F288), h(0x64F2E0), b(0x64F2E8));
        (c.f308, c.f378, c.f3b0, c.f3b8, c.f3c0) = (b(0x64F308) as i8, b(0x64F378), h(0x64F3B0) as i16, h(0x64F3B8), h(0x64F3C0));
        c.f3d0 = wf(0x64F3D0);
        (c.m8, c.m10, c.m20, c.s4) = (mf(8), r.u32(m + 0x10) as i32, r.u16(m + 0x20) as i16, r.u32(sq + 4));
        (c.f120, c.f1f8, c.f1e0, c.f1e8, c.f248, c.f3c8, c.f1a8) = (h(0x64F120), h(0x64F1F8), wf(0x64F1E0), h(0x64F1E8), h(0x64F248), wf(0x64F3C8), w(0x64F1A8));
        s.mp = play(r, p);
        s.sk = body(r, p, code);
    }
    (f.e4df, f.e312, f.e570, f.e574) = (r.u8(0x64E4DF), r.u8(0x64E312), f32::from_bits(r.u32(0x64E570)), f32::from_bits(r.u32(0x64E574)));
    (f.ef62, f.e35b, f.e308, f.f0d1, f.ee3b) = (r.u8(0x64EF62), r.u8(0x64E35B), r.u8(0x64E308), r.u8(0x64F0D1) as i8, r.u8(0x64EE3B));
    let f4 = |a: u32| f32::from_bits(r.u32(a));
    f.x4f1b90 = std::array::from_fn(|p| std::array::from_fn(|i| f4(0x4F1B90 + 12 * p as u32 + 4 * i as u32)));
    f
}

/// Player `p`'s skeleton (crate::skeleton::Body) as the RAM holds it.
fn body(r: &fields::Ram, p: u32, code: [u32; 2]) -> skeleton::Body {
    let f = |a: u32| f32::from_bits(r.u32(a));
    let v4 = |a: u32| [f(a), f(a + 4), f(a + 8), f(a + 12)];
    let mat = |a: u32| Mat([0, 0x10, 0x20, 0x30].map(|o| v4(a + o)));
    let sh = 0x52FE20 + 0x1C * p;
    skeleton::Body {
        yaw: r.u32(0x64F1B0 + 4 * p) as i32,
        f118: r.u8(0x64F118 + p) as i8,
        tilt: r.u16(0x64F158 + 4 * p) as i16,
        tilt_at: r.u16(0x64F15A + 4 * p) as i16,
        mirror: r.u8(0x64F348 + p),
        shift: std::array::from_fn(|i| f(sh + 4 * i as u32)),
        shift_k: r.u8(sh + 0x19),
        rise: f(0x52FEC4 + 16 * p),
        root: mat(0x48C3E0 + 0x40 * p),
        bones: std::array::from_fn(|b| mat(0x48C4E0 + 0x5C0 * p + 0x40 * b as u32)),
        limbs: std::array::from_fn(|i| {
            let a = 0x530D50 + 0x200 * p + 0x80 * i as u32;
            Ik {
                len: f(a + 4),
                len2: f(a + 8),
                upper: f(a + 0xC),
                lower: f(a + 0x10),
                reach: f(a + 0x14),
                reach2: f(a + 0x18),
                upper2: f(a + 0x1C),
                lower2: f(a + 0x20),
                root: v4(a + 0x30),
                fix: v4(a + 0x40),
                end: v4(a + 0x50),
                dir: v4(a + 0x70),
            }
        }),
        fwd: v4(0x531150 + 16 * p),
        up: v4(0x531170 + 16 * p),
        spheres: std::array::from_fn(|i| v4(0x48B360 + 0x100 * p + 16 * i as u32)),
        radius: std::array::from_fn(|i| f(0x48B560 + 0x40 * p + 4 * i as u32)),
        capsules: std::array::from_fn(|i| {
            let a = 0x48B7B0 + 0x200 * p + 0x20 * i as u32;
            [v4(a), v4(a + 0x10)]
        }),
        cap_radius: std::array::from_fn(|i| f(0x48BBB0 + 0x40 * p + 4 * i as u32)),
        x8f304: f(0x48F304 + 0x110 * p),
        look: {
            let a = 0x52FC90 + 0x60 * p;
            skeleton::Look {
                target: [f(a), f(a + 4), f(a + 8)],
                dist: f(a + 0x10),
                height: f(a + 0x14),
                on: r.u32(a + 0x18) != 0,
                // (offsets from the program's bytes, which end at the points +0x18)
                pc: Some(r.u32(a + 0x1C)).filter(|&q| q != 0).map(|q| (q + code[p as usize]).wrapping_sub(r.u32(a + 0x18)) as u16),
                src: [0x20, 0x28].map(|o| {
                    let (m, q) = (r.u32(a + o), r.u32(a + o + 4));
                    let k = [0, 0x48C3E0 + 0x40 * p, 0x48C4E0 + 0x5C0 * p, 0x48C520 + 0x5C0 * p, 0x48C560 + 0x5C0 * p, 0x48AE20].iter().position(|&x| x == m).map_or(0xFF, |k| k as u8);
                    (k, Some(q).filter(|&q| q != 0).map(|q| (q.wrapping_sub(r.u32(a + 0x18)) / 12) as u16))
                }),
                time: f(a + 0x44),
                dur: f(a + 0x48),
                h4c: r.u16(a + 0x4C),
                ang: std::array::from_fn(|i| r.u16(a + 0x30 + 2 * i as u32)),
                kind: r.u8(a + 0x4E) as i8,
                side: r.u8(a + 0x4F) as i8,
                held: r.u8(a + 0x50),
            }
        },
    }
}

/// Player `p`'s motion playback (crate::mot::Play) as the RAM holds it: the curves' key pointers as offsets in the
/// motion file the root's x curve reads (Kasumi's and Ayane's from their bins' [22], the common one at 0xA40000).
fn play(r: &fields::Ram, p: u32) -> Play {
    let bases = [(0u8, r.u32(0xB40058)), (1, r.u32(0xEA8058)), (2, 0xA40000)];
    let file = |at: u32| bases.iter().filter(|b| b.1 <= at).max_by_key(|b| b.1).copied().unwrap_or((0, 0));
    let curve = |a: u32| Curve {
        on: r.u16(a) as i16,
        t0: r.u16(a + 2) as i16,
        t1: r.u16(a + 4) as i16,
        dt: r.u16(a + 6) as i16,
        at: r.u32(a + 8).wrapping_sub(file(r.u32(a + 8)).1),
        c: [0xC, 0x10, 0x14, 0x18].map(|o| f32::from_bits(r.u32(a + o))),
    };
    let three = |a: u32| [0, 0x1C, 0x38].map(|o| curve(a + o));
    let f = |a: u32| f32::from_bits(r.u32(a));
    let i = |a: u32| r.u32(a) as i32;
    let buf = 0x5311F0 + 0x330 * p;
    let k = |ptr: u32| (ptr.wrapping_sub(buf) / 0x110) as u8;
    let pose = |b: u32| Pose {
        root: [f(b), f(b + 4), f(b + 8)],
        rot: [0x10, 0x20, 0x30].map(|o| [i(b + o), i(b + o + 4), i(b + o + 8)]),
        limbs: [0, 1, 2, 3].map(|l| {
            let a = b + 0x40 + 0x30 * l;
            Limb { pos: [f(a), f(a + 4), f(a + 8)], rot: [i(a + 0x10), i(a + 0x14), i(a + 0x18)], hinge: [i(a + 0x20), i(a + 0x24)] }
        }),
        frame: i(b + 0x100),
    };
    let (limbs, rots, hinges) = (0x530340 + 0x1A4 * p, 0x530688 + 0x24C * p, 0x530B20 + 0xE0 * p);
    Play {
        file: file(r.u32(limbs + 0x150 + 8)).0,
        root: three(limbs + 0x150),
        rot: [0, 1, 2].map(|g| three(rots + 0x54 * g)),
        limb_pos: [0, 1, 2, 3].map(|l| three(limbs + 0x54 * l)),
        limb_rot: [0, 1, 2, 3].map(|l| three(rots + 0xFC + 0x54 * l)),
        hinge: [0, 1, 2, 3].map(|l| [curve(hinges + 0x38 * l), curve(hinges + 0x38 * l + 0x1C)]),
        poses: [0, 1, 2].map(|j| pose(buf + 0x110 * j)),
        slots: [0, 4, 8].map(|o| k(r.u32(0x5311D0 + 12 * p + o))),
        cur: k(r.u32(0x64F3D8 + 4 * p)),
        delta: [f(0x52FEA0 + 16 * p), f(0x52FEA4 + 16 * p), f(0x52FEA8 + 16 * p)],
        last: [f(0x52FEE0 + 12 * p), f(0x52FEE8 + 12 * p)],
        from: [f(0x52FEC0 + 16 * p), f(0x52FEC8 + 16 * p)],
        slow: [f(0x52FF60 + 16 * p), f(0x52FF68 + 16 * p)],
        target: {
            let (r, l, h) = (0x5300A0 + 0xF0 * p, 0x530280 + 0x40 * p, 0x530300 + 0x20 * p);
            let three = |a: u32| [i(a), i(a + 4), i(a + 8)];
            Pose {
                root: [0.0, f(0x64F198 + 4 * p), 0.0],
                rot: [three(r + 0x50), three(r + 0x60), three(r + 0x40)],
                limbs: [0, 1, 2, 3].map(|k| Limb { pos: [f(l + 0x10 * k), f(l + 0x10 * k + 4), f(l + 0x10 * k + 8)], rot: three(r + 0x10 * k), hinge: [i(h + 8 * k), i(h + 8 * k + 4)] }),
                frame: 0,
            }
        },
    }
}

/// A script pointer as (bin, move, word): the script with the greatest start at or before it (the first such move).
fn at(r: &fields::Ram, ptr: u32) -> At {
    let mut best = (0, At::default());
    for (bin, t) in TABLES {
        for id in 0..1024 {
            let s = r.u32(t + 4 * id);
            if s != 0 && s <= ptr && s > best.0 {
                best = (s, At { bin, id: id as u16, word: ((ptr - s) / 2) as u16 });
            }
        }
    }
    best.1
}

/// Every script of every fighter (and the common ones) steps to its -1 with the ops' lengths (after its header: 0x6666,
/// then 0x1E / 0x7777 + 3 words, which the move start reads); one of Zack's runs off its end.
#[test]
fn every_script_ends() {
    let Some(root) = std::env::var_os("OK_DOA2_ASSETS") else { return };
    let (mut scripts, mut open) = (0, Vec::new());
    for e in std::fs::read_dir(std::path::PathBuf::from(root).join("gameplay")).unwrap() {
        let path = e.unwrap().path();
        let v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for (id, s) in v["scripts"].as_array().unwrap().iter().enumerate().filter(|(_, s)| !s.is_null()) {
            let w: Vec<i16> = s.as_array().unwrap().iter().map(|x| x.as_i64().unwrap() as i16).collect();
            let mut k = usize::from(w.first() == Some(&0x6666));
            if w.get(k).is_some_and(|&op| op == 0x1E || op == 0x7777) {
                k += 4;
            }
            while let Some(&op) = w.get(k).filter(|&&op| op != -1) {
                k += usize::from(script::len(op as u16).unwrap_or_else(|| panic!("{path:?} script {id}: op {op:#x}")));
            }
            scripts += 1;
            if k >= w.len() {
                open.push(format!("{path:?} {id}"));
            }
        }
    }
    assert!(scripts > 10000 && open.len() <= 1, "{scripts} scripts; without an end: {open:?}");
}
