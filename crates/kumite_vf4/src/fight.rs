//! One Virtua Fighter 4 fight, a 60 Hz step at a time: two fighters driven by their pads through their own CTRL
//! scripts, their motions' root motion and air timing, the hit routine (0x144678: guard, counter and minor counter,
//! stun, knockback, launches, juggle scaling, K.O.), the 26 body spheres per fighter (0x11993c: swept contacts, body
//! push, the 8 m leash, fences, ring-out) and the round flow. Ported from vf4conv's gallery (fight.js,
//! fight_rules.js, fight_collision.js), which follows the decompiled routines named; their [G] guesses are marked
//! here too. Addresses are SLUS_203.23's (VF4) unless said; Evolution's tables are read from the pack.

mod crossover;

use crate::ctrl::{self, Request, Script, Vm};
use crate::data::{Common, Fighter as Data, Motion, Move};
use glam::{Mat4, Vec3, Vec4};
use libm::{atan2f, cosf, sinf, sqrtf};
use ok_vf4_converter::rig;

pub const FPS: i32 = 60;
/// energy option table 161..401, default index -> 201 [V table, G default]
pub const MAX_HP: i32 = 201;
/// metres between the fighters at the round's start (PCSX2 training: x -1 and +1)
pub const START_GAP: f32 = 2.0;
const ROUND_TIME: i32 = 30;
const WINS: u32 = 2;
const TAU: f32 = core::f32::consts::TAU;
const PI: f32 = core::f32::consts::PI;

/// Pad bits as the game stores them (CMTR demos): G 1, P 2, K 4, forward 0x10, back 0x20, down 0x40, up 0x80.
pub mod pad {
    pub const G: u32 = 1;
    pub const P: u32 = 2;
    pub const K: u32 = 4;
    pub const F: u32 = 0x10;
    pub const B: u32 = 0x20;
    pub const D: u32 = 0x40;
    pub const U: u32 = 0x80;
}

/// A player's pad as on the screen (left / right, not toward / away).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Buttons {
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
    pub g: bool,
    pub p: bool,
    pub k: bool,
}

// reaction groups in each table (0x145d90)
const GUARD: usize = 0;
const CRUSH: usize = 2;
const NORMAL: usize = 6;
const COUNTER: usize = 8;
const DOWN: usize = 12;
const DOWN_CH: usize = 14;
const AIR: usize = 17;
const KO: usize = 18;
const KO2: usize = 19;
/// guard stun per hit level (0x4e3fa0)
const GT: [[i32; 2]; 14] = [[0, 0], [4, 4], [6, 4], [10, 8], [6, 4], [10, 8], [10, 10], [4, 4], [0, 0], [0, 0], [0, 0], [10, 8], [10, 8], [10, 8]];
/// knockdown reaction fix-ups (0x4f4e68): VFX_TD_NORMAL by stance / height
const TD_SET: [&str; 4] = ["VFX_TD_NORMAL", "VFX_SD_NORMAL", "VFX_AIR_DOWN_UT", "VFX_AD_NORMAL_R"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Stand,
    Crouch,
    Walk,
    Guard,
    Move,
    Attack,
    Throw,
    Hitstun,
    Blockstun,
    Falling,
    Landed,
    Down,
    Rising,
    Thrown,
    Escape,
    Ko,
    Win,
}

impl State {
    /// free to act: stance, walking, crouching, guarding
    pub fn free(self) -> bool {
        matches!(self, State::Stand | State::Crouch | State::Walk | State::Guard)
    }
}

/// What happens when a motion that does not loop ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    None,
    /// back to the stance after an attack, a move, a crouch change
    Recover,
    /// a hit reaction ends: lie down when knocked down
    Fall,
    /// a rise ends
    Stance,
}

/// The motion playing.
#[derive(Clone, Debug)]
pub struct Mot {
    pub name: String,
    /// its frame (fractional in the air's timing)
    pub f: f32,
    pub len: i32,
    looped: bool,
    end: End,
    root_prev: [f32; 3],
    /// played in the other stance (F+0x306 & 0x10: `mot_calc_mirror`)
    pub mirror: bool,
    /// the frames after a motion change, blended from the pose before it
    blend: Option<Blend>,
}

/// The fence side a place is toward (+x, -x, +z, -z), the ring centred on the origin.
fn fence_side(p: Vec3) -> usize {
    if p.x.abs() >= p.z.abs() {
        usize::from(p.x < 0.0)
    } else {
        2 + usize::from(p.z < 0.0)
    }
}

/// The breakable fence's segment at `p`: 24 of 2 m, six a side from -6 m along it (PCSX2 vf4conv10 on ROME:
/// `fence_break_no` 0x737968 8 for z -2..0 and 9 for 0..2 on the +x side; `efc_fence_ctrl_sub_simple` 0x278760 walks 24;
/// the numbers here are this engine's own, not the PS2's order of the sides).
fn fence_segment(p: Vec3) -> usize {
    let side = fence_side(p);
    let along = if side < 2 { p.z } else { p.x };
    side * 6 + (((along + 6.0) / 2.0).floor() as i32).clamp(0, 5) as usize
}

/// The ring-out table's entry (PCSX2 vf4conv9 on NOH: Aoi standing, facing away from the edge, plays entry 1; knocked
/// down facing away, entry 5): standing 0 / 1 facing the edge / away; down 4 / 5 face up with the feet / the head to the
/// edge, 6 / 7 face down head / feet (the face-down pair by the tables' names).
fn ringout_entry(down: bool, face_down: bool, facing: bool) -> usize {
    match (down, face_down, facing) {
        (false, _, true) => 0,
        (false, _, false) => 1,
        (true, false, true) => 4,
        (true, false, false) => 5,
        (true, true, false) => 6,
        (true, true, true) => 7,
    }
}

/// Evolution's frame smoothing at a motion change (`smooth_before_init` 0x2aac10: F+0x392 | 5, F+0x3bc = 0,
/// F+0x3c4 = the frames): every node's matrix moves from the pose shown before the change to the motion's own by `w`,
/// which `mot_calc_ctrl` 0x2ac330 raises by 1 / frames each frame before the pose is made.
#[derive(Clone, Debug)]
struct Blend {
    w: f32,
    frames: f32,
    /// the motion's root at its frame 0: where the blended root starts (`mot_calc_smooth_loop` 0x2ab7d0 blends the
    /// root node's translation too, F+0x392 & 1)
    root0: [f32; 3],
    /// the nodes shown before the change, moved onto the new motion's anchor
    from: Box<[Mat4; 47]>,
}

/// One node's smoothing (`mhara_fsmooth_on` 0x2aaa20, `rotate_smooth_mat` 0x2aad20): the matrix's first two rows and
/// its place by `w` from the saved one's, the rows made orthonormal again (a, then (a x b) x a, a x b).
fn smooth_node(saved: &Mat4, cur: &Mat4, w: f32) -> Mat4 {
    let row = |m: &Mat4, r: usize| Vec3::new(m.x_axis[r], m.y_axis[r], m.z_axis[r]);
    let unit = |v: Vec3| {
        let l = sqrtf(v.dot(v));
        if l > 1.192_092_9e-7 {
            v / l
        } else {
            v
        }
    };
    let a = unit(row(cur, 0) * w + row(saved, 0) * (1.0 - w));
    let c = a.cross(row(cur, 1) * w + row(saved, 1) * (1.0 - w));
    let (b, c) = (unit(c.cross(a)), unit(c));
    let t = cur.w_axis.truncate() * w + saved.w_axis.truncate() * (1.0 - w);
    Mat4::from_cols(Vec4::new(a.x, b.x, c.x, 0.0), Vec4::new(a.y, b.y, c.y, 0.0), Vec4::new(a.z, b.z, c.z, 0.0), t.extend(1.0))
}

/// A fighter's state.
#[derive(Clone, Debug)]
pub struct Fighter {
    pub side: usize,
    pub pos: Vec3,
    pub yaw: f32,
    vel: Vec3,
    ex: f32,
    pub air: bool,
    gmul: f32,
    launch: Option<Vec3>,
    launch_min: f32,
    juggle: i32,
    /// F+0x242: hits in the combo taken (1 a ground hit, +1 each juggle hit)
    pub combo: i32,
    /// Damage in the current combo (Evolution F+0x244), independent of health.
    pub combo_damage: i32,
    /// Damage received since the round started, including Training's nonlethal hits.
    pub damage_taken: u64,
    pub hp: i32,
    pub wins: u32,
    pub mot: Mot,
    pub face: crate::face::Face,
    /// the motion nodes shown last frame (character space) and its root: a motion change blends from them
    shown: Option<Box<([Mat4; 47], [f32; 3])>>,
    /// the stance the next motion is played in (F+0x306 & 8: Brad starts in it, `rob_open` 0x20f694; a motion's
    /// timeline type 6, `pp_mirror`, turns it over; `set_motion_main` 0x200490 plays the next motion by it)
    pub stance: bool,
    pub state: State,
    pub pad: u32,
    pub crouch: bool,
    guarding: bool,
    /// the lock (F+0x12): frames until a reaction frees the fighter
    pub stun: i32,
    hit_done: bool,
    /// F+0x20 & 0x4000: its attack connected this frame or the last (PCSX2: Akira's jab and K, two frames each)
    struck: i32,
    throw_hit: bool,
    pub back_turned: bool,
    target: Option<f32>,
    knock: i32,
    wall_hit: bool,
    /// F+0x24 bit 29: the first fence-break rebound cannot ring out.
    break_rebound: bool,
    /// knocked down by an attack whose type 3 flags have 0x2000_0000: breaks a fence it meets
    breaks: bool,
    last_dmg: i32,
    pub out: bool,
    recent: Vec<String>,
    down_t: i32,
    down_after_landing: Option<String>,
    /// landed this frame: the motion jumps to its landing frame on the next (PCSX2: Brad's VFX_TD_NORMAL shows 47 on
    /// the landing frame, 63 on the next)
    landed: bool,
    vm: Vm,
    request: Option<(String, bool)>,
    /// a branch record's request held to its frame (op 16 in list mode): the motion it belongs to, the word, the frame
    branch: Option<(String, u32, i32)>,
    /// the body spheres' centres (this frame, last frame) and radii; the live attack's sphere mask, the contacts
    cur: [Vec3; 26],
    prev: [Vec3; 26],
    /// the live attack's spheres at the counter's pose: they sweep from `cur` to these
    acur: [Vec3; 26],
    r: [f32; 26],
    atk: u32,
    contact: u32,
    fresh: bool,
    pub flash: i32,
    /// the reactions' damage trail of the HUD
    pub hp_trail: f32,
    /// the attack's recovery end as its result set it (type 4 @0x10 / 12 / 14), else the type 1 record's
    recovery: Option<i32>,
    /// the attack's damage as set at its start (setup type 11's, by distance; else the type 3 record's)
    damage: Option<i32>,
    /// a throw's anchor slide a frame and its last frame (`act_rc_nage_main` 0x209090's F+0xbc)
    slide: Option<(Vec3, i32)>,
    /// Base throw damage waiting for the victim animation's impact frame.
    throw_damage: Option<(i32, i32)>,
    /// smd_nagerare initializes the restricted-escape counter to one.
    escape_attempts: u8,
    /// Preserve a paired escape's facing until its next voluntary motion.
    escape_exit_turn: Option<f32>,
    /// an attack caught (`rcc_kaeshi_check` 0x1f72e0): the catch's bits (F+0x280), the reversal the attack forces
    /// (F+0x284), half its damage (`decide_en_command` 0x20c314's F+0x170)
    caught: Option<(u32, u32, i32)>,
}

/// The phase of the round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Ready,
    Fight,
    Ko,
    Over,
}

/// One enabled vertical collision polygon from ST_*_COL.BIN.
#[derive(Clone, Debug)]
struct Wall {
    normal: Vec3,
    d: f32,
    min: Vec3,
    max: Vec3,
    segment: usize,
    breakable: bool,
}

impl Wall {
    fn push(&self, centre: Vec3, previous: Vec3, radius: f32) -> Vec3 {
        let distance = centre.dot(self.normal) - self.d;
        // One-sided polygons: never pull a body back through a fence after
        // it has passed it. Include a swept crossing from the inside.
        if distance >= radius || (distance < -radius && previous.dot(self.normal) < self.d) {
            return Vec3::ZERO;
        }
        let projected = centre - self.normal * distance;
        let edge = projected - projected.clamp(self.min, self.max);
        let remaining = radius * radius - edge.length_squared();
        if remaining <= 0.0 {
            return Vec3::ZERO;
        }
        self.normal * (sqrtf(remaining) - distance).max(0.0)
    }
}

/// The stage as the fight sees it (collision.json's stage_collision summary).
#[derive(Clone, Debug, Default)]
pub struct Stage {
    pub floor_y: f32,
    /// the ring floor's square (x0, x1, z0, z1)
    pub ring: Option<[f32; 4]>,
    pub walled: bool,
    pub wall: f32,
    walls: Vec<Wall>,
    /// Ground below the ring, used after a ring-out.
    pub out_floor_y: f32,
    /// pp_fall correction for the stage's height below the ring.
    fall_shift: f32,
    /// its fence breaks (stages.json ring kind `breakable_fence`: ROME)
    pub breakable: bool,
    /// ring-out motions: front, back, ..., down (ringout_motion_tables' main)
    pub ringout: Vec<String>,
}

impl Stage {
    /// The stage `code` (ARE, NYC, ...) of collision.json, its floor at `floor_y`.
    pub fn new(common: &Common, code: &str, floor_y: f32) -> Self {
        let c = &common.collision;
        let s = &c["stage_collision"][code]["summary"];
        let ring = s["ring_floor"]["x"][0]
            .as_f64()
            .map(|_| [&s["ring_floor"]["x"][0], &s["ring_floor"]["x"][1], &s["ring_floor"]["z"][0], &s["ring_floor"]["z"][1]].map(|v| v.as_f64().unwrap_or(0.0) as f32));
        let alias = match code {
            "ROM" => "ROME",
            "SUI" => "AQUARIUM",
            "GDN" => "GARDEN",
            c => c,
        };
        let stage_record = c["stages"].as_array().and_then(|l| l.iter().find(|x| x["name"].as_str().is_some_and(|n| n.starts_with(alias))));
        let table = stage_record.and_then(|st| c["ringout_motion_tables"].as_array()?.iter().find(|t| t["va"] == st["ringout_table"]));
        let ringout = table.and_then(|t| t["main"].as_array()).map(|m| m.iter().filter_map(|x| x["name"].as_str().map(str::to_string)).collect()).unwrap_or_default();
        let walls = c["stage_collision"][code]["polys"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| {
                let flags = u32::from_str_radix(p["flags"].as_str()?.trim_start_matches("0x"), 16).ok()?;
                if flags & 0x200 == 0 || p["state"].as_u64()? != 0 || p["pitch"].as_i64()? != 16384 {
                    return None;
                }
                let vector = |v: &serde_json::Value| -> Option<Vec3> { Some(Vec3::new(v[0].as_f64()? as f32, v[1].as_f64()? as f32, v[2].as_f64()? as f32)) };
                let vertices: Vec<Vec3> = p["verts"].as_array()?.iter().filter_map(vector).collect();
                let first = *vertices.first()?;
                let min = vertices.iter().copied().fold(first, Vec3::min);
                let max = vertices.iter().copied().fold(first, Vec3::max);
                Some(Wall { normal: vector(&p["normal"])?, d: p["d"].as_f64()? as f32, min, max, segment: fence_segment((min + max) * 0.5), breakable: flags & 1 != 0 })
            })
            .collect();
        Self {
            floor_y,
            ring,
            walls,
            fall_shift: match stage_record.and_then(|st| st["index"].as_u64()) {
                Some(2 | 35) => -0.4,
                Some(17 | 41) => -0.3,
                _ => 0.0,
            },
            out_floor_y: s["out_floor_y"].as_array().into_iter().flatten().filter_map(|v| v.as_f64()).map(|y| y as f32).filter(|y| *y < floor_y).max_by(f32::total_cmp).unwrap_or(floor_y - 1.0),
            walled: s["walls"]["enabled"].as_u64().is_some_and(|n| n > 0),
            wall: s["walls"]["plane_offset_max"].as_f64().unwrap_or(99.0) as f32,
            breakable: s["walls"]["breakable"].as_u64().is_some_and(|n| n > 0),
            ringout,
        }
    }
}

