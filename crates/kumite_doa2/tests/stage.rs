//! The stages' draw code against the game's (`ee` running SLUS_200.71): which walls stage 12's draw 0x32E568 shows,
//! and how faded, by the eye, on every fight frame of doa2core's ee/rand.jsonl (2191 frames of stage 12); what stage
//! 9's draw 0x325578 draws where, on 47 frames of scratch/s21's m2 fight (every phase of its clock).
#![allow(clippy::unwrap_used, clippy::panic)] // tests: a failure stops them

use kumite_doa2::stage::{nine, walls, Nine};
use serde_json::Value;

/// stage_walls_vs.json: per frame the eye (3 big-endian f32 as hex) and per wall of the pack's list, in its order, the
/// game's draw: `-` none, `1` whole, `a` and an f32 the fade 0x2A9308 took.
#[test]
fn our_walls_are_the_games() {
    let Some(root) = std::env::var_os("OK_DOA2_ASSETS") else { return };
    let index: Value = serde_json::from_slice(&std::fs::read(std::path::Path::new(&root).join("stage_data/index.json")).unwrap()).unwrap();
    let walls = walls(&index["stage12"]["walls"]);
    assert_eq!(walls.len(), 38, "a pack with stage 12's walls");
    let fx: Value = serde_json::from_str(include_str!("stage_walls_vs.json")).unwrap();
    let frames = fx["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 2191);
    let f = |h: &str| f32::from_bits(u32::from_str_radix(h, 16).unwrap());
    for (k, line) in frames.iter().map(|l| l.as_str().unwrap()).enumerate() {
        let eye = [f(&line[0..8]), f(&line[8..16]), f(&line[16..24])];
        let mut rest = &line[24..];
        for w in &walls {
            let want = match &rest[..1] {
                "-" => None,
                "1" => Some(1.0),
                _ => Some(f(&rest[1..9])),
            };
            rest = &rest[if want.is_some_and(|a| a != 1.0) { 9 } else { 1 }..];
            assert_eq!(w.alpha(eye), want, "frame {k} chunk {}", w.chunk);
        }
    }
}

/// stage_nine_vs.json: per frame 0x325578's inputs (its clock, the clock the shaft was placed by, turn, moving object's place, the camera's yaw, the door
/// shown) and its draws grouped by matrix (the game's rows, to 4 places): [matrix, chunk table numbers], the flare
/// (chunk 233) left out.
#[test]
fn our_stage_nine_is_the_games() {
    let fx: Value = serde_json::from_str(include_str!("stage_nine_vs.json")).unwrap();
    let frames = fx.as_array().unwrap();
    assert_eq!(frames.len(), 47);
    let i = |v: &Value| i32::try_from(v.as_i64().unwrap()).unwrap();
    for f in frames {
        let n = Nine { t: i(&f["t"]), shaft: i(&f["shaft"]), turn: i(&f["turn"]), pick: i(&f["pick"]), yaw: i(&f["yaw"]) };
        assert_eq!(f["door"], -1, "all doors shown");
        let mut ours: Vec<(u32, [f32; 16])> = nine(&n).into_iter().map(|(k, m)| (k, std::array::from_fn(|j| m.0[j / 4][j % 4]))).collect();
        let mut want: Vec<(u32, [f32; 16])> = Vec::new();
        for d in f["draws"].as_array().unwrap() {
            let m: [f32; 16] = std::array::from_fn(|j| d[0][j].as_f64().unwrap() as f32);
            want.extend(d[1].as_array().unwrap().iter().map(|k| (u32::try_from(k.as_u64().unwrap()).unwrap(), m)));
        }
        let key = |d: &(u32, [f32; 16])| (d.0, d.1.map(|x| (x * 100.0).round() as i64));
        ours.sort_by_key(key);
        want.sort_by_key(key);
        assert_eq!(ours.len(), want.len(), "frame {} t {:#x}: {:?}", f["frame"], n.t, ours.iter().map(|d| d.0).collect::<Vec<_>>());
        for (a, b) in ours.iter().zip(&want) {
            assert!(a.0 == b.0 && a.1.iter().zip(&b.1).all(|(x, y)| (x - y).abs() < 2e-3), "frame {} t {:#x}: ours {a:?} the game's {b:?}", f["frame"], n.t);
        }
    }
}
