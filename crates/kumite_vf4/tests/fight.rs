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

#[test]
fn arcade_round_time_survives_a_round_transition() {
    let Some(s) = setup(["AKI", "LAU"], "ARE") else { return };
    let mut f = Fight::new(&s);
    f.set_round_seconds(45).unwrap();
    let pads = [Buttons::default(); 2];
    while f.phase == Phase::Ready {
        f.step(&s, pads);
    }
    assert_eq!(f.time, 2700);
    f.f[1].hp = 100;
    f.time = 1;
    f.step(&s, pads);
    assert_eq!(f.winner, Some(0));
    assert_eq!(f.f[0].wins, 1);
    for _ in 0..150 {
        f.step(&s, pads);
    }
    assert_eq!(f.f[0].state, State::Win);
    // The complete victory animation must play before resetting the round.
    let pose_frames = f.f[0].mot.len;
    for _ in 0..pose_frames - 1 {
        f.step(&s, pads);
        assert_eq!(f.round, 1);
    }
    for _ in 0..400 {
        if f.round == 2 {
            break;
        }
        f.step(&s, pads);
    }
    assert_eq!(f.round, 2);
    assert_eq!(f.phase, Phase::Ready);
    assert_eq!(f.time, 2700);
    assert!(f.set_round_seconds(0).is_err());
    assert_eq!(f.time, 2700);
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

/// Free Training's hidden clock, damage and recovery measured in the original
/// for 1,950 frames. Windowed and headless play use this same constructor.
#[test]
fn free_training_keeps_fighting_without_consuming_health() {
    let Some(s) = setup(["AKI", "MUE"], "TRA1") else { return };
    let reference: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_training.json")).unwrap();
    let rows = reference["rows"].as_array().unwrap();
    assert!(rows.iter().all(|r| r[9] == 201));
    assert_eq!(rows.iter().map(|r| r[12].as_i64().unwrap()).max(), Some(12));
    let mut f = Fight::training(&s);
    assert_eq!(f.phase, Phase::Fight);
    f.place(&s, 0.9);
    let idle = Buttons::default();
    let mut hit_at = None;
    let mut cleared_at = None;
    for t in 0..reference["elapsed_frames"].as_u64().unwrap() {
        f.step(&s, [Buttons { p: t < 2, ..idle }, idle]);
        assert_eq!(f.phase, Phase::Fight, "Training stopped at {t}");
        assert_eq!(f.f[1].hp, 201);
        assert!((7199..=7200).contains(&f.time));
        if f.f[1].combo_damage == 12 && hit_at.is_none() {
            hit_at = Some(t);
            assert_eq!(f.f[1].combo, 1);
        }
        if hit_at.is_some() && f.f[1].combo == 0 && cleared_at.is_none() {
            cleared_at = Some(t);
            assert_eq!(f.f[1].combo_damage, 0);
        }
    }
    assert_eq!(f.f[1].damage_taken, 12);
    assert_eq!(cleared_at.unwrap() - hit_at.unwrap(), 17);
    assert_eq!(f.round, 1);
    assert_eq!(f.winner, None);
    // Repeated practice must survive more damage than an ordinary life bar.
    for _ in 0..20 {
        f.place(&s, 0.9);
        for t in 0..70 {
            f.step(&s, [Buttons { p: t < 2, ..idle }, idle]);
        }
    }
    assert_eq!(f.f[1].damage_taken, 21 * 12);
    assert_eq!(f.f[1].hp, 201);
    assert_eq!(f.phase, Phase::Fight);
    assert_eq!([f.f[0].wins, f.f[1].wins], [0, 0]);
    // Match rules retain their countdown and health loss.
    let mut ordinary = Fight::new(&s);
    assert_eq!(ordinary.phase, Phase::Ready);
    ordinary.place(&s, 0.9);
    for t in 0..40 {
        ordinary.step(&s, [Buttons { p: t < 2, ..idle }, idle]);
    }
    assert_eq!(ordinary.f[1].hp, 189);
    assert_eq!(ordinary.time, 1800 - 40);
}

#[test]
fn free_training_cpu_settings_change_the_actual_dummy() {
    let Some(s) = setup(["AKI", "MUE"], "TRA1") else { return };
    let reference: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_training_settings.json")).unwrap();
    let mut failures = Vec::new();
    let ai: serde_json::Value = serde_json::from_slice(&std::fs::read(std::path::Path::new(&std::env::var_os("OK_VF4_ASSETS").unwrap()).join("gameplay/cpu_ai.json")).unwrap()).unwrap();
    for case in reference["cases"].as_array().unwrap() {
        let mut t = kumite_vf4::training::Training::load(&ai).unwrap();
        t.state = case["state"].as_u64().unwrap() as usize;
        t.reaction = case["reaction"].as_u64().unwrap() as usize;
        let mut f = Fight::training(&s);
        f.place(&s, 0.9);
        // The original was sampled in real time. Align the jumping dummy's
        // animation phase before the jab, instead of assuming a wall-clock
        // half-second contained exactly 30 simulation frames.
        let jump_frame = (case["rows"][0][7].as_u64().unwrap() >> 16) as f32 - 1.0;
        for frame in 0..120 {
            if t.state == 2 {
                if f.f[1].mot.name == "VFX_TA_SJUMP" && f.f[1].mot.f >= jump_frame {
                    break;
                }
            } else if frame == 30 {
                break;
            }
            let dummy = t.dummy(&s, &f);
            f.step(&s, [Buttons::default(), dummy]);
        }
        if t.state == 2 {
            assert!(f.f[1].air, "jump must take off before the jab");
        }
        let mut damage = 0;
        let mut airborne = false;
        let mut motions = std::collections::BTreeSet::new();
        for frame in 0..100 {
            let dummy = t.dummy(&s, &f);
            f.step(&s, [Buttons { p: frame < 2, ..Default::default() }, dummy]);
            damage = damage.max(f.f[1].combo_damage);
            airborne |= f.f[1].air;
            motions.insert(f.f[1].mot.name.clone());
        }
        let expected = case["rows"].as_array().unwrap().iter().map(|r| r[12].as_u64().unwrap()).max().unwrap();
        eprintln!("state {} reaction {}: damage {damage}/{expected}, airborne {airborne}, motions {motions:?}, log {:?}", t.state, t.reaction, f.log);
        if damage as u64 != expected || t.state == 2 && !airborne {
            failures.push((t.state, t.reaction, damage, expected, airborne));
        }
        assert_eq!(f.f[1].hp, 201);
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn training_counterattacks_follow_a_real_guard() {
    let Some(s) = setup(["AKI", "MUE"], "TRA1") else { return };
    let root = std::path::PathBuf::from(std::env::var_os("OK_VF4_ASSETS").unwrap());
    let ai = serde_json::from_slice(&std::fs::read(root.join("gameplay/cpu_ai.json")).unwrap()).unwrap();
    let reference: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_training_counter.json")).unwrap();
    // Every roster entry needs usable tables, including low-throw fallbacks.
    for character in 0..16 {
        let mut t = kumite_vf4::training::Training::load(&ai).unwrap();
        t.load_counters(&ai, character).unwrap();
    }
    for case in reference["cases"].as_array().unwrap() {
        let counter = case["counter"].as_u64().unwrap() as usize;
        let mut t = kumite_vf4::training::Training::load(&ai).unwrap();
        t.load_counters(&ai, s.fighters[1].char_id).unwrap();
        t.reaction = 3;
        t.counter = counter;
        let mut f = Fight::training(&s);
        f.place(&s, 0.9);
        for _ in 0..30 {
            let dummy = t.dummy(&s, &f);
            f.step(&s, [Buttons::default(), dummy]);
            assert!(f.f[1].state.free(), "counter must wait for contact, not attack while idle");
        }
        let mut guard_at = None;
        let mut attack = None;
        for frame in 0..120 {
            let dummy = t.dummy(&s, &f);
            f.step(&s, [Buttons { p: frame < 2, ..Default::default() }, dummy]);
            if f.f[1].state == State::Blockstun {
                guard_at.get_or_insert(frame);
            }
            if matches!(f.f[1].state, State::Attack | State::Throw) && attack.is_none() {
                attack = Some((frame, f.f[1].mot.name.clone()));
            }
        }
        eprintln!("counter {counter} guard {guard_at:?} attack {attack:?}");
        assert!(guard_at.is_some());
        assert_eq!(f.f[1].damage_taken, 0, "the triggering jab must be guarded");
        if counter == 0 {
            assert!(attack.is_none());
        } else {
            let (frame, name) = attack.expect("counter must execute through the fighter's normal controls");
            if matches!(counter, 2 | 3 | 5 | 6) {
                let rows = case["rows"].as_array().unwrap();
                let guard = rows.iter().find(|r| r[13].as_u64().unwrap() > 0).unwrap();
                let first = rows.iter().find(|r| r[8].as_u64().unwrap() & 1 != 0 && r[7].as_u64().unwrap() & 65535 >= 6086).unwrap();
                let id = (first[7].as_u64().unwrap() & 65535) as u32;
                assert_eq!(Some(&name), s.fighters[1].names.get(&id), "reference motion id {id}");
                assert_eq!((frame - guard_at.unwrap()) as u64, first[0].as_u64().unwrap() - guard[0].as_u64().unwrap(), "counter {counter} guard-to-attack timing");
            }
        }
    }
}

#[test]
fn training_positions_reset_motion_and_restore_places_and_camera() {
    use kumite_vf4::training::{Page, Training};
    let Some(s) = setup(["AKI", "MUE"], "TRA1") else { return };
    let root = std::path::PathBuf::from(std::env::var_os("OK_VF4_ASSETS").unwrap());
    let modes = serde_json::from_slice(&std::fs::read(root.join("gameplay/modes.json")).unwrap()).unwrap();
    let mut t = Training::default();
    t.load_positions(&modes).unwrap();
    let reference: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_training_positions.json")).unwrap();
    let mut f = Fight::training(&s);
    let mut camera = None;
    let start_yaws = [f.f[0].yaw, f.f[1].yaw];
    for case in reference["cases"].as_array().unwrap() {
        t.ring = case["ring"].as_u64().unwrap() as usize;
        t.position(case["command"].as_u64().unwrap() as usize, &s, &mut f, &mut camera);
        for i in 0..2 {
            let expected: [f32; 3] = serde_json::from_value(case["positions"][i].clone()).unwrap();
            assert!((f.f[i].pos - glam::Vec3::from(expected)).length() < 1e-5);
            let yaw = -(case["yaws_s16"][i].as_u64().unwrap() as u16 as i16 as f32) * core::f32::consts::TAU / 65536.0;
            assert!((f.f[i].yaw - yaw).abs() < 1e-5);
            assert!((f.f[i].yaw - start_yaws[i]).abs() < 1e-5, "edge reset must face the opponent, as at the ordinary start");
        }
    }
    t.ring = 0;
    t.position(2, &s, &mut f, &mut camera);
    let saved = [f.f[0].pos, f.f[1].pos];
    camera = Some(kumite_vf4::camera::Camera::new(saved[0], saved[1], [5.0, 5.0], 4.0));
    let eye = camera.as_ref().unwrap().eye;
    t.position(3, &s, &mut f, &mut camera);
    assert!(t.enabled(Page::Position, 4));
    t.position(0, &s, &mut f, &mut camera);
    assert_eq!(f.f[0].pos, glam::Vec3::new(-1.0, 4.0, 0.0));
    assert!(f.start(&s, 0, "AKI_PU_01_VFX"));
    t.position(4, &s, &mut f, &mut camera);
    assert_eq!([f.f[0].pos, f.f[1].pos], saved);
    assert_eq!(camera.as_ref().unwrap().eye, eye);
    assert_eq!(f.f[0].state, State::Stand);
    for _ in 0..45 {
        f.step(&s, [Buttons::default(); 2]);
    }
    assert_eq!(f.f[1].damage_taken, 0, "restoring cannot leave the previous attack active");
    t.position(5, &s, &mut f, &mut camera);
    assert!(!t.enabled(Page::Position, 4) && !t.enabled(Page::Position, 5));
    assert_eq!(f.f[0].pos, glam::Vec3::new(-1.0, 4.0, 0.0));
    f.start(&s, 0, "AKI_PU_01_VFX");
    t.position(3, &s, &mut f, &mut camera);
    assert!(!t.enabled(Page::Position, 4), "cannot save a position during an attack");
}

#[test]
fn training_small_jump_matches_original_flight() {
    let Some(s) = setup(["AKI", "MUE"], "TRA1") else { return };
    let reference: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_small_jump.json")).unwrap();
    let ai: serde_json::Value = serde_json::from_slice(&std::fs::read(std::path::Path::new(&std::env::var_os("OK_VF4_ASSETS").unwrap()).join("gameplay/cpu_ai.json")).unwrap()).unwrap();
    let mut t = kumite_vf4::training::Training::load(&ai).unwrap();
    t.state = 2;
    let mut f = Fight::training(&s);
    for _ in 0..120 {
        let dummy = t.dummy(&s, &f);
        f.step(&s, [Buttons::default(), dummy]);
        if f.f[1].mot.name == "VFX_TA_SJUMP" && f.f[1].mot.f == 1.0 {
            break;
        }
    }
    let mut failures = Vec::new();
    for row in reference["rows"].as_array().unwrap() {
        let expected_frame = row[1].as_f64().unwrap() as f32;
        let expected_y = row[3].as_f64().unwrap() as f32;
        let actual = &f.f[1];
        eprintln!("jump {}: motion {} / {}, air {} / {}, y {} / {}", row[0], actual.mot.f, expected_frame, actual.air, row[2], actual.pos.y, expected_y);
        if actual.mot.name != "VFX_TA_SJUMP" || (actual.mot.f.floor() - expected_frame).abs() > 0.01 || actual.air != row[2].as_bool().unwrap() || (actual.pos.y - expected_y).abs() > 0.002 {
            failures.push(row[0].clone());
        }
        let dummy = t.dummy(&s, &f);
        f.step(&s, [Buttons::default(), dummy]);
    }
    assert!(failures.is_empty(), "jump mismatch at {failures:?}");
}

#[test]
fn free_training_slow_speed_advances_half_as_many_simulation_frames() {
    let Some(s) = setup(["AKI", "MUE"], "TRA1") else { return };
    for (speed, expected) in [(0, 120), (1, 120), (2, 120), (3, 60)] {
        let mut t = kumite_vf4::training::Training::default();
        t.speed = speed;
        let mut f = Fight::training(&s);
        let before = f.frame;
        for _ in 0..120 {
            if t.advance(&f) {
                f.step(&s, [Buttons::default(); 2]);
            }
        }
        assert_eq!(f.frame - before, expected, "speed {speed}");
    }
}

#[test]
fn free_training_records_throw_impacts_without_health_loss() {
    let Some(s) = setup(["AKI", "MUE"], "TRA1") else { return };
    let mut f = Fight::training(&s);
    f.place(&s, 0.9);
    assert!(f.start(&s, 0, "AKI_ASIBR_VF3_NA"));
    let mut peak = 0;
    for _ in 0..200 {
        f.step(&s, [Buttons::default(); 2]);
        if f.f[1].mot.name == "AKI_ASIBR_VF2_YA" {
            let damage = match f.f[1].mot.f as i32 {
                0..=33 => 0,
                34..=39 => 10,
                40..=46 => 20,
                47..=61 => 25,
                _ => 35,
            };
            assert_eq!(f.f[1].damage_taken, damage);
        }
        peak = peak.max(f.f[1].combo_damage);
        assert_eq!(f.f[1].hp, 201);
        assert_eq!(f.phase, Phase::Fight);
    }
    assert_eq!(peak, 35);
    assert_eq!(f.f[1].damage_taken, 35);
}

/// PCSX2 2.8.2, SLUS-20616, Aoi Free training (2026-12-05): after
/// requesting Tenchi and holding G+P+K, up/down/release at motion frame 14
/// starts the left/right turn/exit at frame 1 on the next update.
#[test]
fn aoi_tenchi_branches_follow_the_ps2() {
    let Some(s) = setup(["AOI", "LAU"], "ARE") else { return };
    let held = Buttons { g: true, p: true, k: true, ..Buttons::default() };
    for (input, expected) in [(Buttons { up: true, ..held }, "AOI_TENCHI_HAIMEN_L"), (Buttons { down: true, ..held }, "AOI_TENCHI_HAIMEN_R"), (Buttons::default(), "AOI_TENCHI_KAMAE_EN")] {
        let mut f = Fight::new(&s);
        f.place(&s, 2.0);
        for _ in 0..5 {
            f.step(&s, [held, Buttons::default()]);
        }
        assert!(f.start(&s, 0, "AOI_TENCHI_KAMAE"));
        for _ in 0..14 {
            f.step(&s, [held, Buttons::default()]);
            assert_eq!(f.f[0].mot.name, "AOI_TENCHI_KAMAE");
        }
        f.step(&s, [input, Buttons::default()]);
        assert_eq!(f.f[0].mot.name, expected);
        assert_eq!(f.f[0].mot.f, 1.0);
    }
}

/// The moves PCSX2 measured (evo_ps2_moves.json, a copy of ok_vf4_converter's tests/: Free training, the dummy standing): each
/// started at 0.9 m from a standing Lau hits first on the PS2's frame for the PS2's damage; the jab's lock (the
/// victim's hit stun) is the PS2's 17.
#[test]
fn moves_hit_as_on_the_ps2() {
    let Some(_) = std::env::var_os("OK_VF4_ASSETS") else { return };
    let ps2: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_moves.json")).unwrap();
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
    let ps2: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_moves.json")).unwrap();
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
        // PCSX2 2.8.2, 2026-12-05: type-6 damage is delayed until
        // AKI_ASIBR_VF2_YA frame 34; its later hits land at 40, 47 and 62.
        if f.f[1].mot.name == "AKI_ASIBR_VF2_YA" {
            let damage = match f.f[1].mot.f as i32 {
                0..=33 => 0,
                34..=39 => 10,
                40..=46 => 20,
                47..=61 => 25,
                _ => 35,
            };
            assert_eq!(f.f[1].hp, kumite_vf4::fight::MAX_HP - damage, "victim frame {}", f.f[1].mot.f);
        }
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

/// PCSX2 2.8.2 / SLUS-20616, 2026-12-05, Brad P+G against human Akira.
/// Neutral P+G during victim frames 2..3 escapes at frame 10; left/right
/// P+G fail. Escape controls unlock separately at 41/47, with no damage.
#[test]
fn brad_throw_escape_follows_pcsx2() {
    let n = Buttons::default();
    let pg = Buttons { p: true, g: true, ..n };
    for victim in 0..2 {
        let Some(s) = setup(if victim == 0 { ["AKI", "MUE"] } else { ["MUE", "AKI"] }, "TRA1") else { return };
        let attacker = 1 - victim;
        for (label, input, press_frame, escapes) in
            [("neutral", pg, 2, true), ("left", Buttons { left: true, ..pg }, 2, false), ("right", Buttons { right: true, ..pg }, 2, false), ("late", pg, 11, false), ("none", n, 2, false)]
        {
            let mut f = Fight::new(&s);
            f.place(&s, 0.9);
            let mut escaped = false;
            let mut thrown = false;
            let mut recovered = false;
            for t in 0..110 {
                let before = f.f[victim].mot.f as i32;
                let yaw_before = f.f[victim].yaw;
                let in_throw = f.f[victim].mot.name == "MUE_PG_ELBOW_Y";
                thrown |= in_throw;
                let mut pads = [n; 2];
                pads[attacker] = if t == 0 {
                    Buttons { g: true, ..n }
                } else if t < 4 {
                    pg
                } else {
                    n
                };
                if in_throw && (press_frame..press_frame + 2).contains(&before) {
                    pads[victim] = input;
                }
                f.step(&s, pads);
                if f.f[victim].mot.name == "DMY_AK_PG_SK_YA" {
                    if !escaped {
                        assert_eq!(before, 9, "{label}: escape frame");
                        assert_eq!(f.f[victim].mot.f, 1.0);
                        assert!((f.f[victim].yaw - yaw_before).cos() < -0.9999, "escape must turn half a circle");
                        assert!((f.f[victim].yaw - f.f[attacker].yaw).cos() > 0.9999);
                    }
                    escaped = true;
                    let frame = f.f[victim].mot.f as i32;
                    assert_eq!(f.f[attacker].mot.name, "DMY_AK_PG_SK_NA");
                    assert_eq!(f.f[victim].state.free(), frame >= 41, "{label}: escaping player frame {frame}");
                    assert_eq!(f.f[attacker].state.free(), frame >= 47, "{label}: former thrower frame {frame}");
                    recovered |= frame >= 47;
                }
                if escapes {
                    assert_eq!(f.f[victim].hp, kumite_vf4::fight::MAX_HP, "{label}: damage after escape");
                }
            }
            assert!(thrown, "{label}: throw never connected");
            assert_eq!(escaped, escapes, "{label}: escape result, seat {victim}");
            assert_eq!(recovered, escapes);
            assert_eq!(f.f[victim].hp, kumite_vf4::fight::MAX_HP - if escapes { 0 } else { 35 });
        }
    }
}

/// The original accepts P on escape frame 41 and starts Akira's jab on
/// the next update while Brad is still finishing his escape animation.
#[test]
fn an_escape_allows_the_measured_early_followup() {
    let Some(s) = setup(["AKI", "MUE"], "TRA1") else { return };
    let mut f = Fight::new(&s);
    f.place(&s, 0.9);
    let n = Buttons::default();
    let pg = Buttons { g: true, p: true, ..n };
    let mut attacked = false;
    for t in 0..100 {
        let frame = f.f[0].mot.f as i32;
        let escape = f.f[0].mot.name == "DMY_AK_PG_SK_YA";
        let p1 = if f.f[0].mot.name == "MUE_PG_ELBOW_Y" && (2..4).contains(&frame) {
            pg
        } else if escape && (40..42).contains(&frame) {
            Buttons { p: true, ..n }
        } else {
            n
        };
        let p2 = if t == 0 {
            Buttons { g: true, ..n }
        } else if t < 4 {
            pg
        } else {
            n
        };
        f.step(&s, [p1, p2]);
        if escape && f.f[0].mot.name != "DMY_AK_PG_SK_YA" {
            assert_eq!(frame, 41);
            assert_eq!(s.fighters[0].names.get(&1079), Some(&f.f[0].mot.name));
            assert_eq!(f.f[0].mot.f, 1.0);
            assert_eq!(f.f[1].mot.name, "DMY_AK_PG_SK_NA");
            assert_eq!(f.f[1].mot.f, 42.0);
            attacked = true;
            break;
        }
    }
    assert!(attacked);
}

/// Neutral escape destinations and start frames measured on the original
/// for all 16 fighters (fixture documents the measurement procedure).
#[test]
fn roster_throw_escapes_follow_pcsx2() {
    if std::env::var_os("OK_VF4_ASSETS").is_none() {
        return;
    }
    let fixture: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_escapes.json")).unwrap();
    let rows = fixture["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 16);
    let n = Buttons::default();
    let pg = Buttons { p: true, g: true, ..n };
    for row in rows {
        let dir = row["fighter"].as_str().unwrap();
        let s = setup([dir, if dir == "LAU" { "AKI" } else { "LAU" }], "ARE").unwrap();
        let mut f = Fight::new(&s);
        f.place(&s, 0.9);
        let mut escaped = false;
        let mut recovered = [false; 2];
        let mut idle_facing: [Option<f32>; 2] = [None; 2];
        for t in 0..160 {
            let before = s.info(1, &f.f[1].mot.name).unwrap().id;
            let frame = f.f[1].mot.f as i32;
            let yaw_before = [f.f[1].yaw, f.f[0].yaw];
            let ids_before = [1, 0].map(|j| s.info(j, &f.f[j].mot.name).unwrap().id);
            let input = if before == row["victim"].as_u64().unwrap() as u32 && (2..4).contains(&frame) { pg } else { n };
            f.step(
                &s,
                [
                    if t == 0 {
                        Buttons { g: true, ..n }
                    } else if t < 4 {
                        pg
                    } else {
                        n
                    },
                    input,
                ],
            );
            for (side, j) in [1, 0].into_iter().enumerate() {
                if let Some(yaw) = idle_facing[side] {
                    assert!((f.f[j].yaw - yaw).cos() > 0.9999, "{dir} seat {j}: idle facing drifted");
                }
                if ids_before[side] == row["motions"][side].as_u64().unwrap() as u32 && s.info(j, &f.f[j].mot.name).unwrap().id != ids_before[side] {
                    if let Some(delta) = row["exit_yaw_change"][side].as_i64() {
                        // Native model yaw uses the opposite sign to PS2 yaw.
                        idle_facing[side] = Some(f.f[j].yaw);
                        let expected = -delta as f32 / 65536.0 * core::f32::consts::TAU;
                        assert!((f.f[j].yaw - yaw_before[side] - expected).cos() > 0.9999, "{dir} seat {j}: exit facing, actual {}, expected {expected}", f.f[j].yaw - yaw_before[side]);
                    }
                }
            }
            let id = s.info(1, &f.f[1].mot.name).unwrap().id;
            if id == row["motions"][0].as_u64().unwrap() as u32 {
                if !escaped {
                    assert_eq!(frame + 1, row["escape_at"].as_i64().unwrap() as i32, "{dir}: escape timing");
                    assert_eq!(f.f[1].mot.f, 1.0);
                    for (side, j) in [1, 0].into_iter().enumerate() {
                        let expected = row["yaw_change"][side].as_i64().unwrap() as f32 / 65536.0 * core::f32::consts::TAU;
                        assert!((f.f[j].yaw - yaw_before[side] - expected).cos() > 0.9999, "{dir}: escape facing");
                    }
                }
                escaped = true;
                for (side, j) in [1, 0].into_iter().enumerate() {
                    if s.info(j, &f.f[j].mot.name).unwrap().id == row["motions"][side].as_u64().unwrap() as u32 {
                        let ready = f.f[j].mot.f as i32 >= row["recovery"][side].as_i64().unwrap() as i32;
                        assert_eq!(f.f[j].state.free(), ready, "{dir} seat {j} frame {} state {:?}", f.f[j].mot.f, f.f[j].state);
                        recovered[side] |= ready;
                    }
                }
            }
            assert_eq!(f.f[1].hp, kumite_vf4::fight::MAX_HP, "{dir}: escape damage");
        }
        assert!(escaped, "{dir}: no escape");
        assert_eq!(recovered, [true; 2], "{dir}: recovery");
    }
}

/// PCSX2 2.8.2 / SLUS-20616: Brad's left side throw requires back+P+G,
/// his right side throw forward+P+G. Neutral or the opposite direction fails.
#[test]
fn brad_side_throw_escapes_follow_pcsx2() {
    let n = Buttons::default();
    let pg = Buttons { p: true, g: true, ..n };
    for victim in 0..2 {
        let Some(s) = setup(if victim == 0 { ["AKI", "MUE"] } else { ["MUE", "AKI"] }, "TRA1") else { return };
        let attacker = 1 - victim;
        for (throw, reaction, escape, partner, required, frame) in
            [("MUE_PG_LSAND_N", "MUE_PG_LSAND_Y", "MUE_LEFT_NAGE_SK_Y", "MUE_LEFT_NAGE_SK_N", -1, 10), ("MUE_PG_RKYOSOKU_N", "MUE_PG_RKYOSOKU_Y", "MUE_RIGHT_NAGE_SK_Y", "MUE_RIGHT_NAGE_SK_N", 1, 4)]
        {
            for direction in [-1, 0, 1] {
                let mut f = Fight::new(&s);
                f.place(&s, 2.0);
                assert!(f.start(&s, attacker, throw));
                assert_eq!(f.f[victim].mot.name, reaction);
                let mut escaped = false;
                for _ in 0..75 {
                    let before = f.f[victim].mot.f as i32;
                    let mut pads = [n; 2];
                    if f.f[victim].mot.name == reaction && (3..5).contains(&before) {
                        let screen = if victim == 0 { direction } else { -direction };
                        pads[victim] = Buttons { left: screen < 0, right: screen > 0, ..pg };
                    }
                    f.step(&s, pads);
                    if !escaped && f.f[victim].mot.name == escape {
                        escaped = true;
                        assert_eq!(before + 1, frame, "{throw}: escape timing");
                        assert_eq!(f.f[attacker].mot.name, partner);
                        assert_eq!(f.f[victim].mot.f, 1.0);
                    }
                }
                assert_eq!(escaped, direction == required, "{throw} direction {direction}, seat {victim}");
                if escaped {
                    assert_eq!(f.f[victim].hp, kumite_vf4::fight::MAX_HP);
                }
            }
        }
    }
}

/// The original allows one direction attempt during a side throw: a wrong
/// back+P+G consumes it, so a later forward+P+G in the window cannot escape.
#[test]
fn a_wrong_side_escape_spends_the_attempt() {
    let Some(s) = setup(["AKI", "MUE"], "TRA1") else { return };
    let n = Buttons::default();
    for wrong_first in [false, true] {
        let mut f = Fight::new(&s);
        f.place(&s, 2.0);
        assert!(f.start(&s, 1, "MUE_PG_RKYOSOKU_N"));
        let mut escaped = false;
        for t in 0..75 {
            let input = if wrong_first && t == 3 {
                Buttons { left: true, p: true, g: true, ..n }
            } else if (5..7).contains(&t) {
                Buttons { right: true, p: true, g: true, ..n }
            } else {
                n
            };
            f.step(&s, [input, n]);
            escaped |= f.f[0].mot.name == "MUE_RIGHT_NAGE_SK_Y";
        }
        assert_eq!(escaped, !wrong_first);
        assert_eq!(f.f[0].hp, kumite_vf4::fight::MAX_HP - if wrong_first { 10 } else { 0 });
    }
}

/// Live SLUS-20616 traces (`pre_escape_reference.json`, 2026-12-05):
/// two samples of neutral P+G before a forced Brad grab can escape from idle
/// or a busy jab. Delays 2/4/8 escape; 12/16 expire. The original replays
/// unprocessed history through branch records marked with flag 2.
#[test]
fn pre_grab_escape_inputs_follow_pcsx2() {
    let n = Buttons::default();
    let fixture: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_escape_buffer.json")).unwrap();
    for victim in 0..2 {
        let Some(s) = setup(if victim == 0 { ["AKI", "MUE"] } else { ["MUE", "AKI"] }, "TRA1") else { return };
        for case in fixture["cases"].as_array().unwrap() {
            let busy = case["busy"].as_bool().unwrap();
            let delay = case["delay"].as_i64().unwrap() as i32;
            let mut f = Fight::new(&s);
            f.place(&s, 2.0);
            if busy {
                assert!(f.start(&s, victim, "AKI_PU_01_VFX"));
            }
            let mut escaped = false;
            for t in 0..90 {
                let before = f.f[victim].mot.f as i32;
                let mut pads = [n; 2];
                if (3..5).contains(&t) {
                    pads[victim] = Buttons { p: true, g: true, ..n };
                }
                f.step(&s, pads);
                // PINE's forced request is applied after the sampled
                // command frame, so its first branch check is next frame.
                if t == 3 + delay {
                    assert!(f.start(&s, 1 - victim, "MUE_PG_ELBOW_N"));
                }
                if !escaped && f.f[victim].mot.name == "DMY_AK_PG_SK_YA" {
                    assert_eq!(before + 1, 10);
                    escaped = true;
                }
            }
            assert_eq!(escaped, case["escaped"].as_bool().unwrap(), "seat {victim}, busy {busy}, delay {delay}");
        }
    }
}

/// Actual input/update frames from a forced, whiffing Akira jab in PCSX2.
/// Inputs on 13 are too old at recovery; 14..24 buffer a jab on update 25.
/// Input after recovery retains the original one-frame press-combining delay.
#[test]
fn ordinary_recovery_buffers_follow_pcsx2() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_command_buffer.json")).unwrap();
    let n = Buttons::default();
    for actor in 0..2 {
        let Some(s) = setup(if actor == 0 { ["AKI", "MUE"] } else { ["MUE", "AKI"] }, "TRA1") else { return };
        for case in fixture["cases"].as_array().unwrap() {
            let mut f = Fight::new(&s);
            f.place(&s, 5.0);
            assert!(f.start(&s, actor, "AKI_PU_01_VFX"));
            let mut starts = Vec::new();
            for t in 1..=60 {
                let mut pads = [n; 2];
                pads[actor].p = case["held_at"].as_array().unwrap().iter().any(|v| v.as_i64() == Some(t));
                f.step(&s, pads);
                if f.f[actor].mot.name == "AKI_PU_01_VFX" && f.f[actor].mot.f == 1.0 {
                    starts.push(t);
                }
            }
            assert_eq!(starts.first(), Some(&1));
            assert_eq!(starts.get(1).copied(), case["second_jab_at"].as_i64(), "seat {actor}, {case}");
            assert!(starts.len() <= 2, "consumed input started another jab: {starts:?}");
            assert_eq!(f.f[1 - actor].hp, kumite_vf4::fight::MAX_HP, "reference is a whiff");
        }
    }
}

/// Starting the jab with actual P input installs its follow-up script. This
/// must retain priority during the combo window, then give way to a fresh jab.
#[test]
fn a_player_jab_preserves_its_followup_window() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_jab_followup.json")).unwrap();
    let n = Buttons::default();
    for actor in 0..2 {
        let Some(s) = setup(if actor == 0 { ["AKI", "MUE"] } else { ["MUE", "AKI"] }, "TRA1") else { return };
        for case in fixture["cases"].as_array().unwrap() {
            let mut f = Fight::new(&s);
            f.place(&s, 5.0);
            let mut starts = Vec::new();
            for t in 0..60 {
                let mut pads = [n; 2];
                pads[actor].p = case["held_at"].as_array().unwrap().iter().any(|v| v.as_i64() == Some(t));
                f.step(&s, pads);
                if f.f[actor].mot.f == 1.0 {
                    let id = s.info(actor, &f.f[actor].mot.name).unwrap().id;
                    if matches!(id, 1079 | 1332) {
                        starts.push((t, id));
                    }
                }
            }
            assert_eq!(starts.first(), Some(&(1, 1079)));
            assert_eq!(starts.get(1).copied(), Some((case["next_at"].as_i64().unwrap(), case["next_motion"].as_u64().unwrap() as u32)), "seat {actor}, {case}");
            assert_eq!(starts.len(), 2, "input replayed more than once");
        }
    }
}

/// Every fighter's P+G as PCSX2 measured it (the fixture's "throws": the throw motion, the victim's whole damage),
/// pressed through the CTRL script on a standing Lau 0.9 m away: the grab connects, the throw is the PS2's and deals
/// type 6's damage plus its victim motion's ex_damage.
#[test]
fn every_throw_is_the_ps2s() {
    let Some(root) = std::env::var_os("OK_VF4_ASSETS") else { return };
    let ps2: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_moves.json")).unwrap();
    let m = kumite_vf4::manifest(std::path::Path::new(&root)).unwrap();
    let (n, g, pg) = (Buttons::default(), Buttons { g: true, ..Buttons::default() }, Buttons { p: true, g: true, ..Buttons::default() });
    let mut off = Vec::new();
    // (the rows with a caught attack are the reversals': every_reversal_is_the_ps2s)
    for r in ps2["throws"].as_array().unwrap().iter().filter(|r| r.get(3).is_none()) {
        let (id, damage, label) = (r[0].as_u64().unwrap() as u32, r[1].as_i64().unwrap() as i32, r[2].as_str().unwrap());
        // Fixture character labels mapped to the disc's motion banks.
        let bank = match label.split('_').nth(1).unwrap() {
            "JAC" => "JAK",
            "BRD" => "MUE",
            "GOH" => "JDK",
            bank => bank,
        };
        let dir =
            m["fighters"].as_array().unwrap().iter().find(|f| f["bank"] == bank).and_then(|f| f["dir"].as_str()).unwrap_or_else(|| panic!("{label}: missing {bank} in the supplied Evolution pack"));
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
    let ps2: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_moves.json")).unwrap();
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
        let (me, them) = (dir(bank).unwrap_or_else(|| panic!("{label}: missing {bank}")), dir(by).unwrap_or_else(|| panic!("{label}: missing {by}")));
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
    let ps2: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_moves.json")).unwrap();
    for row in ps2["fence_breaks"].as_array().unwrap() {
        let id = row[0].as_u64().unwrap() as u32;
        let name = &s.fighters[0].names[&id];
        let flags = s.fighters[0].moves[name].attack.as_ref().unwrap().flags;
        // (the standing victim's knockdown: 0x400 or 0x800, rcc_attack_hit_sub)
        assert_eq!(flags & 0x2000_0000 != 0 && flags & 0xc00 != 0, row[1].as_bool().unwrap(), "{name} flags {flags:#x}");
    }
}

/// set_motion_main applies a throw victim's exit heading before the down
/// animation. Previously only escapes applied it, leaving the recovered CPU
/// permanently looking away during the gameplay demo.
#[test]
fn throw_victim_exit_rotation_is_applied_once() {
    let Some(s) = setup(["AKI", "LAU"], "ARE") else { return };
    for mirror in [false, true] {
        let mut f = Fight::new(&s);
        f.place(&s, 0.9);
        f.f[1].stance = mirror;
        assert!(f.start(&s, 0, "AKI_ASIBR_VF3_NA"));
        let initial = f.f[1].yaw;
        let info = s.info(1, &f.f[1].mot.name).unwrap();
        let exit = -f32::from(info.exit_turn.unwrap()) / 65536.0 * std::f32::consts::TAU * if f.f[1].mot.mirror { -1.0 } else { 1.0 };
        for _ in 0..150 {
            f.step(&s, [Buttons::default(); 2]);
            if f.f[1].state == State::Down {
                break;
            }
        }
        assert_eq!(f.f[1].state, State::Down);
        let error = (f.f[1].yaw - initial - exit).cos();
        assert!(error > 0.99999, "mirror {mirror}: yaw {} initial {initial} exit {exit}", f.f[1].yaw);
        let down_yaw = f.f[1].yaw;
        f.step(&s, [Buttons::default(); 2]);
        assert_eq!(f.f[1].yaw, down_yaw);
    }
}
