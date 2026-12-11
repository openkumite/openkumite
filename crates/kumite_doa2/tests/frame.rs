//! Our own fight frames against the game's (`ee` running SLUS_200.71, doa2core re/frame.py: the RAM at each frame's
//! start 0x2016F0): VERSUS Kasumi vs Ayane, both pads random (re/randpad.py seeds 21 / 22, idle 0.2 / 0.4). The fight is
//! read from the RAM once, at the first frame; then kumite_doa2::frame carries it, from the pads alone, and each
//! frame's result must equal the game's next frame. Needs the pack (OK_DOA2_ASSETS).
#![allow(clippy::unwrap_used, clippy::panic)] // tests: a failure stops them

use kumite_doa2::chooser::{Common, Fighter};
use kumite_doa2::input::Pad;
use serde_json::Value;

mod fields;

#[test]
fn our_frames_are_the_games() {
    let Some(root) = std::env::var_os("OK_DOA2_ASSETS") else { return };
    let Some(trace) = std::env::var_os("DOA2_TRACE") else { return };
    let root = std::path::PathBuf::from(root);
    let json = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(root.join(format!("gameplay/{name}.json"))).unwrap()).unwrap();
    let index: Value = serde_json::from_slice(&std::fs::read(root.join("motion/index.json")).unwrap()).unwrap();
    let mot = |name: &str| kumite_doa2::mot::Mot(std::fs::read(root.join("motion").join(index[name].as_str().unwrap())).unwrap());
    let mut d = [Fighter::from_json(&json("kasumi")).unwrap(), Fighter::from_json(&json("ayane")).unwrap()];
    (d[0].mot, d[1].mot) = (mot("kasumi"), mot("ayane"));
    let mut c = Common::from_json(&json("common")).unwrap();
    c.mot = mot("common");
    c.camera.bytes = std::fs::read(root.join("gameplay/camera.bin")).unwrap();
    let t: Value = serde_json::from_slice(&std::fs::read(trace).unwrap()).unwrap();
    let units = t["units"].as_array().unwrap();
    let mut ram = fields::Ram(Default::default());
    ram.put(&units[0]["in"]);
    let stages: Value = serde_json::from_slice(&std::fs::read(root.join("stage_data/index.json")).unwrap()).unwrap();
    let st = &stages[format!("stage{:02}", ram.u8(0x64E2E0 + u32::from(ram.u8(0x64E34E))))];
    let data = std::fs::read(root.join("stage_data").join(st["file"].as_str().unwrap())).unwrap();
    let g = kumite_doa2::ground::Ground::new(&st["ground"][usize::from(ram.u8(0x64E313))], &data).unwrap();
    let code = d.each_ref().map(|d| d.look_code.len() as u32);
    let mut f = fields::all(&ram, code);
    for (k, u) in units.iter().enumerate().skip(1) {
        let pads = [0u32, 1].map(|p| Pad::from_pad(ram.u16(0x5A5AE4 + 0x2C * p), ram.u16(0x5A5AEA + 0x2C * p)));
        kumite_doa2::frame(&mut f, [&d[0], &d[1]], &c, &g, pads);
        ram.put(&u["in"]);
        let want = fields::all(&ram, code);
        if f != want {
            panic!("frame {k} (step {}): {}", u["step"], diff(&format!("{f:#?}"), &format!("{want:#?}")));
        }
    }
    eprintln!("{} frames equal", units.len() - 1);
}

/// The lines of two pretty Debug texts that differ, each with its path (field names, element indices).
fn diff(a: &str, b: &str) -> String {
    // (indent, name, children seen)
    let mut path: Vec<(usize, String, usize)> = vec![(0, String::new(), 0)];
    let mut out = Vec::new();
    for (x, y) in a.lines().zip(b.lines()) {
        let (ind, t) = (x.len() - x.trim_start().len(), x.trim());
        if t.starts_with([']', '}', ')']) {
            path.pop();
            continue;
        }
        path.retain(|p| p.0 < ind || p.1.is_empty());
        let top = path.last_mut().map_or(0, |p| {
            p.2 += 1;
            p.2 - 1
        });
        let name = t.split_once(": ").map_or(top.to_string(), |(n, _)| n.to_owned());
        if x != y && out.len() < 400 {
            let p: Vec<&str> = path.iter().skip(1).map(|p| p.1.as_str()).collect();
            out.push(format!("{}.{name} = {} (game: {})", p.join("."), t, y.trim()));
        }
        if t.ends_with(['[', '{', '(']) {
            path.push((ind, name, 0));
        }
    }
    out.join("\n")
}
