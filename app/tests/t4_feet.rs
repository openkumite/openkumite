//! The fighters' feet on a Tekken 4 arena's ground: each arena's CPU fight run headless to nine moments (a round), each foot's
//! skin (its vertices as drawn, the foot IK's pose) against the ground under each vertex (the game's log, "sole I
//! foot_X: Y ground G gap D own C"). No foot more than 2 cm under the ground; a fighter's lower foot not 2-10 cm over it
//! more than its motion lifts it over the fight's floor (C; higher: in the air); no node past the walls ("inwall I: ...",
//! each step). Tekken 4's wall reactions happen on its arenas (the sim's "wall Splat / Hit / Slide" lines; at least one splat
//! over the twelve rounds). OK_T4_ROOT: a game folder with the Tekken Tag and Tekken 4 packs; skipped without it or a GPU.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // tests: a failure stops them

mod common;

use std::path::PathBuf;
use std::process::Command;

#[test]
fn tekken4_fighters_stand_on_the_ground() {
    let Some(root) = std::env::var_os("OK_T4_ROOT").map(PathBuf::from).filter(|r| r.join("packs/t4/manifest.json").is_file()) else {
        return eprintln!("skipping: no OK_T4_ROOT");
    };
    let dir = std::env::temp_dir().join(format!("openkumite_t4_feet_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("openkumite_game"), "ttt").unwrap();
    let mut bad = vec![];
    let mut walls = std::collections::BTreeMap::new();
    let runs: Vec<(u32, &str)> = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 16].into_iter().flat_map(|v| ["330", "700", "1100", "1500", "1900", "2300", "2700", "3100", "3500"].map(|f| (v, f))).collect();
    let logs = common::four_at_a_time(&runs, |(v, frames)| {
        let o = Command::new(env!("CARGO_BIN_EXE_openkumite"))
            .arg("--assets")
            .arg(&root)
            .args(["--mode", "ttt-vs", "--stage", &(200 + v).to_string(), "--ai", "1,2", "--size", "320x240", "--frames", frames, "--shot"])
            .arg(dir.join(format!("{v}_{frames}.png")))
            .env("OPENKUMITE_SAVE_DIR", &dir)
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stderr).into_owned()
    });
    for ((v, frames), log) in runs.iter().zip(&logs) {
        // (its wall reactions up to this moment: the round's last moment has them all)
        let seen: Vec<String> = log.lines().filter_map(|l| l.split_once("ttt: wall ")).map(|(_, w)| w.split(':').next().unwrap_or_default().to_string()).collect();
        walls.insert(v, seen);
        // ("I foot_X: Y ground G gap D own C at X Z")
        let num = |f: &str, k: usize| f.split_whitespace().nth(k).and_then(|d| d.parse::<f32>().ok()).unwrap();
        // (its gap over what the motion's own clearance over the fight's floor leaves)
        let soles: Vec<(&str, f32, f32)> = log.lines().filter_map(|l| l.split_once("sole ")).map(|(_, f)| (f, num(f, 6), num(f, 6) - num(f, 8).max(0.0))).collect();
        if soles.is_empty() {
            return eprintln!("skipping: no fight drawn (a GPU?):\n{log}");
        }
        // (no node of either fighter past the walls, any step up to this moment: the walls themselves, not the walk
        // grid, whose margin a splat's body comes inside)
        for l in log.lines().filter(|l| l.contains("inwall ")) {
            bad.push(format!("arena {v} at {frames}: in a wall: {l}"));
        }
        for (f, gap, _) in &soles {
            if *gap < -0.02 {
                bad.push(format!("arena {v} at {frames}: sinks: {f}"));
            }
        }
        for i in ["0 ", "1 "] {
            let low = soles.iter().filter(|s| s.0.starts_with(i)).map(|s| s.2).fold(f32::MAX, f32::min);
            if (0.02..0.10).contains(&low) {
                bad.push(format!("arena {v} at {frames}: fighter {i}floats {low}"));
            }
        }
    }
    eprintln!("wall reactions by arena: {walls:?}");
    assert!(walls.values().flatten().any(|w| w == "Splat"), "no wall splat in twelve rounds: {walls:?}");
    assert!(bad.is_empty(), "{bad:#?}");
    let _ = std::fs::remove_dir_all(&dir);
}
