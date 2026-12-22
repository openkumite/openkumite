//! Two Dead or Alive 2 costumes on a stage in one picture, to compare our drawing with the game's:
//! `cargo run --release -p doa2_pak --features native --example doa2_shot -- PACK/assets OUT.png [--p1 kas00] [--p2 aya00] [--stage stage12]
//! [--frames N] [--size WxH]` (default 1920x1080: 16:9, the game's vertical view kept); `--ee DUMP.jsonl:K` poses both
//! fighters and the camera as the game's own code had them on line K of a `doa2conv game --dump` (bone world matrices
//! 0x48C4E0 + 0x5C0 per player, camera 0x64E480 in SLUS_200.71).
use anyhow::{Context, Result};
use doa2_pak::{bout::ROSTER, front::*};
use glam::{Mat4, Quat, Vec3};
use kumite_assets::{Character, Stage};
use kumite_game::dead_or_alive::doa2::{self, stage::Wall, vmath::Mat};
use kumite_render::{Camera, Renderer, SkinnedModel};
use std::path::Path;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, root, out, ..] = &args[..] else { anyhow::bail!("doa2_shot PACK/assets OUT.png [options]") };
    shot(Path::new(root), &args, Path::new(out))
}

fn write_png(path: &Path, img: &kumite_render::Image) -> Result<()> {
    let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path)?), img.width, img.height);
    enc.set_color(png::ColorType::Rgba);
    enc.write_header()?.write_image_data(&img.rgba)?;
    Ok(())
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// The stage's lights and fog in a fight (common.json "light"; none in packs before it), stage 9's at its clock `x30e8`,
/// the camera's yaw (`cam`'s eye and target) and its lamp's flash [6530F2], stage 38's / 44's by its storm's flash; the lights.
fn light_of(root: &Path, number: u8, (x30e8, yaw): (i32, i32), lamp_flash: u16, s38: doa2::camera::Storm, cam: &mut Camera) -> Option<doa2::light::Lights> {
    let t = kumite_fs::read(&root.join("gameplay/common.json")).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).and_then(|c| doa2::light::Tables::from_json(&c["light"]))?;
    let at = doa2::camera::Camera { e480: cam.eye.to_array(), e490: cam.target.to_array(), e46c: yaw, ..Default::default() };
    let f = doa2::commands::Fight { e2e0: number, x30e8, lamp_flash, s38, cam: at, ..Default::default() };
    let l = doa2::light::stage(&t, &f);
    cam.light = Some(fighter_light(&l));
    set_fog(cam, &t, &f);
    Some(l)
}

