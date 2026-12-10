//! The set chooser against the game's own (`ee` running SLUS_200.71, doa2core re/ctrace.py): VERSUS Kasumi vs Ayane,
//! both pads random; per chooser call what it read (both sides' player structs and globals, the side's ring, the
//! fight's globals) and what it left. Needs the pack's gameplay (OK_DOA2_ASSETS = the pack's game root).
#![allow(clippy::unwrap_used, clippy::panic)] // tests: a failure stops them

use kumite_doa2::chooser::{self, Common, Fighter};
use kumite_doa2::commands::{Fight, Input, Ring, Side};
use serde_json::Value;

/// Callees not ported yet (the CPU, tag battles, Hitomi's and character 24's specials): calls that reach them are
/// skipped.
const UNPORTED: [&str; 5] = ["20e528", "20ed18", "212c88", "212d60", "203c48"];

fn side(names: &[String], v: &[Value], ring: Ring) -> Side {
    let mut s = Side { ring, ..Side::default() };
    for (k, x) in names.iter().zip(v) {
        let n = x.as_i64().unwrap();
        match k.as_str() {
            "chr" => s.chr = n as u8,
            "b2" => s.b2 = n as u8,
            "health" => s.health = n as u16,
            "b26" => s.b26 = n as u16,
            "gd40" => s.gd40 = n as u16,
            "fb90" => s.fb90 = n as u8,
            "action" => s.action = n as u16,
            "next" => s.next = n as u16,
            "b32" => s.b32 = n as u8,
            "state" => s.state = n as u8,
            "b34" => s.b34 = n as u8,
            "b35" => s.b35 = n as u8,
            "b37" => s.b37 = n as u8,
            "b39" => s.b39 = n as u8,
            "b3a" => s.b3a = n as i8,
            "b3b" => s.b3b = n as u8,
            "b41" => s.b41 = n as u8,
            "b42" => s.b42 = n as u8,
            "b44" => s.b44 = n as u8,
            "b48" => s.b48 = n as u8,
            "b4a" => s.b4a = n as u8,
            "b4b" => s.b4b = n as u8,
            "b50" => s.b50 = n as u16,
            "b5a" => s.b5a = n as u8,
            "b5b" => s.b5b = n as u8,
            "b62" => s.b62 = n as u8,
            "f10" => s.f10 = f32::from_bits(n as u32),
            "facing" => s.facing = n as u8,
            "gbd0" => s.gbd0 = n as u32,
            "gd8" => s.gd8 = n as u16,
            "gbe0" => s.gbe0 = n as u32,
            "gf8" => s.gf8 = n as i32,
            "gc00" => s.gc00 = n as i32,
            "gc10" => s.gc10 = n as i32,
            "gc38" => s.gc38 = n as u8,
            "gc40" => s.gc40 = n as u8,
            "g48" => s.g48 = n as u16,
            "g50" => s.g50 = n as u16,
            "gc58" => s.gc58 = n as u8,
            "gc60" => s.gc60 = n as u8,
            "gc68" => s.gc68 = n as u8,
            "g78" => s.g78 = n as u16,
            "g80" => s.g80 = n as u16,
            "g90" => s.g90 = n as i16,
            "g98" => s.g98 = n as i16,
            "ga0" => s.ga0 = n as u8,
            "gcb8" => s.gcb8 = n as i16,
            "gcc0" => s.gcc0 = n as i16,
            "gcc8" => s.gcc8 = n as u8,
            "gcd0" => s.gcd0 = n as u8,
            "count" => s.count = n as i8,
            "gd30" => s.gd30 = n as u8,
            "gd48" => s.gd48 = n as u16,
            "gd70" => s.gd70 = n as u8,
            "gd78" => s.gd78 = n as u8,
            "gd80" => s.gd80 = n as i16,
            "gd98" => s.gd98 = n as i16,
            "gda0" => s.gda0 = n as u8,
            "gdd0" => s.gdd0 = f32::from_bits(n as u32),
            "x2e78" => s.x2e78 = n as u8,
            "fc00" => s.fc00 = n as u8,
            "f9a2" => s.f9a2 = n as u8,
            "e3a8" => s.e3a8 = n as u8,
            "e248" => s.e248 = n as u8,
            q if q.starts_with("queue") => s.queue[usize::from(q.as_bytes()[5] - b'0')] = n as u16,
            other => panic!("field {other}"),
        }
    }
    s
}

