//! Virtua Fighter 4 Evolution as the main game: a fight (Training FREE: P2 a standing dummy unless a pad or a
//! script drives it) of two of its fighters on one of its stages, by kumite_vf4's rules, drawn from the pack's
//! models; in a window, or headless (`--shot FILE.png --frames N`). Options: `--player DIR`, `--opponent DIR`
//! (AKI, LAU, ...), `--stage CODE` (ARE, NYC, ...), `--p1 SCRIPT`, `--p2 SCRIPT` (`r*30,p,n*40`: l r u d g p k n
//! held for so many frames), `--vs` (P2 on the second set of keys), `--clip DIR` (headless: every frame's picture).

use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use kumite_assets::vf4::{Blend, Model};
use kumite_render::{Camera, Renderer, SkinVertex, SkinnedModel, StaticMesh, StaticVertex};
use kumite_vf4::fight::{Buttons, Fight, Setup};
use std::path::Path;
use std::sync::Arc;

/// One drawn part of a fighter: its mesh on the fighter's bones, its hand-shape group (`hand_l_3`...).
struct Piece {
    model: SkinnedModel,
    group: Option<String>,
}

/// A fighter's model: its parts, and for each skin joint the rig joint posing it and its inverse bind.
struct Body {
    pieces: Vec<Piece>,
    joints: Vec<(usize, Mat4)>,
}

pub struct Scene {
    setup: Setup,
    pub fight: Fight,
    bodies: [Body; 2],
    stage: Vec<StaticMesh>,
    camera: Camera,
    vf4cam: Option<kumite_vf4::camera::Camera>,
    /// the way the fighters' shadows fall on this stage (its record's +0x3c, `set_shadow_vec` 0x2b4200)
    shadow_vec: Vec3,
    /// `--cpu`: P2 the CPU (kumite_vf4::cpu)
    cpu: Option<kumite_vf4::cpu::Cpu>,
    /// the stage's music (stages.json's bgm; Training's by P1's character), looped from its loop point
    pub music: Option<kumite_game::sound::Track>,
    /// the sound effects this step asked for (Scene::sounds; the caller plays them)
    pub sounds: Vec<std::path::PathBuf>,
    /// gameplay/sounds.json and audio/se.json, and the pack's root
    sound_ids: serde_json::Value,
    se: serde_json::Value,
    root: std::path::PathBuf,
    /// the fight's HUD (crate::vf4hud) and the egui layer it is drawn on
    hud: Option<(crate::vf4hud::Hud, crate::debug::EguiLayer)>,
}

/// Stage `code`'s music: its stages.json bgm (`current_stgsnd` +2), the training rooms' by P1's character
/// (`chara_to_stage_bgm`; Goh's and Brad's none: the PS2 picks one of the first 13 at random, here the first), as
/// audio/music.json converted it.
fn music(root: &Path, code: &str, char_id: usize) -> Option<kumite_game::sound::Track> {
    let json = |f: &str| kumite_fs::read(&root.join(f)).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let (stages, tracks) = (json("gameplay/stages.json")?, json("audio/music.json")?);
    let stage = stages["stages"].as_array()?.iter().find(|s| s["code"] == code)?;
    let training = &stages["training_bgm_by_character"];
    let bgm = if stage["bgm"].is_null() && code.starts_with("TRA") { training.get(char_id).filter(|b| !b.is_null()).or(training.get(0))? } else { &stage["bgm"] };
    let t = &tracks["tracks"][bgm["disc"].as_str()?];
    let mut track = kumite_game::sound::Track::plain(&root.join(t["file"].as_str()?), true);
    track.loop_at = t["loop_seconds"].as_f64().unwrap_or(0.0);
    Some(track)
}

/// The `arg` value of a command line option.
fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn texture(r: &Renderer, p: &kumite_assets::vf4::Part) -> Arc<kumite_render::Texture> {
    // (an opaque material's alpha is a gloss factor for an added pass, not see-through: vf4conv's gltf.rs; the
    // material's diffuse tints its texture, bind_texture_mater_list2: Lion's vest, Akira's belt)
    let opaque = |t: &kumite_assets::Image| -> Vec<u8> {
        let mut rgba = t.rgba.clone();
        if p.color != [1.0; 4] {
            for px in rgba.as_chunks_mut::<4>().0 {
                for (v, c) in px.iter_mut().zip(p.color) {
                    *v = (*v as f32 * c.clamp(0.0, 1.0)).round() as u8;
                }
            }
        }
        if p.blend == Blend::Opaque {
            rgba.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        }
        rgba
    };
    match &p.texture {
        Some(t) if p.tiled => r.texture_tiled(t.width, t.height, &opaque(t)),
        Some(t) => r.texture(t.width, t.height, &opaque(t)),
        None => r.texture(1, 1, &p.color.map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8)),
    }
}

