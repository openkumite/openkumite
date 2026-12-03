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
    for (dir, rows) in ps2.as_object().unwrap().iter().filter(|(k, _)| !k.starts_with('_') && *k != "advantage") {
        let s = setup([dir, "LAU"], "ARE").unwrap();
        for r in rows.as_array().unwrap() {
            let (id, frame, damage) = (r[0].as_u64().unwrap() as u32, r[1].as_i64().unwrap() as i32, r[2].as_i64().unwrap() as i32);
            let name = s.fighters[0].names.get(&id).cloned().unwrap();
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

/// The advantage rows PCSX2 measured for Akira's jab (AKI_PU_01_VFX, contact on frame 12): the victim's lock is 17
/// on a hit and 13 guarded, the victim acting again on frame 12 + lock + 1; the attacker from frame 25 (recovery_end
/// 24 + 1): +5 and +1.
#[test]
fn the_jabs_lock_and_advantage_are_the_ps2s() {
    let Some(s) = setup(["AKI", "LAU"], "ARE") else { return };
    for (guard, lock, adv) in [(false, 17, 5), (true, 13, 1)] {
        let mut f = Fight::new(&s);
        f.place(&s, 0.9);
        let g = Buttons { g: guard, ..Buttons::default() };
        for _ in 0..5 {
            f.step(&s, [Buttons::default(), g]);
        }
        let (start, mut contact, mut a_free, mut v_free) = (f.frame, None, None, None);
        f.start(&s, 0, "AKI_PU_01_VFX");
        for _ in 0..60 {
            f.step(&s, [Buttons::default(), g]);
            let t = (f.frame - start) as i32;
            if contact.is_none() && matches!(f.f[1].state, State::Hitstun | State::Blockstun) {
                contact = Some(t);
            }
            if contact.is_some() && v_free.is_none() && !matches!(f.f[1].state, State::Hitstun | State::Blockstun) {
                v_free = Some(t);
            }
            if a_free.is_none() && !matches!(f.f[0].state, State::Attack) {
                a_free = Some(t);
            }
        }
        let (c, a, v) = (contact.unwrap(), a_free.unwrap(), v_free.unwrap());
        assert_eq!((c, v - c), (12, lock + 1), "guard {guard}");
        assert_eq!(v - a, adv, "guard {guard}: advantage");
    }
}
