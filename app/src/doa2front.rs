//! Dead or Alive 2 Hardcore's front (alpha): two costumes on a stage, headless (`--shot FILE.png --frames N`).
//! Options: `--p1 kas00 --p2 aya00 --stage stage12`, `--size WxH`; `--ee DUMP.jsonl:K` poses both fighters and the
//! camera as the game's own code had them on line K of a `doa2conv game --dump` (bone world matrices 0x48C4E0 +
//! 0x5C0 per player, camera 0x64E480 in SLUS_200.71), to compare our drawing with the game's.

use anyhow::{Context, Result};
use glam::{Mat4, Quat, Vec3};
use kumite_assets::{Character, Stage};
use kumite_doa2::stage::Wall;
use kumite_render::{Camera, Renderer, SkinVertex, SkinnedModel, StaticMesh, StaticVertex};
use std::path::Path;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// A costume as drawn: one skinned model a picture (its primitives' vertices only), and whether it is blended.
pub(crate) fn body(r: &Renderer, ch: &Character) -> Vec<(bool, SkinnedModel)> {
    // (the costumes' texture coordinates run past 0..1: the face's, v from -0.8, wraps as the GS's REPEAT does)
    let tex: Vec<_> = ch.textures.iter().map(|t| r.texture_tiled(t.width, t.height, &t.rgba)).collect();
    let mut models = Vec::new();
    for &[picture, start, end] in &ch.parts {
        let (Some(t), Some(used)) = (tex.get(picture), ch.indices.get(start..end)) else { continue };
        let mut at = std::collections::BTreeMap::new();
        let mut vertices: Vec<SkinVertex> = Vec::new();
        let indices: Vec<u32> = used
            .iter()
            .filter_map(|&i| {
                let v = ch.vertices.get(i as usize)?;
                let v = SkinVertex { pos: v.pos, uv: v.uv, joints: v.joints, weights: v.weights, normal: v.normal, look: v.look };
                Some(*at.entry(i).or_insert_with(|| {
                    vertices.push(v);
                    vertices.len() as u32 - 1
                }))
            })
            .collect();
        // (the pack's materials are all blended: the costume's pictures' alpha cuts its hair and edges)
        let blended = if start >= ch.blend_from { 0 } else { indices.len() };
        models.push((blended == 0, r.skinned(&vertices, &indices, blended, [blended; 2], t.clone())));
    }
    models
}

/// The stage as the game draws it: every chunk lifted 1 m (its draw matrix, 0x2A8900 called from 0x32E644, is a
/// translation by (0, 1, 0)): the fighters' and the camera's floor is at y = 1. The walls its draw code shows by the
/// eye (`walls`: stage_data's, kumite_doa2::stage) are kept with their vertices (`Scenery::shown`).
// shortcut: the lift is read from stage12's draws only; upgrade: check each stage's in an ee dump
pub(crate) fn stage(r: &Renderer, st: &Stage, walls: &[Wall]) -> Scenery {
    let tex: Vec<_> = st.textures.iter().map(|t| r.texture_tiled(t.width, t.height, &t.rgba)).collect();
    let mut out = Scenery { meshes: Vec::new(), walls: Vec::new() };
    for m in st.sky.iter().chain(&st.meshes) {
        let Some(t) = tex.get(m.texture) else { continue };
        let v: Vec<StaticVertex> = m.vertices.iter().map(|v| StaticVertex { pos: [v.pos[0], v.pos[1] + 1.0, v.pos[2]], uv: v.uv, color: v.color, cell: v.cell, normal: v.normal }).collect();
        let wall = m.chunk.and_then(|c| walls.iter().find(|w| w.chunk == c));
        // (a fading wall drawn through 0x2A9308: blended by its vertices' alpha)
        let blend = if wall.is_some_and(|w| w.fade) { 3 } else { m.blend };
        out.meshes.push(r.sorted_mesh(&v, &m.indices, t.clone()).blended(blend));
        if let Some(w) = wall {
            out.walls.push((out.meshes.len() - 1, w.clone(), v, 1.0));
        }
    }
    out
}

/// A stage's meshes and its walls: each wall mesh's index, wall, vertices and the alpha they are drawn with.
pub(crate) struct Scenery {
    meshes: Vec<StaticMesh>,
    walls: Vec<(usize, Wall, Vec<StaticVertex>, f32)>,
}