/// Both fighters' data, the shared tables and the stage.
pub struct Setup {
    pub common: Common,
    pub cameras: crate::camera::Cameras,
    pub fighters: [Data; 2],
    pub scripts: [Script; 2],
    pub stage: Stage,
}

/// The fight: everything that changes, `Clone` (a rollback's snapshot).
#[derive(Clone, Debug)]
pub struct Fight {
    pub f: [Fighter; 2],
    pub phase: Phase,
    pub pt: i32,
    pub time: i32,
    round_time: i32,
    pub round: u32,
    pub winner: Option<usize>,
    pub frame: u64,
    training: bool,
    hs: i32,
    seed: u32,
    dir: Vec3,
    /// the body push's direction (frozen inside 1.2 m)
    dir_push: Vec3,
    /// F+0x1e0: the fighters' horizontal distance as `rob_info_sub` 0x20e160 left it last frame (kept while within
    /// 0.05 m)
    dist: f32,
    /// what happened (hits, guards, K.O.s), the last ones
    pub log: Vec<String>,
    /// the breakable fence's broken segments this round (fence_segment)
    broken: [bool; 24],
}

/// Setup type 11, damage by distance (Evolution `smd_dist_damage` 0x1ff580; charlogic.md 2.1.1): the attack's
/// damage `d0` and the record's two or three points, at the distance `d` when the motion starts.
fn dist_damage(d0: i32, (da, db, xa, xb, xc): (i32, i32, f32, f32, f32), d: f32) -> i32 {
    let ((mut n, mut dn), (mut f, mut df)) = if xc < xa { ((xc, d0), (xa, da)) } else { ((xa, da), (xc, d0)) };
    if d < n {
        return dn;
    }
    if d > f {
        return df;
    }
    if db != 0 {
        if xb <= d {
            (n, dn) = (xb, db);
        } else {
            (f, df) = (xb, db);
        }
    }
    // (f32 in this order; cvt.w.s truncates)
    (dn as f32 + (df - dn) as f32 * (d - n) / (f - n)) as i32
}

/// The swept test of two spheres moving from `.0` to `.1` (0x11a8f0): their start offset, its dot with the relative
/// motion and that motion's square when they touch on the way.
fn sweep(a: (Vec3, Vec3), b: (Vec3, Vec3), rr: f32) -> Option<(Vec3, f32, f32)> {
    let d0 = a.0 - b.0;
    let dv = a.1 - b.1 - d0;
    let aa = dv.dot(dv);
    if aa == 0.0 {
        return None;
    }
    let bb = d0.dot(dv);
    let cc = d0.dot(d0) - rr * rr;
    if bb * bb - aa * cc < 0.0 || (cc > 0.0 && cc + 2.0 * bb + aa > 0.0 && (bb >= 0.0 || aa <= -bb)) {
        return None;
    }
    Some((d0, bb, aa))
}

fn wrap(mut a: f32) -> f32 {
    while a > PI {
        a -= TAU;
    }
    while a < -PI {
        a += TAU;
    }
    a
}

fn forward(yaw: f32) -> Vec3 {
    Vec3::new(-sinf(yaw), 0.0, -cosf(yaw))
}

fn turn(v: Vec3, a: f32) -> Vec3 {
    let (s, c) = (sinf(a), cosf(a));
    Vec3::new(v.x * c + v.z * s, v.y, -v.x * s + v.z * c)
}

impl Setup {
    /// A motion of fighter `i` by name: its own bank first, then COMMON, then the opponent's (a throw's victim plays
    /// the thrower's *_YA motion).
    pub fn motion(&self, i: usize, name: &str) -> Option<(&Motion, bool)> {
        self.fighters.get(i)?.bank.get(name).map(|m| (m, true)).or_else(|| self.common.bank.get(name).map(|m| (m, false))).or_else(|| self.fighters.get(1 - i)?.bank.get(name).map(|m| (m, true)))
    }

    pub fn info(&self, i: usize, name: &str) -> Option<&Move> {
        self.fighters.get(i)?.moves.get(name).or_else(|| self.common.moves.get(name)).or_else(|| self.fighters.get(1 - i)?.moves.get(name))
    }

    pub fn name_of(&self, i: usize, id: u32) -> Option<&str> {
        self.fighters.get(i)?.names.get(&id).or_else(|| self.common.names.get(&id)).map(String::as_str)
    }

    fn basic(&self, i: usize, row: usize) -> Option<&str> {
        self.fighters.get(i)?.basic.get(row)?.as_deref().filter(|n| self.motion(i, n).is_some())
    }

    /// The motion nodes of fighter `f` this frame (character space, blended after a motion change) and its root; `ahead`:
    /// the pose at the motion's counter, where its attack spheres strike.
    fn nodes(&self, i: usize, f: &Fighter, ahead: bool) -> Option<(rig::Posed, [f32; 3])> {
        let d = self.fighters.get(i)?;
        let (m, _) = self.motion(i, &f.mot.name)?;
        let last = (m.frames.max(1) - 1) as f32;
        // (the pose, its body spheres and the hips F+0x98, our place, show the motion one frame behind its counter:
        // PCSX2, the hips less the anchor at the jab's frame n equal its root curve at n - 1, the joint matrices its
        // pose at n - 1, and the walk and jab push on the PS2's frames only so); the attack spheres strike from the
        // counter's own pose (PCSX2: Jeffry's TA_CMB_UP1, Kage's SHIJI_WARE, Goh's EL_ROKUORI hit on their first active
        // frame, which the pose at n - 1 misses by 4-7 cm) shortcut: read off the hits, not the code; find where
        // rcc_attack_hit_check's contacts (+0x34) take the attack spheres from
        let frame = (f.mot.f - 1.0).clamp(0.0, last);
        let lag = frame;
        let frame = if ahead { f.mot.f.clamp(0.0, last) } else { frame };
        // shortcut: the rig's trig is the host's (std sinf / atan2f), not detmath: VF4 has no online play yet; port
        // rig.rs onto libm before it does
        let mut v = m.ch.sample(frame);
        if f.mot.mirror {
            rig::mirror(&mut v);
        }
        let mut posed = rig::pose_sampled(d.skeleton, &v);
        let mut root = m.root(lag, f.mot.mirror);
        if let Some(b) = &f.mot.blend {
            root = [0, 1, 2].map(|k| b.root0[k] * (1.0 - b.w) + root[k] * b.w);
            // (each node smoothed in its parent's frame, then made on its parent's blended matrix: mot_recalc_rot_loop
            // 0x2a78f0; PCSX2, Akira's feet swap over the walk's blend into his stance along the arc the legs turn)
            let cur = posed.nodes.map(|n| Mat4::from_cols_array(&n));
            let mut out = cur;
            out[0] = smooth_node(&b.from[0], &cur[0], b.w);
            for (p, children) in rig::LINKS {
                for &c in children {
                    out[c] = out[p] * smooth_node(&(b.from[p].inverse() * b.from[c]), &(cur[p].inverse() * cur[c]), b.w);
                }
            }
            // the wrists' twist frames ride on their forearms (nodes 11, 19)
            for (t, n) in [(&mut posed.tekubi_l, 11), (&mut posed.tekubi_r, 19)] {
                *t = (out[n] * cur[n].inverse() * Mat4::from_cols_array(t)).to_cols_array();
            }
            posed.nodes = out.map(|n| n.to_cols_array());
        }
        Some((posed, root))
    }

    /// The joints' world matrices of fighter `f` (its placement on the stage) this frame, in the rig's joint order.
    pub fn pose(&self, i: usize, f: &Fighter) -> Vec<Mat4> {
        self.pose_at(i, f, false)
    }

    /// Fighter `f`'s hips in the world this frame (F+0x8c, the motion's node 46: its k_kosi joint).
    pub fn hips(&self, i: usize, f: &Fighter) -> Vec3 {
        let k = self.fighters.get(i).and_then(|d| d.joints.iter().position(|j| j.name == "k_kosi"));
        k.and_then(|k| self.pose(i, f).get(k).map(|m| m.w_axis.truncate())).unwrap_or(f.pos)
    }

    /// The same model-to-world anchor used by the skeleton and authored cameras.
    pub fn model_transform(&self, i: usize, f: &Fighter) -> Mat4 {
        let root = self.nodes(i, f, false).map_or([0.0; 3], |(_, root)| root);
        let lift = if f.air { root[1] } else { 0.0 };
        Mat4::from_translation(f.pos) * Mat4::from_rotation_y(f.yaw) * Mat4::from_translation(Vec3::new(-root[0], -lift, -root[2]))
    }

    fn pose_at(&self, i: usize, f: &Fighter, ahead: bool) -> Vec<Mat4> {
        let Some(d) = self.fighters.get(i) else { return Vec::new() };
        let Some((posed, root)) = self.nodes(i, f, ahead) else { return Vec::new() };
        let joints: Vec<rig::JointIn> = d.joints.iter().map(|j| rig::JointIn { name: &j.name, inv_bind: j.inv_bind, parent: j.parent }).collect();
        let worlds = rig::joint_worlds(&joints, &posed);
        // on the ground the anchor follows the root over the floor; in the air the root is the anchor
        let lift = if f.air { root[1] } else { 0.0 };
        let place = Mat4::from_translation(f.pos) * Mat4::from_rotation_y(f.yaw) * Mat4::from_translation(Vec3::new(-root[0], -lift, -root[2]));
        worlds.iter().map(|w| place * Mat4::from_cols_array(w)).collect()
    }
}

impl Fighter {
    fn new(side: usize) -> Self {
        Self {
            side,
            pos: Vec3::ZERO,
            yaw: 0.0,
            vel: Vec3::ZERO,
            ex: 0.0,
            air: false,
            gmul: 1.0,
            launch: None,
            launch_min: 1.0,
            juggle: 0,
            combo: 0,
            combo_damage: 0,
            damage_taken: 0,
            hp: MAX_HP,
            wins: 0,
            mot: Mot { name: String::new(), f: 0.0, len: 1, looped: true, end: End::None, root_prev: [0.0; 3], mirror: false, blend: None },
            face: crate::face::Face::new(side),
            shown: None,
            stance: false,
            state: State::Stand,
            pad: 0,
            crouch: false,
            guarding: false,
            stun: 0,
            hit_done: false,
            struck: 0,
            throw_hit: false,
            back_turned: false,
            target: None,
            knock: 0,
            wall_hit: false,
            break_rebound: false,
            breaks: false,
            last_dmg: 0,
            out: false,
            recent: Vec::new(),
            down_t: 0,
            down_after_landing: None,
            landed: false,
            vm: Vm::default(),
            request: None,
            branch: None,
            cur: [Vec3::ZERO; 26],
            prev: [Vec3::ZERO; 26],
            acur: [Vec3::ZERO; 26],
            r: [0.0; 26],
            atk: 0,
            contact: 0,
            fresh: true,
            flash: 0,
            hp_trail: MAX_HP as f32,
            damage: None,
            recovery: None,
            slide: None,
            throw_damage: None,
            escape_attempts: 0,
            escape_exit_turn: None,
            caught: None,
        }
    }

    fn facing_to(&self, o: Vec3) -> f32 {
        atan2f(-(o.x - self.pos.x), -(o.z - self.pos.z))
    }
}

impl Fight {
    /// Broken panel at a world-space point on the breakable fence.
    pub fn fence_broken(&self, position: Vec3) -> bool {
        self.broken[fence_segment(position)]
    }

    pub fn new(s: &Setup) -> Self {
        let mut fight = Self {
            f: [Fighter::new(0), Fighter::new(1)],
            phase: Phase::Ready,
            pt: 0,
            time: ROUND_TIME * FPS,
            round_time: ROUND_TIME * FPS,
            round: 1,
            winner: None,
            frame: 0,
            training: false,
            hs: 0,
            seed: 1,
            dir: Vec3::X,
            dir_push: Vec3::Z,
            dist: START_GAP,
            log: Vec::new(),
            broken: [false; 24],
        };
        fight.reset_round(s);
        fight
    }

    /// Free Training starts immediately and records damage without depleting
    /// health (`rob_sub_energy` 0x1fc9b8). The original refreshes its 120-second
    /// clock each frame; it is hidden by the Training HUD.
    pub fn training(s: &Setup) -> Self {
        let mut fight = Self::new(s);
        fight.training = true;
        fight.phase = Phase::Fight;
        fight.time = 120 * FPS;
        fight
    }

    /// Match option, retained across rounds. Training owns its separate clock.
    pub fn set_round_seconds(&mut self, seconds: u32) -> anyhow::Result<()> {
        anyhow::ensure!((1..=120).contains(&seconds), "round time must be 1..120 seconds");
        self.round_time = seconds as i32 * FPS;
        if !self.training {
            self.time = self.round_time;
        }
        Ok(())
    }

    /// The seeded generator (the gallery's mulberry32): win poses.
    fn rand(&mut self) -> f32 {
        self.seed = self.seed.wrapping_add(0x6d2b_79f5);
        let mut t = self.seed;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        (t ^ (t >> 14)) as f32 / 4_294_967_296.0
    }

    fn say(&mut self, line: String) {
        if self.log.len() >= 64 {
            self.log.remove(0);
        }
        self.log.push(line);
    }

