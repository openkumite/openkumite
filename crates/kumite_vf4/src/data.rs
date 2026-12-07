//! The pack's data as the fight reads it (ok_vf4_converter::pack): each fighter's motions (MOTDAT curves), move
//! records (MOTHEAD), command script (CTRL), basic motion table and rig; the shared COMMON bank, the hit reaction
//! tables, physics and collision. Any file may be missing or bad: loading says which, never panics.

use anyhow::{bail, Context, Result};
use ok_vf4_converter::rig::{Key, NodeChannels};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn json(root: &Path, file: &str) -> Result<Value> {
    let bytes = kumite_fs::read(&root.join(file)).with_context(|| format!("reading {file}"))?;
    serde_json::from_slice(&bytes).with_context(|| format!("{file}: not JSON"))
}

fn num(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str().and_then(|s| i64::from_str_radix(s.trim_start_matches("0x"), 16).ok()))
}

fn int(v: &Value, k: &str) -> i32 {
    num(&v[k]).unwrap_or(0) as i32
}

fn f(v: &Value, k: &str) -> f32 {
    v[k].as_f64().unwrap_or(0.0) as f32
}

/// One motion's curves (60 Hz frames).
pub struct Motion {
    pub name: String,
    pub frames: u32,
    pub ch: NodeChannels,
}

impl Motion {
    /// The centre node's (46: the hips' anchor, `w[46] = w[0] x t(46)` in 0x185860) translation at `frame`: where
    /// the motion carries the fighter (character space; node 0 stays at the origin), y its hips' height.
    /// `mirror`: in the other stance (x negated: `mirror_trns_unit`).
    pub fn root(&self, frame: f32, mirror: bool) -> [f32; 3] {
        let node = self.ch.nodes.get(46);
        let [x, y, z] = [0, 1, 2].map(|i| node.and_then(|n| n[i].as_deref()).map_or(0.0, |k| ok_vf4_converter::rig::eval_keys(k, frame)));
        [if mirror { -x } else { x }, y, z]
    }
}

/// A motion bank (`assets/motion/<bank>.json`).
#[derive(Default)]
pub struct Bank {
    pub motions: Vec<Motion>,
    by_name: HashMap<String, usize>,
}

impl Bank {
    pub fn load(root: &Path, label: &str) -> Result<Self> {
        let v = json(root, &format!("motion/{}.json", label.to_lowercase()))?;
        let mut bank = Bank::default();
        for m in v["motions"].as_array().context("a motion bank without motions")? {
            let frames = m["frames"].as_u64().unwrap_or(1) as u32;
            let chans = m["ch"].as_array().into_iter().flatten().filter_map(|c| {
                let node = c[0].as_u64()? as u8;
                let kind = c[1].as_str()?;
                let keys: Vec<Key> = c[2]
                    .as_array()?
                    .iter()
                    .filter_map(|k| {
                        let (fr, val) = (k[0].as_u64()? as u16, k[1].as_f64()? as f32);
                        let tin = k[2].as_f64().unwrap_or(0.0) as f32;
                        let tout = k.get(3).and_then(Value::as_f64).map_or(tin, |t| t as f32);
                        Some((fr, val, tin, tout))
                    })
                    .collect();
                Some((node, kind, keys))
            });
            let name = m["name"].as_str().unwrap_or_default().to_string();
            bank.by_name.entry(name.clone()).or_insert(bank.motions.len());
            bank.motions.push(Motion { name, frames, ch: NodeChannels::from_engine(frames, chans) });
        }
        Ok(bank)
    }

    pub fn get(&self, name: &str) -> Option<&Motion> {
        self.by_name.get(name).and_then(|&i| self.motions.get(i))
    }
}