/// 0x23E370 for a dump's line: both sides' shadow chunks by its bones (`ee_line`), the stage's light 1 as `light_of`
/// has it and [652D94] eased from 0xFF.
// shortcut: the level a fight settles at (60 frames' easing), not the dump's own ([652D94] is not in it); upgrade: dump it
fn still_shadows(
    root: &Path,
    number: u8,
    (x30e8, yaw): (i32, i32),
    (eye, target): (Vec3, Vec3),
    line: &serde_json::Value,
    g: &doa2::ground::Ground,
    s: &[Shadows; 2],
) -> Vec<Vec<kumite_render::LineVertex>> {
    let t = kumite_fs::read(&root.join("gameplay/common.json")).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).and_then(|c| doa2::light::Tables::from_json(&c["light"]));
    let (Some(t), Some((bones, ..))) = (t, ee_line(line)) else { return Vec::new() };
    let at = doa2::camera::Camera { e480: eye.to_array(), e490: target.to_array(), e46c: yaw, ..Default::default() };
    let f = doa2::commands::Fight { e2e0: number, e4df: 1, x30e8, cam: at, ..Default::default() };
    let mut level = 0xFF;
    let mut shade = None;
    for _ in 0..60 {
        shade = doa2::shadow::light(&f, &doa2::light::records(&t, &f)[1], &mut level);
    }
    let Some((way, d)) = shade else { return Vec::new() };
    (0..2)
        .flat_map(|p| {
            let game: Vec<Mat> = bones[p].iter().map(|m| Mat(std::array::from_fn(|r| std::array::from_fn(|i| m[4 * r + i])))).collect();
            doa2::shadow::places(&game, way, g, number).map(|at| shadow_chunks(&s[p], &at, d)).unwrap_or_default()
        })
        .collect()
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
fn ee_frame(
    spec: &str,
    chains: &mut [doa2::chains::Chains; 2],
    cloths: &mut [doa2::cloth::Cloths; 2],
    ground: &doa2::ground::Ground,
    chars: &[Character; 2],
) -> Result<([Vec<Mat4>; 2], Vec3, Vec3, f32)> {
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
            // the cloths likewise (the line's "cloths": the points as the game had them, kumite_game::dead_or_alive::doa2::cloth::Cloths::put)
            let cl = &mut cloths[p];
            let body = doa2::cloth::Body { bones: &bones, inv: &inv, held: cl.held(&bones) };
            cl.frame(last.is_none(), &body, ground, &doa2::commands::Side::default());
            let b: Option<Vec<u8>> = f["cloths"][p].as_str().and_then(|h| (0..h.len() / 2).map(|i| u8::from_str_radix(h.get(2 * i..2 * i + 2)?, 16).ok()).collect());
            if let Some(b) = b {
                anyhow::ensure!(cl.put(&b), "--ee: the line's cloth points are not the costume's");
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

/// The stage's chunks line K of an ee dump drew (`draws3d` of its file: the dump's chunk + 1, the table's number;
/// none 0) and their matrices.
fn ee_draws(spec: &str, stage: &str) -> Result<Vec<(u32, Mat, f32)>> {
    let (file, k) = spec.rsplit_once(':').context("--ee DUMP.jsonl:LINE")?;
    let k: usize = k.parse().context("--ee: the line number")?;
    let text = kumite_fs::read(Path::new(file))?;
    let line = text.split(|&b| b == b'\n').nth(k).context("--ee: no such line")?;
    let f: serde_json::Value = serde_json::from_slice(line)?;
    // (with its alpha: 0x2A9308's f12, else 1)
    let draw = |d: &serde_json::Value| -> Option<(u32, Mat, f32)> {
        let k = d["chunk"].as_u64().map_or(Some(0), |c| u32::try_from(c + 1).ok())?;
        let m = d["m"].as_array().filter(|m| m.len() == 16)?;
        let a = if d["fn"].as_str() == Some("0x2a9308") { d["f12"].as_f64().unwrap_or(1.0) as f32 } else { 1.0 };
        Some((k, Mat(std::array::from_fn(|r| std::array::from_fn(|i| m[4 * r + i].as_f64().unwrap_or(0.0) as f32))), a))
    };
    let mine = |d: &&serde_json::Value| d["file"].as_str().is_some_and(|f| f.contains(&format!("/{stage}/")));
    Ok(f["draws3d"].as_array().into_iter().flatten().filter(mine).filter_map(draw).collect())
}

/// Stage 9's draw inputs from a PINE dump's line (`misc`: RAM 0x6530E0.., the clock at +8, the turn at +0x18; `yaw`,
/// `pitch`); None for an ee line.
fn pine_nine(spec: &str) -> Option<doa2::stage::Nine> {
    let (file, k) = spec.rsplit_once(':')?;
    let text = kumite_fs::read(Path::new(file)).ok()?;
    let f: serde_json::Value = serde_json::from_slice(text.split(|&b| b == b'\n').nth(k.parse().ok()?)?).ok()?;
    let misc = f["misc"].as_str()?;
    let word = |o: usize| Some(i32::from_le_bytes(u32::from_str_radix(misc.get(2 * o..2 * o + 8)?, 16).ok()?.to_be_bytes()));
    let t = word(8)?;
    Some(doa2::stage::Nine { t, shaft: t, turn: word(0x18)?, pick: 1, yaw: f["yaw"].as_u64()? as u32 as i32, pitch: f["pitch"].as_u64()? as u32 as i32 })
}

/// Stage 38's draws (thirty_eight, then its water with their alphas) from a PINE dump's line with the game's RAM of
/// that frame (its "s38": 0x5F7A60.. 0x120 bytes, the storm; "rings": 0x5E24C0.. 0x3A0, "splash": 0x5E2830.. 0x1A4;
/// doa2draw_scratch m12/adds38.py); None without them. The bolts before the frame are taken as the frame's.
fn pine_thirty_eight(spec: &str, storm: &doa2::stage::StormTables, g: &doa2::ground::Ground) -> Option<Vec<(u32, Mat, f32)>> {
    let (file, k) = spec.rsplit_once(':')?;
    let text = kumite_fs::read(Path::new(file)).ok()?;
    let f: serde_json::Value = serde_json::from_slice(text.split(|&b| b == b'\n').nth(k.parse().ok()?)?).ok()?;
    let bytes = |key: &str| -> Option<Vec<u8>> {
        let h = f[key].as_str()?;
        (0..h.len() / 2).map(|i| u8::from_str_radix(h.get(2 * i..2 * i + 2)?, 16).ok()).collect()
    };
    let (sb, rb, pb) = (bytes("s38")?, bytes("rings")?, bytes("splash")?);
    let u32_ = |b: &[u8], o: usize| Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?));
    let u16_ = |b: &[u8], o: usize| Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?));
    let f32_ = |b: &[u8], o: usize| Some(f32::from_bits(u32_(b, o)?));
    let v3 = |b: &[u8], o: usize| Some([f32_(b, o)?, f32_(b, o + 4)?, f32_(b, o + 8)?]);
    let s = |a: usize| a - 0x5F7A60;
    let mut fight = doa2::commands::Fight { e2e0: 38, e4df: f["scene"].as_u64().unwrap_or(1) as u8, ..Default::default() };
    let cam = &mut fight.cam;
    let eye = &f["cam"]["eye"];
    cam.e480 = std::array::from_fn(|i| eye[i].as_f64().unwrap_or(0.0) as f32);
    (cam.e468, cam.e46c) = (f["pitch"].as_u64()? as u32 as i32, f["yaw"].as_u64()? as u32 as i32);
    let t = &mut fight.s38;
    for (i, b) in t.bolts.iter_mut().enumerate() {
        *b = (u16_(&sb, 0x20 * i + 0x1C)?, u32_(&sb, 0x20 * i + 0x14)? as i32);
    }
    t.flash = (u16_(&sb, s(0x5F7B3C))? as i16, u32_(&sb, s(0x5F7B34))? as i32, u32_(&sb, s(0x5F7B38))?, u16_(&sb, s(0x5F7B3E))? as i16);
    t.flip = u16_(&sb, s(0x5F7B46))?;
    (t.level, t.spin) = (f32_(&sb, s(0x5F7B60))?, u32_(&sb, s(0x5F7B64))? as i32);
    (t.cycle, t.beat) = (u16_(&sb, s(0x5F7B6C))? as i16, u16_(&sb, s(0x5F7B6E))? as i16);
    t.smoke = (u32_(&sb, s(0x5F7B7C))?, u32_(&sb, s(0x5F7B78))?);
    for i in 0..8 {
        t.splash[i] = (u16_(&pb, 0x30 * i + 0x14)?, u16_(&pb, 0x30 * i + 0x16)? as i16);
        fight.water.splash[i] = doa2::camera::Splash { at: v3(&pb, 0x30 * i)?, alpha: f32_(&pb, 0x30 * i + 0x1C)?, scale: f32_(&pb, 0x30 * i + 0x20)?, ring: f32_(&pb, 0x30 * i + 0x24)? };
    }
    let w = &mut fight.water;
    // (each list: the last index after it (-1 as set up: none), the records' addresses in its order from its first word, as 0x30DAF0 adds them)
    let n = (u32_(&pb, 0x1A0)? as i32 + 1).max(0) as usize;
    w.order = (0..n.min(8)).map(|i| Some(((u32_(&pb, 0x180 + 4 * i)? as usize).checked_sub(0x5E2830)? / 0x30) as u8)).collect::<Option<_>>()?;
    let n = (u32_(&rb, 0x360)? as i32 + 1).max(0) as usize;
    w.rings = (0..n.min(24))
        .map(|i| {
            let o = (u32_(&rb, 0x300 + 4 * i)? as usize).checked_sub(0x5E24C0)?;
            Some(doa2::camera::Ring { rec: (o / 0x20) as u8, at: v3(&rb, o)?, frames: u16_(&rb, o + 0x10)? as i16, size: f32_(&rb, o + 0x18)? })
        })
        .collect::<Option<_>>()?;
    w.shown = u16_(&sb, s(0x5F7B44))? == 0;
    let bolts = fight.s38.bolts;
    let mut out: Vec<(u32, Mat, f32)> = doa2::stage::thirty_eight(storm, &fight, &bolts, g).into_iter().map(|(c, m)| (c, m, 1.0)).collect();
    out.extend(doa2::stage::water(&fight));
    Some(out)
}

