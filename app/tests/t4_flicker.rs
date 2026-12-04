//! No Tekken 4 arena blinks: each one's fight (the fighters standing, the camera swaying with them) drawn 40 frames in
//! a row, a pixel that jumps in brightness and back on the next frame three times or more is a blink (layers fighting
//! for depth, a texture's frames swapped wrongly, a pass toggling); the arenas' own animations (slides, fades, the
//! crowd, the fighters) change smoothly. An arena blinks when it has more than twice Tekken Tag's own arenas' (their
//! fine edges shimmer as the camera sways); Building's and Parking's floors fighting their layers had 6 to 9 times. OK_T4_ROOT: a game folder with the Tekken Tag and Tekken 4 packs
//! (`packs/ttt`, `packs/t4`); skipped without it or a GPU. A failing arena leaves its blink map (white: blinks).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // tests: a failure stops them

use std::path::{Path, PathBuf};
use std::process::Command;

/// The PNG's luma (0-255), its width.
fn luma(file: &Path) -> Option<(Vec<i16>, usize)> {
    let mut r = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(file).ok()?)).read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let px = info.color_type.samples();
    let l = buf[..info.buffer_size()].chunks(px).map(|p| ((u32::from(p[0]) * 3 + u32::from(p[1]) * 6 + u32::from(p[2])) / 10) as i16).collect();
    Some((l, info.width as usize))
}

/// Per pixel, the frames it jumps by more than 48 and back on the next.
fn blinks(frames: &[Vec<i16>]) -> Vec<u8> {
    let mut n = vec![0u8; frames[0].len()];
    for w in frames.windows(3) {
        for (i, c) in n.iter_mut().enumerate() {
            let (a, b) = (w[1][i] - w[0][i], w[2][i] - w[1][i]);
            if a.abs() > 48 && b.abs() > 48 && a.signum() != b.signum() {
                *c = c.saturating_add(1);
            }
        }
    }
    n
}

#[test]
fn blinks_count_only_what_jumps_and_comes_back() {
    let f = |v: i16| vec![v; 2];
    assert_eq!(blinks(&[f(0), f(100), f(0), f(100), f(0)]), vec![3, 3]);
    assert_eq!(blinks(&[f(0), f(60), f(120), f(180), f(240)]), vec![0, 0]);
}

#[test]
fn no_tekken4_arena_blinks() {
    let Some(root) = std::env::var_os("OK_T4_ROOT").map(PathBuf::from).filter(|r| r.join("packs/t4/manifest.json").is_file()) else {
        return eprintln!("skipping: no OK_T4_ROOT");
    };
    let dir = std::env::temp_dir().join(format!("openkumite_t4_flicker_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("openkumite_game"), "ttt").unwrap();
    // (arena `stage`'s blinks per pixel, its picture's width; None without pictures)
    let run = |stage: usize| -> Option<(Vec<u8>, usize)> {
        let shot = dir.join(format!("a{stage}.png"));
        let o = Command::new(env!("CARGO_BIN_EXE_openkumite"))
            .arg("--assets")
            .arg(&root)
            .args(["--mode", "ttt-vs", "--stage", &stage.to_string(), "--size", "640x360", "--frames", "400", "--shots", "40", "--shot"])
            .arg(&shot)
            .env("OPENKUMITE_SAVE_DIR", &dir)
            .output()
            .unwrap();
        let frames: Option<Vec<(Vec<i16>, usize)>> = (0..40).map(|k| luma(&shot.with_extension(format!("{k}.png")))).collect();
        let Some(frames) = frames else {
            eprintln!("skipping: no pictures (a GPU?):\n{}", String::from_utf8_lossy(&o.stderr));
            return None;
        };
        let width = frames[0].1;
        Some((blinks(&frames.into_iter().map(|f| f.0).collect::<Vec<_>>()), width))
    };
    let count = |n: &[u8]| n.iter().filter(|&&c| c >= 3).count();
    // (the camera's sway shimmers every arena's fine edges alike: Tekken Tag's own arenas 0 and 3 give the level)
    let mut level = 0;
    for stage in [0, 3] {
        let Some((n, _)) = run(stage) else { return };
        level = level.max(count(&n));
    }
    let mut bad = vec![];
    for v in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 16] {
        let Some((n, width)) = run(200 + v) else { return };
        eprintln!("arena {v}: {} blinking pixels (Tekken Tag's: {level})", count(&n));
        if count(&n) > 2 * level {
            let map = dir.join(format!("a{v}_blinks.png"));
            let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&map).unwrap()), width as u32, (n.len() / width) as u32);
            e.set_color(png::ColorType::Grayscale);
            e.write_header().unwrap().write_image_data(&n.iter().map(|&c| if c >= 3 { 255 } else { c * 60 }).collect::<Vec<u8>>()).unwrap();
            bad.push(format!("arena {v}: {} ({})", count(&n), map.display()));
        }
    }
    assert!(bad.is_empty(), "blinking: {bad:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
