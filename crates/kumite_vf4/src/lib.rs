//! Virtua Fighter 4 Evolution's own rules, separate from the Tekken games': the fight (`fight`), the command
//! recognizer (`ctrl`), from the pack ok_vf4_converter writes (`data`). Pure: no drawing, no sound, no clock.

pub mod camera;
pub mod cpu;
pub mod ctrl;
pub mod data;
pub mod fight;

use anyhow::{Context, Result};
use std::path::Path;

/// The pack's manifest (its game root's parent holds it; a folder given as the assets may hold it itself).
pub fn manifest(root: &Path) -> Result<serde_json::Value> {
    let at = [root.join("manifest.json"), root.join("../manifest.json")];
    let bytes = at.iter().find_map(|p| kumite_fs::read(p).ok()).context("the Virtua Fighter 4 pack has no manifest.json")?;
    serde_json::from_slice(&bytes).context("manifest.json: not JSON")
}

/// A fight's setup: fighters `dirs` (AKI, LAU, ...; the second in its 2P costume when both are the same) on stage
/// `stage` (ARE, NYC, ...), from the pack's game root `root`.
pub fn setup(root: &Path, dirs: [&str; 2], stage: &str) -> Result<fight::Setup> {
    let m = manifest(root)?;
    let common = data::Common::load(root)?;
    let a = data::Fighter::load(root, &m, &common, dirs[0], 0)?;
    let b = data::Fighter::load(root, &m, &common, dirs[1], usize::from(dirs[0] == dirs[1]))?;
    let floor_y = m["stages"].as_array().into_iter().flatten().find(|s| s["code"].as_str() == Some(stage)).and_then(|s| s["floor_y"].as_f64()).context("no such stage in the pack")? as f32;
    let scripts = [ctrl::Script::new(&a.ctrl), ctrl::Script::new(&b.ctrl)];
    let stage = fight::Stage::new(&common, stage, floor_y);
    Ok(fight::Setup { common, fighters: [a, b], scripts, stage })
}