/// MOTHEAD setup type 3: the attack.
#[derive(Clone, Copy, Debug, Default)]
pub struct Attack {
    /// byte 0 (F+0x30): 4 a catch, no strike (the reversals' DMY_*_MISS)
    pub attr: u8,
    pub reaction: u8,
    pub hit_level: i32,
    /// knockback class (u8 3)
    pub class: usize,
    pub damage: i32,
    /// u16 8: stun options (1, 2: hit stun rules; 4, 8: guard stun rules)
    pub opt: i32,
    pub angle: i32,
    pub flags: u32,
}

/// MOTHEAD setup type 2: air timing (0x18f4a8).
#[derive(Clone, Copy, Debug, Default)]
pub struct Air {
    pub takeoff: i32,
    pub land_win: i32,
    pub land_frame: i32,
    pub land_h: f32,
    pub gmul: f32,
    pub vmul: f32,
}

/// MOTHEAD setup type 4: stun overrides (guard, hit, counter hit) and the attack spheres' growth.
#[derive(Clone, Copy, Debug, Default)]
pub struct Windows {
    pub guard: i32,
    pub hit: i32,
    pub counter: i32,
    pub grow: f32,
    /// i16 @0x10 / @0x12 / @0x14: the attacker's own recovery end when guarded / hit / counter-hit (-1: keep
    /// recovery_end; `rcc_attack_result_follow2` 0x1fa3c0)
    pub recovery: [i32; 3],
}

/// A timeline event (MOTHEAD's frame-keyed records).
#[derive(Clone, Debug)]
pub struct Event {
    pub frame: i32,
    pub kind: String,
    pub id: i32,
}

/// An authored camera request in a motion timeline (Evolution pp_si_camera).
#[derive(Clone, Debug)]
pub struct CameraEvent {
    pub frame: i32,
    pub camera: i32,
    pub bank: u8,
    pub end_frame: i32,
}

/// A motion's move record.
#[derive(Clone, Debug, Default)]
pub struct Move {
    pub id: u32,
    /// the motion header's flags (F+0x310)
    pub flags: u32,
    /// Setup type 23 overrides the half-turn on entry (header flag 0x400000).
    pub entry_turn: Option<i16>,
    /// Rotation on leaving the motion (types 6, 7 or 15; header bit 0x100).
    pub exit_turn: Option<i16>,
    /// Setup type 25 (F+0x28), including restricted throw escape attempts.
    pub state_flags_b: u32,
    /// smd_kao_mot (setup 27): separate authored facial motion.
    pub face_motion: Option<u32>,
    /// smd_ringout: outward speed and vertical speed in gravity units.
    pub ringout_speed: Option<(f32, f32)>,
    pub hit_start: Option<i32>,
    pub hit_end: Option<i32>,
    pub recovery_end: Option<i32>,
    pub attack: Option<Attack>,
    /// setup type 6: the victim's motion id and the damage
    pub throw: Option<(u32, i32)>,
    pub air: Option<Air>,
    pub windows: Option<Windows>,
    /// setup type 5 of a reaction motion: launch angle and energy (motion_launch_override_type5)
    pub launch: Option<(i32, f32)>,
    /// setup type 11: damage by distance (damage_a, damage_b, dist_a, dist_b, dist_c)
    pub by_distance: Option<(i32, i32, f32, f32, f32)>,
    /// setup type 13, `smd_kaesare`: the attack's class (F+0x31c) and the reversal it forces (F+0x324)
    pub kaesare: Option<(u32, u32)>,
    /// setup type 14, `smd_kaeseru`: what a catch motion reverses (F+0x320)
    pub kaeseru: Option<u32>,
    pub timeline: Vec<Event>,
    pub cameras: Vec<CameraEvent>,
    pub branches: Vec<Branch>,
    /// Victim animation frame at which the throw's base damage lands (setup type 7).
    pub throw_damage_frame: Option<i32>,
}

/// A MOTHEAD branch record (VF4's 16 bytes, docs/move_input.md 3.2; the pack's `cond`, `mask`, `value` words): the
/// input conditions (table 0x5161e8 indices), the hold condition, the frame window, and its pc-list's instructions,
/// one from each entry (list mode moves to the next entry after each).
#[derive(Clone, Debug, Default)]
pub struct Branch {
    pub flags: u8,
    pub cond: [u8; 2],
    pub hold: u8,
    pub hold_frames: u16,
    pub window: (i32, i32),
    pub ins: Vec<[u32; 2]>,
}

