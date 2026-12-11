//! The stages' draw code against the game's (`ee` running SLUS_200.71): which walls stage 12's draw 0x32E568 shows,
//! and how faded, by the eye, on every fight frame of doa2core's ee/rand.jsonl (2191 frames of stage 12).
#![allow(clippy::unwrap_used, clippy::panic)] // tests: a failure stops them

use kumite_doa2::stage::walls;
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