fn fight(names: &[String], v: &[Value], sides: [Side; 2]) -> Fight {
    let mut f = Fight { sides, ..Fight::default() };
    for (k, x) in names.iter().zip(v) {
        let n = x.as_i64().unwrap();
        match k.as_str() {
            "c84" => f.c84 = n as u8,
            "mode" => f.mode = n as u8,
            "c8a" => f.c8a = n as u8,
            "d91" => f.d91 = n as u8,
            "d92" => f.d92 = n as u8,
            "e45a" => f.e45a = n as u8,
            "e452" => f.e452 = n as u8,
            "e4e1" => f.e4e1 = n as u8,
            "dbe8" => f.dbe8 = n as i32,
            "dbec" => f.dbec = n as i32,
            "dbf0" => f.dbf0 = n as i32,
            "dbf4" => f.dbf4 = n as i32,
            "action" => f.action = n as u16,
            "x5b1a10" => f.x5b1a10 = n as u8,
            "ef60" => f.ef60 = n as u8,
            "db90" => f.db90 = n as u32,
            other => panic!("field {other}"),
        }
    }
    f
}

#[test]
fn the_chooser_does_what_the_game_does() {
    let Some(root) = std::env::var_os("OK_DOA2_ASSETS") else { return };
    let root = std::path::PathBuf::from(root).join("gameplay");
    let json = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(root.join(format!("{name}.json"))).unwrap()).unwrap();
    let d = [Fighter::from_json(&json("kasumi")).unwrap(), Fighter::from_json(&json("ayane")).unwrap()];
    let common = Common::from_json(&json("common")).unwrap();
    let t: Value = serde_json::from_str(include_str!("chooser_vs_kasumi_ayane.json")).unwrap();
    let names = |k: &str| t["fields"][k].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let (pn, gn, fnames) = (names("player"), names("globals"), names("fight"));
    let fields: Vec<String> = pn.iter().chain(&gn).cloned().collect();
    let (mut run, mut skipped, mut changed) = (0, 0, 0);
    for c in t["calls"].as_array().unwrap() {
        if c["callees"].as_array().unwrap().iter().any(|x| UNPORTED.contains(&x.as_str().unwrap())) {
            skipped += 1;
            continue;
        }
        let at = c["side"].as_u64().unwrap() as usize;
        let r: Vec<u16> = c["ring"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u16).collect();
        let mut ring = Ring { newest: r[64] as u8, ..Ring::default() };
        for (e, v) in ring.at.iter_mut().zip(r.chunks(4)) {
            *e = Input { frames: v[0], held: v[1], new: v[2], mash: v[3] };
        }
        let sides = |v: &Value| {
            let s: Vec<Side> = (0..2).map(|p| side(&fields, v[p].as_array().unwrap(), if p == at { ring } else { Ring::default() })).collect();
            [s[0], s[1]]
        };
        let mut f = fight(&fnames, c["fight"].as_array().unwrap(), sides(&c["sides"]));
        let want = fight(&fnames, c["out"]["fight"].as_array().unwrap(), sides(&c["out"]["sides"]));
        changed += usize::from(f != want);
        chooser::choose(&mut f, [&d[0], &d[1]], &common, at);
        if f != want {
            let (a, b) = (format!("{f:?}"), format!("{want:?}"));
            let diff: Vec<String> = a.split(", ").zip(b.split(", ")).filter(|(x, y)| x != y).map(|(x, y)| format!("{x} (game: {y})")).collect();
            panic!("step {} side {at} callees {}: {}", c["step"], c["callees"], diff.join("; "));
        }
        run += 1;
    }
    eprintln!("{run} calls checked ({changed} changed something), {skipped} skipped");
    assert!(run > 100 && changed > 50, "{run} calls checked, {changed} changed, {skipped} skipped");
}