/// Move records by motion name, and names by global id (`gameplay/moves_<bank>.json`).
fn load_moves(root: &Path, bank: &str, moves: &mut HashMap<String, Move>, names: &mut HashMap<u32, String>) -> Result<()> {
    let v = json(root, &format!("gameplay/moves_{}.json", bank.to_lowercase()))?;
    for m in v["mothead"]["motions"].as_array().context("no move records")? {
        let name = m["name"].as_str().unwrap_or_default().to_string();
        let id = m["global_id"].as_u64().unwrap_or(0) as u32;
        let mut rec = Move { id, flags: num(&m["flags"]).unwrap_or(0) as u32, ..Move::default() };
        for s in m["setup"].as_array().into_iter().flatten() {
            match s["type"].as_u64() {
                // (recovery_end -1: none, the motion runs to its end; LAU_TIG_CMB_PU_01 goes on to its next motion)
                Some(1) => (rec.hit_start, rec.hit_end, rec.recovery_end) = (Some(int(s, "hit_start")), Some(int(s, "hit_end")), Some(int(s, "recovery_end")).filter(|&r| r >= 0)),
                Some(2) if rec.air.is_none() => {
                    rec.air = Some(Air {
                        takeoff: num(&s["u16_2"]).map_or(-1, |t| if t == 0xffff { -1 } else { t as i32 }),
                        land_win: int(s, "u16_4"),
                        land_frame: int(s, "u16_6").max(int(s, "u16_4")),
                        land_h: f(s, "f32_12"),
                        gmul: 1.0 + f(s, "f32_16"),
                        vmul: f(s, "f32_20"),
                    })
                }
                Some(3) if rec.attack.is_none() => {
                    rec.attack = Some(Attack {
                        attr: int(s, "attr") as u8,
                        reaction: int(s, "reaction") as u8,
                        hit_level: int(s, "hit_level"),
                        class: int(s, "u8_3") as usize,
                        damage: int(s, "damage"),
                        opt: int(s, "u16_8"),
                        angle: int(s, "angle"),
                        flags: num(&s["flags"]).unwrap_or(0) as u32,
                    })
                }
                Some(4) => {
                    let w = |k: &str| s[k].as_i64().unwrap_or(-1) as i32;
                    rec.windows = Some(Windows { guard: int(s, "u16_0"), hit: int(s, "u16_2"), counter: int(s, "u16_4"), grow: f(s, "f32_8"), recovery: [w("w16"), w("w18"), w("w20")] })
                }
                Some(13) => rec.kaesare = Some((num(&s["flags_a"]).unwrap_or(0) as u32, num(&s["flags_b"]).unwrap_or(0) as u32)),
                Some(14) => rec.kaeseru = Some(num(&s["flags"]).unwrap_or(0) as u32),
                Some(11) => rec.by_distance = Some((int(s, "damage_a"), int(s, "damage_b"), f(s, "dist_a"), f(s, "dist_b"), f(s, "dist_c"))),
                Some(6) if rec.throw.is_none() => {
                    rec.throw = Some((s["victim_motion"]["id"].as_u64().unwrap_or(0) as u32, int(s, "damage")));
                    rec.exit_turn = Some(int(s, "u16_4") as u16 as i16);
                }
                Some(7) => {
                    rec.throw_damage_frame = Some(int(s, "u16_0") as u16 as i16 as i32);
                    rec.exit_turn = Some(int(s, "x16_2") as u16 as i16);
                }
                Some(15) => rec.exit_turn = Some(int(s, "u16_0") as u16 as i16),
                Some(23) => rec.entry_turn = Some(int(s, "u16_0") as u16 as i16),
                Some(25) => rec.state_flags_b = num(&s["flags"]).unwrap_or(0) as u32,
                Some(31) => rec.ringout_speed = Some((f(s, "f32_0"), f(s, "f32_4"))),
                Some(27) => rec.face_motion = num(&s["u16_0"]).filter(|&id| id > 0).map(|id| id as u32),
                _ => {}
            }
        }
        for e in m["timeline"].as_array().into_iter().flatten() {
            if matches!(e["kind"].as_str(), Some("camera" | "camera_reset")) {
                rec.cameras.push(CameraEvent {
                    frame: int(e, "frame"),
                    camera: if e["kind"] == "camera_reset" { -1 } else { int(e, "camera") },
                    bank: int(e, "bank") as u8,
                    end_frame: int(e, "end_frame"),
                });
            }
            // (ex_damage: its damage; b12, pp_set_down_cnt: the lock)
            let id = num(&e["sound_id"])
                .or_else(|| num(&e["face"]))
                .or_else(|| num(&e["eye"]))
                .or_else(|| num(&e["id"]))
                .or_else(|| num(&e["damage"]))
                .or_else(|| num(&e["u16_2"]))
                .or_else(|| num(&e["end_frame"]))
                .unwrap_or(-1) as i32;
            rec.timeline.push(Event { frame: int(e, "frame"), kind: if e["type"].as_u64() == Some(38) { "fall".into() } else { e["kind"].as_str().unwrap_or_default().into() }, id });
        }
        for b in m["branches"].as_array().into_iter().flatten() {
            let (cond, mask) = (num(&b["cond"]).unwrap_or(0) as u32, num(&b["mask"]).unwrap_or(0) as u32);
            let ins = b["refs"].as_array().into_iter().flatten().map(|r| [0, 1].map(|k| num(&r["words"][k]).unwrap_or(0) as u32)).collect();
            let window = ((mask >> 16) as u16 as i16 as i32, num(&b["value"]).unwrap_or(0) as u16 as i16 as i32);
            rec.branches.push(Branch { flags: cond as u8, cond: [(cond >> 8) as u8, (cond >> 16) as u8], hold: (cond >> 24) as u8, hold_frames: mask as u16, window, ins });
        }
        names.entry(id).or_insert_with(|| name.clone());
        moves.entry(name).or_insert(rec);
    }
    Ok(())
}