/// Stage 9's lamp flash [6530F2] in a PINE dump's line (`misc` +0x12); None for an ee line.
fn pine_flash(spec: &str) -> Option<u16> {
    let (file, k) = spec.rsplit_once(':')?;
    let text = kumite_fs::read(Path::new(file)).ok()?;
    let f: serde_json::Value = serde_json::from_slice(text.split(|&b| b == b'\n').nth(k.parse().ok()?)?).ok()?;
    let b = |o: usize| u8::from_str_radix(f["misc"].as_str()?.get(2 * o..2 * o + 2)?, 16).ok();
    Some(u16::from_le_bytes([b(0x12)?, b(0x13)?]))
}

/// Stage 38/44's flash and optional cloud counters in a PINE dump (s38 from 0x5F7A60, flicker at 0x650A08).
fn pine_storm(spec: &str) -> Option<(doa2::camera::Storm, doa2::camera::RigMotion)> {
    let (file, k) = spec.rsplit_once(':')?;
    let text = kumite_fs::read(Path::new(file)).ok()?;
    let f: serde_json::Value = serde_json::from_slice(text.split(|&b| b == b'\n').nth(k.parse().ok()?)?).ok()?;
    let word = |key: &str, o: usize| Some(u32::from_be_bytes(u32::from_str_radix(f[key].as_str()?.get(2 * o..2 * o + 8)?, 16).ok()?.to_le_bytes()));
    let flash = (word("s38", 0xDC)? as u16 as i16, word("s38", 0xD4)? as i32, word("s38", 0xD8)?, (word("s38", 0xDC)? >> 16) as u16 as i16);
    // Older captures stop at +0x120, just before the cloud records.
    let clouds = [0x128, 0x138].map(|o| {
        let left = word("s38", o).unwrap_or(0);
        word("s38", o + 4).unwrap_or(0).saturating_sub(left) as u16
    });
    let storm = doa2::camera::Storm { flash, flicker: f32::from_bits(word("flicker", 0)?), ..Default::default() };
    Some((storm, doa2::camera::RigMotion { clouds, ..Default::default() }))
}