    /// Start a motion; false when the fighter has none of that name.
    fn play(&mut self, s: &Setup, i: usize, name: &str, looped: bool, end: End, state: Option<State>) -> bool {
        let Some((m, _)) = s.motion(i, name) else { return false };
        let len = m.frames.max(1) as i32;
        let mirror = self.f[i].stance;
        // smd_init 0x1ffe58 / 0x2001a0: entry rotation, unlike the turn
        // applied when leaving a motion. PS2 yaw points toward +X at +90°;
        // our right-handed model transform points toward -X, so negate it.
        // Keep the previous pose in world space.
        // A paired throw's victim already has its final facing assigned by
        // throw_connect; applying the header turn again would undo alignment.
        let entry_turn = s
            .info(i, name)
            .filter(|m| m.flags & 0x40_0000 != 0 && state != Some(State::Thrown))
            .map_or(0.0, |m| -f32::from(m.entry_turn.unwrap_or(i16::MIN)) / 65536.0 * TAU * if mirror { -1.0 } else { 1.0 });
        // set_motion_main 0x200370: apply the OLD header's exit rotation
        // before loading the next motion, with the old motion's mirror sign.
        // Paired requests assign an explicit yaw and therefore override this.
        // An escape can become actionable before its animation ends: keep its
        // pending turn until a voluntary request, as before.
        let voluntary = state.is_some_and(|st| st.free() || matches!(st, State::Attack | State::Move | State::Throw));
        let exit_turn = if let Some(turn) = self.f[i].escape_exit_turn {
            if voluntary {
                turn
            } else {
                0.0
            }
        } else if matches!(state, Some(State::Thrown | State::Escape)) {
            0.0
        } else {
            s.info(i, &self.f[i].mot.name).filter(|m| m.flags & 0x100 != 0).map_or(0.0, |m| -f32::from(m.exit_turn.unwrap_or(i16::MIN)) / 65536.0 * TAU * if self.f[i].mot.mirror { -1.0 } else { 1.0 })
        };
        let motion_turn = entry_turn + exit_turn;
        // where the blended root starts, F+0x98 less the anchor F+0x80 (F+0x20's low half is the motion's flags):
        // without flag 8 `trans_pos_ctrl` 0x1fea10 puts the anchor at the hips less the new root(0); with it the anchor
        // stays when the old motion had 0x10 (standing), else `set_motion_main` 0x2002b0 puts it on the hips (PCSX2:
        // the stance's walk keeps -1.0, the K's anchor jumps to hips + 0.069, the walk's stance starts on the hips)
        let flags = |n: &str| s.info(i, n).map(|m| m.flags);
        let root = m.root(0.0, mirror);
        let root0 = match (flags(name), flags(&self.f[i].mot.name)) {
            (Some(new), Some(old)) if new & 8 != 0 && old & 0x10 != 0 => self.f[i].mot.root_prev,
            (Some(new), _) if new & 8 != 0 => [0.0, root[1], 0.0],
            _ => root,
        };
        // the blend's frames (smooth_before_init 0x2aac10): 10 for a launched body (F+0x18 & 0x100), 5 for a motion with
        // flags 0x4000, 4 when it is the motion `rob_mk_old` (a task, every frame) kept last frame (F+0x570 +4), else 7
        // (PCSX2: Akira's walk into his stance moves the feet over 7 frames)
        let frames = if self.f[i].state == State::Falling {
            10.0
        } else if s.info(i, name).is_some_and(|m| m.flags & 0x4000 != 0) {
            5.0
        } else if self.f[i].mot.name == name {
            4.0
        } else {
            7.0
        };
        // (the anchor F+0x80 moves so that the new motion's first root is where the hips are: PCSX2, Akira's kick after
        // his stance, anchor = hips + its root's 0.069 back; the pose shown moved onto it)
        // (`mot_calc_init` 0x2acc70: no smoothing at all, F+0x392 & 3 cleared, for a motion whose flags (F+0x20 = F+0x310's
        // motion head flags, `play_motion` 0x1fec68) have 0x1_0200: Brad's K_UFYARA1 (0x201) moves at once in PCSX2
        // trace2; nor with F+0x392 & 2 / 0x80 from the motion's `smd_smooth` 0x1ff270 op) shortcut: smd_smooth's bits not
        // read; the converter's setup data would carry them
        let smooth = s.info(i, name).is_none_or(|m| m.flags & 0x1_0200 == 0);
        let blend = self.f[i].shown.as_ref().filter(|_| smooth).map(|sh| {
            let step = Mat4::from_translation(Vec3::new(root0[0] - sh.1[0], 0.0, root0[2] - sh.1[2]));
            Blend { w: 0.0, frames, root0, from: Box::new(sh.0.map(|n| step * n)) }
        });
        let damage = s.info(i, name).and_then(|m| Some(dist_damage(m.attack?.damage, m.by_distance?, self.dist)));
        let f = &mut self.f[i];
        f.damage = damage;
        f.break_rebound = false;
        f.face.eye = 0;
        f.throw_damage = None;
        f.escape_exit_turn = None;
        f.escape_attempts = u8::from(s.info(i, name).is_some_and(|m| m.throw_damage_frame.is_some()));
        f.recovery = None;
        f.mot = Mot { name: name.to_string(), f: 0.0, len, looped, end, root_prev: if blend.is_some() { root0 } else { root }, mirror, blend };
        if motion_turn != 0.0 {
            f.yaw = wrap(f.yaw + motion_turn);
            if let Some(b) = &mut f.mot.blend {
                let r0 = Vec3::new(b.root0[0], 0.0, b.root0[2]);
                let about = Mat4::from_translation(r0) * Mat4::from_rotation_y(-motion_turn) * Mat4::from_translation(-r0);
                *b.from = b.from.map(|n| about * n);
            }
        }
        if !f.air {
            f.gmul = 1.0;
        }
        f.hit_done = false;
        if let Some(st) = state {
            f.state = st;
        }
        true
    }

    fn stance(&mut self, s: &Setup, i: usize) {
        let crouch = self.f[i].crouch;
        let name = if crouch { s.basic(i, 1) } else { s.basic(i, 0) }.map(str::to_string);
        if let Some(n) = name {
            self.play(s, i, &n, true, End::None, Some(if crouch { State::Crouch } else { State::Stand }));
        }
    }

    fn reset_round(&mut self, s: &Setup) {
        self.broken = [false; 24];
        // (PCSX2, training: 1P at x -1, 2P at +1, z 0)
        let gap = START_GAP / 2.0;
        let y = s.stage.floor_y;
        self.f[0].pos = Vec3::new(-gap, y, 0.0);
        self.f[1].pos = Vec3::new(gap, y, 0.0);
        self.f[0].yaw = self.f[0].facing_to(self.f[1].pos);
        self.f[1].yaw = self.f[1].facing_to(self.f[0].pos);
        for i in 0..2 {
            let wins = self.f[i].wins;
            let (pos, yaw) = (self.f[i].pos, self.f[i].yaw);
            // (Brad, id 15, in the other stance: rob_open 0x20f694)
            self.f[i] = Fighter { pos, yaw, wins, stance: s.fighters.get(i).is_some_and(|d| d.char_id == 15), ..Fighter::new(i) };
            self.stance(s, i);
        }
        self.dir = (self.f[1].pos - self.f[0].pos).normalize_or(Vec3::X);
        self.phase = Phase::Ready;
        self.pt = 0;
        self.time = self.round_time;
        self.winner = None;
    }

    /// Fighter `i` starts the motion `name` as a request of its own would (a scripted move, the tests); false when it
    /// has none of that name. A type-6 throw request starts its paired victim
    /// too, as the original's direct class-5 request does.
    pub fn start(&mut self, s: &Setup, i: usize, name: &str) -> bool {
        if self.f.get(i).is_none() {
            return false;
        }
        if let Some(info) = s.info(i, name).filter(|m| m.throw.is_some()) {
            self.f[i].vm.nage = 0x0500_0000 | info.id;
            self.throw_connect(s, i, 0);
            return self.f[i].mot.name == name;
        }
        let st = self.move_state(s, i, name);
        self.play(s, i, name, false, End::Recover, st)
    }

    /// Both fighters stood `gap` metres apart about the ring's centre (along x, as the round starts), facing each
    /// other, the fight on.
    pub fn place(&mut self, s: &Setup, gap: f32) {
        let y = s.stage.floor_y;
        self.f[0].pos = Vec3::new(-gap / 2.0, y, 0.0);
        self.f[1].pos = Vec3::new(gap / 2.0, y, 0.0);
        for i in 0..2 {
            let o = self.f[1 - i].pos;
            self.f[i].yaw = self.f[i].facing_to(o);
            self.f[i].fresh = true;
        }
        self.dir = (self.f[1].pos - self.f[0].pos).normalize_or(Vec3::X);
        // (F+0x1e0 as rob_info would leave it: type 11's damage by distance reads it)
        self.dist = gap;
        self.phase = Phase::Fight;
        self.pt = 0;
    }

    /// Free Training position commands restart both fighters in stance,
    /// clearing attacks, flight, command buffers and damage counters together.
    pub fn reset_training_positions(&mut self, s: &Setup, positions: [Vec3; 2], yaws: [f32; 2]) {
        if !self.training {
            return;
        }
        let frame = self.frame;
        *self = Self::training(s);
        self.frame = frame;
        for i in 0..2 {
            self.f[i].pos = positions[i];
            self.f[i].yaw = yaws[i];
            self.f[i].fresh = true;
        }
        self.dir = (positions[1] - positions[0]).normalize_or(Vec3::X);
        self.dist = (positions[1] - positions[0]).length();
    }

    /// What the CTRL scripts read of fighter `i`.
    fn view(&self, s: &Setup, i: usize) -> ctrl::View {
        let f = &self.f[i];
        let o = &self.f[1 - i];
        let info = s.info(i, &f.mot.name);
        let id = info.map_or(0, |m| m.id);
        let he = info.and_then(|m| m.hit_end).unwrap_or(0);
        let attacking = matches!(f.state, State::Attack | State::Throw);
        ctrl::View {
            motion_id: id,
            frame: f.mot.f as i32,
            len: f.mot.len,
            crouch: f.crouch,
            side: i,
            ko: f.hp <= 0,
            female: matches!(s.fighters[i].char_id, 1 | 5 | 10 | 12),
            char_id: s.fighters[i].char_id as u32,
            attacking,
            active: (f.mot.f as i32) < he,
            airborne: f.air || matches!(f.state, State::Falling),
            down: f.state == State::Down,
            back_turned: f.back_turned,
            hit_start: info.and_then(|m| m.hit_start).unwrap_or(1),
            hit_end: info.and_then(|m| m.hit_end).unwrap_or(f.mot.len),
            recovery_end: info.and_then(|m| m.recovery_end).unwrap_or(f.mot.len),
            dist: (f.pos - o.pos).length(),
            throw_hit: f.throw_hit,
            upright: matches!(f.state, State::Stand | State::Walk | State::Guard | State::Attack | State::Blockstun),
        }
    }

    /// One 60 Hz step with both players' pads.
    pub fn step(&mut self, s: &Setup, pads: [Buttons; 2]) {
        self.step_driver(s, pads, false);
    }

    fn step_driver(&mut self, s: &Setup, pads: [Buttons; 2], external: bool) {
        self.frame += 1;
        let fighting = self.phase == Phase::Fight;
        for i in 0..if external { 1 } else { 2 } {
            // the screen's pad -> toward / away: 1P starts on the left, facing right
            let b = pads[i];
            let right = (self.f[1 - i].pos - self.f[i].pos).dot(self.screen_right()) > 0.0;
            let mut p = 0;
            for (on, bit) in [(b.g, pad::G), (b.p, pad::P), (b.k, pad::K), (b.up, pad::U), (b.down, pad::D)] {
                if on {
                    p |= bit;
                }
            }
            if b.right {
                p |= if right { pad::F } else { pad::B };
            }
            if b.left {
                p |= if right { pad::B } else { pad::F };
            }
            self.f[i].pad = p;
        }
        // command recognition (CTRL bytecode): a request starts on this frame
        let mut command_ready = [false; 2];
        for i in 0..if external { 1 } else { 2 } {
            let (me, opp) = (self.view(s, i), self.view(s, 1 - i));
            // (the frame after the catch, `rct_main` 0x1f4ac8: the forced reversal, else the stance's reversal script
            // on the catch's bits; its throw starts at once, `decide_en_command`)
            if let Some((bits, forced, half)) = self.f[i].caught.take() {
                let word = if forced != 0 { Some(forced) } else { self.f[i].vm.reversal(&s.scripts[i], bits, &me, &opp) };
                if let Some(w) = word {
                    self.f[i].vm.nage = w;
                    // (request flags 0x20: half the caught attack's damage to the throw)
                    self.throw_connect(s, i, if w & 0x20_0000 != 0 { half } else { 0 });
                }
                continue;
            }
            let f = &self.f[i];
            // Input on an escape's final recovery frame is recognized for
            // the following update (PCSX2: P at escape 41 starts jab at 42).
            let escape_ready = f.state == State::Escape && f.mot.f as i32 + 1 >= s.info(i, &f.mot.name).and_then(|m| m.recovery_end).unwrap_or(f.mot.len);
            // control() releases a completed hit/guard lock below. Recognize
            // the buffered command now so it can start on that same frame,
            // rather than inserting an extra idle frame after recovery.
            let reaction_ready = matches!(f.state, State::Hitstun | State::Blockstun) && f.stun == 0;
            let locked = !fighting || (!escape_ready && !reaction_ready && !matches!(f.state, State::Stand | State::Crouch | State::Walk | State::Guard | State::Move | State::Attack | State::Throw));
            let attack_ready = matches!(f.state, State::Attack | State::Throw) && f.recovery.or_else(|| s.info(i, &f.mot.name).and_then(|m| m.recovery_end)).is_some_and(|r| f.mot.f as i32 >= r);
            let busy = !f.state.free() && !escape_ready && !reaction_ready && !attack_ready;
            command_ready[i] = !busy && !locked;
            let pad = f.pad;
            let mut vm = std::mem::take(&mut self.f[i].vm);
            let req = vm.frame(&s.scripts[i], pad, &me, &opp, busy, locked);
            self.f[i].vm = vm;
            if let Some(word) = req {
                let name = match ctrl::resolve(word) {
                    Some(Request::Basic(mut row)) => {
                        // act_rc_move_yoke_check: an evade without an incoming
                        // evadable strike uses the character's failed animation.
                        // Direction-dependent half-circular checks remain open.
                        if matches!(row, 26 | 27) {
                            let op = &self.f[1 - i];
                            let evadable = op.state == State::Attack
                                && !self.f[i].back_turned
                                && s.info(1 - i, &op.mot.name).is_some_and(|m| m.attack.is_some_and(|a| a.attr & 0x0a == 2) && op.mot.f < m.hit_end.unwrap_or(0) as f32);
                            if !evadable {
                                row = if row == 26 { 28 } else { 30 };
                            }
                        }
                        s.basic(i, row).map(|n| (n.to_string(), true))
                    }
                    Some(Request::Motion(id)) => s.name_of(i, id).filter(|n| s.motion(i, n).is_some()).map(|n| (n.to_string(), false)),
                    None => None,
                };
                if let Some(n) = name {
                    self.f[i].request = Some(n);
                }
            }
        }
        if fighting {
            for i in 0..if external { 1 } else { 2 } {
                self.branch(s, i);
            }
        }
        for i in 0..if external { 1 } else { 2 } {
            let f = &mut self.f[i];
            f.vm.finish_branch_frame(command_ready[i], f.request.is_some());
            self.control(s, i, fighting);
            self.turn(s, i);
        }
        if self.hs > 0 {
            self.hs -= 1;
        }
        for i in 0..if external { 1 } else { 2 } {
            self.tick(s, i);
        }
        if external {
            self.build(s, 0);
            self.f[0].knock = (self.f[0].knock - 1).max(0);
            self.f[0].flash = (self.f[0].flash - 1).max(0);
            return;
        }
        self.resolve(s);
        let d = Vec3::new(self.f[0].pos.x - self.f[1].pos.x, 0.0, self.f[0].pos.z - self.f[1].pos.z).length();
        if d > 0.05 {
            self.dist = d;
        }
        self.pt += 1;
        match self.phase {
            Phase::Ready => {
                if self.pt >= 100 {
                    self.phase = Phase::Fight;
                    self.pt = 0;
                }
            }
            Phase::Fight => {
                if self.training {
                    self.time = 120 * FPS;
                }
                if self.time > 0 {
                    self.time -= 1;
                }
                if self.time == 0 {
                    let w = match self.f[0].hp.cmp(&self.f[1].hp) {
                        std::cmp::Ordering::Greater => Some(0),
                        std::cmp::Ordering::Less => Some(1),
                        std::cmp::Ordering::Equal => None,
                    };
                    self.end_round(w, "time");
                }
            }
            Phase::Ko => {
                if self.pt == 150 {
                    if let Some(w) = self.winner {
                        let mut list: Vec<String> = s.cameras.winners.get(s.fighters[w].char_id).into_iter().flatten().take(3).filter_map(|p| s.name_of(w, p.motion).map(str::to_string)).collect();
                        if list.is_empty() {
                            list = s.fighters[w].bank.motions.iter().filter(|m| m.name.contains("_SYORI_") && !m.name.ends_with("_KAO")).map(|m| m.name.clone()).collect();
                        }
                        if !list.is_empty() {
                            let k = ((self.rand() * list.len() as f32) as usize).min(list.len() - 1);
                            let n = list[k].clone();
                            self.play(s, w, &n, false, End::None, Some(State::Win));
                        }
                    }
                }
                let pose_finished = self.winner.is_none_or(|w| self.f[w].state != State::Win || self.f[w].mot.f >= self.f[w].mot.len as f32);
                if self.pt >= 330 && pose_finished {
                    if self.f.iter().any(|f| f.wins >= WINS) {
                        self.phase = Phase::Over;
                        self.pt = 0;
                    } else {
                        self.round += 1;
                        self.reset_round(s);
                    }
                }
            }
            Phase::Over => {
                if self.pt == 420 {
                    for f in &mut self.f {
                        f.wins = 0;
                    }
                    self.round = 1;
                    self.reset_round(s);
                }
            }
        }
        for f in &mut self.f {
            if (f.hp as f32) > f.hp_trail {
                f.hp_trail = f.hp as f32;
            } else {
                f.hp_trail = (f.hp_trail - 1.2).max(f.hp as f32);
            }
            if f.flash > 0 {
                f.flash -= 1;
            }
        }
    }