fn body(r: &Renderer, model: &Model, rig: &[kumite_vf4::data::Joint]) -> Body {
    let joints = model.joints.iter().zip(&model.inverse_bind).map(|(name, ib)| (rig.iter().position(|j| &j.name == name).unwrap_or(0), *ib)).collect();
    let mut pieces = model
        .parts
        .iter()
        .filter(|p| !p.indices.is_empty())
        .map(|p| {
            // (lit as VF4's GL-like El3D does: kumite_render's lighting 5, the ambient by the material's own share)
            // (a two-layer cloth, object flag 0x4000: Lau's apron, Pai's cloth, each layer and its `_u` underside on one
            // plane, wound the other way; the PS2 shows each from its own side) shortcut: each layer 2 mm out to the side
            // its triangles face, not culled (kumite_render draws both sides)
            let mut out = vec![Vec3::ZERO; p.vertices.len()];
            if p.display_flags & 0x4000 != 0 {
                for t in p.indices.as_chunks::<3>().0 {
                    let [a, b, c] = t.map(|i| p.vertices.get(i as usize).map_or(Vec3::ZERO, |v| Vec3::from(v.pos)));
                    let n = (b - a).cross(c - a);
                    t.iter().for_each(|&i| out.get_mut(i as usize).into_iter().for_each(|o| *o += n));
                }
            }
            let v: Vec<SkinVertex> = p
                .vertices
                .iter()
                .zip(&out)
                .map(|(v, o)| SkinVertex {
                    pos: (Vec3::from(v.pos) + o.normalize_or_zero() * 0.002).to_array(),
                    uv: v.uv,
                    joints: v.joints,
                    weights: v.weights,
                    normal: v.normal,
                    look: [0.0, 5.0, p.ambient, 0.0],
                })
                .collect();
            // (the blended parts drawn after the others)
            let from = if matches!(p.blend, Blend::Blend | Blend::Add) { 0 } else { p.indices.len() };
            Piece { model: r.skinned(&v, &p.indices, from, [from, from], texture(r, p)), group: p.group.clone() }
        })
        .collect::<Vec<_>>();
    // the drop shadow (make_shadow_mesh 0x2b4d20): the body's own triangles flattened on the floor, one mesh a fighter
    // on its first piece (the renderer's shadow picture takes four models)
    let (mut sv, mut si) = (Vec::new(), Vec::new());
    for p in model.parts.iter().filter(|p| p.group.as_deref().is_none_or(|g| g.ends_with("_0"))) {
        let base = sv.len() as u32;
        sv.extend(p.vertices.iter().map(|v| SkinVertex { pos: v.pos, uv: v.uv, joints: v.joints, weights: v.weights, normal: v.normal, look: [0.0; 4] }));
        si.extend(p.indices.iter().map(|i| i + base));
    }
    if let Some(first) = pieces.iter_mut().find(|p| p.group.is_none()) {
        r.set_shadow(&mut first.model, &sv, &si);
    }
    Body { pieces, joints }
}