/// A joint of the fighter's rig (`<costume>.rig.json`): name, parent, the inverse bind it is posed with.
pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    pub inv_bind: [f32; 16],
}

/// A body sphere (collision.json, the character record's 26-sphere table): on a joint, an offset, a radius.
#[derive(Clone, Debug)]
pub struct Sphere {
    pub joint: String,
    pub offset: [f32; 3],
    pub radius: f32,
}

/// A knockback class (physics.json, 0x56dcb0): launch angles and energies.
#[derive(Clone, Copy, Debug, Default)]
pub struct KnockClass {
    pub angle_down_hit: i32,
    pub angle_normal: i32,
    pub angle_airborne: i32,
    pub angle_counter: i32,
    pub angle_crouch: i32,
    pub energy_mult: f32,
    pub down_hit_energy: f32,
    pub launch_normal: f32,
    pub launch_airborne: f32,
    pub launch_counter: f32,
    pub launch_crouch: f32,
}

/// The shared tables.
pub struct Common {
    pub input: crate::ctrl::InputRules,
    pub bank: Bank,
    pub moves: HashMap<String, Move>,
    pub names: HashMap<u32, String>,
    /// hit reaction tables (0x45d850): table -> group -> 4 columns of motion ids
    pub reactions: Vec<Vec<[u32; 4]>>,
    pub reaction_names: HashMap<u32, String>,
    pub knock: Vec<KnockClass>,
    pub gravity: f32,
    /// per character id: weight (kg), lowest launch root height
    pub weights: Vec<(f32, f32)>,
    /// Per character: ordinary and small jump flight durations, in frames.
    pub jump_airtime: Vec<[f32; 2]>,
    /// limb (attack reaction) -> sphere mask (0x56dbe0), its mirror limb (0x56dba0)
    pub limbs: Vec<(u32, usize)>,
    pub push: [f32; 6],
    pub collision: Value,
    /// motion name -> launch override (setup type 5 of a reaction motion)
    pub launch: HashMap<String, (i32, f32)>,
    pub basic: Value,
}

