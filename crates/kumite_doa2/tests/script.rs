//! The script interpreter against the game's own (`ee` running SLUS_200.71, doa2core re/utrace.py at 0x28FD38 /
//! 0x28E218 + 0x28FCB8 + 0x293620, every call): VERSUS Kasumi vs Ayane, both pads random (re/randpad.py seeds 21 / 22,
//! idle 0.2 / 0.4); per call the RAM it read and what it changed. Needs the pack's gameplay (OK_DOA2_ASSETS).
#![allow(clippy::unwrap_used, clippy::panic)] // tests: a failure stops them

use kumite_doa2::chooser::{Common, Fighter};
use kumite_doa2::commands::Fight;
use kumite_doa2::motion;
use kumite_doa2::script::{self, At, Trail};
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

/// The motion steps 0x2930B8 (re/utrace.py at 0x2930B8 / 0x29ADDC; seeds as above, the calls before step 2700;
/// seeds 31 / 41 / 51 equal too, 1784 calls in all).
#[test]
fn the_motion_steps_do_what_the_game_does() {
    let (run, changed) = lockstep(include_str!("steps_vs_kasumi_ayane.json"), motion::steps);
    assert!(run > 70 && changed > 70, "{run} calls checked, {changed} changed");
}

/// Runs `step` on each unit of trace `t`; (units run, units that changed something).
fn lockstep(t: &str, step: fn(&mut Fight, [&Fighter; 2], &Common, usize)) -> (usize, usize) {
    let Some(root) = std::env::var_os("OK_DOA2_ASSETS") else { return (usize::MAX, usize::MAX) };
    let root = std::path::PathBuf::from(root).join("gameplay");
    let json = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(root.join(format!("{name}.json"))).unwrap()).unwrap();
    let d = [Fighter::from_json(&json("kasumi")).unwrap(), Fighter::from_json(&json("ayane")).unwrap()];
    let common = Common::from_json(&json("common")).unwrap();
    let t: Value = serde_json::from_str(t).unwrap();
    let mut ram = fields::Ram(Default::default());
    let (mut run, mut changed) = (0, 0);
    for u in t["units"].as_array().unwrap() {
        ram.put(&u["in"]);
        let mut f = fight(&ram);
        let mut out = fields::Ram(ram.0.clone());
        out.put(&u["out"]);
        let want = fight(&out);
        changed += usize::from(f != want);
        step(&mut f, [&d[0], &d[1]], &common, u["a0"].as_u64().unwrap() as usize);
        if f != want {
            let (a, b) = (format!("{f:?}"), format!("{want:?}"));
            let diff: Vec<String> = a.split(", ").zip(b.split(", ")).filter(|(x, y)| x != y).map(|(x, y)| format!("{x} (game: {y})")).collect();
            panic!("step {} player {}: {}", u["step"], u["a0"], diff.join("; "));
        }
        run += 1;
    }
    eprintln!("{run} calls checked ({changed} changed something)");
    (run, changed)
}

/// commands::Fight with the script state the RAM holds.
fn fight(r: &fields::Ram) -> Fight {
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
        (c.f188, c.f190, c.f1a0, c.f1c8, c.f1d0, c.f1d8, c.f1f0, c.f200) = (wf(0x64F188), wf(0x64F190), h(0x64F1A0), b(0x64F1C8), wf(0x64F1D0), b(0x64F1D8), h(0x64F1F0), h(0x64F200));
        (c.f208, c.f210, c.f218, c.f240, c.f250, c.f258, c.f260, c.f268) = (h(0x64F208) as i16, h(0x64F210) as i16, h(0x64F218), b(0x64F240), b(0x64F250), b(0x64F258), h(0x64F260), b(0x64F268));
        (c.f270, c.f278, c.f280, c.f290, c.f298, c.f2a0, c.f2a8, c.f2b0) = (b(0x64F270), b(0x64F278), b(0x64F280), w(0x64F290) as i32, w(0x64F298) as i32, wf(0x64F2A0), h(0x64F2A8), b(0x64F2B0));
        (c.f2b8, c.f2c0, c.f2c8, c.f2d0, c.f2d8, c.f2f0, c.f2f8) = (b(0x64F2B8), b(0x64F2C0), wf(0x64F2C8), wf(0x64F2D0), b(0x64F2D8), b(0x64F2F0), b(0x64F2F8));
        (c.f300, c.f310, c.f340, c.f350, c.f358, c.f360, c.f368, c.f370) = ([q(0x64F300), q(0x64F301)], h(0x64F310), h(0x64F340), h(0x64F350), b(0x64F358), h(0x64F360), b(0x64F368), b(0x64F370));
        (c.f130, c.f220, c.f230, c.f318, c.f320, c.f328, c.f330, c.f338) = (h(0x64F130), b(0x64F220), h(0x64F230), b(0x64F318), wf(0x64F320), h(0x64F328), h(0x64F330), h(0x64F338));
        c.x0490 = r.u16(0x530490 + 0x1A4 * p) as i16;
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
        (c.x2fe38, c.x2fe3a, c.fx4c) = (r.u8(0x52FE38 + 0x1C * p), r.u8(0x52FE3A + 0x1C * p), r.u16(0x52FCDC + 0x60 * p));
        (c.f0d8, c.f140, c.f148, c.f228, c.f238, c.f288, c.f2e0, c.f2e8) = (b(0x64F0D8), b(0x64F140), h(0x64F148), b(0x64F228), wf(0x64F238), b(0x64F288), h(0x64F2E0), b(0x64F2E8));
        (c.f308, c.f378, c.f3b0, c.f3b8, c.f3c0) = (b(0x64F308) as i8, b(0x64F378), h(0x64F3B0) as i16, h(0x64F3B8), h(0x64F3C0));
        c.f3d0 = wf(0x64F3D0);
        (c.m8, c.m10, c.m20, c.s4) = (mf(8), r.u32(m + 0x10) as i32, r.u16(m + 0x20) as i16, r.u32(sq + 4));
    }
    f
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