impl Scene {
    pub fn load(r: &Renderer, root: &Path, args: &[String]) -> Result<Self> {
        let p1 = arg(args, "--player").unwrap_or_else(|| "AKI".into()).to_uppercase();
        let p2 = arg(args, "--opponent").unwrap_or_else(|| "LAU".into()).to_uppercase();
        let stage = arg(args, "--stage").unwrap_or_else(|| "ARE".into()).to_uppercase();
        let stage_code = stage.clone();
        let setup = kumite_vf4::setup(root, [&p1, &p2], &stage)?;
        let m = kumite_vf4::manifest(root)?;
        let model = |path: &Path| -> Result<Model> { Model::from_glb(&kumite_fs::read(path).with_context(|| format!("reading {}", path.display()))?) };
        let bodies = [0, 1].map(|i| model(&setup.fighters[i].model).map(|m| body(r, &m, &setup.fighters[i].joints)));
        let [a, b] = bodies;
        let bodies = [a?, b?];
        let file = m["stages"].as_array().into_iter().flatten().find(|s| s["code"].as_str() == Some(&stage)).and_then(|s| s["file"].as_str()).context("no such stage")?;
        let st = model(&root.join(file))?;
        let stage = st
            .parts
            .iter()
            .filter(|p| !p.indices.is_empty() && p.display.is_none_or(|g| kumite_vf4::stage_draws(&stage_code, g)))
            // (a blended mirror-mapped object, header flag 0x8: the PS2 maps it by El3D_mirmap_calc_mat 0x39cf10 from
            // its plane, not its disc picture; PCSX2's TRA1 glass shows the room through it from both sides, no
            // panels) shortcut: not drawn; port the VU1 mirmap micro's colour for its faint sheen
            .filter(|p| !(p.display_flags & 8 != 0 && p.blend == Blend::Blend))
            // (an alpha-list object of flag 0x800 with an opaque picture, TRA1's windows and wall band: PCSX2 shows the
            // control room and the beige panels behind them, not their dark room pictures) shortcut: not drawn; find
            // the pass that gives them their run-time picture
            .filter(|p| !(p.display_flags & 0x80_0800 == 0x80_0800 && p.texture.as_ref().is_some_and(|t| t.rgba.iter().skip(3).step_by(4).all(|&a| a == 255))))
            .map(|p| {
                let v: Vec<StaticVertex> = p.vertices.iter().zip(&p.colors).map(|(v, c)| StaticVertex { pos: v.pos, uv: v.uv, color: *c, cell: [0.0; 4], normal: [0.0, 0.0, 0.0, 16.0] }).collect();
                let mesh = r.static_mesh(&v, &p.indices, texture(r, p));
                match p.blend {
                    Blend::Add => mesh.blended(1),
                    Blend::Blend => mesh.blended(3),
                    Blend::Opaque | Blend::Cut => mesh,
                }
            })
            .collect();
        let fight = Fight::new(&setup);
        let mut camera = Camera::new(Vec3::ZERO, Vec3::Z, 34f32.to_radians());
        // (init_cam_etc 0x2178a0's nlPerspective: near 0.1, far 1000, PCSX2's 0x736374; NYC's sky stands 750 m away)
        camera.clip = Some((0.1, 1000.0));
        let light: Option<serde_json::Value> = kumite_fs::read(&root.join("gameplay/stage_light.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
        camera.light = light.as_ref().and_then(|v| rob_light(v, &stage_code));
        camera.fog = light.as_ref().and_then(|v| stage_fog(v, &stage_code));
        if camera.light.is_none() {
            log::warn!("no ROB_LIGHT for stage {stage_code} in gameplay/stage_light.json");
        }
        // (collision.json's stage records name the stage "TRA1 STAGE", the pack's code TRA1)
        let shadow_vec = setup.common.collision["stages"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|s| s["name"].as_str().and_then(|n| n.split(' ').next()) == Some(stage_code.as_str()))
            .and_then(|s| s["shadow_vec"].as_array().map(|v| Vec3::from_slice(&v.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).chain([0.0; 3]).take(3).collect::<Vec<_>>())))
            .unwrap_or(Vec3::new(1.0, -1.0, 0.2));
        let cpu = if args.iter().any(|a| a == "--cpu") {
            let ai: serde_json::Value = serde_json::from_slice(&kumite_fs::read(&root.join("gameplay/cpu_ai.json")).context("reading gameplay/cpu_ai.json")?).context("cpu_ai.json: not JSON")?;
            Some(kumite_vf4::cpu::Cpu::new(&ai, setup.fighters[1].char_id, 1).context("no CPU table for P2 in cpu_ai.json")?)
        } else {
            None
        };
        let music = music(root, &stage_code, setup.fighters[0].char_id);
        let training = args.iter().any(|a| a == "--training");
        let hud = crate::vf4hud::Hud::load(root, [0, 1].map(|i| setup.fighters[i].char_id), training).map(|h| (h, crate::debug::EguiLayer::new(r.device(), r.overlay_format(), None)));
        let json = |f: &str| kumite_fs::read(&root.join(f)).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).unwrap_or_default();
        let (sound_ids, se) = (json("gameplay/sounds.json"), json("audio/se.json"));
        if se.is_null() {
            log::warn!("no audio/se.json in the pack: no sound effects");
        }
        let mut scene = Self { setup, fight, bodies, stage, camera, vf4cam: None, shadow_vec, cpu, music, sounds: Vec::new(), sound_ids, se, root: root.to_path_buf(), hud };
        scene.aim(true);
        Ok(scene)
    }

    pub fn step(&mut self, mut pads: [Buttons; 2]) {
        if let Some(cpu) = &mut self.cpu {
            use kumite_vf4::cpu::{FWD, G};
            let p = cpu.pad(&kumite_vf4::cpu::Cpu::seen(&self.setup, &self.fight, 1));
            let (fw, bk) = (p & FWD != 0, p & 0x20 != 0);
            let right = self.fight.toward_right(1);
            pads[1] = Buttons { left: if right { bk } else { fw }, right: if right { fw } else { bk }, up: p & 0x80 != 0, down: p & 0x40 != 0, g: p & G != 0, p: p & 2 != 0, k: p & 4 != 0 };
        }
        let round = self.fight.round;
        let (phase, pt) = (self.fight.phase, self.fight.pt);
        let before = [0, 1].map(|i| (self.fight.f[i].mot.name.clone(), self.fight.f[i].mot.f));
        self.fight.step(&self.setup, pads);
        self.sounds.clear();
        self.sound_requests(phase, pt, &before);
        if let Some((h, _)) = &mut self.hud {
            h.step(&self.fight);
        }
        // (a new round: the camera set again)
        self.aim(self.fight.round != round || self.fight.pt == 0 && self.fight.phase == kumite_vf4::fight::Phase::Ready);
    }

    /// The sound file of bank `bank`'s Sesq set / sequence (audio/se.json).
    fn se_file(&self, bank: &str, set: i64, seq: i64) -> Option<std::path::PathBuf> {
        self.se["banks"][bank]["sequences"][format!("{set}_{seq}")].as_str().map(|f| self.root.join(f))
    }

