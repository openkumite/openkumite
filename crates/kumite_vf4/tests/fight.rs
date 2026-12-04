//! A fight from the pack (`OK_VF4_ASSETS`: the Virtua Fighter 4 pack's game root, `packs/vf4/assets`): unset, skipped.
#![allow(clippy::unwrap_used, clippy::panic)]

use kumite_vf4::fight::{Buttons, Fight, Phase, State};

fn setup(dirs: [&str; 2], stage: &str) -> Option<kumite_vf4::fight::Setup> {
    let Some(root) = std::env::var_os("OK_VF4_ASSETS") else {
        eprintln!("OK_VF4_ASSETS is not set: skipped");
        return None;
    };
    Some(kumite_vf4::setup(std::path::Path::new(&root), dirs, stage).unwrap())
}

/// The bank code of a fixture row: the shared bank's (CMN) rows are the fighter's in their label (WN_JEF_6K).
fn row_code<'a>(code: &'a str, label: Option<&'a str>) -> &'a str {
    if code == "CMN" {
        label.and_then(|l| l.split('_').nth(1)).unwrap_or(code)
    } else {
        code
    }
}

/// The pack's fighter folder of a motion bank's code (the PS2 measurements name the banks).
fn dir_of(code: &str) -> &str {
    match code {
        "WLF" => "WOL",
        "LEI" => "BOZ",
        "VAN" => "BLK",
        c => c,
    }
}

/// Akira's jab (P) on a standing Lau: it hits once on its first active frame for MOTHEAD's damage, Lau reacts; the
/// same inputs give the same fight (hash) twice.
#[test]
fn a_jab_hits() {
    let Some(s) = setup(["AKI", "LAU"], "ARE") else { return };
    let run = || {
        let mut f = Fight::new(&s);
        let idle = Buttons::default();
        while f.phase != Phase::Fight {
            f.step(&s, [idle, idle]);
        }
        // walk in to jab range
        for _ in 0..600 {
            if (f.f[0].pos - f.f[1].pos).length() <= 1.3 {
                break;
            }
            f.step(&s, [Buttons { right: true, ..idle }, idle]);
        }
        for _ in 0..30 {
            f.step(&s, [idle, idle]);
        }
        let start = f.f[1].hp;
        let mut log = Vec::new();
        for t in 0..120 {
            let p1 = Buttons { p: (2..6).contains(&t), ..idle };
            f.step(&s, [p1, idle]);
            log.push(format!("{t} {} {:.1} {} | {} {}", f.f[0].mot.name, f.f[0].mot.f, f.f[1].hp, f.f[1].mot.name, f.f[0].pos));
        }
        (start - f.f[1].hp, f.hash(), log, f.log.clone())
    };
    let (dmg, h, log, events) = run();
    eprintln!("{}\n{events:?}", log.join("\n"));
    assert!(dmg > 0, "the jab did no damage");
    assert_eq!(run().1, h, "the same inputs, another fight");
}

