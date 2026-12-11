//! The CPU player against the game's own (`ee` running SLUS_200.71, doa2core re/utrace.py on 0x2040C8, its return
//! 0x2024E0): VERSUS Kasumi vs Ayane from ee/vs.bin with player 2 made a CPU (+0 = 0), player 1 random (randpad 21).
//! Per call the RAM it read and what it left; our step from the RAM read must leave the game's CPU record, chosen
//! action and the side's +0x30 / +0x41. The trace (DOA2_CPU_TRACE, doa2core scratch/s24/u21.json) is game RAM, kept
//! out of the repository; needs the pack (OK_DOA2_ASSETS).
#![allow(clippy::unwrap_used, clippy::panic)] // tests: a failure stops them

use kumite_doa2::chooser::{Common, Fighter};
use serde_json::Value;

mod fields;

/// Callees not ported yet: calls that reach them are skipped.
const PORTED: [&str; 17] =
    ["202f50", "202f60", "202f70", "209920", "2b45f0", "20b1a8", "20b5a8", "20b5f0", "20b658", "20b960", "20b9b0", "20ba20", "20c530", "2bef20", "371c70", "398a70", "203260"];

#[test]
fn the_cpu_does_what_the_game_does() {
    let (Some(root), Some(trace)) = (std::env::var_os("OK_DOA2_ASSETS"), std::env::var_os("DOA2_CPU_TRACE")) else { return };
    let root = std::path::PathBuf::from(root).join("gameplay");
    let json = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(root.join(format!("{name}.json"))).unwrap()).unwrap();
    let d = [Fighter::from_json(&json("kasumi")).unwrap(), Fighter::from_json(&json("ayane")).unwrap()];
    let c = Common::from_json(&json("common")).unwrap();
    let t: Value = serde_json::from_slice(&std::fs::read(trace).unwrap()).unwrap();
    let mut ram = fields::Ram(Default::default());
    let (mut run, mut skipped) = (0, 0);
    for u in t["units"].as_array().unwrap() {
        ram.put(&u["in"]);
        if u["callees"].as_array().unwrap().iter().any(|x| !PORTED.contains(&x.as_str().unwrap())) {
            skipped += 1;
            continue;
        }
        let side = usize::from(ram.u8(0x64DC22));
        let mut f = fields::all(&ram, [0, 0]);
        kumite_doa2::cpu::choose(&mut f, [&d[0], &d[1]], &c, side);
        let mut out = fields::Ram(ram.0.clone());
        out.put(&u["out"]);
        let want = fields::all(&out, [0, 0]);
        let got = (f.cpu[side], f.action, f.sides[side].next, f.sides[side].b41, f.sides[side].gd48);
        let exp = (want.cpu[side], want.action, want.sides[side].next, want.sides[side].b41, want.sides[side].gd48);
        if got != exp {
            let diff: Vec<String> = (0..0xF8).filter(|&i| got.0 .0[i] != exp.0 .0[i]).map(|i| format!("+{i:x}: {:02x} (game {:02x})", got.0 .0[i], exp.0 .0[i])).collect();
            panic!("step {} callees {}: record {:?}; action / next / +0x41 / gd48 {:?} (game {:?})", u["step"], u["callees"], diff, (got.1, got.2, got.3, got.4), (exp.1, exp.2, exp.3, exp.4));
        }
        run += 1;
    }
    eprintln!("{run} calls equal, {skipped} skipped (unported callees)");
    assert!(run > 0);
}