    /// This step's sounds (gameplay/sounds.json, PCSX2-measured by vf4conv12): the announcer on se_system (port 0) at
    /// the round's intro (set 1 sequences 1, 1 + the round, 11, 12) and the K.O. (sequence 16, the second K.O. 15); each
    /// motion's timeline `sound` events (snd_req_rob_act's port 1, se_fd: sounds.json `ids`) as its frame passes them.
    /// shortcut: the intro's four calls spread over our 100-frame Ready (the PS2's ~0.5 / 1.5 / 2.5 s apart); hit /
    /// guard sounds by hit kind (the attacker's sounds_1p / _2p) and voices not yet
    fn sound_requests(&mut self, phase: kumite_vf4::fight::Phase, pt: i32, before: &[(String, f32); 2]) {
        use kumite_vf4::fight::Phase;
        let f = &self.fight;
        let mut want: Vec<(String, i64, i64)> = Vec::new();
        let sys = |seq: i64| ("SE_SYSTEM".to_string(), 1, seq);
        if f.phase == Phase::Ready {
            for (at, seq) in [(1, 1), (30, 1 + i64::from(f.round)), (60, 11)] {
                if pt < at && f.pt >= at {
                    want.push(sys(seq));
                }
            }
        }
        if phase == Phase::Ready && f.phase == Phase::Fight {
            want.push(sys(12));
        }
        if phase == Phase::Fight && f.phase == Phase::Ko && f.f.iter().any(|x| x.hp == 0) {
            want.push(sys(if f.f.iter().map(|x| x.wins).sum::<u32>() > 1 { 15 } else { 16 }));
        }
        let ids = &self.sound_ids;
        let resolve = |id: i64| -> Option<(i64, i64)> {
            let e = if id < 3201 { &ids["ids"][id as usize] } else { &ids["added"][(id - 3201) as usize] };
            let (a, b) = (e[0].as_i64()?, e[1].as_i64()?);
            (0..0x7ffd).contains(&a).then_some((a, b))
        };
        for i in 0..2 {
            let m = &f.f[i].mot;
            let from = if m.name == before[i].0 { before[i].1 } else { -1.0 };
            let Some(info) = self.setup.info(i, &m.name) else { continue };
            for e in info.timeline.iter().filter(|e| e.kind == "sound" && e.id >= 0 && (e.frame as f32) > from && e.frame as f32 <= m.f) {
                if let Some((set, seq)) = resolve(i64::from(e.id)) {
                    want.push(("SE_FD".into(), set, seq));
                }
            }
        }
        self.sounds = want.into_iter().filter_map(|(b, set, seq)| self.se_file(&b, set, seq)).collect();
    }

    /// The fight camera (kumite_vf4::camera, calc_rob_camera's normal case) onto the renderer's.
    fn aim(&mut self, snap: bool) {
        let [a, b] = [self.fight.f[0].pos, self.fight.f[1].pos];
        let floor = self.setup.stage.floor_y;
        let hips = [0, 1].map(|i| self.setup.hips(i, &self.fight.f[i]).y);
        match &mut self.vf4cam {
            Some(c) if !snap => c.step(a, b, hips, floor, 0.1),
            c => *c = Some(kumite_vf4::camera::Camera::new(a, b, hips, floor)),
        }
        if let Some(c) = &self.vf4cam {
            // nlPerspective (0x1c74f0) at 45 degrees: 534.64 pixels a unit across, 579.41 (= 240 / tan 22.5) up (PCSX2
            // state 16's matrix 0x64a180), its middle at XYOFFSET's (256, 240) (the GS packets: 1792, 1808), so 16
            // lines more above it than below; the display (DISPLAY1 0x923ad0: DW 2560, MAGH 4, DH 448) shows the 512 x
            // 448 frame 4:3 (PCSX2's picture)
            let t = 1.0 / (c.fov.to_radians() / 2.0).tan();
            let (across, up) = (534.64 / 579.41 * t * 240.0 / 256.0 / 0.75, t * 240.0 / 224.0);
            (self.camera.eye, self.camera.target) = (c.eye, c.target);
            // (the shadows' darkening read off PCSX2's TRA1, the floor 0.8 of its lit colour under them) shortcut: the
            // colour disp_shadow_mesh 0x2b4b60 draws with is not read; take it from El3D's packets
            let around = [a, b].map(|p| Vec3::new(p.x, floor, p.z));
            self.camera.shadow = Some(kumite_render::Shadow { toward: -self.shadow_vec.normalize_or(Vec3::NEG_Y), floor, colour: Vec3::ZERO, alpha: Some(0.2), around: Some(around) });
            (self.camera.fov_y, self.camera.y_stretch, self.camera.y_shift) = (2.0 * (1.0 / across).atan(), up / across, -16.0 / 224.0);
        }
    }