impl Common {
    pub fn load(root: &Path) -> Result<Self> {
        let mut moves = HashMap::new();
        let mut names = HashMap::new();
        load_moves(root, "cmn", &mut moves, &mut names)?;
        let r = json(root, "gameplay/reactions.json")?;
        let reactions = r["tables"]
            .as_array()
            .context("no reaction tables")?
            .iter()
            .map(|t| t["groups"].as_array().into_iter().flatten().map(|g| [0, 1, 2, 3].map(|i| g[i].as_u64().unwrap_or(0) as u32)).collect())
            .collect();
        let reaction_names = r["names"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_str()?.to_string()))).collect();
        let p = json(root, "gameplay/physics.json")?;
        let knock = p["knockback_classes"]["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|e| KnockClass {
                angle_down_hit: int(e, "angle_down_hit"),
                angle_normal: int(e, "angle_normal"),
                angle_airborne: int(e, "angle_airborne"),
                angle_counter: int(e, "angle_counter"),
                angle_crouch: int(e, "angle_crouch"),
                energy_mult: f(e, "energy_mult"),
                down_hit_energy: f(e, "down_hit_energy"),
                launch_normal: f(e, "launch_mult_normal"),
                launch_airborne: f(e, "launch_mult_airborne"),
                launch_counter: f(e, "launch_mult_counter"),
                launch_crouch: f(e, "launch_mult_crouch"),
            })
            .collect();
        let weights = p["characters"]["entries"].as_array().into_iter().flatten().map(|e| (f(e, "weight_kg"), f(e, "launch_min_root_height"))).collect();
        let jump_airtime = p["characters"]["entries"].as_array().into_iter().flatten().map(|e| [f(e, "jump_airtime_frames"), f(e, "small_jump_airtime_frames")]).collect();
        let launch =
            p["motion_launch_override_type5"]["entries"].as_array().into_iter().flatten().filter_map(|e| Some((e["motion"].as_str()?.to_string(), (int(e, "angle"), f(e, "energy"))))).collect();
        let collision = json(root, "gameplay/collision.json")?;
        let limbs = collision["limbs"].as_array().into_iter().flatten().map(|l| (num(&l["mask"]).unwrap_or(0) as u32, l["mirror_limb"].as_u64().unwrap_or(0) as usize)).collect();
        let k = &collision["constants"];
        let c = |key: &str| k.as_object().and_then(|o| o.iter().find(|(n, _)| n.starts_with(key))).and_then(|(_, v)| v.as_f64()).unwrap_or(0.0) as f32;
        let push = [c("push_k_base"), c("push_k_lin"), c("push_k_quad"), c("push_k_per_pair"), c("dir_lock_distance"), c("max_separation")];
        Ok(Self {
            input: if kumite_fs::exists(&root.join("gameplay/input.json")) {
                crate::ctrl::InputRules::from_json(json(root, "gameplay/input.json")?).context("gameplay/input.json")?
            } else {
                crate::ctrl::InputRules::default()
            },
            bank: Bank::load(root, "cmn")?,
            moves,
            names,
            reactions,
            reaction_names,
            knock,
            gravity: p["constants"]["gravity_per_frame2"]["value"].as_f64().unwrap_or(0.002_994_445) as f32,
            weights,
            jump_airtime,
            limbs,
            push,
            collision,
            launch,
            basic: json(root, "gameplay/basic_motions.json")?,
        })
    }
}