impl Scenery {
    /// The meshes the stage's draw code shows from the game's eye `eye` (0x64E480), fading walls faded.
    pub(crate) fn shown(&mut self, r: &Renderer, eye: [f32; 3]) -> Vec<&StaticMesh> {
        let mut hidden = vec![false; self.meshes.len()];
        for (k, w, v, drawn) in &mut self.walls {
            let Some(a) = w.alpha(eye) else {
                hidden[*k] = true;
                continue;
            };
            if a != *drawn {
                let faded: Vec<StaticVertex> = v.iter().map(|v| StaticVertex { color: [v.color[0], v.color[1], v.color[2], v.color[3] * a], ..*v }).collect();
                r.move_mesh(&mut self.meshes[*k], &faded);
                *drawn = a;
            }
        }
        self.meshes.iter().zip(hidden).filter(|m| !m.1).map(|m| m.0).collect()
    }
}

/// An ee dump's fight line: both fighters' 23 bone world matrices (the game's rows) and the camera (eye, target, fov
/// degrees).
fn ee_line(f: &serde_json::Value) -> Option<([[[f32; 16]; 23]; 2], Vec3, Vec3, f32)> {
    let v3 = |v: &serde_json::Value| Vec3::new(v[0].as_f64().unwrap_or(0.0) as f32, v[1].as_f64().unwrap_or(0.0) as f32, v[2].as_f64().unwrap_or(0.0) as f32);
    let bones = |p: usize| std::array::from_fn(|b| std::array::from_fn(|i| f["bones"][p][b][i].as_f64().unwrap_or(0.0) as f32));
    f["bones"].as_array().is_some_and(|b| b.len() == 2).then(|| ([bones(0), bones(1)], v3(&f["cam"]["eye"]), v3(&f["cam"]["tgt"]), f["cam"]["fov"].as_f64().unwrap_or(35.5) as f32))
}

/// Line `k` of an ee dump (its fight lines up to `k` move the costumes' chains: reset on the first, a step each after,
/// as 0x22B538 does each drawn frame): both fighters' bones and chain joints as the costumes' glb nodes' world
/// matrices, and the camera.
fn ee_frame(spec: &str, chains: &mut [kumite_doa2::chains::Chains; 2], ground: &kumite_doa2::ground::Ground, chars: &[Character; 2]) -> Result<([Vec<Mat4>; 2], Vec3, Vec3, f32)> {
    use kumite_doa2::vmath::Mat;
    let (file, k) = spec.rsplit_once(':').context("--ee DUMP.jsonl:LINE")?;
    let k: usize = k.parse().context("--ee: the line number")?;
    let text = kumite_fs::read(Path::new(file))?;
    let mut last = None;
    for line in text.split(|&b| b == b'\n').take(k + 1) {
        let f: serde_json::Value = serde_json::from_slice(line).unwrap_or_default();
        let Some(l) = ee_line(&f) else {
            last = None;
            continue;
        };
        for (p, c) in chains.iter_mut().enumerate() {
            let bones: [Mat; 23] = l.0[p].map(|m| Mat(std::array::from_fn(|r| std::array::from_fn(|i| m[4 * r + i]))));
            let inv: Vec<Mat> = bones.iter().take(15).map(Mat::rigid_inverse).collect();
            if last.is_none() {
                c.reset(&bones, &inv, ground);
            } else {
                c.step(&bones, &inv, ground);
            }
            // a PINE dump's chain nodes (doa2core ps2/pine.py) as the game had them
            let b: Option<Vec<u8>> = f["chains"][p].as_str().and_then(|h| (0..h.len() / 2).map(|i| u8::from_str_radix(h.get(2 * i..2 * i + 2)?, 16).ok()).collect());
            if let Some(b) = b {
                anyhow::ensure!(c.put(&b), "--ee: the line's chain nodes are not the costume's");
            }
        }
        last = Some(l);
    }
    let (bones, eye, target, fov) = last.context("--ee: that line is not in a fight")?;
    // the game's matrices are the bones' world places already (row vectors: its rows are glam's columns)
    let nodes = |p: usize| -> Vec<Mat4> {
        let game: [Mat; 23] = bones[p].map(|m| Mat(std::array::from_fn(|r| std::array::from_fn(|i| m[4 * r + i]))));
        let mut n: Vec<Mat4> = (0..chars[p].nodes.len()).map(|k| bones[p].get(k).map_or(Mat4::IDENTITY, |m| Mat4::from_cols_slice(m))).collect();
        let inv: Vec<Mat> = game.iter().take(15).map(Mat::rigid_inverse).collect();
        for (j, m) in chains[p].joints(&game, &inv) {
            if let Some(n) = n.get_mut(j) {
                *n = Mat4::from_cols_slice(&m.0.concat());
            }
        }
        n
    };
    Ok(([nodes(0), nodes(1)], eye, target, fov))
}