    pub fn draw(&mut self, r: &mut Renderer) -> Result<()> {
        let mut shown = Vec::new();
        for i in 0..2 {
            let f = &self.fight.f[i];
            let worlds = self.setup.pose(i, f);
            let body = &self.bodies[i];
            let bones: Vec<Mat4> = body.joints.iter().map(|(j, ib)| worlds.get(*j).copied().unwrap_or(Mat4::IDENTITY) * *ib).collect();
            for p in &body.pieces {
                r.update_bones(&p.model, &bones);
            }
            // the hand shapes the motion holds (nodes 13, 21: 0.2 a fist .. 0 open; vf4conv's bake; swapped in the other
            // stance, rig::mirror)
            let s = self.setup.motion(i, &f.mot.name).map_or([0, 0], |(m, _)| {
                (if f.mot.mirror { [21usize, 13] } else { [13, 21] }).map(|n| {
                    let v = m.ch.nodes.get(n).and_then(|c| c[0].as_deref()).map_or(0.2, |k| ok_vf4_converter::rig::eval_keys(k, f.mot.f));
                    ((0.2 - v) / 0.2 * 7.0).round().clamp(0.0, 7.0) as usize
                })
            });
            shown.push([format!("hand_l_{}", s[0]), format!("hand_r_{}", s[1])]);
        }
        let models: Vec<&SkinnedModel> = self.bodies.iter().zip(&shown).flat_map(|(b, s)| b.pieces.iter().filter(move |p| p.group.as_ref().is_none_or(|g| s.contains(g))).map(|p| &p.model)).collect();
        let stage: Vec<&StaticMesh> = self.stage.iter().collect();
        let size = r.size();
        let fight = &self.fight;
        let mut frame = self.hud.as_mut().map(|(h, egui)| egui.run(None, size, |ctx| h.draw(ctx, fight)));
        r.render_with(&self.camera, &[], &stage, &models, None, &[], frame.as_mut().map(|f| f as &mut dyn kumite_render::Overlay))?;
        Ok(())
    }
}

/// The fighters' lights on stage `code` (`stage_light.def`'s `ROB_LIGHT: SN_<code>` block, as set_stage_light 0x28ea90
/// copies it to 0x78c4b8; PCSX2's TRA1 there equal): its ambient and its first two infinite lights, each
/// `LIGHT_INFINITE: lx ly lz r g b ...` the way it shines. el_set_light_info 0x28d770 halves the lights' colours for
/// the VU1's 128 = 1, not the ambient (PCSX2 state 16: El3D's ambient 0x924bd0 0.6, light 0 at 0x924c10 0.45): here
/// 1 = the texture's own colour, so the ambient counts double.
fn rob_light(v: &serde_json::Value, code: &str) -> Option<kumite_render::StageLight> {
    let name = format!("SN_{}", code.replace("VF1_", "VF"));
    let block = v["items"].as_array()?.iter().find(|b| b["block"] == "ROB_LIGHT" && b["args"][0] == name.as_str())?;
    let rows = block["rows"].as_array()?;
    let vals = |key: &'static str| {
        rows.iter().filter(move |r| r["key"] == key).map(|r| r["values"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect::<Vec<_>>()).unwrap_or_default())
    };
    let ambient = vals("GLOBAL_AMBIENT").next().filter(|a| a.len() >= 3).map(|a| 2.0 * Vec3::new(a[0], a[1], a[2]))?;
    let lights: Vec<(Vec3, Vec3)> = vals("LIGHT_INFINITE").filter(|l| l.len() >= 6).map(|l| (Vec3::new(l[3], l[4], l[5]), -Vec3::new(l[0], l[1], l[2]).normalize_or_zero())).collect();
    // (NYC's block has its ambient alone: no light)
    let (key, toward) = lights.first().copied().unwrap_or((Vec3::ZERO, Vec3::Y));
    let second = lights.get(1).copied().unwrap_or((Vec3::ZERO, Vec3::Y));
    Some(kumite_render::StageLight { ambient, key, toward, material: Vec3::ONE, fill: Vec3::ZERO, pulse: None, more: Some([second, (Vec3::ZERO, Vec3::Y)]) })
}

/// The stage's fog (STAGE_FOG: colour, start, end, density) as the VU1 microcode fogs the stage (PCSX2 state 16,
/// TRA1's 0.8 0.8 0.6 / 0 / 80 / 0.3: VU1 qwords 630..631 = 255 - 0.9563 x depth, clamped to 178.5..255 for the GS's
/// FOG; FOGCOL the colour).
fn stage_fog(v: &serde_json::Value, code: &str) -> Option<([f32; 3], [f32; 3])> {
    let name = format!("SN_{}", code.replace("VF1_", "VF"));
    let block = v["items"].as_array()?.iter().find(|b| b["block"] == "STAGE_FOG" && b["args"][0] == name.as_str())?;
    let f: Vec<f32> = block["rows"][0]["values"].as_array()?.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect();
    let [r, g, b, start, end, density] = f[..] else { return None };
    let slope = 255.0 * density / (end - start).max(0.001);
    (density > 0.0).then_some(([r, g, b], [255.0 + slope * start, -slope / 1000.0, 255.0 * (1.0 - density)]))
}