    /// Whether fighter `i`'s opponent is to the right on the screen (its pad's forward is right then).
    pub fn toward_right(&self, i: usize) -> bool {
        (self.f[1 - i].pos - self.f[i].pos).dot(self.screen_right()) > 0.0
    }

    /// The fighters' distance apart (F+0x1e0, as rob_info leaves it).
    pub fn dist(&self) -> f32 {
        self.dist
    }

    /// The camera's right on the screen: 1P on the left (the line between them, eased).
    fn screen_right(&self) -> Vec3 {
        self.dir
    }

    /// game_judge: draw, K.O., excellent, time over, ring out.
    pub fn judge(&self) -> usize {
        if self.f.iter().any(|f| f.out) {
            4
        } else if self.winner.is_none() {
            0
        } else if self.f.iter().any(|f| f.hp == 0) {
            if self.winner.is_some_and(|w| self.f[w].hp == MAX_HP) {
                2
            } else {
                1
            }
        } else {
            3
        }
    }

    fn end_round(&mut self, winner: Option<usize>, why: &str) {
        if self.phase != Phase::Fight {
            return;
        }
        self.winner = winner;
        if let Some(w) = winner {
            self.f[w].wins += 1;
        }
        self.phase = Phase::Ko;
        self.pt = 0;
        self.say(format!("round {} ends ({why}): winner {winner:?}", self.round));
    }

    /// One frame of control from the fighter's pad (fighter-relative bits).
    fn control(&mut self, s: &Setup, i: usize, fighting: bool) {
        // stun timers count down every frame (V+0x12)
        {
            let f = &mut self.f[i];
            // the lock counts down to 0 and the frame after, the victim acts again (c + lock + 1, charlogic.md
            // 2.1.0); its reaction plays on to its end unless it does (PCSX2: Lau's K_UFYARA1 under Akira's jab, lock
            // 17 of its 29 frames)
            // (a knockdown's lock stays while the victim flies and lies, and is 0 when it rises: PCSX2, Akira's K 28)
            if f.stun > 0 && !matches!(f.state, State::Falling | State::Landed | State::Down) {
                f.stun -= 1;
            } else if f.stun == 0 && matches!(f.state, State::Hitstun | State::Blockstun) {
                if f.state == State::Blockstun && f.pad & pad::G != 0 {
                    f.state = State::Guard;
                } else {
                    f.state = if f.crouch { State::Crouch } else { State::Stand };
                    f.mot.end = End::Stance;
                }
            }
            // rob_info (0x2016c4): the combo ends when the standing victim's
            // stun reaches zero, even while its reaction animation continues.
            if f.stun == 0 && matches!(f.state, State::Hitstun | State::Blockstun) {
                f.combo = 0;
                f.combo_damage = 0;
            }
        }
        // an attack's recovery over (type 1 recovery_end), the attacker acts again; its motion plays on to its end
        // otherwise (charlogic.md 2.1.0)
        let f = &mut self.f[i];
        let rec = f.recovery.or_else(|| s.info(i, &f.mot.name).and_then(|m| m.recovery_end));
        if matches!(f.state, State::Attack | State::Throw) && rec.is_some_and(|r| f.mot.f as i32 >= r) {
            f.state = if f.crouch { State::Crouch } else { State::Stand };
        }
        self.down_tick(s, i);
        if !fighting {
            // Release a held walk when the round is judged. Otherwise the
            // looping root keeps carrying the winner out during the result.
            if self.phase == Phase::Ko && self.f[i].state.free() && matches!(self.f[i].state, State::Walk | State::Guard | State::Crouch) {
                self.stance(s, i);
            }
            return;
        }
        let f = &self.f[i];
        let p = f.pad;
        // While busy, the recognizer only returns requests accepted by the
        // current follow-up script (including its wait/window checks). Those
        // requests can cancel the current attack instead of waiting for idle.
        if let Some((name, basic)) = (self.f[i].state != State::Escape).then(|| self.f[i].request.take()).flatten() {
            if self.f[i].state.free() || matches!(self.f[i].state, State::Attack | State::Move | State::Throw) {
                let st = if basic { Some(State::Move) } else { self.move_state(s, i, &name) };
                if self.play(s, i, &name, false, End::Recover, st) {
                    if basic || !(name.contains("_SY_") || name.contains("SYAGAMI")) || name.contains("_SY_TA") {
                        self.f[i].crouch = false;
                    }
                    self.f[i].throw_hit = false;
                    return;
                }
            }
        }
        let f = &self.f[i];
        if !f.state.free() {
            return;
        }
        let (g, d, fw, bk) = (p & pad::G != 0, p & pad::D != 0, p & pad::F != 0, p & pad::B != 0);
        self.f[i].guarding = g;
        let state = self.f[i].state;
        let crouch = self.f[i].crouch;
        let go = |fight: &mut Fight, row: usize, looped: bool, end: End, st: State| -> bool {
            match s.basic(i, row).map(str::to_string) {
                Some(n) => fight.play(s, i, &n, looped, end, Some(st)),
                None => false,
            }
        };
        if d {
            if !crouch {
                self.f[i].crouch = true;
                if !go(self, if g { 10 } else { 2 }, false, End::Recover, State::Crouch) {
                    self.stance(s, i);
                }
            } else if g && state != State::Guard {
                go(self, 7, true, End::None, State::Guard);
            } else if !g && state == State::Guard {
                self.stance(s, i);
            }
            return;
        }
        if crouch {
            self.f[i].crouch = false;
            if !go(self, 3, false, End::Recover, State::Stand) {
                self.stance(s, i);
            }
            return;
        }
        if g {
            if state != State::Guard && !go(self, 4, true, End::None, State::Guard) {
                self.f[i].state = State::Guard;
            }
            return;
        }
        if state == State::Guard {
            self.stance(s, i);
            return;
        }
        if fw || bk {
            let row = if fw { 14 } else { 19 };
            if s.basic(i, row).is_some_and(|n| n != self.f[i].mot.name) {
                go(self, row, true, End::None, State::Walk);
            }
            return;
        }
        if state == State::Walk {
            self.stance(s, i);
        }
    }

    /// The motion's branch list (F+0x384, run every frame before the commands: docs/move_input.md 3.1): the first record
    /// whose window holds the frame and whose inputs pass runs its pc-list; a wait (op 16, `v << 16 | 0x210` on F+field)
    /// holds the request to its frame, which then plays at once in the motion's state. Another motion drops it.
    /// (PCSX2: Kage's 6P, P let go by its frame 15, goes on to KAG_NEW_HIJI_N after hit_end + 1)
    /// History-enabled records also inspect unprocessed inputs (at most 12
    /// frames back). Fragments with unsupported operations still do not fire.
    fn branch(&mut self, s: &Setup, i: usize) {
        let f = &self.f[i];
        if !matches!(f.state, State::Attack | State::Move | State::Throw | State::Thrown) || f.branch.as_ref().is_some_and(|b| b.0 != f.mot.name) {
            self.f[i].branch = None;
            return;
        }
        let fr = f.mot.f as i32 + 1;
        if f.branch.is_none() {
            let me = self.view(s, i);
            let opponent = s.info(1 - i, &self.f[1 - i].mot.name);
            let restricted = opponent.is_some_and(|m| m.state_flags_b & 0xc_1000 != 0);
            // rct_main 0x1f5b68: the side throw's required escape direction.
            let mut toward = if opponent.is_some_and(|m| m.state_flags_b & 0x8_0000 != 0) { pad::F } else { pad::B };
            if self.f[1 - i].mot.mirror && opponent.is_some_and(|m| matches!(m.id, 0xcdd | 0xcdf)) {
                toward ^= pad::F | pad::B;
            }
            let mut attempts = f.escape_attempts;
            let fire = |b: &crate::data::Branch, input: &ctrl::BranchInput| {
                let mut at = 0;
                for &[w, a] in &b.ins {
                    match w & 0xffff {
                        0x210 => at = at.max(me.field(a, 0) as i32 + (w >> 16) as u16 as i16 as i32),
                        0x3f => {
                            // rctc_check_nuke 0x1ef6f0: a wrong directional
                            // attempt also spends the limited counter.
                            if restricted {
                                if attempts == 0 {
                                    return None;
                                }
                                attempts -= 1;
                            }
                        }
                        4 if input.branch_direction(w >> 16) => {}
                        0x46 if input.held() & toward != 0 => {}
                        2 => return Some((a, at)),
                        0x2d => return Some((0x1200_0000u32.wrapping_add(a), at)),
                        _ => return None,
                    }
                }
                None
            };
            let branches = s.info(i, &f.mot.name).map_or(&[][..], |m| m.branches.as_slice());
            let replays = branches.iter().any(|b| b.flags & 2 != 0);
            let mut fire = fire;
            let found = f.vm.branch_inputs().find_map(|(historical, input)| {
                branches
                    .iter()
                    .filter(|b| {
                        (!historical || b.flags & 2 != 0)
                            && input.branch_hold(b.hold, b.hold_frames, &s.common.input)
                            && (b.window.0..=b.window.1).contains(&fr)
                            && b.cond.iter().all(|&c| input.input(c, &s.common.input))
                    })
                    .find_map(|b| fire(b, &input))
            });
            if replays {
                self.f[i].vm.consume_branch_history();
            }
            self.f[i].branch = found.map(|(w, at)| (self.f[i].mot.name.clone(), w, at));
            self.f[i].escape_attempts = attempts;
        }
        let Some((_, word, at)) = self.f[i].branch.clone() else { return };
        if fr < at {
            return;
        }
        self.f[i].branch = None;
        if word >> 24 == 0x10 {
            self.throw_escape(s, i, word);
            return;
        }
        let name = match ctrl::resolve(word) {
            Some(Request::Motion(id)) => s.name_of(i, id).filter(|n| s.motion(i, n).is_some()).map(str::to_string),
            Some(Request::Basic(row)) => s.basic(i, row).map(str::to_string),
            None => None,
        };
        if let Some(n) = name {
            let st = self.f[i].state;
            self.play(s, i, &n, false, End::Recover, Some(st));
        }
    }

    /// An attack, a throw or a move, by the motion's record.
    fn move_state(&self, s: &Setup, i: usize, name: &str) -> Option<State> {
        let info = s.info(i, name);
        let lvl = info.and_then(|m| m.attack).map_or(-1, |a| a.hit_level);
        Some(if info.is_some_and(|m| m.attack.is_some() || m.throw.is_some()) {
            if (8..=10).contains(&lvl) {
                State::Throw
            } else {
                State::Attack
            }
        } else {
            State::Move
        })
    }