/// The costume's chains (`<id>.chains.json` beside its glb; none in packs before them) and the stage's ground
/// ([64E313] 0: its first).
pub(crate) fn chains_of(glb: &Path) -> kumite_doa2::chains::Chains {
    let v = kumite_fs::read(&glb.with_extension("chains.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    kumite_doa2::chains::Chains::from_json(&v.unwrap_or_default())
}

/// The stage's walls its draw code shows by the eye (none in packs before them).
fn walls_of(root: &Path, stage: &str) -> Vec<Wall> {
    let index: Option<serde_json::Value> = kumite_fs::read(&root.join("stage_data/index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    index.map(|i| kumite_doa2::stage::walls(&i[stage]["walls"])).unwrap_or_default()
}

fn ground_of(root: &Path, stage: &str) -> Result<kumite_doa2::ground::Ground> {
    let flat = || kumite_doa2::ground::Ground::new(&serde_json::json!({"flat": 1.0}), &[]);
    let index: Option<serde_json::Value> = kumite_fs::read(&root.join("stage_data/index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let g = index.and_then(|i| {
        let data = kumite_fs::read(&root.join("stage_data").join(i[stage]["file"].as_str()?)).ok()?;
        kumite_doa2::ground::Ground::new(&i[stage]["ground"][0], &data)
    });
    g.or_else(flat).context("the stage's ground")
}

pub fn shot(root: &Path, args: &[String], out: &Path) -> Result<()> {
    let size = arg(args, "--size").and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))).unwrap_or((640, 448));
    let (p1, p2, st) = (arg(args, "--p1").unwrap_or("kas00".into()), arg(args, "--p2").unwrap_or("aya00".into()), arg(args, "--stage").unwrap_or("stage12".into()));
    let setup = kumite_doa2::setup(root, [&p1, &p2], &st)?;
    let mut r = Renderer::headless(size.0, size.1)?;
    let chars = [Character::load(&setup.fighters[0])?, Character::load(&setup.fighters[1])?];
    let bodies = [body(&r, &chars[0]), body(&r, &chars[1])];
    let mut scenery = stage(&r, &Stage::load(&setup.stage)?, &walls_of(root, &st));
    let frame: usize = arg(args, "--frames").and_then(|f| f.parse().ok()).unwrap_or(1);
    let (poses, places, eye, target, fov) = match arg(args, "--ee") {
        Some(spec) => {
            let mut chains = setup.fighters.each_ref().map(|f| chains_of(f));
            let (nodes, eye, target, fov) = ee_frame(&spec, &mut chains, &ground_of(root, &st)?, &chars)?;
            (nodes, [Mat4::IDENTITY; 2], eye, target, fov)
        }
        None => {
            // shortcut: the stance (each costume's first move) facing each other 2 m apart, a fixed eye; upgrade: the
            // game's camera and start positions from the fight data (PLAN.md phase 3)
            let stance = |ch: &Character| ch.pose(ch.clip("move 000").unwrap_or(0), frame, true);
            let place = |x: f32, turn: f32| Mat4::from_rotation_translation(Quat::from_rotation_y(turn), Vec3::new(x, 1.0, 0.0));
            let places = [place(-1.0, std::f32::consts::FRAC_PI_2), place(1.0, -std::f32::consts::FRAC_PI_2)];
            ([stance(&chars[0]), stance(&chars[1])], places, Vec3::new(0.0, 2.2, 4.0), Vec3::new(0.0, 2.0, 0.0), 35.5)
        }
    };
    for k in 0..2 {
        let skin = chars[k].skin_matrices(&poses[k], places[k]);
        for (_, m) in &bodies[k] {
            r.update_bones(m, &skin);
        }
    }
    let cam = Camera::new(eye, target, fov.to_radians());
    let statics = scenery.shown(&r, eye.to_array());
    // both fighters' opaque parts before any blended one (the hair before the face would hide it)
    let mut models: Vec<&(bool, SkinnedModel)> = bodies.iter().flatten().collect();
    models.sort_by_key(|m| m.0);
    let models: Vec<&SkinnedModel> = models.into_iter().map(|m| &m.1).collect();
    r.render_with(&cam, &[], &statics, &models, None, &[], None)?;
    crate::write_png(out, &r.capture()?)
}