/// The title screen: the pack's ui/title.png (DSP_LOGO's title layout on its 640 x 448 screen) 4:3 on black, the
/// release stage's mark ("ALPHA") at its lower right as Tekken 4's title has its mark; never in a fight.
fn draw_title(ctx: &egui::Context, pic: &mut Option<egui::TextureHandle>, root: &Path) {
    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.rect_filled(ctx.content_rect(), 0.0, egui::Color32::BLACK);
    let v = crate::art::Screen::fit(ctx.content_rect()).rect;
    if pic.is_none() {
        match crate::art::load_png(&root.join("ui/title.png")) {
            Ok(img) => *pic = Some(ctx.load_texture("vf4_title", img, egui::TextureOptions::LINEAR)),
            Err(e) => log::warn!("ui/title.png: {e:#}"),
        }
    }
    if let Some(t) = pic {
        painter.image(t.id(), v, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
    }
    if let Some(mark) = crate::gamedata::release_stage(crate::gamedata::Part::Vf4) {
        let at = egui::pos2(v.left() + v.width() * 598.0 / 640.0, v.top() + v.height() * 436.0 / 448.0);
        painter.text(at, egui::Align2::RIGHT_BOTTOM, mark, egui::FontId::proportional(v.height() * 18.0 / 448.0), egui::Color32::from_rgb(222, 214, 96));
    }
}

/// The PS2's picture: its textures filtered (the GS's bilinear).
fn settings() -> kumite_render::RenderSettings {
    kumite_render::RenderSettings { smooth_textures: true, ..Default::default() }
}

/// 48 kHz stereo float samples as a 16-bit WAV.
fn wav(samples: &[f32]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut w = Vec::with_capacity(44 + data as usize);
    for (tag, v) in [(&b"RIFF"[..], 36 + data), (b"WAVEfmt ", 16)] {
        w.extend_from_slice(tag);
        w.extend_from_slice(&v.to_le_bytes());
    }
    w.extend_from_slice(&[1, 0, 2, 0]);
    w.extend_from_slice(&48_000u32.to_le_bytes());
    w.extend_from_slice(&(48_000u32 * 4).to_le_bytes());
    w.extend_from_slice(&[4, 0, 16, 0]);
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        w.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    w
}

/// `r*30,p,n*40`: per token the buttons held (l r u d g p k; n none) for so many frames.
fn script(s: &str) -> Vec<Buttons> {
    let mut out = Vec::new();
    for tok in s.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let (keys, n) = tok.split_once('*').map_or((tok, 1), |(k, n)| (k, n.parse().unwrap_or(1)));
        let has = |c: char| keys.contains(c);
        let b = Buttons { left: has('l'), right: has('r'), up: has('u'), down: has('d'), g: has('g'), p: has('p'), k: has('k') };
        out.extend(std::iter::repeat_n(b, n));
    }
    out
}

/// Headless: `frames` steps by the scripts, then the picture into `out`.
pub fn shot(root: &Path, args: &[String], out: &Path) -> Result<()> {
    let size = arg(args, "--size").and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))).unwrap_or((960, 720));
    let mut r = Renderer::headless(size.0, size.1)?;
    r.set_settings(settings());
    if args.iter().any(|a| a == "--title") {
        let mut egui = crate::debug::EguiLayer::new(r.device(), r.overlay_format(), None);
        let mut pic = None;
        let mut frame = egui.run(None, [size.0, size.1], |ctx| draw_title(ctx, &mut pic, root));
        r.render_with(&Camera::new(Vec3::ZERO, Vec3::Z, 1.0), &[], &[], &[], None, &[], Some(&mut frame))?;
        return crate::write_png(out, &r.capture()?);
    }
    let mut scene = Scene::load(&r, root, args)?;
    let frames: usize = arg(args, "--frames").and_then(|f| f.parse().ok()).unwrap_or(1);
    let scripts = [arg(args, "--p1"), arg(args, "--p2")].map(|s| s.map(|s| script(&s)).unwrap_or_default());
    // (`--clip DIR`: every frame's picture there too, NNNN.png; `--training`: the fight on from the first frame, as
    // Training FREE; `--trace FILE`: every frame's motions, places and camera, as JSON lines)
    let clip = arg(args, "--clip").map(std::path::PathBuf::from);
    if args.iter().any(|a| a == "--training") {
        scene.fight.place(&scene.setup, kumite_vf4::fight::START_GAP);
    }
    let mut trace = String::new();
    // (`--audio FILE.wav`: what the fight plays, mixed as a video's sound: 48 kHz stereo)
    let mut audio = crate::audio::Audio::capture();
    audio.music(scene.music.as_ref());
    for t in 0..frames {
        if let Some(c) = audio.capture.as_mut() {
            c.step = t as u64;
        }
        let pads = [0, 1].map(|i| scripts[i].get(t).copied().unwrap_or_default());
        scene.step(pads);
        for p in &scene.sounds {
            audio.sfx(p, 1.0, 1.0);
        }
        // (each rig joint's world place too, by name: the PS2's joint matrices beside them)
        let f = |i: usize| {
            let joints: serde_json::Map<String, serde_json::Value> =
                scene.setup.fighters[i].joints.iter().zip(scene.setup.pose(i, &scene.fight.f[i])).map(|(j, m)| (j.name.clone(), serde_json::json!(m.w_axis.truncate().to_array()))).collect();
            serde_json::json!({"motion": scene.fight.f[i].mot.name, "frame": scene.fight.f[i].mot.f, "hp": scene.fight.f[i].hp, "pos": scene.fight.f[i].pos.to_array(), "joints": joints})
        };
        let cam = scene.vf4cam.as_ref().map(|c| (c.eye.to_array(), c.target.to_array()));
        trace += &format!("{}\n", serde_json::json!({"t": t, "f": [f(0), f(1)], "eye": cam.map(|c| c.0), "target": cam.map(|c| c.1)}));
        if let Some(dir) = &clip {
            scene.draw(&mut r)?;
            std::fs::create_dir_all(dir)?;
            crate::write_png(&dir.join(format!("{t:04}.png")), &r.capture()?)?;
        }
    }
    for f in &scene.fight.f {
        log::info!("{} frame {} hp {} at {}", f.mot.name, f.mot.f, f.hp, f.pos);
    }
    for l in &scene.fight.log {
        log::info!("{l}");
    }
    if let (Some(path), Some(c)) = (arg(args, "--audio"), audio.capture.as_ref()) {
        let mixed = crate::video::mix(&c.events, frames as u64, audio.music_volume);
        std::fs::write(&path, wav(&mixed)).with_context(|| format!("writing {path}"))?;
    }
    if let Some(path) = arg(args, "--trace") {
        std::fs::write(&path, trace).with_context(|| format!("writing {path}"))?;
    }
    // (`--eye x,y,z` with `--look x,y,z`: the last picture from there, as a PCSX2 still with the camera written)
    let v3 = |n: &str| arg(args, n).map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect::<Vec<f32>>()).filter(|v| v.len() == 3).map(|v| Vec3::new(v[0], v[1], v[2]));
    if let (Some(eye), Some(look)) = (v3("--eye"), v3("--look")) {
        (scene.camera.eye, scene.camera.target) = (eye, look);
    }
    scene.draw(&mut r)?;
    crate::write_png(out, &r.capture()?)
}