    /// Facing (0x18e558 / 0x18e920): toward the opponent at the state's rate, degrees a frame: idle 12, guard 24,
    /// moving 8, an attack's recovery 2, none while an attack is live or in a reaction.
    fn turn(&mut self, s: &Setup, i: usize) {
        let o = self.f[1 - i].pos;
        let f = &mut self.f[i];
        let (dx, dz) = (o.x - f.pos.x, o.z - f.pos.z);
        if sqrtf(dx * dx + dz * dz) > 0.2 {
            f.target = Some(atan2f(-dx, -dz));
        }
        let Some(target) = f.target else { return };
        let mut diff = wrap(target - f.yaw);
        let back = 0x4800 as f32 / 65536.0 * TAU;
        f.back_turned = diff.abs() > back;
        // Evolution rob_revise 0x200c40: free motions carrying 0x1000
        // retain their facing. Ordinary idle motions have this flag.
        let hold_facing = matches!(f.state, State::Stand | State::Crouch) && s.info(i, &f.mot.name).is_some_and(|m| m.flags & 0x1000 != 0);
        let rate = if f.air
            || hold_facing
            || f.escape_exit_turn.is_some()
            || matches!(f.state, State::Hitstun | State::Falling | State::Landed | State::Down | State::Thrown | State::Escape | State::Ko | State::Win)
        {
            0.0
        } else if matches!(f.state, State::Guard | State::Blockstun) {
            24.0
        } else if matches!(f.state, State::Attack | State::Throw) {
            if f.mot.f as i32 >= f.mot.len {
                2.0
            } else {
                0.0
            }
        } else if matches!(f.state, State::Move | State::Rising) {
            8.0
        } else {
            12.0
        };
        if rate == 0.0 || diff.abs() <= 0x5b as f32 / 65536.0 * TAU {
            return;
        }
        if diff.abs() > back {
            diff = wrap(diff - PI);
        }
        let step = rate * PI / 180.0;
        f.yaw += diff.clamp(-step, step);
    }

    /// One game frame of the fighter: the motion's time (with the air's sync), root motion on the ground, velocity
    /// (0x18e188), timeline events, the motion's end.
    fn tick(&mut self, s: &Setup, i: usize) {
        // a motion that does not loop plays its frames 1..=len, then what follows starts (PCSX2: Akira's jab 1079
        // frames 1..32, his stance's frame 1 the next)
        let f = &mut self.f[i];
        if !f.mot.looped && f.mot.f >= f.mot.len as f32 && f.mot.end != End::None {
            let end = f.mot.end;
            f.mot.end = End::None;
            match end {
                End::Recover | End::Stance if matches!(f.state, State::Attack | State::Throw | State::Escape | State::Move | State::Crouch | State::Stand) => self.stance(s, i),
                End::Fall if matches!(f.state, State::Falling | State::Ko | State::Landed | State::Thrown) => {
                    let n = self.f[i].mot.name.clone();
                    self.down(s, i, &n);
                }
                End::Stance if f.state == State::Rising => self.stance(s, i),
                _ => {}
            }
        }
        let floor = if self.f[i].out { s.stage.out_floor_y } else { s.stage.floor_y };
        let info = s.info(i, &self.f[i].mot.name).cloned();
        let air = info.as_ref().and_then(|m| m.air);
        let jump = [39, 40].iter().position(|&row| s.basic(i, row) == Some(self.f[i].mot.name.as_str()));
        let jump_duration = jump.and_then(|kind| s.common.jump_airtime.get(s.fighters[i].char_id).map(|frames| frames[kind]));
        let jump_hips =
            if jump.is_some() && !self.f[i].air && air.is_some_and(|a| self.f[i].mot.f < a.takeoff as f32 && self.f[i].mot.f + 1.0 >= a.takeoff as f32) { s.hips(i, &self.f[i]).y } else { 0.0 };
        let Some((m, _)) = s.motion(i, &self.f[i].mot.name) else { return };
        let g = s.common.gravity;
        let f = &mut self.f[i];
        let mut step = 1.0;
        if let (true, Some(a)) = (std::mem::take(&mut f.landed), air) {
            f.mot.f = f.mot.f.max(a.land_frame as f32 - 1.0);
        }
        if let (true, Some(a)) = (f.air, air) {
            if (jump.is_some() && f.mot.f + 1.0 > a.land_win as f32) || (jump.is_none() && f.mot.f > a.land_win as f32 && f.vel.y < 0.0) {
                // frames until the root reaches floor + landing height (0x191ad0)
                let acc = g * f.gmul;
                let y = f.pos.y - (floor + a.land_h);
                let b = f.vel.y - acc / 2.0;
                let mut n = if acc <= 0.0 { 99.0 } else { ((b + sqrtf((b * b + 2.0 * acc * y).max(0.0))) / acc).round().max(0.0) };
                let rem = if jump.is_some() {
                    // rob_get_land_coma (0x1fcb30) checks the rounded flight
                    // prediction, then rob_coma_control compares the candidate
                    // next animation frame, including during ascent.
                    let predicted = f.pos.y + n * (f.vel.y - 0.5 * (n + 1.0) * acc);
                    if (predicted - a.land_h).abs() >= 0.02 {
                        n += 1.0;
                    }
                    a.land_frame as f32 - (f.mot.f + 1.0).floor()
                } else {
                    a.land_frame as f32 - f.mot.f
                };
                step = if rem < n {
                    0.0
                } else if rem > n {
                    1.5
                } else {
                    1.0
                };
            }
        }
        let f0 = f.mot.f;
        f.mot.f += step;
        let last = (m.frames.max(1) - 1) as f32;
        let mut t = f.mot.f;
        let mut wrapped = false;
        if f.mot.looped {
            if t > last && last > 0.0 {
                t %= last;
                f.mot.f = t;
                wrapped = true;
            }
        } else {
            t = t.min(last);
        }
        // the blend after a motion change moves on (mot_calc_ctrl: F+0x3bc += 1 / F+0x3c4, then the pose), the root by it
        if let Some(b) = &mut f.mot.blend {
            b.w += 1.0 / b.frames;
        }
        if f.mot.blend.as_ref().is_some_and(|b| b.w >= 1.0) {
            f.mot.blend = None;
        }
        let mut now = m.root((t - 1.0).max(0.0), f.mot.mirror);
        let mut d = if let Some(b) = f.mot.blend.as_mut() {
            // (a loop wrapping inside the blend: its start where its end was)
            if wrapped {
                let (end, st) = (m.root(last, f.mot.mirror), m.root(0.0, f.mot.mirror));
                b.root0 = [0, 1, 2].map(|k| b.root0[k] + (end[k] - st[k]) * b.w / (1.0 - b.w));
            }
            now = [0, 1, 2].map(|k| b.root0[k] * (1.0 - b.w) + now[k] * b.w);
            [0, 1, 2].map(|k| now[k] - f.mot.root_prev[k])
        } else if wrapped {
            let end = m.root(last, f.mot.mirror);
            let st = m.root(0.0, f.mot.mirror);
            [0, 1, 2].map(|k| end[k] - f.mot.root_prev[k] + now[k] - st[k])
        } else {
            [0, 1, 2].map(|k| now[k] - f.mot.root_prev[k])
        };
        f.mot.root_prev = now;
        if !f.mot.looped && f.mot.f > (f.mot.len + 1) as f32 {
            d = [0.0; 3];
        }
        let dv = turn(Vec3::new(d[0], 0.0, d[2]), f.yaw);
        if !f.air {
            f.pos += dv;
        }
        if let Some((v, last)) = f.slide {
            if f.mot.f as i32 > last {
                f.slide = None;
            } else if f.mot.f >= 2.0 {
                f.pos += v;
            }
        }
        // act_rc_jump (0x20a0e0): ordinary jumps use the character's flight
        // duration and the motion's landing height, starting at its takeoff.
        if let (Some(duration), Some(a)) = (jump_duration, air) {
            if !f.air && duration > 0.0 && f0 < a.takeoff as f32 && f.mot.f >= a.takeoff as f32 {
                f.pos.y = jump_hips;
                f.air = true;
                f.gmul = a.gmul;
                f.vel = Vec3::new(0.0, 0.5 * duration * g * f.gmul + (floor + a.land_h - f.pos.y) / duration, 0.0);
                f.ex = 0.0;
            }
        }
        // a launch takes off on the reaction's take-off frame (0x195978 state 1)
        if let (Some(launch), false, Some(a)) = (f.launch, f.air, air) {
            if a.takeoff >= 0 && f.mot.f >= a.takeoff as f32 {
                // the root becomes the anchor (the motion's own at the frame before: PCSX2, Brad's VFX_TD_NORMAL takes
                // off from its frame 0's 1.016); launched bodies start at least the lowest launch height up
                f.pos.y += m.root(f0.min(last), f.mot.mirror)[1];
                f.pos.y = f.pos.y.max(floor + f.launch_min);
                f.air = true;
                f.vel = launch;
                f.ex = 0.0;
                f.launch = None;
                f.gmul = a.gmul;
            }
        }
        // velocity: Euler with gravity in the air, a slide decaying on the ground (0.4 a frame, 0.6 when down)
        // (it lands when the last frame left the root at or under floor + the landing height: PCSX2, Brad at 4.398 of
        // 4.4 lands the frame after, the motion's landing frame shown the frame after that)
        let jump_moved = f.air && jump.is_some();
        if jump_moved {
            f.pos += f.vel;
            f.vel.y -= g * f.gmul;
        }
        let landing_y = f.pos.y + if jump_moved { f.vel.y } else { 0.0 };
        if f.air && !(f.vel.y < 0.0 && landing_y <= floor + air.map_or(0.0, |a| a.land_h)) {
            if !jump_moved {
                f.pos += f.vel;
                f.vel.y -= g * f.gmul;
            }
        } else if f.air {
            f.air = false;
            f.pos.y = floor;
            f.vel.y = 0.0;
            f.landed = true;
            if f.state == State::Falling {
                f.state = State::Landed;
            }
            f.mot.root_prev = m.root((air.map_or(f.mot.f, |a| f.mot.f.max(a.land_frame as f32)) - 1.0).clamp(0.0, last), f.mot.mirror);
            if let Some(from) = f.down_after_landing.take() {
                self.down(s, i, &from);
                return;
            }
        } else if f.vel.x != 0.0 || f.vel.z != 0.0 || f.ex != 0.0 {
            f.pos.x += f.vel.x + f.ex;
            f.pos.z += f.vel.z;
            let k = if matches!(f.state, State::Down | State::Landed | State::Rising) { 0.6 } else { 0.4 };
            f.vel.x *= k;
            f.vel.z *= k;
            f.ex *= k;
            if f.vel.x.abs() + f.vel.z.abs() + f.ex.abs() < 1e-5 {
                (f.vel.x, f.vel.z, f.ex) = (0.0, 0.0, 0.0);
            }
        }
        // timeline type 7 sets the lying flags (0xc00) where a knocked-down body lands: no more juggles
        if let Some(info) = &info {
            let (a, b) = (f0 as i32, f.mot.f as i32);
            if info.timeline.iter().any(|e| e.kind == "set_flags_c00" && e.frame > a && e.frame <= b) && f.state == State::Falling {
                f.state = State::Landed;
            }
            // (type 12, pp_set_down_cnt 0x1fe1d0: the lock F+0x12, how long the body lies: a throw's victim motion's 10)
            if let Some(e) = info.timeline.iter().find(|e| e.kind == "b12" && e.frame > a && e.frame <= b) {
                f.stun = e.id.max(0);
            }
            // (type 6, pp_mirror 0x1fe510: the stance turns over)
            if info.timeline.iter().filter(|e| e.kind == "toggle_side" && e.frame > a && e.frame <= b).count() % 2 == 1 {
                f.stance = !f.stance;
            }
        }
        if let Some(info) = &info {
            for e in &info.timeline {
                let crossed = if wrapped { e.frame > f0 as i32 || e.frame <= f.mot.f as i32 } else { (e.frame > f0 as i32 || (f0 == 0.0 && e.frame == 0)) && e.frame <= f.mot.f as i32 };
                if crossed {
                    match e.kind.as_str() {
                        "face" => f.face.event(e.id),
                        "eye" => f.face.eye = e.id as u8,
                        _ => {}
                    }
                }
            }
        }
        if f.out {
            if f0 < f.mot.len as f32 && f.mot.f >= f.mot.len as f32 && !f.air {
                f.pos.y = s.stage.out_floor_y;
            }
            if let Some(event) = info.as_ref().and_then(|m| m.timeline.iter().find(|e| e.kind == "fall" && e.id >= e.frame && f.mot.f >= e.frame as f32 && f.mot.f <= e.id as f32)) {
                f.pos.y += s.stage.fall_shift / (event.id - event.frame + 1) as f32;
            }
        }
        f.face.step(info.as_ref().is_none_or(|m| m.face_motion.is_none()));
        // (type 15, pp_ex_damage 0x1fdf50: the one playing it takes the damage, a throw's hits in its victim motion, the
        // thrower's record) shortcut: the opponent's damage percent (x (100 + it) / 100) is taken as 0 until the pack has it
        let (a, b) = (f0 as i32, f.mot.f as i32);
        // Separate recovery windows; the animations continue after control
        // returns (PCSX2: escape 41, former thrower 47, animation end 48).
        if f.state == State::Escape && b >= info.as_ref().and_then(|m| m.recovery_end).unwrap_or(f.mot.len) {
            f.state = State::Stand;
        }
        let mut ex: i32 = s.info(i, &f.mot.name).map_or(0, |m| m.timeline.iter().filter(|e| e.kind == "ex_damage" && e.frame > a && e.frame <= b).map(|e| e.id.max(0)).sum());
        // act_rc_nagerare_main: base damage waits for the victim's type-7
        // impact frame and for landing. Changing the motion cancels this debt.
        if !f.air && f.throw_damage.is_some_and(|(at, _)| b >= at) {
            if let Some((_, damage)) = f.throw_damage.take() {
                ex += damage;
            }
        }
        if ex > 0 {
            f.combo += 1;
            f.combo_damage += ex;
            f.damage_taken = f.damage_taken.saturating_add(ex as u64);
            if !self.training {
                f.hp = (f.hp - ex).max(0);
            }
            if f.hp == 0 {
                self.end_round(Some(1 - i), "K.O.");
            }
        }
    }

    /// The body spheres this frame (0x119cd0 / 0x11a210): centres on their joints (y kept over the floor), radii,
    /// the live attack's mask.
    fn build(&mut self, s: &Setup, i: usize) {
        let joints = s.pose(i, &self.f[i]);
        self.f[i].shown = s.nodes(i, &self.f[i], false).map(|(p, r)| Box::new((p.nodes.map(|n| Mat4::from_cols_array(&n)), r)));
        let d = &s.fighters[i];
        let info = s.info(i, &self.f[i].mot.name);
        let f = &mut self.f[i];
        let atk = info.and_then(|m| m.attack);
        let hit_end = info.and_then(|m| m.hit_end).unwrap_or(f.mot.len);
        let hit_start = info.and_then(|m| m.hit_start).unwrap_or(1);
        let live = atk.is_some() && matches!(f.state, State::Attack | State::Throw) && (f.mot.f as i32) < hit_end;
        // (the other stance strikes with the other limb: the reaction through au_mirror_tbl 0x56dba0)
        let limb = |r: u8| s.common.limbs.get(r as usize).map_or(0, |l| if f.mot.mirror { s.common.limbs.get(l.1).map_or(0, |m| m.0) } else { l.0 });
        f.atk = if live { atk.map_or(0, |a| limb(a.reaction)) } else { 0 };
        let grow = info.and_then(|m| m.windows).map_or(1.2, |w| if w.grow != 0.0 { w.grow } else { 1.2 });
        let launched = f.state == State::Falling;
        let ahead = if f.atk != 0 { s.pose_at(i, f, true) } else { Vec::new() };
        f.prev = f.cur;
        for (k, sp) in d.spheres.iter().take(26).enumerate() {
            let centre = |joints: &[Mat4]| {
                let at = d.joints.iter().position(|j| j.name == sp.joint).and_then(|j| joints.get(j)).copied().unwrap_or(Mat4::from_translation(f.pos));
                let mut c = at.transform_point3(Vec3::from(sp.offset));
                if c.y < s.stage.floor_y {
                    c.y = s.stage.floor_y + 0.0001;
                }
                c
            };
            f.cur[k] = centre(&joints);
            f.acur[k] = if f.atk & (1 << k) != 0 { centre(&ahead) } else { f.cur[k] };
            let mut r = sp.radius * if launched { 1.3 } else { 1.0 };
            if f.atk & (1 << k) != 0 && f.mot.f as i32 >= hit_start {
                r *= grow;
            }
            if k == 3 && f.crouch {
                r *= 1.2;
            }
            f.r[k] = r;
        }
        if f.fresh {
            f.prev = f.cur;
            f.fresh = false;
        }
    }