/// The moves PCSX2 measured (ok_vf4_converter's tests/evo_ps2_moves.json: Free training, the dummy standing): each
/// started at 0.9 m from a standing Lau hits first on the PS2's frame for the PS2's damage; the jab's lock (the
/// victim's hit stun) is the PS2's 17.
#[test]
fn moves_hit_as_on_the_ps2() {
    let Some(_) = std::env::var_os("OK_VF4_ASSETS") else { return };
    let ps2: serde_json::Value = serde_json::from_slice(&std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../vf4eng_conv/tests/evo_ps2_moves.json")).unwrap()).unwrap();
    let (mut ok, mut all, mut off) = (0, 0, Vec::new());
    for (code, rows) in ps2.as_object().unwrap().iter().filter(|(k, _)| k.len() == 3 && k.chars().all(|c| c.is_ascii_uppercase())) {
        for r in rows.as_array().unwrap() {
            let dir = dir_of(row_code(code, r[3].as_str()));
            let s = setup([dir, if dir == "LAU" { "AKI" } else { "LAU" }], "ARE").unwrap();
            let (id, frame, damage) = (r[0].as_u64().unwrap() as u32, r[1].as_i64().unwrap() as i32, r[2].as_i64().unwrap() as i32);
            let name = s.fighters[0].names.get(&id).or_else(|| s.common.names.get(&id)).cloned().unwrap();
            let mut got = None;
            for gap in [0.9f32, 0.7, 1.1] {
                let mut f = Fight::new(&s);
                f.place(&s, gap);
                assert!(f.start(&s, 0, &name), "{name}");
                for _ in 0..80 {
                    let hp = f.f[1].hp;
                    f.step(&s, [Buttons::default(); 2]);
                    if f.f[1].hp < hp {
                        got = Some((f.f[0].mot.f as i32, hp - f.f[1].hp));
                        break;
                    }
                }
                if got.is_some() {
                    break;
                }
            }
            all += 1;
            if got == Some((frame, damage)) {
                ok += 1;
            } else {
                off.push(format!("{dir} {name}: ours {got:?}, PS2 ({frame}, {damage})"));
            }
        }
    }
    eprintln!("{ok} of {all} as on the PS2; {off:#?}");
    // (Akira's MOUKO-like distance damage and the crouch jabs out of reach are the converter's known ones)
    assert_eq!(ok, all, "{off:#?}");
}

/// The advantage rows PCSX2 measured (ok_vf4_converter's tests/evo_ps2_moves.json "advantage": hit and guard, the
/// move started at 0.9 m from a standing or guarding dummy): the contact on the PS2's frame, the victim's lock and
/// the advantage (the victim's first free frame less the attacker's) the PS2's; a hit the PS2 does not answer with a
/// plain stun (advantage null) knocks ours down with the PS2's lock (rcc_set_down's F+0x12). Counter hits need the
/// dummy attacking (not here); a string's later contacts are left out.
#[test]
fn locks_and_advantage_are_the_ps2s() {
    let Some(_) = std::env::var_os("OK_VF4_ASSETS") else { return };
    let ps2: serde_json::Value = serde_json::from_slice(&std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../vf4eng_conv/tests/evo_ps2_moves.json")).unwrap()).unwrap();
    let (mut all, mut off) = (0, Vec::new());
    for (code, rows) in ps2["advantage"].as_object().unwrap() {
        for r in rows.as_array().unwrap() {
            let dir = dir_of(row_code(code, r[5].as_str()));
            let s = setup([dir, if dir == "LAU" { "AKI" } else { "LAU" }], "ARE").unwrap();
            // (the advantage where it was measured, else the lock alone)
            let (Some(c), Some(lock)) = (r[2].as_i64(), r[3].as_i64()) else { continue };
            let (id, mode, c, lock, adv) = (r[0].as_u64().unwrap() as u32, r[1].as_str().unwrap(), c as i32, lock as i32, r[4].as_i64().map(|a| a as i32));
            let name = s.fighters[0].names.get(&id).or_else(|| s.common.names.get(&id)).cloned().unwrap();
            let first = s.fighters[0].moves.get(&name).and_then(|m| m.hit_start);
            if mode == "counter" || first != Some(c) {
                continue;
            }
            all += 1;
            let mut f = Fight::new(&s);
            f.place(&s, 0.9);
            // (the dummy's "guard all" crouches under a low: levels 3, 5, 12 hit a standing guard)
            let low = s.fighters[0].moves.get(&name).and_then(|m| m.attack).is_some_and(|a| matches!(a.hit_level, 3 | 5 | 12));
            let g = Buttons { g: mode == "guard", down: mode == "guard" && low, ..Buttons::default() };
            for _ in 0..5 {
                f.step(&s, [Buttons::default(), g]);
            }
            let (start, mut contact, mut a_free, mut v_free, mut down) = (f.frame, None, None, None, None);
            f.start(&s, 0, &name);
            for _ in 0..90 {
                f.step(&s, [Buttons::default(), g]);
                let t = (f.frame - start) as i32;
                let stunned = matches!(f.f[1].state, State::Hitstun | State::Blockstun);
                if contact.is_none() && f.f[1].state == State::Falling {
                    (contact, down) = (Some(t), Some(f.f[1].stun));
                }
                if contact.is_none() && stunned {
                    contact = Some(t);
                }
                if contact.is_some() && v_free.is_none() && !stunned {
                    v_free = Some(t);
                }
                if a_free.is_none() && !matches!(f.f[0].state, State::Attack | State::Throw) {
                    a_free = Some(t);
                }
            }
            let got = match down {
                Some(l) if mode == "hit" && adv.is_none() => contact.map(|c| (c, l, None)),
                _ => contact.zip(v_free).zip(a_free).map(|((c, v), a)| (c, v - c - 1, adv.map(|_| v - a))),
            };
            if got != Some((c, lock, adv)) {
                off.push(format!("{dir} {name} {mode}: ours (contact, lock, advantage) {got:?}, PS2 ({c}, {lock}, {adv:?})"));
            }
        }
    }
    assert!(all >= 28 && off.is_empty(), "{all} rows; {off:#?}");
}

/// PCSX2's training state 16 (Akira vs Brad, both standing at x -1 / +1): Brad stands in the other stance (F+0x306
/// 0x58: his motion mirrored, rob_open), so his right ankle is on the far side; the joints' places as the PS2's joint
/// matrices (0x7c2d70.., 0x7c5630..) within 2 cm.
#[test]
fn brad_stands_mirrored_as_on_the_ps2() {
    let Some(s) = setup(["AKI", "MUE"], "TRA1") else { return };
    let mut f = Fight::new(&s);
    f.place(&s, kumite_vf4::fight::START_GAP);
    f.step(&s, [Buttons::default(); 2]);
    assert!(!f.f[0].mot.mirror && f.f[1].mot.mirror);
    // (PS2 matrix index: Akira 17 the left toe; Brad 20 the right ankle, 17 the left toe)
    for (i, joint, ps2) in [(0, "k_toe_l", [-1.229, 4.019, -0.256]), (1, "k_asi_r", [1.318, 4.131, -0.172]), (1, "k_toe_l", [0.452, 4.023, 0.121])] {
        let j = s.fighters[i].joints.iter().position(|j| j.name == joint).unwrap();
        let at = s.pose(i, &f.f[i])[j].w_axis.truncate();
        assert!(at.distance(glam::Vec3::from(ps2)) < 0.02, "{i} {joint} at {at}, the PS2's {ps2:?}");
    }
}

/// PCSX2's slow trace of training state 16 (vf4eng2: Akira walks in, jabs and kicks Brad; the pad script as
/// vf4front's `--p1`): after `t` frames each fighter plays the PS2's motion with its hips (F+0x98) within 5 cm, the
/// motion changes blended (smooth_before_init) and the push split as the PS2's; Brad's flight after the kick's launch
/// (take-off, the push both ways in the air, the landing) too; on the frames the jab connects (F+0x20 & 0x4000) only
/// Brad is pushed, Akira within 5 mm of the PS2's place (vf4eng4's trace3: 1.2 cm off when both were). (Akira's
/// anchor then is up to 9 cm behind the PS2's during the K: his hips lean back against the planted foot more than
/// the PS2's, a pose difference; open, not checked.) With Brad's arms solved on table 0 (vf4eng10: his hands
/// within 0.3 cm of the PS2's) the jab's place holds; Brad's reaction (K_UFYARA1) moves its root at once as the PS2's
/// (Blend::root), 2.1 cm further out from frame 68 on (open: the push at 68).
#[test]
fn the_traced_fight_follows_pcsx2() {
    let Some(s) = setup(["AKI", "MUE"], "TRA1") else { return };
    let ps2 = [
        (24, "AKI_TA_WALKF", -0.937, "MUE_TA_IDOL", 1.002),
        (40, "AKI_TA_WALKF", -0.356, "MUE_TA_IDOL", 1.019),
        (64, "AKI_PU_01_VFX", 0.12, "MUE_TA_IDOL", 1.102),
        (72, "AKI_PU_01_VFX", 0.169, "K_UFYARA1", 1.324),
        (88, "AKI_PU_01_VFX", 0.053, "K_UFYARA1", 1.551),
        (112, "AKI_TA_KI_VFX", 0.397, "MUE_TA_IDOL", 1.544),
        (128, "", 0.0, "VFX_TD_NORMAL", 1.909),
        (144, "", 0.0, "VFX_TD_NORMAL", 2.423),
        (156, "", 0.0, "VFX_TD_NORMAL", 2.809),
    ];
    let (n, r, p, k) = (Buttons::default(), Buttons { right: true, ..Buttons::default() }, Buttons { p: true, ..Buttons::default() }, Buttons { k: true, ..Buttons::default() });
    let script: Vec<Buttons> = [(n, 20), (r, 25), (n, 10), (p, 3), (n, 45), (k, 3), (n, 60)].iter().flat_map(|&(b, c)| std::iter::repeat_n(b, c)).collect();
    let mut f = Fight::new(&s);
    f.place(&s, kumite_vf4::fight::START_GAP);
    // (the PS2's state 16 has Brad 4 frames into his idle: trace2's t 0 MUE_TA_IDOL frame 4)
    f.f[1].mot.f = 4.0;
    let still = [(68, 0.1925), (69, 0.1919)];
    let mut off = Vec::new();
    for (t, pad) in script.iter().enumerate() {
        f.step(&s, [*pad, n]);
        for &(at, x) in still.iter().filter(|e| e.0 == t + 1) {
            if (f.f[0].pos.x - x).abs() > 0.005 {
                off.push(format!("{at} 0: ours at {:.4}, the PS2's at {x}", f.f[0].pos.x));
            }
        }
        // (ours after t + 1 steps is PCSX2's frame t + 1: its pad shows a frame late)
        for &(at, ma, xa, mb, xb) in ps2.iter().filter(|e| e.0 == t + 1) {
            for (i, m, x) in [(0, ma, xa), (1, mb, xb)].into_iter().filter(|e| !e.1.is_empty()) {
                if f.f[i].mot.name != m || (f.f[i].pos.x - x).abs() > 0.05 {
                    off.push(format!("{at} {i}: ours {} at {:.3}, the PS2's {m} at {x}", f.f[i].mot.name, f.f[i].pos.x));
                }
            }
        }
    }
    assert!(off.is_empty(), "{off:#?}");
}

/// Akira's P+G on the training dummy as PCSX2's trace3 (vf4eng4's `ps2_trace3_throw.json`): the grab PG_NG_MIS_00
/// (8 frames), then AKI_ASIBR_VF3_NA / AKI_ASIBR_VF2_YA on both from the same frame, the victim carried about the
/// thrower's anchor (x and the side it lands on), its lie after the throw (pp_set_down_cnt) and its rise on the PS2's
/// frames; 10 + 25 damage (type 6, the victim motion's ex_damage). (Places within 8 cm: the walk before ends 4-6 cm
/// off the PS2's; the thrower's drift after the release, frames 74.., is not checked: ours goes 0.3 m further.)
#[test]
fn a_throw_follows_pcsx2() {
    let Some(s) = setup(["AKI", "MUE"], "TRA1") else { return };
    // (PCSX2 frame, fighter, motion, hips x, z)
    let ps2 = [
        (54, 0, "PG_NG_MIS_00", -0.046, -0.014),
        (62, 0, "AKI_ASIBR_VF3_NA", 0.183, 0.044),
        (62, 1, "AKI_ASIBR_VF2_YA", 1.170, -0.001),
        (96, 1, "AKI_ASIBR_VF2_YA", 0.621, 0.247),
        (104, 0, "AKI_ASIBR_VF3_NA", 0.101, 0.196),
        (135, 1, "VFX_DD_KAMAE", 0.621, 0.248),
        (143, 1, "VFX_DT_SONOBA", 0.623, 0.248),
        (184, 1, "MUE_TA_IDOL", f32::NAN, f32::NAN),
        (187, 0, "AKIRA_TA_KAMAE_VFX", f32::NAN, f32::NAN),
    ];
    let (n, r, g, pg) = (Buttons::default(), Buttons { right: true, ..Buttons::default() }, Buttons { g: true, ..Buttons::default() }, Buttons { p: true, g: true, ..Buttons::default() });
    let script: Vec<Buttons> = [(n, 20), (r, 30), (n, 2), (g, 1), (pg, 3), (n, 150)].iter().flat_map(|&(b, c)| std::iter::repeat_n(b, c)).collect();
    let mut f = Fight::new(&s);
    f.place(&s, kumite_vf4::fight::START_GAP);
    let mut off = Vec::new();
    for (t, pad) in script.iter().enumerate() {
        f.step(&s, [*pad, n]);
        for &(at, i, m, x, z) in ps2.iter().filter(|e| e.0 == t + 1) {
            let p = f.f[i].pos;
            if f.f[i].mot.name != m || (!x.is_nan() && ((p.x - x).abs() > 0.08 || (p.z - z).abs() > 0.08)) {
                off.push(format!("{at} {i}: ours {} at {:.3} {:.3}, the PS2's {m} at {x} {z}", f.f[i].mot.name, p.x, p.z));
            }
        }
    }
    assert_eq!(f.f[1].hp, kumite_vf4::fight::MAX_HP - 35);
    assert!(off.is_empty(), "{off:#?}");
}

/// Every fighter's P+G as PCSX2 measured it (the fixture's "throws": the throw motion, the victim's whole damage),
/// pressed through the CTRL script on a standing Lau 0.9 m away: the grab connects, the throw is the PS2's and deals
/// type 6's damage plus its victim motion's ex_damage.
#[test]
fn every_throw_is_the_ps2s() {
    let Some(root) = std::env::var_os("OK_VF4_ASSETS") else { return };
    let ps2: serde_json::Value = serde_json::from_slice(&std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../vf4eng_conv/tests/evo_ps2_moves.json")).unwrap()).unwrap();
    let m = kumite_vf4::manifest(std::path::Path::new(&root)).unwrap();
    let (n, g, pg) = (Buttons::default(), Buttons { g: true, ..Buttons::default() }, Buttons { p: true, g: true, ..Buttons::default() });
    let mut off = Vec::new();
    // (the rows with a caught attack are the reversals': every_reversal_is_the_ps2s)
    for r in ps2["throws"].as_array().unwrap().iter().filter(|r| r.get(3).is_none()) {
        let (id, damage, label) = (r[0].as_u64().unwrap() as u32, r[1].as_i64().unwrap() as i32, r[2].as_str().unwrap());
        // (the labels' JAC is the bank JAK; a pack without Brad or Goh skips theirs)
        let bank = label.split('_').nth(1).map(|b| if b == "JAC" { "JAK" } else { b }).unwrap();
        let Some(dir) = m["fighters"].as_array().unwrap().iter().find(|f| f["bank"] == bank).and_then(|f| f["dir"].as_str()) else {
            eprintln!("{label}: no {bank} in the pack, skipped");
            continue;
        };
        let s = setup([dir, if dir == "LAU" { "AKI" } else { "LAU" }], "ARE").unwrap();
        let mut f = Fight::new(&s);
        f.place(&s, 0.9);
        let mut thrown = String::new();
        for t in 0..300 {
            f.step(
                &s,
                [
                    if t == 0 {
                        g
                    } else if t < 4 {
                        pg
                    } else {
                        n
                    },
                    n,
                ],
            );
            if f.f[0].state == State::Throw && s.fighters[0].names.get(&id).is_some_and(|x| *x == f.f[0].mot.name) {
                thrown.clone_from(&f.f[0].mot.name);
            }
        }
        let got = kumite_vf4::fight::MAX_HP - f.f[1].hp;
        if thrown.is_empty() || got != damage {
            off.push(format!("{label}: ours {:?} {got}, PS2 {id} {damage}", thrown));
        }
    }
    assert!(off.is_empty(), "{off:#?}");
}

/// Every reversal PCSX2 measured (the fixture's "throws" rows with the attack caught): the attacker (Sarah, Brad for
/// Akira, Goh for Brad) starts the caught attack 0.9 m away, the reverser inputs the row's command (4P+K, 1P+K, ...)
/// a few frames before it lands: its catch takes it, the reversal is the PS2's and deals type 6's damage, its victim
/// motion's ex_damage and half the caught attack's.
#[test]
fn every_reversal_is_the_ps2s() {
    let Some(root) = std::env::var_os("OK_VF4_ASSETS") else { return };
    let ps2: serde_json::Value = serde_json::from_slice(&std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../vf4eng_conv/tests/evo_ps2_moves.json")).unwrap()).unwrap();
    let m = kumite_vf4::manifest(std::path::Path::new(&root)).unwrap();
    let dir = |bank: &str| m["fighters"].as_array().unwrap().iter().find(|f| f["bank"] == bank).and_then(|f| f["dir"].as_str()).map(str::to_string);
    let mut off = Vec::new();
    let mut n = 0;
    for r in ps2["throws"].as_array().unwrap().iter().filter(|r| r.get(3).is_some()) {
        let (id, damage, label, caught) = (r[0].as_u64().unwrap() as u32, r[1].as_i64().unwrap() as i32, r[2].as_str().unwrap(), r[3].as_u64().unwrap() as u32);
        let code = label.split('_').nth(1).unwrap();
        let bank = match code {
            "BRD" => "MUE",
            "GOH" => "JDK",
            c => c,
        };
        let by = match code {
            "AKI" => "MUE",
            "BRD" => "JDK",
            _ => "SAR",
        };
        let (Some(me), Some(them)) = (dir(bank), dir(by)) else {
            eprintln!("{label}: not in the pack, skipped");
            continue;
        };
        let s = setup([&me, &them], "ARE").unwrap();
        let Some(attack) = s.fighters[1].names.get(&caught).cloned() else {
            off.push(format!("{label}: no attack {caught}"));
            continue;
        };
        let hs = s.fighters[1].moves.get(&attack).and_then(|m| m.hit_start).unwrap_or(10);
        // the command: its direction from the label (1P on the left: 4 is left), then P+K
        let cmd = label.split("_KA_").nth(1).and_then(|c| c.chars().next()).unwrap();
        let d = Buttons { left: matches!(cmd, '1' | '4'), right: matches!(cmd, '3' | '6'), down: matches!(cmd, '1' | '2' | '3'), ..Buttons::default() };
        let pk = Buttons { p: true, k: true, ..d };
        let mut f = Fight::new(&s);
        f.place(&s, 0.9);
        let mut got = String::new();
        let press = hs - 6;
        for t in -4..200 {
            if t == 0 {
                f.start(&s, 1, &attack);
            }
            let p1 = if t < press - 2 {
                Buttons::default()
            } else if t < press {
                d
            } else if t < press + 3 {
                pk
            } else {
                Buttons::default()
            };
            f.step(&s, [p1, Buttons::default()]);
            if f.f[0].state == State::Throw && s.fighters[0].names.get(&id).is_some_and(|x| *x == f.f[0].mot.name) {
                got.clone_from(&f.f[0].mot.name);
            }
        }
        n += 1;
        let dealt = kumite_vf4::fight::MAX_HP - f.f[1].hp;
        if got.is_empty() || dealt != damage {
            off.push(format!("{label} on {attack}: ours {got:?} {dealt}, PS2 {id} {damage}; {:?}", f.log));
        }
    }
    assert!(n > 0 && off.is_empty(), "{off:#?}");
}

/// ROME's fence breaks (ok_vf4_converter's tests/evo_ps2_moves.json "fence_breaks", PCSX2 vf4conv10: [Goh's attack,
/// the fence broke]): the knockdowns whose type 3 flags have 0x2000_0000 break it (the toe kick has the flag and no
/// knockdown).
#[test]
fn rome_fence_breaks_by_the_ps2s_flag() {
    let Some(s) = setup(["JDK", "SAR"], "ROM") else { return };
    assert!(s.stage.breakable, "stages.json: ROME's ring is a breakable fence");
    let ps2: serde_json::Value = serde_json::from_slice(&std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../vf4eng_conv/tests/evo_ps2_moves.json")).unwrap()).unwrap();
    for row in ps2["fence_breaks"].as_array().unwrap() {
        let id = row[0].as_u64().unwrap() as u32;
        let name = &s.fighters[0].names[&id];
        let flags = s.fighters[0].moves[name].attack.as_ref().unwrap().flags;
        // (the standing victim's knockdown: 0x400 or 0x800, rcc_attack_hit_sub)
        assert_eq!(flags & 0x2000_0000 != 0 && flags & 0xc00 != 0, row[1].as_bool().unwrap(), "{name} flags {flags:#x}");
    }
}