/// In a window: P1 on the arrows and J (guard), K (punch), L (kick); with `--vs`, P2 on F H T G and Z X C (else the
/// training dummy, or `--p2`'s script). Escape quits.
pub fn play(root: &Path, args: &[String]) -> Result<()> {
    use winit::application::ApplicationHandler;
    use winit::event::{ElementState, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::keyboard::{KeyCode, PhysicalKey};
    use winit::window::{Window, WindowId};

    struct Play {
        root: std::path::PathBuf,
        args: Vec<String>,
        window: Option<Arc<Window>>,
        renderer: Option<Renderer>,
        scene: Option<Scene>,
        held: std::collections::HashSet<KeyCode>,
        script: Vec<Buttons>,
        clock: std::time::Instant,
        steps: u64,
        audio: Option<crate::audio::Audio>,
        /// the title screen until a button: its egui layer and picture
        title: Option<(crate::debug::EguiLayer, Option<egui::TextureHandle>)>,
        error: Option<anyhow::Error>,
    }

    impl Play {
        fn pads(&self) -> [Buttons; 2] {
            let k = |c| self.held.contains(&c);
            let p1 = Buttons {
                left: k(KeyCode::ArrowLeft),
                right: k(KeyCode::ArrowRight),
                up: k(KeyCode::ArrowUp),
                down: k(KeyCode::ArrowDown),
                g: k(KeyCode::KeyJ),
                p: k(KeyCode::KeyK),
                k: k(KeyCode::KeyL),
            };
            let p2 = if self.args.iter().any(|a| a == "--vs") {
                Buttons { left: k(KeyCode::KeyF), right: k(KeyCode::KeyH), up: k(KeyCode::KeyT), down: k(KeyCode::KeyG), g: k(KeyCode::KeyZ), p: k(KeyCode::KeyX), k: k(KeyCode::KeyC) }
            } else {
                self.script.get(self.steps as usize).copied().unwrap_or_default()
            };
            [p1, p2]
        }
    }

    impl ApplicationHandler for Play {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            if self.window.is_some() {
                return;
            }
            let made = (|| -> Result<()> {
                let window = Arc::new(
                    el.create_window(
                        Window::default_attributes()
                            .with_title(format!("OpenKumite: Virtua Fighter 4 Evolution{}", crate::gamedata::stage_note(crate::gamedata::Part::Vf4)))
                            .with_inner_size(winit::dpi::LogicalSize::new(960, 720)),
                    )?,
                );
                let size = window.inner_size();
                let mut r = Renderer::new(window.clone(), size.width.max(1), size.height.max(1))?;
                r.set_settings(settings());
                self.scene = Some(Scene::load(&r, &self.root, &self.args)?);
                self.title = Some((crate::debug::EguiLayer::new(r.device(), r.overlay_format(), Some(&window)), None));
                (self.window, self.renderer) = (Some(window), Some(r));
                Ok(())
            })();
            if let Err(e) = made {
                self.error = Some(e);
                el.exit();
            }
        }

        fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::CloseRequested => el.exit(),
                WindowEvent::Resized(s) => {
                    if let Some(r) = &mut self.renderer {
                        r.resize(s.width.max(1), s.height.max(1));
                    }
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    if let PhysicalKey::Code(c) = event.physical_key {
                        if c == KeyCode::Escape {
                            el.exit();
                        }
                        // (the title: Enter, Space or a fight button starts the fight, its clock and its music)
                        let start = matches!(c, KeyCode::Enter | KeyCode::Space | KeyCode::KeyJ | KeyCode::KeyK | KeyCode::KeyL);
                        if event.state == ElementState::Pressed && start && self.title.take().is_some() {
                            (self.clock, self.steps) = (std::time::Instant::now(), 0);
                            if let (Some(a), Some(s)) = (self.audio.as_mut(), &self.scene) {
                                a.music(s.music.as_ref());
                            }
                            return;
                        }
                        if event.state == ElementState::Pressed {
                            self.held.insert(c);
                        } else {
                            self.held.remove(&c);
                        }
                    }
                }
                WindowEvent::RedrawRequested if self.title.is_some() => {
                    if let (Some((egui, pic)), Some(r), Some(w)) = (self.title.as_mut(), self.renderer.as_mut(), self.window.as_deref()) {
                        let size = r.size();
                        let mut frame = egui.run(Some(w), size, |ctx| draw_title(ctx, pic, &self.root));
                        if let Err(e) = r.render_with(&Camera::new(Vec3::ZERO, Vec3::Z, 1.0), &[], &[], &[], None, &[], Some(&mut frame)) {
                            log::error!("{e:#}");
                        }
                    }
                }
                WindowEvent::RedrawRequested => {
                    // 60 steps a second of the clock
                    let due = (self.clock.elapsed().as_secs_f64() * 60.0) as u64;
                    while self.steps < due {
                        let pads = self.pads();
                        if let Some(s) = &mut self.scene {
                            s.step(pads);
                            if let Some(a) = self.audio.as_mut() {
                                for p in &s.sounds {
                                    a.sfx(p, 1.0, 1.0);
                                }
                            }
                        }
                        self.steps += 1;
                    }
                    if let (Some(s), Some(r)) = (&mut self.scene, &mut self.renderer) {
                        if let Err(e) = s.draw(r) {
                            log::error!("{e:#}");
                        }
                    }
                }
                _ => {}
            }
        }

        fn about_to_wait(&mut self, el: &ActiveEventLoop) {
            el.set_control_flow(ControlFlow::Poll);
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
    }

    let script = arg(args, "--p2").map(|s| script(&s)).unwrap_or_default();
    let mut app = Play {
        root: root.to_path_buf(),
        args: args.to_vec(),
        window: None,
        renderer: None,
        scene: None,
        held: Default::default(),
        script,
        clock: std::time::Instant::now(),
        steps: 0,
        audio: crate::audio::Audio::new(),
        title: None,
        error: None,
    };
    EventLoop::new()?.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    /// TRA1's ROB_LIGHT as ok_vf4_converter writes stage_light.def: the ambient doubled, the first light's colour and
    /// the way to it, the second's; another stage's block not taken.
    #[test]
    fn a_stages_fighter_light() {
        let row = |k: &str, v: &[f64]| serde_json::json!({"key": k, "values": v});
        let v = serde_json::json!({"items": [
            {"block": "STAGE_LIGHT", "args": ["SN_TRA1"], "rows": [row("GLOBAL_AMBIENT", &[0.1, 0.1, 0.1])]},
            {"block": "ROB_LIGHT", "args": ["SN_TRA1"], "rows": [
                row("GLOBAL_AMBIENT", &[0.6, 0.6, 0.6]),
                row("LIGHT_INFINITE", &[0.5, -1.0, -0.5, 0.9, 0.9, 0.9, 0.8, 0.8, 0.8, 1.0]),
                row("LIGHT_INFINITE", &[-0.5, 1.0, 0.5, 0.58, 0.85, 1.0, 0.15, 0.25, 0.25, 1.0])]},
            {"block": "ROB_LIGHT", "args": ["SN_NYC"], "rows": [row("GLOBAL_AMBIENT", &[0.4, 0.5, 0.45])]}]});
        let l = super::rob_light(&v, "TRA1").unwrap();
        assert_eq!((l.ambient, l.key), (glam::Vec3::splat(1.2), glam::Vec3::splat(0.9)));
        assert!((l.toward - glam::Vec3::new(-0.5, 1.0, 0.5).normalize()).length() < 1e-6);
        assert_eq!(l.more.unwrap()[0].0, glam::Vec3::new(0.58, 0.85, 1.0));
        assert!(super::rob_light(&v, "ARE").is_none());
        // (an ambient alone: no light)
        assert_eq!(super::rob_light(&v, "NYC").unwrap().key, glam::Vec3::ZERO);
    }
}