    /// Per-frame resolution in 0x11993c's order: spheres, swept contacts, body push and leash, walls, ring-out, then
    /// the hits found before any push.
    fn resolve(&mut self, s: &Setup) {
        for i in 0..2 {
            self.build(s, i);
        }
        // 0x11a8f0: the swept test of all 26 x 26 pairs; the closest approach for the push
        let (mut n, mut dmax) = (0, 0.0f32);
        self.f[0].contact = 0;
        self.f[1].contact = 0;
        for i in 0..26 {
            for j in 0..26 {
                let (a, b) = (&self.f[0], &self.f[1]);
                let rr = a.r[i] + b.r[j];
                // attack spheres never push; they strike sweeping on to the counter's pose
                let atk = (a.atk >> i) & 1 != 0 || (b.atk >> j) & 1 != 0;
                let ahead = |f: &Fighter, k: usize| if (f.atk >> k) & 1 != 0 { (f.cur[k], f.acur[k]) } else { (f.prev[k], f.cur[k]) };
                let struck = atk && sweep(ahead(a, i), ahead(b, j), rr).is_some();
                let touch = sweep((a.prev[i], a.cur[i]), (b.prev[j], b.cur[j]), rr);
                if struck {
                    self.f[0].contact |= 1 << i;
                    self.f[1].contact |= 1 << j;
                }
                let Some((d0, bb, aa)) = touch else { continue };
                n += 1;
                if atk {
                    continue;
                }
                let t = -bb / aa;
                let dd = d0.dot(d0);
                let d2 = if t <= 0.0 {
                    dd
                } else if t >= 1.0 {
                    dd + bb
                } else {
                    dd + bb * t
                };
                dmax = dmax.max(sqrtf(d2.max(0.0)));
            }
        }
        let hit = [0, 1].map(|i| self.contact_ok(s, i) && self.f[i].atk & self.f[i].contact != 0);
        for (f, h) in self.f.iter_mut().zip(hit) {
            f.struck = if h { 2 } else { (f.struck - 1).max(0) };
        }
        if !self.f.iter().any(|f| f.out) {
            self.push(s, n, dmax, self.dist);
            self.leash(s);
        }
        for i in 0..2 {
            self.walls(s, i);
        }
        if self.phase == Phase::Fight {
            for i in 0..2 {
                if self.ringout(s, i) {
                    self.end_round(Some(1 - i), "ring out");
                    return;
                }
            }
            // both attacks are tested before either applies; the bigger damage first (0x1442c8)
            let dmg = |i: usize| s.info(i, &self.f[i].mot.name).and_then(|m| m.attack).map_or(0, |a| a.damage);
            let mut order: Vec<usize> = (0..2).filter(|&i| hit[i]).collect();
            order.sort_by_key(|&i| -dmg(i));
            for i in order {
                if matches!(self.f[i].state, State::Attack | State::Throw) {
                    self.apply_hit(s, i);
                }
            }
        }
        // the screen's right: from 1P toward 2P, eased so cross-ups turn it slowly
        let axis = Vec3::new(self.f[1].pos.x - self.f[0].pos.x, 0.0, self.f[1].pos.z - self.f[0].pos.z);
        if axis.length() > 1e-3 {
            self.dir = (self.dir + (axis.normalize() - self.dir) * 0.06).normalize_or(self.dir);
        }
        for f in &mut self.f {
            if f.knock > 0 {
                f.knock -= 1;
            }
        }
    }

    /// The registration filter (0x143f90): a live attack and what the victim is doing.
    fn contact_ok(&self, s: &Setup, i: usize) -> bool {
        let (a, d) = (&self.f[i], &self.f[1 - i]);
        if a.hit_done || !matches!(a.state, State::Attack | State::Throw) {
            return false;
        }
        let Some(info) = s.info(i, &a.mot.name) else { return false };
        let Some(atk) = info.attack else { return false };
        // (a catch motion's "attack", attr 4, only catches: `kaeshi`)
        if atk.attr & 4 != 0 {
            return false;
        }
        // rcc_attack_hit_check 0x1faa80..0x1fab0c. Successful evade motions
        // carry 0x04000000; ordinary linear strikes cannot register on them.
        // Circular/special attributes 0x08/0x20 bypass this filter.
        if atk.attr & 0x28 == 0 && s.info(1 - i, &d.mot.name).is_some_and(|m| m.flags & 0x0400_4000 == 0x0400_0000) {
            return false;
        }
        let hs = info.hit_start.unwrap_or(1);
        let he = info.hit_end.unwrap_or(hs + 1);
        let fr = a.mot.f as i32;
        // start inclusive, end exclusive
        if fr < hs || fr >= he {
            return false;
        }
        let lvl = atk.hit_level;
        if matches!(d.state, State::Down | State::Rising | State::Landed) {
            if lvl != 11 && lvl != 13 {
                return false;
            }
        } else if lvl == 11 || lvl == 13 {
            return false;
        }
        if matches!(d.state, State::Thrown | State::Escape | State::Ko) || d.out {
            return false;
        }
        !((8..=10).contains(&lvl) && (d.crouch || d.state == State::Falling))
    }

    /// The reaction motion (0x145d90).
    fn reaction(&self, s: &Setup, v: usize, flags: u32, group: usize, crouch: bool, airborne: bool) -> Option<String> {
        let tables = &s.common.reactions;
        let t = tables.get((flags & 0x7f) as usize).or(tables.first())?;
        let col = usize::from(flags & 0x100 != 0) + if self.f[v].back_turned { 2 } else { 0 };
        let mut id = t.get(group)?.get(col).copied()?;
        if id >= 0x10000 {
            id &= 0x1fff;
        }
        if id == 0x208 {
            return Some(TD_SET[usize::from(crouch)].into());
        }
        if id == 0xca && airborne {
            return Some(TD_SET[2].into());
        }
        s.common.reaction_names.get(&id).cloned().or_else(|| s.name_of(v, id).map(str::to_string))
    }

    /// The knockback velocity (0x147278): energy from the damage and the attack's class, speed from the victim's
    /// weight.
    fn knock(&self, s: &Setup, a: usize, v: usize, dmg: i32, elev: f32, e_mul: f32) -> Vec3 {
        let atk = s.info(a, &self.f[a].mot.name).and_then(|m| m.attack).unwrap_or_default();
        let k = &s.common.knock;
        let cls = k.get(if atk.class == 1 { 0 } else { atk.class }).or(k.first()).copied().unwrap_or_default();
        let e = sqrtf(dmg.max(0) as f32 / 30.0) * 30.0 * 0.0025 * cls.energy_mult * e_mul;
        let w = s.common.weights.get(s.fighters[v].char_id).map_or(70.0, |w| w.0);
        let speed = sqrtf(e / (w * 0.17 + 20.0));
        // (its angle negated in the other stance)
        let angle = if self.f[a].mot.mirror { -atk.angle } else { atk.angle };
        let dir = turn(forward(self.f[a].yaw), angle as f32 / 65536.0 * TAU);
        let (h, vy) = (speed * cosf(elev), speed * sinf(elev));
        Vec3::new(dir.x * h, vy, dir.z * h)
    }

    /// The attacker's recovery end by its attack's result (0 guarded, 1 hit, 2 counter hit): the type 4 record's
    /// own when not -1, clamped below the motion's length (`smd_attack_sub` 0x1ff860: F+0x2d2, `set_mot_dat`'s frame
    /// count; PCSX2: Jacky's 6P guarded recovers on 38, past its recovery_end 36) and to the next frame at least.
    fn result_recovery(&mut self, a: usize, info: &Move, result: usize) {
        let Some(w) = info.windows else { return };
        // (a counter hit's -1 falls through to the hit's: rcc_attack_result_follow2's order)
        let v = if result == 2 && w.recovery[2] < 0 { w.recovery[1] } else { w.recovery.get(result).copied().unwrap_or(-1) };
        if v < 0 {
            return;
        }
        let f = &mut self.f[a];
        f.recovery = Some(v.min(f.mot.len - 1).max(f.mot.f as i32 + 1));
    }

    /// The outcome of a hit (0x144678).
    fn apply_hit(&mut self, s: &Setup, a: usize) {
        let v = 1 - a;
        let Some(info) = s.info(a, &self.f[a].mot.name).cloned() else { return };
        let Some(atk) = info.attack else { return };
        let (lvl, fl) = (atk.hit_level, atk.flags);
        let mut dmg = self.f[a].damage.unwrap_or(atk.damage);
        let base_dmg = dmg;
        self.f[a].hit_done = true;
        // high attacks whiff over a crouching fighter
        if (lvl == 0 || lvl == 1) && self.f[v].crouch {
            self.f[a].hit_done = false;
            return;
        }
        if (8..=10).contains(&lvl) {
            self.f[a].throw_hit = true;
            self.throw_connect(s, a, 0);
            return;
        }
        if self.kaeshi(s, a, &info, dmg) {
            return;
        }
        // (a standing guard the attack's 0x20_0000 goes through staggers: rcc_check_guard_ta 0x1f7740 -> rcc_yoroke, the
        // guard's lock; PCSX2, Kage's GA_HAPA on the guarding dummy locks 23)
        let vf = &self.f[v];
        let broke = fl & 0x20_0000 != 0 && !vf.crouch && !vf.back_turned && (matches!(vf.state, State::Guard | State::Blockstun) || (vf.state.free() && vf.guarding));
        if self.guard(s, a, &info, lvl, fl, dmg) {
            return;
        }
        // counter hit: the victim in an attack; full before its active frames end, minor after
        let mut counter = 0;
        if matches!(self.f[v].state, State::Attack | State::Throw) {
            let vhe = s.info(v, &self.f[v].mot.name).and_then(|m| m.hit_end).unwrap_or(i32::MAX);
            counter = if (self.f[v].mot.f as i32) < vhe { 2 } else { 1 };
            dmg += if counter == 2 { dmg / 2 } else { dmg / 4 };
        }
        let airborne = self.f[v].air || self.f[v].state == State::Falling;
        let lying = matches!(self.f[v].state, State::Landed | State::Down);
        if airborne {
            // rcc_attack_hit_sub 0x1f9898: multiply then convert toward zero.
            // The original deals 9, rather than 10, for a 12-point air hit.
            dmg = (dmg as f32 * 0.8) as i32;
        }
        let ko = !self.training && self.f[v].hp <= dmg;
        // down (`rcc_attack_hit_sub` 0x1f9aa0, efc_type = type 3 @0xc): none when the flag staggers this counter
        // (0x4000_0000 full, 0x10_0000 minor), else 0x400, 0x1000 on a full counter, 0x800, or 30 damage without 0x8000
        // (PCSX2: Lau's, Shun's and Pai's K, 0x601 / 0x416, knock the standing dummy down; Jacky's, 0x8201, do not).
        // shortcut: efc_type2 (@0x10) and the victim's F+0x1d0 / F+0x20 0x100_0000 cases are not in the pack yet
        let staggers = (fl & 0x4000_0000 != 0 && counter == 2) || (fl & 0x10_0000 != 0 && counter == 1);
        let kd = airborne || ko || (!staggers && (fl & (0x400 | 0x800) != 0 || (fl & 0x1000 != 0 && counter == 2) || (dmg >= 30 && fl & 0x8000 == 0)));
        let crouch = self.f[v].crouch;
        let c = usize::from(crouch);
        let group = if ko {
            if counter != 0 {
                KO2
            } else {
                KO
            }
        } else if airborne {
            AIR
        } else if kd {
            (if counter == 2 { DOWN_CH } else { DOWN }) + c
        } else if (fl & 0x80_0000 != 0 && !crouch) || (fl & 0x100_0000 != 0 && crouch) {
            CRUSH + c
        } else {
            (if counter == 2 { COUNTER } else { NORMAL }) + c
        };
        let mut name = self.reaction(s, v, fl, group, crouch, airborne);
        // juggle scaling from the 4th hit (0x191c98)
        let vf = &mut self.f[v];
        vf.combo = if airborne { vf.combo.max(1) + 1 } else { 1 };
        if vf.combo >= 4 {
            dmg = (dmg as f32 * libm::powf(0.8, (vf.combo - 3) as f32)).round() as i32;
        }
        vf.combo_damage = if vf.combo == 1 { 0 } else { vf.combo_damage } + dmg;
        vf.damage_taken = vf.damage_taken.saturating_add(dmg.max(0) as u64);
        if !self.training {
            vf.hp = (vf.hp - dmg).max(0);
        }
        vf.flash = 10;
        vf.crouch = false;
        self.result_recovery(a, &info, if counter == 2 { 2 } else { 1 });
        // hit stun (`set_dc_HIT` 0x1f68b0): type 4's, else damage x 4 / 5 + 8, at least the recovery left after the
        // first active frame when u16 8 & 2 (F+0x2d8 - F+0x2d4). Its clamps to the attacker's recovery left (+6 / -2)
        // are off under the flag word 0x737f90's 0x2000_0000 (PCSX2: Shun's 2K locks 16 where they give 24).
        let w = info.windows.unwrap_or_default();
        let mut stun = if counter == 2 { w.counter } else { w.hit };
        if stun == 0 || atk.opt & 2 != 0 {
            stun = dmg * 4 / 5 + 8;
            if atk.opt & 2 != 0 {
                let rec_end = self.f[a].recovery.or(info.recovery_end).unwrap_or(self.f[a].mot.len);
                stun = stun.max(rec_end - info.hit_start.unwrap_or(0));
            }
        }
        let down = kd || ko;
        // (a stagger, rcc_attack_hit_sub 0x1f9e10 -> rcc_yoroke, takes set_dc_GUARD's lock: PCSX2, Shun's 4K 0x1c0802d
        // locks 24 on hit and counter hit)
        let crush = (fl & 0x80_0000 != 0 && !crouch) || (fl & 0x100_0000 != 0 && crouch);
        if !down && (crush || staggers || broke) {
            stun = self.guard_lock(a, &info, lvl, base_dmg);
        }
        if name.as_deref().is_none_or(|n| s.motion(v, n).is_none()) {
            let list: &[&str] = if down { &TD_SET } else { &["K_UFYARA1", "VFX_TA_CM_YARARE"] };
            name = list.iter().find(|n| s.motion(v, n).is_some()).map(|n| n.to_string());
        }
        let name = name.unwrap_or_default();
        self.play(s, v, &name, false, End::Fall, Some(if down { State::Falling } else { State::Hitstun }));
        // (rcc_set_down sets the lock too: set_dc_HIT's)
        self.f[v].stun = stun;
        // hitstop counter (no freeze: it only gates throws, escapes and the CPU) (0x147160)
        self.hs = self.hs.max((stun + 3).min(34));
        // the reaction starts facing the attacker (+0x2a4)
        if !airborne {
            self.f[v].yaw = self.f[v].facing_to(self.f[a].pos) + if self.f[v].back_turned { PI } else { 0.0 };
        }
        // knockback / launch (0x1454f8, 0x1458b0, docs/physics.md 4.4)
        let raw = atk.damage;
        if down {
            self.f[v].juggle = if airborne { self.f[v].juggle } else { 0 } + 1;
            let k = &s.common.knock;
            let c = k.get(if atk.class == 1 { 0 } else { atk.class }).or(k.first()).copied().unwrap_or_default();
            let (mut elev, mut e_mul, mut e0) = (c.angle_normal, c.launch_normal, None);
            if let Some(&(angle, energy)) = s.common.launch.get(&name) {
                (elev, e0) = (angle, Some(energy));
            } else if lying {
                (elev, e0) = (c.angle_down_hit, Some(c.down_hit_energy));
            } else if crouch {
                (elev, e_mul) = (c.angle_crouch, c.launch_crouch);
            } else if airborne {
                (elev, e_mul) = (c.angle_airborne, c.launch_airborne);
            } else if counter == 2 {
                (elev, e_mul) = (c.angle_counter, c.launch_counter);
            }
            let juggle = self.f[v].juggle;
            if !s.common.launch.contains_key(&name) && juggle >= 2 {
                let same = self.f[a].recent.iter().filter(|x| **x == self.f[a].mot.name).count() as i32;
                elev = (elev - 0x600 * same).max(-0x3e00);
            }
            if juggle > 3 {
                elev = (elev - 0x600 * (juggle - 1)).max(if elev < -0x3e00 { 0 } else { -0x3e00 });
            }
            elev = elev.min(0x3e00);
            let a_rad = elev as f32 / 65536.0 * TAU;
            let mut kv = match e0 {
                Some(e) => {
                    let w = s.common.weights.get(s.fighters[v].char_id).map_or(70.0, |w| w.0);
                    let sp = sqrtf(e / (w * 0.17 + 20.0));
                    let d2 = forward(self.f[a].yaw);
                    Vec3::new(d2.x * sp * cosf(a_rad), sp * sinf(a_rad), d2.z * sp * cosf(a_rad))
                }
                None => self.knock(s, a, v, raw, a_rad, e_mul),
            };
            if let Some(vm) = s.info(v, &name).and_then(|m| m.air).map(|a| a.vmul).filter(|&m| m != 0.0) {
                kv.y *= vm;
            }
            let vf = &mut self.f[v];
            if vf.air {
                vf.vel = kv;
                vf.launch = None;
            } else {
                vf.launch = Some(kv);
                vf.vel = Vec3::ZERO;
            }
            vf.launch_min = s.common.weights.get(s.fighters[v].char_id).map_or(1.0, |w| w.1);
        } else {
            let kv = self.knock(s, a, v, raw, 0.0, 1.0);
            let vf = &mut self.f[v];
            vf.vel = Vec3::new(kv.x, 0.0, kv.z);
            // e.x = 2 vx: the original's extra world-X slide
            vf.ex = 2.0 * kv.x;
        }
        let mn = self.f[a].mot.name.clone();
        self.f[a].recent.push(mn.clone());
        if self.f[a].recent.len() > 16 {
            self.f[a].recent.remove(0);
        }
        let vf = &mut self.f[v];
        vf.knock = 20;
        vf.wall_hit = false;
        vf.breaks = down && fl & 0x2000_0000 != 0;
        vf.last_dmg = dmg;
        let stun_now = vf.stun;
        let ch = if counter == 2 { "COUNTER " } else { "" };
        self.say(format!("{} {mn} {ch}hit {dmg} -> {} {name}{} stun {stun_now}", s.fighters[a].dir, s.fighters[v].dir, if down { " (down)" } else { "" }));
        if self.f[v].hp <= 0 {
            self.end_round(Some(a), "K.O.");
        }
    }