/// The fighters' lights in a PINE dump's 0x532EA0 (0x190 bytes; none in older dumps): per light (0x80 each) its way
/// (+0x30) and colour (+0x70), the ambient at +0x180.
fn pine_lights(spec: &str) -> Option<doa2::light::Lights> {
    let (file, k) = spec.rsplit_once(':')?;
    let text = kumite_fs::read(Path::new(file)).ok()?;
    let f: serde_json::Value = serde_json::from_slice(text.split(|&b| b == b'\n').nth(k.parse().ok()?)?).ok()?;
    let hex = f["light"].as_str()?;
    let word = |o: usize| Some(f32::from_bits(u32::from_be_bytes(u32::from_str_radix(hex.get(2 * o..2 * o + 8)?, 16).ok()?.to_le_bytes())));
    let v3 = |o: usize| Some([word(o)?, word(o + 4)?, word(o + 8)?]);
    let light = |i: usize| Some((v3(0x80 * i + 0x30)?, v3(0x80 * i + 0x70)?));
    Some(doa2::light::Lights { ambient: v3(0x180)?, lights: [light(0)?, light(1)?, light(2)?] })
}

/// The stage's walls its draw code shows by the eye (none in packs before them).
fn walls_of(root: &Path, stage: &str) -> Vec<Wall> {
    let index: Option<serde_json::Value> = kumite_fs::read(&root.join("stage_data/index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    index.map(|i| doa2::stage::walls(&i[stage]["walls"])).unwrap_or_default()
}

fn ground_of(root: &Path, stage: &str) -> Result<doa2::ground::Ground> {
    let flat = || doa2::ground::Ground::new(&serde_json::json!({"flat": 1.0}), &[]);
    let index: Option<serde_json::Value> = kumite_fs::read(&root.join("stage_data/index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let g = index.and_then(|i| {
        let data = kumite_fs::read(&root.join("stage_data").join(i[stage]["file"].as_str()?)).ok()?;
        doa2::ground::Ground::new(&i[stage]["ground"][0], &data)
    });
    g.or_else(flat).context("the stage's ground")
}

fn shot(root: &Path, args: &[String], out: &Path) -> Result<()> {
    let size = arg(args, "--size").and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))).unwrap_or((1920, 1080));
    let (p1, p2, st) = (arg(args, "--p1").unwrap_or("kas00".into()), arg(args, "--p2").unwrap_or("aya00".into()), arg(args, "--stage").unwrap_or("stage12".into()));
    let setup = doa2::setup(root, [&p1, &p2], &st)?;
    let mut r = Renderer::headless(size.0, size.1)?;
    r.set_settings(kumite_render::RenderSettings { smooth_textures: true, ..Default::default() });
    let chars = [Character::load(&setup.fighters[0])?, Character::load(&setup.fighters[1])?];
    let bodies = [body(&r, &chars[0]), body(&r, &chars[1])];
    let number: u8 = st.trim_start_matches("stage").parse().unwrap_or(0);
    let mut scenery = stage(&r, &Stage::load(&setup.stage)?, &walls_of(root, &st), number);
    let frame: usize = arg(args, "--frames").and_then(|f| f.parse().ok()).unwrap_or(1);
    let (mut cloths, cloth_parts): ([doa2::cloth::Cloths; 2], [Vec<usize>; 2]) = {
        let [a, b] = [0, 1].map(|k| cloths_of(&setup.fighters[k], &bodies[k]));
        ([a.0, b.0], [a.1, b.1])
    };
    let (poses, places, eye, target, fov) = match arg(args, "--ee") {
        Some(spec) => {
            let mut chains = setup.fighters.each_ref().map(|f| chains_of(f));
            let (nodes, eye, target, fov) = ee_frame(&spec, &mut chains, &mut cloths, &ground_of(root, &st)?, &chars)?;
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
    let mut placed: [Vec<(u32, [f32; 3], Option<[f32; 3]>)>; 2] = Default::default();
    for k in 0..2 {
        let skin = chars[k].skin_matrices(&poses[k], places[k]);
        for (_, m, _) in &bodies[k] {
            r.update_bones(m, &skin);
        }
        // (the cloths only from a dump: they hang as stored in the stance)
        if arg(args, "--ee").is_some() {
            placed[k] = cloth_places(&cloths[k], &chars[k], &skin);
            face(&r, &chars[k], &bodies[k], &Default::default(), &Default::default(), &Default::default(), 0.0, (&placed[k], &cloth_parts[k]));
        }
    }
    // the faces' weights and hands of the dump's line (its "faces": per player channel 0's and 2's 24 weights; "hands":
    // per player both hands' pose and way; "chests": per player the chest's weight; none: at rest)
    if let Some((file, k)) = arg(args, "--ee").as_deref().and_then(|s| s.rsplit_once(':')) {
        let text = kumite_fs::read(Path::new(file))?;
        let line = k.parse().ok().and_then(|k: usize| text.split(|&b| b == b'\n').nth(k));
        let f: serde_json::Value = line.and_then(|l| serde_json::from_slice(l).ok()).unwrap_or_default();
        let clock = arg(args, "--ee").and_then(|s| pine_nine(&s)).map_or((0x3EF, 0), |n| (n.t, n.yaw));
        if number == 36 {
            let names = [&p1, &p2].map(|id| ROSTER.iter().find(|who| id.starts_with(who.1)).map_or(id.as_str(), |who| who.3));
            scenery.notice(&r, names, frame.saturating_sub(1) as u32, f["notice"].as_str());
        }
        let shadows = setup.fighters.each_ref().map(|f| shadows_of(f));
        r.set_shadow_volumes(still_shadows(root, number, clock, (eye, target), &f, &ground_of(root, &st)?, &shadows));
        for k in 0..2 {
            let mut m = [doa2::face::Morph::default(); 2];
            for (c, m) in m.iter_mut().enumerate() {
                for (i, w) in m.weights.iter_mut().enumerate() {
                    if let Some(x) = f["faces"][k][c][i].as_f64() {
                        *w = x as f32;
                    }
                }
            }
            let hands = [0, 1].map(|h| {
                let x = &f["hands"][k][h];
                doa2::face::Hand { pose: x[0].as_i64().unwrap_or(0) as i16, t: x[1].as_f64().unwrap_or(0.0) as f32, ..Default::default() }
            });
            face(&r, &chars[k], &bodies[k], &face_of(&setup.fighters[k], &bodies[k]), &m, &hands, f["chests"][k].as_f64().unwrap_or(0.0) as f32, (&placed[k], &cloth_parts[k]));
        }
    }
    // stage 9's, 10's, 14's and 18's chunks as the dump's line drew them (else, as in a PS2 line without draws, at the
    // fight's start, the `frame`th draw)
    let mut ee = arg(args, "--ee").map(|spec| ee_draws(&spec, &st)).transpose()?.filter(|d| !d.is_empty());
    if matches!(number, 38 | 44) && ee.is_none() {
        let index: serde_json::Value = kumite_fs::read(&root.join("stage_data/index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let storm = doa2::stage::StormTables::from_json(&index[st.as_str()]["storm"]).unwrap_or_default();
        ee = arg(args, "--ee").and_then(|spec| pine_thirty_eight(&spec, &storm, &ground_of(root, &st).ok()?));
        if number == 44 {
            ee = ee.map(|d| d.into_iter().filter_map(|(c, m, a)| Some((doa2::stage::forty_four(c)?, m, a))).collect());
        }
    }
    let mut tints: Vec<[f32; 4]> = ee.iter().flatten().map(|d| [1.0, 1.0, 1.0, d.2]).collect();
    let draws = match (ee.map(|d| d.into_iter().map(|(c, m, _)| (c, m)).collect()), number) {
        (Some(d), _) => d,
        (None, 9) => {
            let n = arg(args, "--ee").and_then(|s| pine_nine(&s)).unwrap_or(doa2::stage::Nine { t: 0x3EF, shaft: 0x3EF, turn: 0, pick: 1, yaw: 0, pitch: 0 });
            let intro = kumite_fs::read(&root.join("stage_data/s09_dat.bin")).ok().and_then(|d| doa2::stage::Intro::new(&d));
            let mut d = doa2::stage::nine(&n, intro.as_ref());
            // (and its flare, by the dump's camera; the roll taken as 0)
            let c = doa2::camera::Camera { e480: eye.to_array(), e490: target.to_array(), e468: n.pitch, e46c: n.yaw, e4a0: fov, ..Default::default() };
            if let Some((k, m, tint)) = doa2::stage::flare(n.t, &c) {
                tints.resize(d.len(), [1.0; 4]);
                tints.push(tint);
                d.push((k, m));
            }
            d
        }
        (None, 13) => doa2::stage::thirteen(eye.to_array()),
        (None, 14) => doa2::stage::fourteen(frame as u32),
        (None, 24) => {
            let n = arg(args, "--ee").and_then(|s| pine_nine(&s));
            let d = doa2::stage::twenty_four(&doa2::camera::Camera { e480: eye.to_array(), e46c: n.map_or(0, |n| n.yaw), ..Default::default() });
            tints = d.iter().map(|d| [1.0, 1.0, 1.0, d.2]).collect();
            d.into_iter().map(|(c, m, _)| (c, m)).collect()
        }
        (None, 20) => {
            let n = arg(args, "--ee").and_then(|s| pine_nine(&s));
            doa2::stage::twenty(&doa2::camera::Camera { e468: n.map_or(0, |n| n.pitch), e46c: n.map_or(0, |n| n.yaw), ..Default::default() })
        }
        (None, 5) => {
            doa2::stage::five(&doa2::stage::Five { flip: frame as u32, s5: [0; 2], spin: [0; 5], yaw: arg(args, "--ee").and_then(|s| pine_nine(&s)).map_or(0, |n| n.yaw), eye: eye.to_array() })
        }
        (None, 18) => doa2::stage::eighteen(frame as u32, 0),
        // (a PINE line has no stage 37 state: the gates sunk, as 2.2 s into a round, no glow, no flicker)
        (None, 37) => doa2::stage::thirty_seven(&doa2::stage::ThirtySeven { eye: eye.to_array(), to: target.to_array(), gate: 0.0, glow: 1.0, flicker: 0.0 }),
        // (nor stage 19's: all fences standing as the zone shows them, the fighters in the camera's zone, nothing broken)
        (None, 19) => {
            let yaw = arg(args, "--ee").and_then(|s| pine_nine(&s)).map_or(0, |n| n.yaw);
            let zone = doa2::camera::zone19(0, eye.x, eye.z).unwrap_or(6);
            let t = doa2::stage::Nineteen { eye: eye.to_array(), yaw, zone, zones: [None; 2], e4e1: 2, e32d: 0, e337: 0, x8e0: 0, x8fb: 0, x8fc: 0, x8fd: 0, obj: doa2::camera::fence_zones(zone) };
            let d = doa2::stage::nineteen(&t).0;
            tints = d.iter().map(|d| [1.0, 1.0, 1.0, d.2]).collect();
            d.into_iter().map(|(c, m, _)| (c, m)).collect()
        }
        // (nor stage 36's doors: shut)
        (None, 36) => {
            let yaw = arg(args, "--ee").and_then(|s| pine_nine(&s)).map_or(0, |n| n.yaw);
            let d = doa2::stage::thirty_six(&doa2::stage::ThirtySix { eye: eye.to_array(), to: target.to_array(), yaw, door: 90.0 });
            tints = d.iter().map(|d| [1.0, 1.0, 1.0, d.2]).collect();
            d.into_iter().map(|(c, m, _)| (c, m)).collect()
        }
        // (nor stage 2's flares' random numbers: their middle, 0.5; the roll taken as 0)
        (None, 2) => {
            let n = arg(args, "--ee").and_then(|s| pine_nine(&s));
            let c = doa2::camera::Camera { e480: eye.to_array(), e490: target.to_array(), e468: n.map_or(0, |n| n.pitch), e46c: n.map_or(0, |n| n.yaw), e4a0: fov, ..Default::default() };
            let d = doa2::stage::two(&c, Some(&[0.5; 24]));
            tints = d.iter().map(|d| [1.0, 1.0, 1.0, d.2]).collect();
            d.into_iter().map(|(c, m, _)| (c, m)).collect()
        }
        (None, 10) => doa2::stage::ten(&doa2::stage::Ten { eye: eye.to_array(), yaw: 0, fighters: [[-1.0, 1.0, 0.0], [1.0, 1.0, 0.0]], lit: [1; 9] }),
        _ => Vec::new(),
    };
    let (s38, rig) = arg(args, "--ee").and_then(|s| pine_storm(&s)).unwrap_or_default();
    let sky = if matches!(number, 38 | 44) { rig.cloud_offsets(number) } else { [0.; 2] };
    scenery.place_scrolled(&r, &draws, &tints, sky);
    // (the flip-books as the `frame`th draw shows them: --frames N for a dump whose stage clock is N)
    scenery.flip(|c| doa2::stage::flips(number, (frame as u32).saturating_sub(1), c));
    let mut cam = Camera::new(eye, target, fov.to_radians());
    // (the game's frame starts with a black 640x448 sprite: behind the stage is black)
    cam.background = Some([0, 0, 0]);
    cam.gamma = true;
    cam.clip = Some(doa2::stage::CLIP);
    cam.strips_depth = true;
    let flash = arg(args, "--ee").and_then(|s| pine_flash(&s)).unwrap_or(0);
    let stage = light_of(root, number, arg(args, "--ee").and_then(|s| pine_nine(&s)).map_or((0x3EF, 0), |n| (n.t, n.yaw)), flash, s38, &mut cam);
    // (the fighters' lights from the dump when it has them: an intro's or a win's camera light is not the stage's)
    if let (Some(own), Some(stage)) = (arg(args, "--ee").and_then(|s| pine_lights(&s)), stage) {
        for b in &bodies {
            own_lights(&r, b, &stage, &own);
        }
    }
    let statics = scenery.shown(&r, eye.to_array());
    // both fighters' opaque parts before any blended one (the hair before the face would hide it)
    let mut models: Vec<&(bool, SkinnedModel, Vec<u32>)> = bodies.iter().flatten().collect();
    models.sort_by_key(|m| m.0);
    let models: Vec<&SkinnedModel> = models.into_iter().map(|m| &m.1).collect();
    r.render_with(&cam, &[], &statics, &models, None, &[], None)?;
    write_png(out, &r.capture()?)
}