/// A fighter of the pack (its manifest's entry) in one costume.
pub struct Fighter {
    pub dir: String,
    pub name: String,
    pub char_id: usize,
    pub costume: usize,
    pub bank: Bank,
    pub moves: HashMap<String, Move>,
    pub names: HashMap<u32, String>,
    pub ctrl: Value,
    /// the basic motion table's names (stance, crouch, guard, walks, dashes, evades...: basic_motions.json roles)
    pub basic: Vec<Option<String>>,
    pub skeleton: usize,
    pub joints: Vec<Joint>,
    pub spheres: Vec<Sphere>,
    pub model: PathBuf,
    pub faces: [Option<PathBuf>; 3],
    pub talking_face: Option<(PathBuf, crate::face::Rig)>,
}

impl Fighter {
    /// The fighter `dir` (AKI, LAU, ...) in costume `costume` (0: 1P) from the pack's game root `root`.
    pub fn load(root: &Path, manifest: &Value, common: &Common, dir: &str, costume: usize) -> Result<Self> {
        let Some(e) = manifest["fighters"].as_array().into_iter().flatten().find(|f| f["dir"].as_str() == Some(dir)) else { bail!("no fighter {dir} in the pack") };
        let label = e["bank"].as_str().context("no motion bank")?;
        let char_id = e["char_id"].as_u64().unwrap_or(0) as usize;
        let mut moves = HashMap::new();
        let mut names = HashMap::new();
        load_moves(root, label, &mut moves, &mut names)?;
        let c = e["costumes"].get(costume).or_else(|| e["costumes"].get(0)).context("no costume")?;
        let rig = json(root, c["rig"].as_str().unwrap_or_default())?;
        let joints = rig["joints"]
            .as_array()
            .context("a rig without joints")?
            .iter()
            .map(|j| Joint {
                name: j["name"].as_str().unwrap_or_default().into(),
                parent: j["parent"].as_u64().map(|p| p as usize),
                inv_bind: std::array::from_fn(|i| j["inv_bind"][i].as_f64().unwrap_or(0.0) as f32),
            })
            .collect::<Vec<_>>();
        if joints.iter().any(|j| j.parent.is_some_and(|p| p >= joints.len())) {
            bail!("a rig's joint has no parent there");
        }
        let basic = common.basic["characters"]
            .as_array()
            .and_then(|cs| cs.iter().find(|c| c["char_id"].as_u64() == Some(char_id as u64)))
            .and_then(|c| c["tables"][0].as_array())
            .map(|t| t.iter().map(|id| id.as_u64().and_then(|id| common.basic["names"][id.to_string()].as_str()).map(str::to_string)).collect())
            .unwrap_or_default();
        let spheres = common.collision["characters"]
            .as_array()
            .and_then(|cs| cs.iter().find(|c| c["char_id"].as_u64() == Some(char_id as u64)))
            .and_then(|c| c["spheres"].as_array())
            .map(|s| {
                s.iter()
                    .map(|s| Sphere { joint: s["node"].as_str().unwrap_or("k_kosi").into(), offset: std::array::from_fn(|i| s["offset"][i].as_f64().unwrap_or(0.0) as f32), radius: f(s, "radius") })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            dir: dir.into(),
            name: e["name"].as_str().unwrap_or(dir).into(),
            char_id,
            costume,
            bank: Bank::load(root, label)?,
            moves,
            names,
            ctrl: json(root, e["ctrl"].as_str().unwrap_or_default())?,
            basic,
            skeleton: rig["skeleton"].as_u64().unwrap_or(0) as usize,
            joints,
            spheres,
            model: root.join(c["file"].as_str().unwrap_or_default()),
            talking_face: c["talking_face"].as_str().map(|file| crate::face::Rig::load(root, char_id, costume).map(|rig| (root.join(file), rig))).transpose()?,
            faces: std::array::from_fn(|i| {
                c["faces"].as_array().into_iter().flatten().find(|f| f["name"].as_str().is_some_and(|n| n.ends_with(&format!("_{:02}", i + 1)))).and_then(|f| f["file"].as_str()).map(|f| root.join(f))
            }),
        })
    }
}