    /// A catch motion (attack attr & 4, its window) taking the attack (`rcc_check_guard_ta` 0x1f7514 ->
    /// `rcc_kaeshi_check` 0x1f72e0): the catch's mask (type 14, F+0x320) against the attack's level and class (type 13,
    /// F+0x31c): it keeps the bits for its reversal next frame; true when caught (no hit).
    fn kaeshi(&mut self, s: &Setup, a: usize, info: &Move, dmg: i32) -> bool {
        let v = 1 - a;
        let vf = &self.f[v];
        let Some(c) = s.info(v, &vf.mot.name).filter(|m| m.attack.is_some_and(|k| k.attr & 4 != 0)) else { return false };
        let fr = vf.mot.f as i32;
        if vf.state != State::Attack || fr < c.hit_start.unwrap_or(1) || fr >= c.hit_end.unwrap_or(0) {
            return false;
        }
        let mask = c.kaeseru.unwrap_or(0);
        let (class, forced) = info.kaesare.unwrap_or((0, 0));
        let lvl = info.attack.map_or(0, |k| k.hit_level);
        // (the facing against the line to the attacker, in the game's 0x10000 a turn)
        let off = (wrap(vf.yaw - vf.facing_to(self.f[a].pos)) / TAU * 65536.0) as i32;
        let bits = if mask == 0x4000_0000 {
            Some((mask, vf.vm.kaeshi))
        } else {
            let level = match lvl {
                3 | 5 | 6 | 11 | 12 => 0x0400_0000,
                2 | 4 | 13 => 0x0200_0000,
                _ => 0x0100_0000,
            };
            let mut m = level | (mask & class);
            let ok = mask & level != 0
                && mask & class != 0
                && !(s.fighters[v].char_id == 9 && class & 4 != 0 && vf.hp < 21)
                && if mask & 0x0800_0000 != 0 {
                    m |= 0x0800_0000;
                    vf.crouch && (mask & 0xc00 == 0 || !(-0x57ff..0x5800).contains(&off))
                } else {
                    !vf.crouch && (mask & 0xc00 == 0 || (-0x2800..=0x2800).contains(&off))
                };
            // (the attack's side bit, class bit 31, against the attacker's stance F+0x306 & 0x10: PCSX2, Akira takes
            // Brad's punches with the _MIR reversals)
            if (class & 0x8000_0000 != 0) != self.f[a].stance {
                m |= 0x8000_0000;
            }
            ok.then_some((m, forced))
        };
        let Some((bits, forced)) = bits else { return false };
        self.f[v].caught = Some((bits, forced, dmg >> 1));
        let line = format!("{} {} caught by {} {}", s.fighters[a].dir, self.f[a].mot.name, s.fighters[v].dir, self.f[v].mot.name);
        self.say(line);
        true
    }

    /// The guard lock (`set_dc_GUARD` 0x146fc0): type 4's, else by damage or the recovery left, in 10..=26.
    fn guard_lock(&self, a: usize, info: &Move, lvl: i32, dmg: i32) -> i32 {
        let atk = info.attack.unwrap_or_default();
        let stun = info.windows.map_or(0, |w| w.guard);
        if stun != 0 {
            return stun;
        }
        let stun = if atk.opt & 8 == 0 {
            (if dmg >= 15 { 10 } else { 6 }) + dmg * 2 / 3
        } else {
            let gt = GT.get(lvl as usize).copied().unwrap_or([0, 0]);
            (info.recovery_end.unwrap_or(0) - self.f[a].mot.f as i32) - gt[if atk.opt & 4 != 0 { 0 } else { 1 }]
        };
        stun.clamp(10, 26)
    }

    /// The guard decision (0x1460b0 / 0x146160 / 0x146348); true when the attack was blocked.
    fn guard(&mut self, s: &Setup, a: usize, info: &Move, lvl: i32, fl: u32, dmg: i32) -> bool {
        let v = 1 - a;
        let vf = &self.f[v];
        let guarding = (matches!(vf.state, State::Guard | State::Blockstun) || (vf.state.free() && vf.guarding)) && !vf.back_turned;
        if !guarding || fl & 0x1_0000 != 0 {
            return false;
        }
        let crouch = vf.crouch;
        let blocked =
            if !crouch { !(lvl == 3 || lvl == 5 || lvl == 12) && fl & 0x20_0000 == 0 } else { lvl == 3 || lvl == 5 || lvl == 12 || lvl == 6 || ((lvl == 2 || lvl == 4) && fl & 0x2_0000 != 0) };
        if !blocked {
            return false;
        }
        let stun = self.guard_lock(a, info, lvl, dmg);
        self.result_recovery(a, info, 0);
        if (lvl == 2 || lvl == 4) && crouch && fl & 0x2_0000 != 0 {
            self.f[v].damage_taken = self.f[v].damage_taken.saturating_add((dmg / 2).max(0) as u64);
            if !self.training {
                self.f[v].hp = (self.f[v].hp - dmg / 2).max(1);
            }
        }
        let name = self.reaction(s, v, fl, GUARD + usize::from(crouch), crouch, false).filter(|n| s.motion(v, n).is_some()).unwrap_or_else(|| "GU_TA_00".into());
        self.play(s, v, &name, false, End::None, Some(State::Blockstun));
        self.f[v].stun = stun;
        self.hs = self.hs.max((stun + 3).min(34));
        let gk = self.knock(s, a, v, dmg, 0.0, if fl & 0x2_0000 != 0 { 0.5 } else { 1.0 });
        self.f[v].vel = Vec3::new(gk.x, 0.0, gk.z);
        self.f[v].ex = 2.0 * gk.x;
        let line = format!("{} {} guarded by {} (stun {stun})", s.fighters[a].dir, self.f[a].mot.name, s.fighters[v].dir);
        self.say(line);
        true
    }

    /// A grab connected (`rcc_attack_hit_sub_nage` 0x1f9100): the thrower plays the throw its `rctc_nage_set` kept
    /// (F+0x1fc), the victim that throw's type 6 motion, both from the next frame on and from where their hips are
    /// (PCSX2 trace3: Akira's PG_NG_MIS_00 hits on its frame 8, then AKI_ASIBR_VF3_NA / AKI_ASIBR_VF2_YA frame 1 on
    /// both, each root where it was). Base damage lands at the victim's type-7
    /// impact frame; additional hits follow its ex_damage animation events.
    fn throw_connect(&mut self, s: &Setup, a: usize, extra: i32) {
        let v = 1 - a;
        let throw = match ctrl::resolve(std::mem::take(&mut self.f[a].vm.nage)) {
            Some(Request::Motion(id)) => s.name_of(a, id).filter(|n| s.motion(a, n).is_some()).map(str::to_string),
            _ => None,
        };
        let Some((throw, (victim, mut damage))) = throw.and_then(|n| Some((n.clone(), s.info(a, &n)?.throw?))) else {
            self.f[a].hit_done = false;
            return;
        };
        let Some(name) = s.name_of(a, victim).or_else(|| s.name_of(v, victim)).filter(|n| s.motion(v, n).is_some()).map(str::to_string) else {
            self.f[a].hit_done = false;
            return;
        };
        // (both motions are made about one anchor in the thrower's facing: the victim turns to it, its anchor where
        // its hips stay; the thrower's anchor slides there on frames 2 to the throw's hit_start, F+0x2d4, evenly:
        // PCSX2, Akira's from 0.180 to Lau's -0.228 by 0.0215 a frame, frames 2..20)
        // (the thrower's motion mirrored when the two stand in different stances: PCSX2, Akira's throw on the dummy
        // (in the other stance here) kneels left knee forward and drifts to the camera's side as ours then does)
        // shortcut: the rule is read off one trace, not the code; check a same-stance throw (Brad) in PCSX2
        let st = self.f[a].stance;
        self.f[a].stance = st != self.f[v].stance;
        self.play(s, a, &throw, false, End::Recover, Some(State::Throw));
        self.f[a].stance = st;
        self.f[a].hit_done = true;
        self.f[v].crouch = false;
        let turned = self.f[v].yaw - self.f[a].yaw;
        self.f[v].yaw = self.f[a].yaw;
        self.play(s, v, &name, false, End::Fall, Some(State::Thrown));
        // (the pose it blends from keeps its old facing: turned about its hips)
        if let Some(b) = &mut self.f[v].mot.blend {
            let r0 = Vec3::new(b.root0[0], 0.0, b.root0[2]);
            let about = Mat4::from_translation(r0) * Mat4::from_rotation_y(turned) * Mat4::from_translation(-r0);
            *b.from = b.from.map(|n| about * n);
        }
        let anchor = |i: usize| self.f[i].pos - turn(Vec3::from(self.f[i].mot.root_prev) * Vec3::new(1.0, 0.0, 1.0), self.f[a].yaw);
        let to = s.info(a, &throw).and_then(|m| m.hit_start).unwrap_or(1);
        self.f[a].slide = (to > 1).then(|| ((anchor(v) - anchor(a)) / (to - 1) as f32, to));
        if damage != 0 {
            damage += extra;
        }
        let impact = s.info(v, &name).and_then(|m| m.throw_damage_frame).unwrap_or(1);
        self.f[v].throw_damage = (damage > 0).then_some((impact, damage));
        let line = format!("{} throw {throw} -> {} {name} {damage}", s.fighters[a].dir, s.fighters[v].dir);
        self.say(line);
    }

    /// Evolution's paired escape request (decide_en_command 0x20c668).
    /// The type-6 partner is the former thrower; both pending damage and grab
    /// alignment are cancelled. Each animation releases control independently.
    fn throw_escape(&mut self, s: &Setup, i: usize, word: u32) {
        if self.f[i].state != State::Thrown {
            return;
        }
        let o = 1 - i;
        let Some(name) = s.name_of(i, word & 0x7fff).or_else(|| s.name_of(o, word & 0x7fff)).filter(|n| s.motion(i, n).is_some()).map(str::to_string) else { return };
        let Some((partner, 0)) = s.info(i, &name).and_then(|m| m.throw) else { return };
        let Some(other) = s.name_of(o, partner).or_else(|| s.name_of(i, partner)).filter(|n| s.motion(o, n).is_some()).map(str::to_string) else { return };
        self.f[o].yaw = self.f[i].yaw;
        self.f[i].stance = self.f[o].stance;
        for (j, motion) in [(i, name), (o, other)] {
            self.play(s, j, &motion, false, End::Recover, Some(State::Escape));
            let f = &mut self.f[j];
            f.escape_exit_turn =
                Some(s.info(j, &motion).filter(|m| m.flags & 0x100 != 0).map_or(0.0, |m| -f32::from(m.exit_turn.unwrap_or(i16::MIN)) / 65536.0 * TAU * if f.mot.mirror { -1.0 } else { 1.0 }));
            f.slide = None;
            f.branch = None;
            f.request = None;
            f.stun = 0;
            f.vel = Vec3::ZERO;
            f.ex = 0.0;
            f.crouch = false;
            f.hit_done = true;
        }
    }

    /// The knockdown chain: reaction, lying, rise [G timing: the game's rises are chosen by input or the CPU].
    fn down(&mut self, s: &Setup, i: usize, from: &str) {
        if self.f[i].air {
            self.f[i].down_after_landing = Some(from.to_string());
            return;
        }
        // A completed knockout already contains its authored resting pose.
        // Entering the recoverable down idle can point the head and feet the
        // opposite way (K_UFYARAKO -> VFX_DD_KAMAE), rotating a dead body around
        // its hips. Hold the terminal reaction until the round director cuts.
        if self.f[i].hp <= 0 && self.f[i].mot.name == from && self.f[i].mot.f >= self.f[i].mot.len as f32 {
            let f = &mut self.f[i];
            f.state = State::Down;
            f.down_t = 0;
            f.combo = 0;
            f.combo_damage = 0;
            f.mot.looped = false;
            f.mot.end = End::None;
            f.vel = Vec3::ZERO;
            f.ex = 0.0;
            f.launch = None;
            return;
        }
        let thrown = self.f[i].state == State::Thrown;
        let face_down = from.contains("UTU") || from.ends_with("_UT");
        // (PCSX2, training: Brad lies in VFX_DD_KAMAE after VFX_TD_NORMAL, 20 frames, then VFX_DT_SONOBA rises in
        // place: a fighter that presses nothing)
        let lie = if face_down { ["VFX_DD_KAMAE_R", "VFX_DD_NORMALDOWN_R"] } else { ["VFX_DD_KAMAE", "VFX_DD_NORMALDOWN"] };
        self.f[i].state = State::Down;
        self.f[i].combo = 0;
        self.f[i].combo_damage = 0;
        if let Some(n) = lie.iter().find(|n| s.motion(i, n).is_some()) {
            self.play(s, i, n, true, End::None, Some(State::Down));
        }
        // (it rises when the lock runs out, shown the frame after it acts: PCSX2, Akira's P+G throw sets 10 on
        // AKI_ASIBR_VF2_YA's frame 70, Lau lies 8 frames from its end) shortcut: no lock left, the 20 frames PCSX2's
        // dummy lies after VFX_TD_NORMAL; where the original sets that lock is not found yet
        let stun = self.f[i].stun;
        self.f[i].down_t = if self.f[i].hp <= 0 {
            0
        } else if thrown && stun > 0 {
            stun + 2
        } else {
            20
        };
    }

    fn down_tick(&mut self, s: &Setup, i: usize) {
        let f = &mut self.f[i];
        if f.state != State::Down || f.down_t <= 0 || f.hp <= 0 {
            return;
        }
        f.down_t -= 1;
        if f.down_t > 0 || self.phase != Phase::Fight {
            return;
        }
        f.stun = 0;
        let face_down = f.mot.name.ends_with("_R");
        let rise = if face_down { ["VFX_DT_SONOBA_R", "VFX_DS_UTUBUSE_RISEF"] } else { ["VFX_DT_SONOBA", "VFX_DS_AOMUKE_RISEF"] };
        // (it rises facing the way it lies: PCSX2, Lau thrown by Akira rises backing away from him)
        match rise.iter().find(|n| s.motion(i, n).is_some()) {
            Some(n) => {
                self.play(s, i, n, false, End::Stance, Some(State::Rising));
            }
            None => self.stance(s, i),
        }
    }

    /// The body push (0x11a020 + 0x11a3f8): its direction frozen inside 1.2 m so the fighters do not swap sides.
    fn push(&mut self, s: &Setup, n: i32, d: f32, dist: f32) {
        let [base, lin, quad, pair, lock, _] = s.common.push;
        let (a, b) = (&self.f[0], &self.f[1]);
        if dist > lock || a.mot.f as i32 == 1 || b.mot.f as i32 == 1 {
            let v = Vec3::new(a.pos.x - b.pos.x, 0.0, a.pos.z - b.pos.z);
            // (the direction from 1P to 2P's other way: kept until the next unlock)
            if v.length_squared() > 1e-8 {
                self.dir_push = v.normalize();
            }
        }
        if d <= 0.0 || matches!(a.state, State::Thrown | State::Escape) || matches!(b.state, State::Thrown | State::Escape) {
            return;
        }
        // (an airborne body, F+0x18 & 8, is pushed with the other: rcc_calc_rob_coli 0x205160; PCSX2, Brad launched off
        // Akira's K moves on faster, Akira stays)
        let flat = |f: &Fighter| f.state == State::Falling && !f.air;
        let lying = |f: &Fighter| matches!(f.state, State::Down | State::Landed | State::Rising);
        // (an attacker is pushed as much as its victim: PCSX2, Akira's jab on Brad moves both anchors F+0x80 apart;
        // but not on the frames its attack connects, F+0x20 & 0x4000, tested before the airborne and down states:
        // PCSX2, Akira's jab and K, his anchor still while Brad's moves)
        let who = if a.struck > 0 || b.struck > 0 {
            if a.struck == 0 {
                1
            } else if b.struck == 0 {
                2
            } else {
                3
            }
        } else if flat(a) || flat(b) {
            if flat(a) {
                if flat(b) {
                    3
                } else {
                    2
                }
            } else {
                1
            }
        } else if lying(a) || lying(b) {
            if !lying(a) {
                1
            } else if !lying(b) {
                2
            } else {
                3
            }
        } else {
            3
        };
        let mut k = base;
        if dist < 1.0 {
            k += quad * (1.0 - dist) * (1.0 - dist) + lin * (1.0 - dist) + pair * n as f32;
        }
        let k = k.clamp(0.05, 1.0);
        let p = self.dir_push * if who == 3 { d * 0.5 } else { d } * k;
        if who & 1 != 0 {
            self.f[0].pos += p;
        }
        if who & 2 != 0 {
            self.f[1].pos -= p;
        }
    }

    /// The leash (0x11ac50): fighters more than 8 m apart are pulled back together.
    fn leash(&mut self, s: &Setup) {
        let max = s.common.push[5];
        let d = Vec3::new(self.f[1].pos.x - self.f[0].pos.x, 0.0, self.f[1].pos.z - self.f[0].pos.z);
        let len = d.length();
        if max <= 0.0 || len < max {
            return;
        }
        let d = d * ((max - len) / len);
        self.f[0].pos -= d * 0.5;
        self.f[1].pos += d * 0.5;
    }

    /// Fences (0x11b5c4): the body spheres pushed back inside; a fighter knocked into one plays a wall hit [V/G].
    fn walls(&mut self, s: &Setup, i: usize) {
        if !s.stage.walled {
            return;
        }
        const WALL_SET: [usize; 16] = [0, 1, 2, 3, 7, 8, 12, 13, 15, 16, 18, 19, 21, 22, 24, 25];
        let f = &self.f[i];
        if f.out {
            return;
        }
        let (mut px, mut pz) = (0.0f32, 0.0f32);
        let mut main = None;
        let mut largest = 0.0;
        for wall in &s.stage.walls {
            if self.broken[wall.segment] {
                continue;
            }
            for k in WALL_SET {
                let push = wall.push(f.cur[k], f.prev[k], f.r[k]);
                if push.x.abs() > px.abs() {
                    px = push.x;
                }
                if push.z.abs() > pz.abs() {
                    pz = push.z;
                }
                if push.length_squared() > largest {
                    largest = push.length_squared();
                    main = Some(wall);
                }
            }
        }
        let Some(wall) = main else { return };
        let breaking = wall.breakable && f.breaks && f.knock > 0 && !f.wall_hit;
        if breaking {
            self.broken[wall.segment] = true;
            self.say(format!("{} breaks the fence", s.fighters[i].dir));
        }
        let f = &mut self.f[i];
        f.pos.x += px;
        f.pos.z += pz;
        for c in &mut f.cur {
            c.x += px;
            c.z += pz;
        }
        f.vel.x = 0.0;
        f.vel.z = 0.0;
        f.slide = None;
        f.launch = None;
        // a wall hit while knocked back: the reaction by the side of the body that hits [V tables, G side]
        if f.knock > 0 && !f.wall_hit {
            f.wall_hit = true;
            f.knock = 0;
            let n = Vec3::new(px, 0.0, pz).normalize_or_zero();
            let fw = forward(f.yaw);
            let right = Vec3::new(-fw.z, 0.0, fw.x);
            let (back, side) = (fw.dot(n), right.dot(n));
            let q = if back > 0.7 {
                0
            } else if back < -0.7 {
                2
            } else if side > 0.0 {
                3
            } else {
                1
            };
            let standing = matches!(f.state, State::Hitstun | State::Blockstun);
            let light = f.last_dmg < 21;
            let t = &s.common.collision["wall_hit_motions"];
            let tab = t.as_object().and_then(|o| o.iter().find(|(key, _)| key.starts_with(if standing { "standing" } else { "air/down" })).map(|(_, value)| value));
            let row = tab.map(|t| &t[format!("q{q}")]);
            let name = row.and_then(|r| r[if standing && !light { 1 } else { 0 }]["name"].as_str()).map(str::to_string);
            if let Some(n) = name.filter(|n| s.motion(i, n).is_some()) {
                let down = !standing;
                self.f[i].air = false;
                self.f[i].pos.y = s.stage.floor_y;
                self.f[i].vel = Vec3::ZERO;
                self.play(s, i, &n, false, if down { End::Fall } else { End::Stance }, Some(if down { State::Falling } else { State::Hitstun }));
                self.f[i].break_rebound = breaking;
                self.f[i].stun = if standing { self.f[i].mot.len } else { 0 };
                self.say(format!("{} wall hit {n}", s.fighters[i].dir));
            }
        }
    }

    /// Ring-out (0x11c3b0): a low body sphere outside the ring floor (open stages) [V/G].
    fn ringout(&mut self, s: &Setup, i: usize) -> bool {
        const PROBE_SET: [usize; 14] = [0, 1, 2, 3, 6, 8, 11, 13, 15, 18, 19, 21, 24, 25];
        let Some([x0, x1, z0, z1]) = s.stage.ring else { return false };
        let f = &self.f[i];
        if f.out || f.break_rebound {
            return false;
        }
        let hanging = PROBE_SET.iter().any(|&k| {
            let c = f.cur[k];
            (c.x < x0 || c.x > x1 || c.z < z0 || c.z > z1) && c.y <= s.stage.floor_y + f.r[k] + 0.01
        });
        if !hanging {
            return false;
        }
        let down = matches!(f.state, State::Falling | State::Landed | State::Down | State::Rising | State::Thrown);
        // facing the edge: the front entry, facing away: the back one
        let out = if f.pos.x.abs() > f.pos.z.abs() { Vec3::new(f.pos.x.signum(), 0.0, 0.0) } else { Vec3::new(0.0, 0.0, f.pos.z.signum()) };
        let facing = forward(f.yaw).dot(out) > 0.0;
        let name = s.stage.ringout.get(ringout_entry(down, f.mot.name.contains("UTU"), facing)).cloned();
        self.f[i].out = true;
        self.f[i].air = false;
        self.f[i].pos.y = s.stage.floor_y;
        self.f[i].launch = None;
        self.f[i].vel = Vec3::ZERO;
        self.f[i].slide = None;
        self.f[i].knock = 0;
        self.f[i].down_after_landing = None;
        if let Some(n) = name.filter(|n| s.motion(i, n).is_some()) {
            self.f[i].yaw = atan2f(-out.x, -out.z) + if facing { 0.0 } else { PI };
            self.play(s, i, &n, false, End::None, Some(State::Ko));
            if let Some(m) = s.info(i, &n).filter(|m| m.flags & 0x80 != 0) {
                let (horizontal, vertical) = m.ringout_speed.unwrap_or((0.03, 0.0));
                self.f[i].launch = Some(out * horizontal + Vec3::Y * vertical * s.common.gravity);
                self.f[i].launch_min = 0.0;
            }
        }
        self.say(format!("{} ring out", s.fighters[i].dir));
        true
    }

    /// The state hash of the fight (determinism tests, replays): every fighter's place, motion, frame and health.
    pub fn hash(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut add = |bytes: &[u8]| {
            for b in bytes {
                h = (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        for f in &self.f {
            for v in [f.pos.x, f.pos.y, f.pos.z, f.yaw, f.mot.f] {
                add(&v.to_bits().to_le_bytes());
            }
            add(f.mot.name.as_bytes());
            add(&f.hp.to_le_bytes());
            add(&f.combo_damage.to_le_bytes());
            add(&f.damage_taken.to_le_bytes());
        }
        add(&self.time.to_le_bytes());
        add(&[u8::from(self.training)]);
        h
    }
}

#[cfg(test)]
mod tests {
    /// PCSX2 vf4conv10 on ROME: the +x side's segment 8 is z -2..0, 9 is z 0..2; a gap there is not the next one.
    #[test]
    fn fence_segments_are_2_m() {
        let at = |x, z| super::fence_segment(glam::Vec3::new(x, 0.0, z));
        assert_ne!(at(5.85, -1.0), at(5.85, 1.0));
        assert_eq!(at(5.85, 0.5), at(5.85, 1.5));
        assert_ne!(at(5.85, 1.5), at(5.85, 2.5));
        assert_ne!(at(-5.85, 1.0), at(5.85, 1.0));
    }

    /// tests/evo_ps2_moves.json "ringouts": on NOH Aoi, facing away from the edge, standing -> entry 1, down -> entry 5.
    #[test]
    fn ringout_entries_are_the_ps2s() {
        assert_eq!(super::ringout_entry(false, false, false), 1);
        assert_eq!(super::ringout_entry(true, false, false), 5);
    }

    /// Akira's AKI_SY_PU_MOUKO (damage 35; 22 at 1.55 m, 30 at 0.9, 35 at 0.85) as PCSX2 dealt it by distance.
    #[test]
    fn damage_by_distance_is_the_ps2s() {
        for (d, dmg) in [(2.02, 22), (1.40, 23), (1.33, 24), (1.21, 26), (1.15, 26)] {
            assert_eq!(super::dist_damage(35, (22, 30, 1.55, 0.9, 0.85), d), dmg, "{d}");
        }
    }
}
