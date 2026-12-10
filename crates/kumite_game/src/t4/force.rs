//! TEKKEN FORCE in Tekken 4 (game mode 9, 0x2A9878): one stage of the four (arenas 12-15, the pack's
//! `t4/force/stage_NN.json`), its script run as the game's manager runs it (FM = *(gp-0x56C8), 0x25E790 its frame):
//! the player against the soldiers the script places ([`kumite_sim::t4::melee`]: actor 0 the player, 1 the stage's
//! boss, 2.. the soldiers' records), the timer, score and kills, the camera turning toward the script's look point.
//!
//! The main [`T4Fight`] shows the player and the boss, [`Force::pairs`] the soldiers two by two (each pair a fight of
//! the soldiers' models, rebuilt when a record takes another type: [`Force::built`]).
//!
//! Co-op (OpenKumite's own, as Tekken 3's Force): 2P..4P join beside the lead ([`T4Fight::force_join`]), actors after
//! the records, drawn as more pairs; the camera and the triggers follow the first player standing, the stage is lost
//! once all are down.
//!
//! The stage's doors ([`Object`]): shut at the start, opened (event 5) and closed (event 6) by the script, each moving
//! over its motion's frames with its nodes and its walls (0x202158, 0x201D50).
//!
//! shortcut: the items (event 4) lie where they fall, unthrown (0x25DB40's bounce); the breakable barriers' events 11,
//! 12, 20, 24 and condition 5 (stage 2), events 14, 17, 18, 22, 23 and condition 7 are left out (5 and 7 never hold).
//! Upgrade with their decoding.

use super::*;
use kumite_sim::detmath::DetMath;
use kumite_sim::t4::melee::Melee;
use kumite_sim::t4::Fighter;

/// The soldiers' records (FM+0xC, 13 of 0x20: the boss's place among them is its own here).
pub const RECORDS: usize = 12;
/// The items that may lie at once (FM+0x1C0's pool, 0x25E1D0); an event placing one more places none.
pub const ITEMS: usize = 10;
/// Co-op's leash: the most a living player strays from their middle (mm; 1P's camera pair is at most 3000 long).
const COOP_LEASH: f32 = 1500.0;
/// A soldier waits to be placed while another stands this near its point (mm, 0x25F298).
const CROWD: f32 = 800.0;
/// The timer's cap (frames, 0x25D750).
const TIME_CAP: u32 = 5999;
/// The camera's turn toward the look point at most this a frame (radians, FM+0x1DFC).
const TURN: f32 = 0.0698;
/// An item is picked up within this (mm², 0x25DB40).
const PICKUP: f32 = 476_100.0;
/// A record is freed this long after its soldier fell (frames).
const FREED: u16 = 180;
/// Where a record's body waits unplaced (mm; far from the stage and from each other).
const PARKED: f32 = 1.0e6;
/// SET GAME DIFFICULTY (0x197C18): MEDIUM, as VS against the CPU.
const DIFFICULTY: usize = 1;

/// A stage's script and places (`stage_NN.json`, src/force.rs of ok_tekken4_converter).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Stage {
    pub arena: usize,
    pub areas: Vec<Area>,
    pub points: Vec<Point>,
    pub start: Vec<List>,
    pub triggers: Vec<List>,
    #[serde(default)]
    pub objects: Vec<Object>,
    /// The doors' sound (SE 0x110C on stage 1, 0x110D on 3 and 4; none on 2).
    #[serde(default)]
    pub door_sound: Option<DoorSound>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct DoorSound {
    pub file: String,
    pub volume: f32,
}

/// A moving object (MHO's 0x80-byte objects, 0x20A730; src/force.rs `objects`): its id (events 5 / 6 name it), its
/// quads in the walls (`t4_quads` indices, placed shut), the nodes moving with it, its motions (opening, closing) and the
/// pivot a turn is about.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Object {
    pub id: i16,
    pub quads: Vec<usize>,
    pub nodes: Vec<u32>,
    pub open: Option<Motion>,
    pub close: Option<Motion>,
    pub pivot: [f32; 3],
}

/// A motion (0x311AB0's: mm, radians about x, y, z), over `frames`.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub struct Motion {
    #[serde(rename = "move")]
    pub shift: [f32; 3],
    pub turn: [f32; 3],
    pub frames: i16,
}

/// An object as it stands (its record's +0x5C bit 0, +0x5D, its motion's +0x28, +0x2A): state 0 opening, 1 closing, 2
/// open, 3 shut, from its shut place moved by `shift` and turned `turn` about y round its pivot.
#[derive(Clone, Debug, Default)]
pub struct Door {
    pub state: u8,
    left: i16,
    pub shift: [f32; 3],
    pub turn: f32,
}

impl Door {
    /// Its place from its shut one (mm; for drawing its nodes).
    pub fn place(&self, o: &Object) -> glam::Mat4 {
        let p = Vec3::from(o.pivot);
        glam::Mat4::from_translation(p) * glam::Mat4::from_rotation_y(self.turn) * glam::Mat4::from_translation(Vec3::from(self.shift) - p)
    }

    /// Point `q` of its shut place where it stands now (the same as [`Door::place`], by `detmath`).
    fn at(&self, o: &Object, q: [f32; 3], w: f32) -> [f32; 3] {
        let (s, c) = self.turn.dsin_cos();
        let d = [q[0] + w * (self.shift[0] - o.pivot[0]), q[1] + w * self.shift[1], q[2] + w * (self.shift[2] - o.pivot[2])];
        [c * d[0] + s * d[2] + w * o.pivot[0], d[1], c * d[2] - s * d[0] + w * o.pivot[2]]
    }
}

/// A trigger area: the rectangle of half sizes `half` (x, z) about `at`, turned by `angle` (radians).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Area {
    pub id: u32,
    pub at: [f32; 3],
    pub half: [f32; 3],
    pub angle: f32,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Point {
    pub id: u16,
    pub at: [f32; 3],
    /// 0x10000 a turn.
    pub facing: u16,
}

/// A list node: its subs run while the player stands in area `area` (the start list's once).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct List {
    pub area: u16,
    pub subs: Vec<Sub>,
}

/// Events run when every condition `when` (kind, then u16 +4, +6, +8, +0xA) holds, `times` times (0: every frame).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Sub {
    pub times: u16,
    pub when: Vec<[u16; 5]>,
    pub events: Vec<Event>,
}

/// An event (0x44 bytes, 0x25F7B0's switch): its point, its u16 at +4, +6, +0xA .. +0x1C ([`Event::at`]), its name.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Event {
    pub kind: u16,
    pub point: u16,
    pub w: [u16; 12],
    pub name: String,
}

impl Event {
    /// The u16 at node offset `o` (+4, +6, +0xA .. +0x1C).
    pub fn at(&self, o: usize) -> u16 {
        let k = match o {
            4 => 0,
            6 => 1,
            o => (o.saturating_sub(0xA) / 2) + 2,
        };
        self.w.get(k).copied().unwrap_or(0)
    }
}

/// A soldier's record (FM+0xC, 0x20 bytes; 0x25D750 its frame).
#[derive(Clone, Debug)]
pub struct Enemy {
    /// Its spawn event (type +0xC, health +0x10, score +0x12, CPU level +0x18, delay +0x1A, time bonus +0x1C).
    pub event: Event,
    pub placed: bool,
    pub dead: bool,
    /// +0x14: frames since it was placed or fell.
    pub since: u16,
    /// +0x16: the score it gives, falling a point a frame to a tenth.
    pub score: u16,
    /// +0x18: frames since its spawn.
    pub counter: u16,
}

/// An item on the floor (FM+0x1C0, 0x90 bytes each: 0x25DB40): kind 0-2 LIFE UP, 3 CHARGE, 4 BONUS.
#[derive(Clone, Debug)]
pub struct Item {
    pub kind: u16,
    pub amount: u16,
    pub at: [f32; 3],
    /// Frames left (0: for ever).
    pub left: u16,
    /// Frames on the floor: its turn (0x25DEC8: 0.05 rad a frame about y from none, 0x1D5D60).
    pub age: u16,
}

/// A popup: kind 0 a struck soldier's 10 points at `at` (FM+0x1B50's list, 20 at most with the time bonuses:
/// 0x25D158; rising 20 mm a frame, 30 frames, 0x25D1B8), 1 a TIME BONUS of `value` seconds on line 100 + 20 x (`row`
/// % 8) (0x25F6A8, 64 frames), 2 + k an item of kind k taken at `at` (0x25DB40 state 1: LIFE UP of `value`,
/// CHARGE, BONUS; rising 20 mm a frame, 60 frames).
#[derive(Clone, Debug)]
pub struct Popup {
    pub kind: u8,
    pub value: u16,
    pub at: [f32; 3],
    pub left: u16,
    pub row: u16,
}

pub struct Force {
    pub stage: Arc<Stage>,
    /// The five soldier types' models and lists.
    kinds: Vec<(Arc<Character>, Arc<MoveList>)>,
    /// The soldiers' bodies two by two (records 2k, 2k + 1) and each pair's build count.
    pub pairs: Vec<T4Fight>,
    pub built: Vec<u32>,
    pub melee: Melee,
    /// Each record's soldier (actor 2 + k).
    pub enemies: Vec<Option<Enemy>>,
    /// Each list node's subs' runs left (start list, trigger list).
    left: [Vec<Vec<u16>>; 2],
    pub flags: [u16; 5],
    pub kills: u32,
    since_kill: u32,
    pub frames: u32,
    /// Frames left (gp-0x6B0C).
    pub timer: u32,
    pub score: u32,
    /// The floor under the lead at its level (mm): the fight camera's 0.
    ground: f32,
    /// The CHAIN (gp-0x536c) and its frames left (gp-0x5368 / FM+0x1DE0, 0x80 at each link); its line's slide
    /// (FM+0x1DE4: 240 at the start, in and out 20 a frame) and white flash (FM+0x1DE6: 0x80 at each link, 8 off a
    /// frame once in), 0x25D1B8.
    pub chain: u32,
    pub chain_left: u32,
    pub chain_x: i16,
    pub chain_flash: i16,
    pub look: [f32; 3],
    yaw: f32,
    /// Where the last soldier fell (FM+0x1760).
    fell: [f32; 3],
    pub items: Vec<Item>,
    /// The items picked up by kind (FM+0x1DC6), tallied at the stage's clear (0x2648E8).
    pub taken: [u32; 5],
    /// The boss placed (FM+0x1758).
    pub boss: bool,
    /// The stage's end: cleared or lost.
    pub over: Option<bool>,
    pub popups: Vec<Popup>,
    /// The TIME BONUS popups shown (FM+0x1B58: their next line; 0 once the last is gone).
    bonuses: u16,
    /// The players' actors: 1P's 0, then 2P..4P's as they join (OpenKumite's own co-op, after the records).
    pub players: Vec<usize>,
    /// Each [`Stage::objects`]' state, the closes waiting (FM+0x1DE8: id, frames + 1; four at most) and the walls with
    /// every door shut.
    pub doors: Vec<Door>,
    closing: Vec<(i16, u16)>,
    shut: Arc<[kumite_sim::t4::Wall]>,
}

/// Is `p` (x, z) in area `a`?
fn inside(a: &Area, p: [f32; 2]) -> bool {
    let (dx, dz) = (p[0] - a.at[0], p[1] - a.at[2]);
    let (s, c) = (a.angle.dsin(), a.angle.dcos());
    let (x, z) = (dx * c - dz * s, dx * s + dz * c);
    x.abs() <= a.half[0] && z.abs() <= a.half[2]
}

/// x² + z² (products and sums: the same bits on every platform, as `powi` is not).
fn flat2(x: f32, z: f32) -> f32 {
    x * x + z * z
}

/// `v` against `w` by operator `op` (0 ==, 1 and 3 >=, 2 and 4 <, 5 !=; 0x25ED30's).
fn holds(op: u16, v: i64, w: i64) -> bool {
    match op {
        0 => v == w,
        1 | 3 => v >= w,
        2 | 4 => v < w,
        5 => v != w,
        _ => false,
    }
}

impl Force {
    /// Stage `arena`'s script and the soldiers from the game root `root`.
    pub fn load(root: &Path, arena: usize) -> Result<(Stage, Vec<(Arc<Character>, Arc<MoveList>)>)> {
        let stage: Stage = kumite_sim::data::load(&root.join(format!("t4/force/stage_{arena:02}.json")))?;
        let mut kinds = vec![];
        for k in 0..5 {
            let ch = Character::load(&root.join(format!("t4/force/soldier_{k}.glb")))?;
            let mut list = MoveList::load(&root.join(format!("t4/force/soldier_{k}.json"))).with_context(|| format!("Tekken 4's soldier {k}"))?;
            let mut ch = ch;
            ch.vertices.iter_mut().for_each(|v| v.normal = v.normal.map(|n| n * crate::UNITS));
            list.skeleton = skeleton(&ch);
            // the air moves land by game bone 49 (0xD7 49), a helper under game bone 13 past the soldiers' 21 bones;
            // without it a launched soldier lies out the launch's 255-frame hold
            // shortcut: Kazuya's helper place (fighters 00), until the soldiers' own is read in PCSX2
            let one = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
            list.skeleton.resize(48, (None, [0.0; 3], one));
            list.skeleton.push((Some(12), [100.1, 0.1, -50.1], one));
            kinds.push((Arc::new(ch), Arc::new(list)));
        }
        Ok((stage, kinds))
    }

    fn point(&self, id: u16) -> Option<&Point> {
        self.stage.points.iter().find(|p| p.id == id)
    }

    /// Actor `a`'s place (x, z).
    fn at(&self, a: usize) -> [f32; 2] {
        self.melee.actors.get(a).map_or([0.0; 2], |f| [f.hips[0], f.hips[2]])
    }

    /// The first player standing (1P while up): the camera's and the triggers' (1P's alone in the game).
    pub fn lead(&self) -> usize {
        self.players.iter().copied().find(|&a| self.melee.actors.get(a).is_some_and(|f| f.health > 0)).unwrap_or(0)
    }

    /// Object `id` asked to open (0) or close (1) (+0x5D; 0x201B48's table: a shut one opens, an open one closes).
    /// A TIME BONUS popup of `secs` (0x25F6A8: 20 at most with the points').
    fn bonus(&mut self, secs: u16) {
        if self.popups.iter().filter(|p| p.kind < 2).count() < 20 {
            self.popups.push(Popup { kind: 1, value: secs, at: [0.0; 3], left: 64, row: self.bonuses });
            self.bonuses += 1;
        }
    }

    /// Door `id` opening (`to` 0, from shut) or closing (1, from open): whether it started.
    fn door_to(&mut self, id: i16, to: u8) -> bool {
        let Some(k) = self.stage.objects.iter().position(|o| o.id == id) else { return false };
        let (Some(o), Some(d)) = (self.stage.objects.get(k), self.doors.get_mut(k)) else { return false };
        let (from, motion) = if to == 0 { (3, o.open) } else { (2, o.close) };
        let go = d.state == from;
        if go {
            (d.state, d.left) = (to, motion.map_or(0, |m| m.frames));
        }
        go
    }

    fn living(&self) -> usize {
        self.enemies.iter().flatten().filter(|e| e.placed && !e.dead).count()
    }
}

impl T4Fight {
    /// TEKKEN FORCE: this fight's P1 the player, its P2 the stage's boss (waiting), on `stage` with the soldiers `kinds`
    /// ([`Force::load`]); the start list run.
    pub fn force(&mut self, stage: Stage, kinds: Vec<(Arc<Character>, Arc<MoveList>)>) {
        let first = kinds.first().cloned();
        let Some((c, l)) = first else { return };
        let pairs: Vec<T4Fight> = (0..RECORDS / 2).map(|_| self.force_pair([c.clone(), c.clone()], [l.clone(), l.clone()])).collect();
        let mut fight = self.start_fight();
        let [p, mut boss] = std::mem::take(&mut fight.p);
        boss.shift([PARKED - boss.root[0], PARKED - boss.root[1]]);
        boss.health = 0;
        let mut actors = vec![p, boss];
        for k in 0..RECORDS {
            let mut s = Fighter::new(&l, [PARKED + 3000.0 * (k + 1) as f32, PARKED], 0, false);
            s.health = 0;
            actors.push(s);
        }
        let mut team = vec![0; actors.len()];
        team.iter_mut().skip(1).for_each(|t| *t = 1);
        let rand = fight.rand.clone();
        let mut melee = Melee::new(fight, actors, team);
        (melee.fight.rand, melee.free) = (rand, true);
        let left = [&stage.start, &stage.triggers].map(|ls| ls.iter().map(|n| n.subs.iter().map(|s| if s.times == 0 { u16::MAX } else { s.times }).collect()).collect());
        let n = pairs.len();
        let doors = vec![Door { state: 3, ..Door::default() }; stage.objects.len()];
        let mut f = Force {
            stage: Arc::new(stage),
            kinds,
            pairs,
            built: vec![0; n],
            melee,
            enemies: vec![None; RECORDS],
            left,
            flags: [0; 5],
            kills: 0,
            since_kill: 0,
            frames: 0,
            timer: 0,
            score: 0,
            chain: 0,
            ground: 0.0,
            chain_left: 0,
            chain_x: 240,
            chain_flash: 0,
            look: [0.0; 3],
            yaw: 0.0,
            fell: [0.0; 3],
            items: vec![],
            taken: [0; 5],
            boss: false,
            over: None,
            popups: vec![],
            bonuses: 0,
            players: vec![0],
            doors,
            closing: vec![],
            shut: self.walls.clone(),
        };
        self.door_walls(&mut f);
        // (every soldier's CPU at the stage's start, the boss's level (0x1C3800 -> 0x1C30E8); a placed one takes only
        // its level's parameters, 0x1D3CD0, the rest kept from the record's soldier before)
        let level = self.boss_level(&f);
        for a in 2..2 + RECORDS {
            self.force_cpu(&mut f, a, level);
        }
        self.script(&mut f, 0);
        let p = f.at(0);
        f.yaw = (f.look[0] - p[0]).datan2(f.look[2] - p[1]);
        // (the camera started on the player and the point ahead, as a round's start)
        self.force_camera(&mut f);
        let l = self.lists[0].clone();
        let under = eye_floor(self.floor.as_deref(), &f.melee.fight);
        f.melee.fight.end_event();
        f.melee.fight.restart_camera([&l, &l], under);
        self.hidden = [false, true];
        self.phase = Phase::Fight;
        self.force = Some(Box::new(f));
    }

    /// A player joins (OpenKumite's own co-op, as Tekken 3's Force: 2P..4P's START), `c` with list `l`, beside the
    /// lead at full health; `cpu` an AI seat. Its body is the next pair's after the records'.
    pub fn force_join(&mut self, c: Arc<Character>, l: Arc<MoveList>, cpu: bool) {
        let Some(mut f) = self.force.take() else { return };
        let a = f.melee.actors.len();
        let (pair, side) = ((a - 2) / 2, (a - 2) % 2);
        if side == 0 {
            let mut p = self.force_pair([c.clone(), c.clone()], [l.clone(), l.clone()]);
            p.hidden = [false, true];
            f.pairs.push(p);
            f.built.push(0);
        } else if let Some(pf) = f.pairs.get(pair) {
            let (mut cs, mut ls) = (pf.characters.clone(), pf.lists.clone());
            (cs[1], ls[1]) = (c, l.clone());
            f.pairs[pair] = self.force_pair(cs, ls);
            f.pairs[pair].hidden = [false; 2];
            f.built[pair] += 1;
        }
        // (1 m to the lead's side a player already in: 1P's right, then left, then behind)
        let lead = &f.melee.actors[f.lead()];
        let (s, c) = (f32::from(lead.facing) * std::f32::consts::TAU / 65536.0).dsin_cos();
        let off = [[1000.0, 0.0], [-1000.0, 0.0], [0.0, -1000.0]][(f.players.len() - 1).min(2)];
        let at = [lead.root[0] + off[0] * c + off[1] * s, lead.root[1] - off[0] * s + off[1] * c];
        let mut p = Fighter::new(&l, at, lead.facing, false);
        p.walls_of(lead);
        p.health = self.max_health;
        let m = &mut f.melee;
        m.actors.push(p);
        // (its first foe the boss's record: none facing itself, or the melee stands still; the nearest from the next step)
        m.team.push(0);
        m.target.push(1);
        m.cpu.push(None);
        m.taken.push(0);
        f.players.push(a);
        self.force = Some(f);
        if cpu {
            self.force_seat(self.force.as_ref().map_or(0, |f| f.players.len() - 1));
        }
    }

    /// The stage's boss placed at once (`--boss`, a test's: its script's event 3, the players 2.5 m before it with the
    /// timer full, the soldiers before it skipped).
    pub fn force_boss(&mut self) {
        let Some(mut f) = self.force.take() else { return };
        let stage = f.stage.clone();
        if let Some(e) = stage.start.iter().chain(&stage.triggers).flat_map(|n| &n.subs).flat_map(|s| &s.events).find(|e| e.kind == 3) {
            self.event(&mut f, e);
            let b = &f.melee.actors[1];
            let (root, facing) = (b.root, b.facing);
            // (toward its facing, else the first eighth turn round with floor at its own level 1.5 and 2.5 m out)
            let level = |x: f32, z: f32| self.floor.as_ref().map_or(0.0, |fl| fl.under(Vec3::new(x, 0.0, z), 1.0e9));
            let own = level(root[0], root[1]);
            let facing = (0..8u16)
                .map(|k| facing.wrapping_add(k * 0x2000))
                .find(|&t| {
                    let (s, c) = (f32::from(t) * std::f32::consts::TAU / 65536.0).dsin_cos();
                    [1500.0, 2500.0].iter().all(|d| (level(root[0] + d * s, root[1] + d * c) - own).abs() < 300.0)
                })
                .unwrap_or(facing);
            let (s, c) = (f32::from(facing) * std::f32::consts::TAU / 65536.0).dsin_cos();
            for (k, a) in f.players.clone().into_iter().enumerate() {
                let side = 1000.0 * k as f32 - 500.0 * (f.players.len() - 1) as f32;
                let at = [root[0] + 2500.0 * s + side * c, root[1] + 2500.0 * c - side * s];
                let p = &mut f.melee.actors[a];
                p.shift([at[0] - p.root[0], at[1] - p.root[1]]);
                p.facing = facing.wrapping_add(0x8000);
            }
            let p = f.at(f.lead());
            f.look = [root[0], 0.0, root[1]];
            f.yaw = (f.look[0] - p[0]).datan2(f.look[2] - p[1]);
            f.timer = TIME_CAP;
            self.force_camera(&mut f);
            // (the camera started there, as the stage's start)
            let l = self.lists[0].clone();
            let under = eye_floor(self.floor.as_deref(), &f.melee.fight);
            f.melee.fight.end_event();
            f.melee.fight.restart_camera([&l, &l], under);
        }
        self.force = Some(f);
    }

    /// Player `j` (0 1P) played by the CPU (an AI seat, `--ai`).
    pub fn force_seat(&mut self, j: usize) {
        let Some(mut f) = self.force.take() else { return };
        if let Some(&a) = f.players.get(j) {
            // (OpenKumite's own: the arcade's parameters, not the soldiers')
            self.force_cpu(&mut f, a, Level { mode: 2, difficulty: 3, stage: 0 });
        }
        self.force = Some(f);
    }

    /// A pair of soldier bodies: their models and lists, the main fight's arena, sounds and rules.
    fn force_pair(&self, c: [Arc<Character>; 2], l: [Arc<MoveList>; 2]) -> T4Fight {
        let mut p = T4Fight::new(c, l, self.floor.clone(), self.ground.clone());
        (p.ui, p.se, p.cpu_data, p.camera_events, p.root) = (self.ui.clone(), self.se.clone(), self.cpu_data.clone(), self.camera_events.clone(), self.root.clone());
        p.set_walls(self.walls.clone());
        p.set_stage(self.stage);
        (p.phase, p.solo, p.hidden) = (Phase::Fight, false, [true; 2]);
        p
    }

    /// Runs list `which`'s (0 the start's, 1 the triggers') subs whose conditions hold (the triggers' while the player
    /// stands in their area).
    fn script(&mut self, f: &mut Force, which: usize) {
        let stage = f.stage.clone();
        let lists = if which == 0 { &stage.start } else { &stage.triggers };
        let p = f.at(f.lead());
        for (i, node) in lists.iter().enumerate() {
            if which == 1 && !stage.areas.iter().any(|a| a.id == u32::from(node.area) && inside(a, p)) {
                continue;
            }
            for (j, sub) in node.subs.iter().enumerate() {
                let left = f.left[which].get(i).and_then(|r| r.get(j)).copied().unwrap_or(0);
                if left == 0 || !sub.when.iter().all(|c| self.condition(f, c)) {
                    continue;
                }
                if left != u16::MAX {
                    if let Some(l) = f.left[which].get_mut(i).and_then(|r| r.get_mut(j)) {
                        *l -= 1;
                    }
                }
                for e in &sub.events {
                    self.event(f, e);
                }
            }
        }
    }

    /// A condition (0x25ECF8 .. 0x25F168).
    fn condition(&self, f: &mut Force, c: &[u16; 5]) -> bool {
        let [kind, a, b, cc, d] = *c;
        match kind {
            // alive at most +4, frames since the last kill at least +6
            1 => f.living() <= usize::from(a) && f.since_kill >= u32::from(b),
            2 => holds(a, i64::from(f.kills), i64::from(b)),
            // the soldier of spawn id +6: +4 0 just felled by the player, 1 fallen (its place kept), 2 placed; then its
            // frames since spawn against +8 by +0xA
            3 => {
                let Some((k, ok, counter)) = f.enemies.iter().enumerate().find_map(|(k, e)| {
                    let e = e.as_ref().filter(|e| e.event.at(0xA) == b)?;
                    let ok = match a {
                        0 => e.dead && e.since < 2 && e.score != 0,
                        1 => e.dead,
                        2 => e.placed,
                        _ => false,
                    };
                    Some((k, ok, e.counter))
                }) else {
                    return false;
                };
                if ok && a == 1 {
                    f.fell = f.melee.actors[2 + k].hips;
                }
                ok && holds(d, i64::from(counter), i64::from(cc))
            }
            4 => holds(a, i64::from(f.timer), i64::from(b)),
            6 => holds(b, i64::from(f.flags[usize::from(a) % 5]), i64::from(cc)),
            _ => false,
        }
    }

    /// An event (0x25F7B0).
    fn event(&mut self, f: &mut Force, e: &Event) {
        let point = f.point(e.point).cloned();
        match e.kind {
            1 => {
                if let Some(p) = point {
                    f.look = p.at;
                }
            }
            2 => {
                if let Some(k) = f.enemies.iter().position(Option::is_none) {
                    f.enemies[k] = Some(Enemy { event: e.clone(), placed: false, dead: false, since: 0, score: 0, counter: 0 });
                    if e.at(0x1A) == 0 {
                        self.place(f, k);
                    }
                }
            }
            3 => {
                if let Some(p) = point {
                    let b = &mut f.melee.actors[1];
                    b.shift([p.at[0] - b.root[0], p.at[2] - b.root[1]]);
                    (b.facing, b.health) = (p.facing, self.max_health);
                    f.boss = true;
                    self.hidden[1] = false;
                    let level = self.boss_level(f);
                    self.force_cpu(f, 1, level);
                }
            }
            4 => {
                let at = if e.at(0xA) == 0 { point.map(|p| p.at) } else { Some(f.fell) };
                if let (Some(at), true) = (at, f.items.len() < ITEMS) {
                    f.items.push(Item { kind: e.at(0xC), amount: e.at(0xE), at, left: e.at(0x10), age: 0 });
                }
            }
            9 => {
                if let Some(p) = point {
                    let a = &mut f.melee.actors[0];
                    a.shift([p.at[0] - a.root[0], p.at[2] - a.root[1]]);
                    a.facing = p.facing;
                }
            }
            10 => {
                let s = u32::from(e.at(4)) * 60;
                f.timer = if e.at(6) == 1 { (f.timer + s).min(TIME_CAP) } else { s.min(TIME_CAP) };
                if e.at(6) == 1 {
                    f.bonus(e.at(4));
                }
            }
            15 | 19 => {
                for (k, en) in f.enemies.iter_mut().enumerate() {
                    if let Some(en) = en.as_mut().filter(|en| en.placed && (e.kind == 19 || en.event.at(0xA) == e.at(4))) {
                        f.melee.actors[2 + k].health = 0;
                        en.score = 0;
                        en.event.w[11] = 0;
                    }
                }
            }
            16 => f.flags[usize::from(e.at(4)) % 5] = e.at(6),
            // (object +4 asked to open, or to close: at once, or +6 frames on (FM+0x1DE8's four))
            5 | 6 => {
                let id = e.at(4) as i16;
                match (e.kind, e.at(6)) {
                    (6, wait @ 1..) if f.closing.len() < 4 => f.closing.push((id, wait + 1)),
                    (6, 1..) => {}
                    (kind, _) => {
                        if f.door_to(id, (kind - 5) as u8) {
                            self.door_sound(f);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Record `k`'s soldier onto its point (0x25F298), unless another stands within [`CROWD`] of it.
    fn place(&mut self, f: &mut Force, k: usize) {
        let Some(e) = f.enemies[k].clone() else { return };
        let Some(p) = f.point(e.event.point).cloned() else { return };
        let near = (0..f.melee.actors.len()).filter(|&a| a != 2 + k && (f.players.contains(&a) || f.melee.standing(a))).any(|a| {
            let q = f.at(a);
            flat2(q[0] - p.at[0], q[1] - p.at[2]) < CROWD * CROWD
        });
        if near {
            return;
        }
        let kind = usize::from(e.event.at(0xC)).min(f.kinds.len().saturating_sub(1));
        let Some((_, l)) = f.kinds.get(kind).cloned() else { return };
        // (the pair's body takes this type: built again when it had another)
        let (pair, side) = (k / 2, k % 2);
        if let Some(pf) = f.pairs.get(pair) {
            if !Arc::ptr_eq(&pf.lists[side], &l) {
                let mut c = pf.characters.clone();
                let mut ls = pf.lists.clone();
                (c[side], ls[side]) = (f.kinds[kind].0.clone(), l.clone());
                let hidden = pf.hidden;
                f.pairs[pair] = self.force_pair(c, ls);
                f.pairs[pair].hidden = hidden;
                f.built[pair] += 1;
            }
        }
        let mut s = Fighter::new(&l, [p.at[0], p.at[2]], p.facing, false);
        // (the stage's walls hold soldiers in as the players: none, a launch threw them out of the corridors)
        s.walls_of(&f.melee.actors[0]);
        s.health = i32::from(e.event.at(0x10));
        f.melee.actors[2 + k] = s;
        if let Some(en) = f.enemies[k].as_mut() {
            (en.placed, en.since, en.score) = (true, 0, en.event.at(0x12));
        }
        f.pairs[pair].hidden[side] = false;
        // (the CPU level +0x18 with the difficulty's adjustment, 0..7: 0x25F5BC)
        let level = (i32::from(e.event.at(0x18)) + [-2, 0, 1, 2, 3][DIFFICULTY]).clamp(0, 7) as usize;
        if let Some(c) = f.melee.cpu[2 + k].as_mut() {
            c.level(level, DIFFICULTY);
        }
    }

    /// The level and stage of the boss's parameters by the Force stage (0x1C30E8: 0x30CEA0, 0x30CEF0).
    fn boss_level(&self, f: &Force) -> Level {
        let at = |t: usize| self.cpu_data.force_levels.get(t).and_then(|t| t.get(DIFFICULTY)).and_then(|t| t.get(f.stage.arena.saturating_sub(12).min(3))).map_or(0, |&v| v as usize);
        Level { mode: 9, difficulty: at(0), stage: at(1) }
    }

    /// Actor `a`'s CPU at `level` against the player.
    fn force_cpu(&self, f: &mut Force, a: usize, level: Level) {
        let mut cpu = Cpu { data: self.cpu_data.clone(), ..Default::default() };
        let o = f.melee.facing(a);
        let (la, lo) = (Self::force_list(f, self, a), Self::force_list(f, self, o));
        let m = &mut f.melee;
        cpu.start(&mut m.fight.rand, [&m.actors[a], &m.actors[o]], [&la, &lo], level);
        if level.mode == 9 {
            cpu.seat(a);
        }
        m.cpu[a] = Some(cpu);
        m.cpu_mode = level.mode;
    }

    /// Actor `a`'s list.
    fn force_list(f: &Force, main: &T4Fight, a: usize) -> Arc<MoveList> {
        match a {
            0 | 1 => main.lists[a].clone(),
            a => f.pairs.get((a - 2) / 2).map_or(main.lists[1].clone(), |p| p.lists[(a - 2) % 2].clone()),
        }
    }

    /// TEKKEN FORCE's frame (0x25E790): the players' pads (1P's first, then each joined one's), the melee, the soldiers'
    /// records, the script, the items, the timer and the camera.
    pub fn step_force(&mut self, pads: &[Pad]) {
        let Some(mut f) = self.force.take() else { return };
        self.sounds.clear();
        let n = f.melee.actors.len();
        if f.over.is_none() {
            let lists: Vec<Arc<MoveList>> = (0..n).map(|a| Self::force_list(&f, self, a)).collect();
            let own: Vec<&MoveList> = lists.iter().map(|l| &**l).collect();
            // (one playing its foe's list after a throw (+0xB8): that list lent, as TAG BRAWL's, so its own moves take it
            // home and it turns to its next foe again)
            // shortcut: built from the frame's start, so a throw's first frame plays the own list; upgrade if a
            // throw's start shows it
            let borrowed: Vec<Option<MoveList>> = (0..n)
                .map(|i| {
                    let j = f.melee.facing(i);
                    (f.melee.actors[i].borrowed && lists[i].character != lists[j].character).then(|| lists[j].lent(lists[i].clone()))
                })
                .collect();
            let lent = |i: usize, _j: usize| -> &MoveList { borrowed.get(i).and_then(Option::as_ref).unwrap_or(own[i]) };
            let pads: Vec<Pad> = (0..n).map(|a| f.players.iter().position(|&p| p == a).and_then(|j| pads.get(j).copied()).unwrap_or_default()).collect();
            // (what TEKKEN FORCE's CPU reads: the soldier nearest its foe (0x1B40B8: none when that one is down for good),
            // and in co-op each player's foe for 1P's +0x68 (0x1B41F8))
            let records = 2..2 + RECORDS;
            let nearest = records.clone().min_by(|&a, &b| f.melee.actors[a].dist.total_cmp(&f.melee.actors[b].dist)).filter(|&a| f.melee.standing(a));
            for a in 1..2 + RECORDS {
                let age = f.enemies.get(a.wrapping_sub(2)).and_then(Option::as_ref).filter(|e| e.placed && !e.dead).map_or(u32::MAX, |e| u32::from(e.since));
                let seen = kumite_sim::t4::cpu::ForceSeat {
                    soldier: a >= 2,
                    targeted: f.players.iter().any(|&p| f.melee.facing(p) == a) || nearest == Some(a),
                    faced: f.melee.facing(f.melee.facing(a)) == a,
                    // shortcut: the boss's +0x2E4 is taken as past 90 (it is the player's foe from its placing); upgrade
                    // if a boss stands off unattacked at its start
                    age,
                    difficulty: DIFFICULTY as u32,
                };
                if let Some(c) = f.melee.cpu[a].as_mut() {
                    c.force = Some(seen);
                }
            }
            f.melee.cpu_control = true;
            // (before the boss, its slot stands in for the game's phantom foe (FM+0x7E0, 0x25CCF0): at the camera's
            // point 1500 mm along the yaw, standing while no soldier stands within 3000 mm, so a player faces and walks
            // on toward it rather than toward the fallen)
            if !f.boss {
                let p = f.melee.actors[f.lead()].hips;
                let near = (2..2 + RECORDS).any(|k| {
                    f.melee.standing(k) && {
                        let q = f.melee.actors[k].hips;
                        flat2(q[0] - p[0], q[2] - p[2]) < 3000.0 * 3000.0
                    }
                });
                let to = [p[0] + f.yaw.dsin() * 1500.0, p[2] + f.yaw.dcos() * 1500.0];
                let b = &mut f.melee.actors[1];
                b.shift([to[0] - b.hips[0], to[1] - b.hips[2]]);
                b.health = i32::from(!near);
            }
            // (co-op, OpenKumite's own: no living player strays further than [`COOP_LEASH`] from their middle, so the
            // camera keeps them all as near as 1P's pair, inside the corridors; before the step, so its push-out parts them)
            let up: Vec<usize> = f.players.iter().copied().filter(|&a| f.melee.actors[a].health > 0).collect();
            if up.len() > 1 {
                let n = up.len() as f32;
                let mid = up.iter().fold([0.0; 2], |m, &a| [m[0] + f.melee.actors[a].hips[0] / n, m[1] + f.melee.actors[a].hips[2] / n]);
                for &a in &up {
                    let h = f.melee.actors[a].hips;
                    let d = [h[0] - mid[0], h[2] - mid[1]];
                    let len = flat2(d[0], d[1]).sqrt();
                    if len > COOP_LEASH {
                        let k = (len - COOP_LEASH) / len;
                        f.melee.actors[a].shift([-d[0] * k, -d[1] * k]);
                    }
                }
            }
            f.melee.step(&own, &lent, &pads);
            self.force_records(&mut f);
            self.script(&mut f, 1);
            self.force_items(&mut f);
            self.force_doors(&mut f);
            f.timer = f.timer.saturating_sub(1);
            (f.frames, f.since_kill) = (f.frames + 1, f.since_kill + 1);
            // (co-op: over once every player is down, each down until the stage's end)
            if f.players.iter().all(|&a| f.melee.actors[a].health <= 0) || f.timer == 0 {
                f.over = Some(false);
            } else if f.boss && f.melee.actors[1].health <= 0 {
                f.over = Some(true);
            }
        }
        self.force_camera(&mut f);
        self.show_force(&mut f);
        self.move_sounds();
        f.pairs.iter_mut().for_each(T4Fight::move_sounds);
        for p in f.pairs.iter_mut() {
            self.sounds.append(&mut p.sounds);
        }
        self.force = Some(f);
    }

    /// The soldiers' records (0x25D750): the unplaced waiting their delay, the fallen counted (score, kills, the time
    /// bonus), the score falling, the long fallen freed.
    fn force_records(&mut self, f: &mut Force) {
        for k in 0..RECORDS {
            let Some(e) = f.enemies[k].as_mut() else { continue };
            e.counter = e.counter.saturating_add(1);
            if !e.placed {
                if e.counter >= e.event.at(0x1A) {
                    self.place(f, k);
                }
                continue;
            }
            if e.dead {
                e.since = e.since.saturating_add(1);
                if e.since > FREED {
                    f.enemies[k] = None;
                    let s = &mut f.melee.actors[2 + k];
                    s.shift([PARKED + 3000.0 * (k + 1) as f32 - s.root[0], PARKED - s.root[1]]);
                    if let Some(p) = f.pairs.get_mut(k / 2) {
                        p.hidden[k % 2] = true;
                    }
                }
                continue;
            }
            e.since = e.since.saturating_add(1);
            if f.melee.actors[2 + k].health <= 0 {
                (e.dead, e.since) = (true, 0);
                f.kills += 1;
                f.since_kill = 0;
                f.fell = f.melee.actors[2 + k].hips;
                f.score = (f.score + u32::from(e.score)).min(999_999);
                let bonus = u32::from(e.event.at(0x1C));
                if bonus > 0 {
                    f.timer = (f.timer + bonus * 60).min(TIME_CAP);
                    f.bonus(bonus as u16);
                }
            } else if e.event.at(0x14) == 1 && e.score > (e.event.at(0x12) / 10).max(1) {
                e.score -= 1;
            }
        }
        // (each placed soldier's and the boss' hit frames (+0x257): 10 points, 0x2616A0 / 0x25D750. +0x257 is cleared
        // every frame (0x1A6DD8 -> 0x1A6398) and set by a hit that lands unguarded (slot +0x2B, 0x1A48F8 -> 0x1A4D90),
        // so a guarded hit, a grab and a throw's damage (0x1A4880, no slot) score nothing. A hit by the one move of kind
        // 0x0A (+0x170) links the CHAIN on contact, guarded or not, 0x1A5E20 -> 0x1B42B8: its nth link n x 100 points,
        // 1000 from the tenth (0x25D590), lost 0x80 frames after the last (0x1B4410))
        let hit: Vec<(usize, bool)> = (1..2 + RECORDS)
            .filter(|&a| if a == 1 { f.boss } else { f.enemies.get(a - 2).is_some_and(|e| e.as_ref().is_some_and(|e| e.placed)) })
            .filter(|&a| f.melee.actors.get(a).is_some_and(Fighter::struck_now))
            .map(|a| (a, f.melee.hits.iter().any(|h| h.1 == a && !h.3)))
            .collect();
        // (the popups' frame and the CHAIN line's, 0x25D1B8)
        let last = f.bonuses;
        f.popups.retain_mut(|p| {
            p.left -= 1;
            if p.kind != 1 {
                p.at[1] += 20.0;
            } else if p.left == 0 && p.row + 1 >= last {
                f.bonuses = 0;
            }
            p.left > 0
        });
        if f.chain_left > 0 {
            f.chain_left -= 1;
            if f.chain_left < 12 {
                f.chain_x -= 20;
            } else {
                f.chain_x += 20;
                if f.chain_x > 0 {
                    f.chain_x = 0;
                    f.chain_flash = (f.chain_flash - 8).max(0);
                }
            }
            if f.chain_left == 0 {
                f.chain = 0;
            }
        }
        for (a, clean) in hit {
            if clean {
                f.score += 10;
                if f.popups.iter().filter(|p| p.kind < 2).count() < 20 {
                    f.popups.push(Popup { kind: 0, value: 10, at: f.melee.actors[a].hips, left: 30, row: 0 });
                }
            }
            let by = f.melee.facing(a);
            if Self::force_list(f, self, by).word(f.melee.actors[by].mv, 2).is_some_and(|w| w >> 8 & 0xFF == 0x0A) {
                f.chain += 1;
                (f.chain_left, f.chain_flash) = (0x80, 0x80);
                f.score += if f.chain < 10 { f.chain * 100 } else { 1000 };
            }
        }
        f.score = f.score.min(999_999);
    }

    /// The items (0x25DB40, 0x25DEC8): the player's within reach picked up (LIFE UP heals and scores its amount,
    /// 0x25DB40; each counted in [`Force::taken`]), the timed ones gone.
    fn force_items(&mut self, f: &mut Force) {
        let max = self.max_health;
        let mut kept = vec![];
        for mut it in std::mem::take(&mut f.items) {
            // (co-op: the first player standing within reach)
            let by = f.players.iter().copied().find(|&a| {
                let p = f.melee.actors[a].hips;
                f.melee.actors[a].health > 0 && flat2(it.at[0] - p[0], it.at[2] - p[2]) <= PICKUP
            });
            if let Some(by) = by {
                f.taken[usize::from(it.kind).min(4)] += 1;
                if it.kind < 3 {
                    let a = &mut f.melee.actors[by];
                    a.health = (a.health + i32::from(it.amount)).min(max);
                    f.score = (f.score + u32::from(it.amount)).min(999_999);
                }
                f.popups.push(Popup { kind: 2 + it.kind.min(4) as u8, value: it.amount, at: it.at, left: 60, row: 0 });
                continue;
            }
            it.age = it.age.wrapping_add(1);
            if it.left > 0 {
                it.left -= 1;
                if it.left == 0 {
                    continue;
                }
            }
            kept.push(it);
        }
        f.items = kept;
    }

    /// A door's sound as it starts to move, but not in the stage's first 3 frames (FM+0x1DD4, 0x25F7B0 / 0x2610xx).
    fn door_sound(&mut self, f: &Force) {
        if let Some(d) = f.stage.door_sound.as_ref().filter(|_| f.frames >= 3) {
            self.sounds.push(Sound { file: self.root.join(&d.file), volume: d.volume, speed: 1.0, voice: None, loop_at: None });
        }
    }

    /// The objects' frame (FM+0x1DE8's closes counted down; 0x202158, 0x201D50): each one moving takes its motion's
    /// share of a frame, at its last frame opening ends open (its walls off: +0x5C bit 0) and closing shut; the walls
    /// placed again when one moved.
    fn force_doors(&mut self, f: &mut Force) {
        let mut due = vec![];
        f.closing.retain_mut(|(id, n)| {
            *n -= 1;
            (*n != 1) || {
                due.push(*id);
                false
            }
        });
        for id in due {
            if f.door_to(id, 1) {
                self.door_sound(f);
            }
        }
        let mut moved = false;
        for (o, d) in f.stage.objects.iter().zip(&mut f.doors) {
            let Some(m) = (match d.state {
                0 => o.open,
                1 => o.close,
                _ => None,
            }) else {
                continue;
            };
            if d.left <= 0 {
                continue;
            }
            let n = f32::from(m.frames);
            d.shift.iter_mut().zip(m.shift).for_each(|(s, m)| *s += m / n);
            // (the turns about y: no other in the data)
            d.turn += m.turn[1] / n;
            d.left -= 1;
            if d.left == 0 {
                d.state += 2;
            }
            moved = true;
        }
        if moved {
            self.door_walls(f);
        }
    }

    /// The walls with the objects where they stand, an open one's quads without a normal (no wall test takes them).
    /// shortcut: stage 2's objects, without motions, are its barriers that wall hits break once event 12 lets them
    /// (event 11 at once, 20 not, 24 builds one again, condition 5 its end): they stand open; upgrade with the breakable
    /// objects' pause (POS runtime +0x1D, +0x1E) in kumite_sim::breaks.
    fn door_walls(&mut self, f: &mut Force) {
        let mut walls = f.shut.to_vec();
        for (o, d) in f.stage.objects.iter().zip(&f.doors) {
            for &q in &o.quads {
                if let Some(w) = walls.get_mut(q) {
                    w.0 = w.0.map(|c| d.at(o, c, 1.0));
                    w.1 = if d.state == 2 || (o.open.is_none() && o.close.is_none()) { [0.0; 3] } else { d.at(o, w.1, 0.0) };
                }
            }
        }
        let walls: Arc<[kumite_sim::t4::Wall]> = walls.into();
        self.walls = walls.clone();
        f.melee.set_walls(walls);
    }

    /// The camera (0x25CC18): its yaw turned toward the look point (at most [`TURN`] a frame), the fight camera on the
    /// player and a point that far along the yaw.
    fn force_camera(&mut self, f: &mut Force) {
        let lead = f.lead();
        let p = f.melee.actors[lead].hips;
        let want = (f.look[0] - p[0]).datan2(f.look[2] - p[2]);
        let mut d = want - f.yaw;
        while d > std::f32::consts::PI {
            d -= std::f32::consts::TAU;
        }
        while d < -std::f32::consts::PI {
            d += std::f32::consts::TAU;
        }
        f.yaw += d.clamp(-TURN, TURN);
        // (its other one: the nearest standing foe within 3000 mm (0x25CCF0), else a point 1500 mm along the yaw)
        // shortcut: past 3000 mm the game takes the nearest of its own points ahead (FM+0x1B5C); upgrade with them
        let d2 = |q: [f32; 3]| flat2(q[0] - p[0], q[2] - p[2]);
        let near = (1..f.melee.actors.len())
            .filter(|&a| !f.players.contains(&a) && f.melee.standing(a))
            .map(|a| f.melee.actors[a].hips)
            .filter(|&q| d2(q) <= 3000.0 * 3000.0)
            .min_by(|a, b| d2(*a).total_cmp(&d2(*b)));
        let mut v = f.melee.actors[lead].clone();
        let to = near.unwrap_or([p[0] + f.yaw.dsin() * 1500.0, p[1], p[2] + f.yaw.dcos() * 1500.0]);
        v.shift([to[0] - p[0], to[2] - p[2]]);
        let mut u = f.melee.actors[lead].clone();
        // (co-op, OpenKumite's own: the pair about the living players' middle along the same line, as far each way
        // as the farthest of them and at least half the lone point's 1500 mm, so the camera keeps them all)
        let up: Vec<[f32; 3]> = f.players.iter().map(|&a| &f.melee.actors[a]).filter(|a| a.health > 0).map(|a| a.hips).collect();
        if up.len() > 1 {
            let n = up.len() as f32;
            let c = [up.iter().map(|q| q[0]).sum::<f32>() / n, up.iter().map(|q| q[2]).sum::<f32>() / n];
            let r = up.iter().map(|q| flat2(q[0] - c[0], q[2] - c[1])).fold(0.0f32, f32::max).sqrt().max(750.0);
            let (dx, dz) = (to[0] - c[0], to[2] - c[1]);
            let len = flat2(dx, dz).sqrt().max(1.0);
            let (ex, ez) = (dx / len * r, dz / len * r);
            u.shift([c[0] - ex - p[0], c[1] - ez - p[2]]);
            v = f.melee.actors[lead].clone();
            v.shift([c[0] + ex - p[0], c[1] + ez - p[2]]);
        }
        // (the fight camera frames its pair over the floor at 0 (0x21E0C8): both put down by the floor under the lead at
        // its own level (stage 1's boss room is 8 m up), and its eye's floor (0x218F10) taken each frame there)
        let fl = self.floor.clone();
        let g = fl.as_deref().map_or(0.0, |fl| fl.under(Vec3::new(p[0], 0.0, p[2]), p[1]));
        f.ground = g;
        u.lift(-g);
        v.lift(-g);
        let l = Self::force_list(f, self, lead);
        f.melee.fight.p = [u, v];
        f.melee.fight.eye_floor(|e, was| fl.as_deref().map_or(was, |fl| fl.eye(Vec3::new(e[0], 0.0, e[2]), was + g) - g));
        f.melee.fight.step_camera([&l, &l]);
    }

    /// The actors into the fights that draw them.
    fn show_force(&mut self, f: &mut Force) {
        let a = &f.melee.actors;
        self.fight = f.melee.fight.clone();
        self.fight.p = [a[0].clone(), a[1].clone()];
        for (k, p) in f.pairs.iter_mut().enumerate() {
            p.fight = f.melee.fight.clone();
            p.fight.breaks = Default::default();
            // (the last pair's second body alone with three players: its first's, hidden)
            let one = |i: usize| a.get(i).or_else(|| a.get(2 + 2 * k)).cloned().unwrap_or_default();
            p.fight.p = [one(2 + 2 * k), one(3 + 2 * k)];
        }
    }

    /// TEKKEN FORCE's camera: the fight camera's (m) over the floor under the lead.
    /// shortcut: the eye is held inside the stage's walls (OpenKumite's own: the fight camera framing a group, or a
    /// fight along a corridor, stood behind them and showed the wall's back): the fight camera's eye, else one as far
    /// behind the lead along the yaw, whichever the walls leave further off, the distance lost partly given back in height;
    /// upgrade with 0x25CC18's 0x189D18 test
    pub(super) fn force_view(&self, f: &Force) -> (Vec3, Vec3, Option<f32>) {
        let (place, at) = f.melee.fight.camera();
        let (side, aim) = (Vec3::from(place) + Vec3::Y * f.ground, Vec3::from(at) + Vec3::Y * f.ground);
        let dist = side.distance(aim);
        // (each wall the aim is before and the eye behind: the eye 200 mm before where the line crosses its quad)
        let held = |mut eye: Vec3| {
            for (q, n) in self.walls.iter() {
                let (n, p0) = (Vec3::from(*n), Vec3::from(q[0]));
                let (da, de) = ((aim - p0).dot(n), (eye - p0).dot(n));
                if da <= 0.0 || de >= 0.0 {
                    continue;
                }
                let hit = aim + (eye - aim) * (da / (da - de));
                let (lo, hi) = q.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), c| (lo.min(Vec3::from(*c)), hi.max(Vec3::from(*c))));
                if hit.cmpge(lo - 1.0).all() && hit.cmple(hi + 1.0).all() {
                    eye = hit + n * 200.0;
                }
            }
            eye
        };
        let mut eye = held(side);
        if eye.distance(aim) < dist - 1.0 {
            // (behind the lead from its foe, else along the yaw)
            let lead = Vec3::from(f.melee.actors[f.lead()].hips);
            let foe = f.melee.target.get(f.lead()).and_then(|&t| f.melee.actors.get(t)).filter(|a| a.health > 0).map(|a| Vec3::from(a.hips));
            let to = foe.map(|o| (o - lead) * Vec3::new(1.0, 0.0, 1.0)).filter(|d| d.length() > 1.0).map_or(Vec3::new(f.yaw.sin(), 0.0, f.yaw.cos()), Vec3::normalize);
            let back = aim - to * dist + Vec3::Y * (side[1] - aim[1]);
            let behind = held(back);
            if behind.distance(aim) > eye.distance(aim) {
                eye = behind;
            }
        }
        let mut eye = eye + Vec3::Y * (dist - eye.distance(aim)) * 0.4;
        // (OpenKumite's own: a body at the eye (co-op's players, a soldier the eye was held behind) has it over its head:
        // 1.6 m over the hips within 600 mm across, none from 1200 mm)
        for b in f.melee.actors.iter().filter(|b| b.hips[0] < PARKED - 1000.0) {
            let d = flat2(b.hips[0] - eye.x, b.hips[2] - eye.z).sqrt();
            let over = b.hips[1] + 1600.0 * (1.0 - ((d - 600.0) / 600.0).clamp(0.0, 1.0));
            if d < 1200.0 && eye.y < over {
                eye.y = over;
            }
        }
        (eye / crate::UNITS, aim / crate::UNITS, None)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)] // tests: a failure stops them
mod tests {
    use super::*;

    #[test]
    fn areas_turn() {
        let a = Area { id: 0, at: [1000.0, 0.0, 0.0], half: [500.0, 0.0, 100.0], angle: std::f32::consts::FRAC_PI_2 };
        assert!(inside(&a, [1000.0, 400.0]));
        assert!(!inside(&a, [1400.0, 0.0]));
        assert!(holds(3, 5, 5) && !holds(4, 5, 5) && holds(5, 4, 5) && holds(0, 5, 5));
    }

    /// `OK_T4_PACK=<a Tekken 4 pack>`: stage 1 with nobody at the pad plays the same twice over; its start list places
    /// the player at point 0, sets the timer and its first soldiers come, and the player falls (or time runs out).
    #[test]
    fn stage_one_runs() {
        let Some(p) = std::env::var_os("OK_T4_PACK") else {
            eprintln!("skipped: OK_T4_PACK unset");
            return;
        };
        let root = Path::new(&p).join("assets");
        let run = || {
            let mut f = T4Fight::load(&root, [0, 1], [1, 1], None, Arc::default()).unwrap();
            let (stage, kinds) = Force::load(&root, 12).unwrap();
            f.force(stage, kinds);
            let (mut trace, mut placed) = (Vec::new(), 0);
            for _ in 0..60 * 120 {
                f.step_force(&[Pad::default()]);
                let g = f.force.as_ref().unwrap();
                placed = placed.max(g.enemies.iter().flatten().filter(|e| e.placed).count());
                trace.push(format!("{:?}", g.melee.actors.iter().map(|a| (a.hips, a.health)).collect::<Vec<_>>()));
                if g.over.is_some() {
                    break;
                }
            }
            let g = f.force.as_ref().unwrap();
            (trace, placed, g.over, g.timer)
        };
        let (a, placed, over, _) = run();
        let (b, ..) = run();
        assert!(a == b, "the runs part at frame {:?}", a.iter().zip(&b).position(|(x, y)| x != y));
        assert!(placed >= 3, "no soldiers came: {placed}");
        assert_eq!(over, Some(false), "the idle player neither fell nor ran out of time");
    }

    /// Stage 1 for `frames` with the Force test video's scripts (t4force1: 1P's loop, 2P..4P joining at 5, 7 and 9 s
    /// with theirs): the longest stand of a soldier (its root in place out of an attack), its longest lie with health
    /// left, and the frames by how many soldiers attack at once (PCSX2's measurement's terms, t4ai2_s/ps/an.py).
    fn soldiers(root: &Path, players: usize, frames: usize, p1: &str) -> (u32, u32, [u32; 8]) {
        let arena = kumite_assets::Stage::load(&root.join("t4/force/stage_12.glb")).unwrap();
        let floor = kumite_sim::Floor { triangles: arena.floor.iter().map(|t| t.map(|v| v * crate::UNITS)).collect(), ..Default::default() };
        let mut f = T4Fight::load(root, [0, 1], [1, 1], Some(Arc::new(floor)), Arc::default()).unwrap();
        let (stage, kinds) = Force::load(root, 12).unwrap();
        f.force(stage, kinds);
        let loops = [p1, "f,n*2,f*40,d/f+1,n*20,1,n*4,2,n*16", "f*10,1,n*3,1,n*3,2,n*14,b*14,3,n*20,b*10", "f,n*2,f*24,1,n*3,1,n*3,2,n*14,b*10,3,n*20"];
        let pads: Vec<Vec<Pad>> = loops.iter().map(|l| crate::parse_script(l).unwrap()).collect();
        let n = 2 + RECORDS;
        let (mut still, mut lie, mut was) = (vec![0u32; n], vec![0u32; n], vec![[0.0f32; 2]; n]);
        let (mut most_still, mut most_lie) = (vec![0u32; n], vec![0u32; n]);
        let mut hist = [0; 8];
        for k in 0..frames {
            for (j, at) in [300, 420, 540].into_iter().enumerate().take(players - 1) {
                if k == at {
                    let (c, l, _) = T4Fight::load_fighter(root, [3, 6, 9][j], 1, None).unwrap();
                    f.force_join(c, l, false);
                }
            }
            let start = [0, 320, 440, 560];
            let now: Vec<Pad> = (0..players).map(|j| k.checked_sub(start[j]).map_or(Pad::default(), |t| pads[j][t % pads[j].len()])).collect();
            f.step_force(&now);
            let g = f.force.as_ref().unwrap();
            if g.over.is_some() {
                break;
            }
            let mut att = 0;
            for a in 2..n {
                let s = &g.melee.actors[a];
                let live = g.enemies[a - 2].as_ref().is_some_and(|e| e.placed && !e.dead) && s.health > 0;
                let l = T4Fight::force_list(g, &f, a);
                let attack = l.word(s.mv, 12).unwrap_or(0) & 0xFF != 0;
                let down = l.word(s.mv, 1).unwrap_or(0) & 0x404 != 0;
                let moved = flat2(s.root[0] - was[a][0], s.root[1] - was[a][1]) > 1.0;
                was[a] = s.root;
                att += usize::from(live && attack);
                still[a] = if live && !attack && !down && !moved { still[a] + 1 } else { 0 };
                lie[a] = if live && down { lie[a] + 1 } else { 0 };
                most_still[a] = most_still[a].max(still[a]);
                most_lie[a] = most_lie[a].max(lie[a]);
            }
            hist[att.min(7)] += 1;
        }
        let g = f.force.as_ref().unwrap();
        eprintln!("{players}P: frames {} 1P health {} kills {} stand {most_still:?} lie {most_lie:?} attacking {hist:?}", g.frames, g.melee.actors[0].health, g.kills);
        (most_still.into_iter().max().unwrap_or(0), most_lie.into_iter().max().unwrap_or(0), hist)
    }

    /// `OK_T4_PACK=… cargo test --release soldiers_keep_fighting -- --nocapture`
    #[test]
    fn soldiers_keep_fighting() {
        let Some(p) = std::env::var_os("OK_T4_PACK") else {
            eprintln!("skipped: OK_T4_PACK unset");
            return;
        };
        let root = Path::new(&p).join("assets");
        let video = "f,n*2,f*30,1,n*4,2,n*16,1+2,n*25";
        // (PCSX2's measurement t4ai2_s/ps/m.py: walking in two of four rounds of seven presses 7 frames apart)
        let mash = [true, true, false, false].map(|walk| ["1", "1", "2", "3", "4", "1", "2"].map(|b| if walk { format!("f+{b}*7,f*7") } else { format!("{b}*7,n*7") }).join(",")).join(",");
        // PCSX2 (stage 1, MEDIUM; t4ai2_s/ps): stands of 250 frames at most idle, 1090 mashing; lies of 111 frames at
        // most (the wake-up 0x1D1678 by 180); 3 soldiers at once attacking in 1.2 % of the frames mashing, 0 idle (the
        // PS2's Force has one player: the crowd is measured alone)
        for (players, frames, p1, stand) in [(1, 60 * 60, "n", 250), (1, 60 * 100, mash.as_str(), 1090), (1, 60 * 60, video, 1090), (4, 60 * 80, video, 1090)] {
            let (still, lie, hist) = soldiers(&root, players, frames, p1);
            let crowd: u32 = hist[3..].iter().sum();
            assert!(still <= stand && lie <= 111 && (players > 1 || crowd * 1000 <= hist.iter().sum::<u32>() * 12), "{players}P {p1}: stand {still}, lie {lie}, attacking {hist:?}");
        }
    }

    /// `OK_T4_PACK=… cargo test --release boss_camera_on_its_floor`: stage 1's boss room (8 m up), the camera looks at the
    /// fight from over its floor: its aim within 1.5 m of the lead's hips, its eye over the room's floor, every frame.
    #[test]
    fn boss_camera_on_its_floor() {
        let Some(p) = std::env::var_os("OK_T4_PACK") else {
            eprintln!("skipped: OK_T4_PACK unset");
            return;
        };
        let root = Path::new(&p).join("assets");
        let arena = kumite_assets::Stage::load(&root.join("t4/force/stage_12.glb")).unwrap();
        let floor = kumite_sim::Floor { triangles: arena.floor.iter().map(|t| t.map(|v| v * crate::UNITS)).collect(), ..Default::default() };
        let mut f = T4Fight::load(&root, [0, 1], [1, 1], Some(Arc::new(floor)), Arc::default()).unwrap();
        let (stage, kinds) = Force::load(&root, 12).unwrap();
        f.force(stage, kinds);
        f.force_boss();
        // (the boss held: the bound is for the camera over fighters on their feet, a juggle's fall outruns its aim)
        if let Some(g) = f.force.as_mut() {
            g.melee.cpu[1] = None;
        }
        for k in 0..600 {
            f.step_force(&[Pad::default()]);
            let g = f.force.as_ref().unwrap();
            let (eye, aim, _) = f.force_view(g);
            let hips = g.melee.actors[g.lead()].hips[1] / crate::UNITS;
            assert!(hips > 7.0, "the lead off the boss room's floor at frame {k}: {hips}");
            assert!((aim.y - hips).abs() < 1.5 && eye.y > g.ground / crate::UNITS, "frame {k}: eye {eye}, aim {aim}, hips {hips}");
        }
    }

    /// `OK_T4_PACK=… cargo test --release eye_out_of_bodies`: four CPU players on stage 1 (the test video's 1:42): the
    /// eye is never inside a body: none drawn has its hips within 600 mm of the eye across and the eye under its head
    /// (hips + 800 mm).
    #[test]
    fn eye_out_of_bodies() {
        let Some(p) = std::env::var_os("OK_T4_PACK") else {
            eprintln!("skipped: OK_T4_PACK unset");
            return;
        };
        let root = Path::new(&p).join("assets");
        let arena = kumite_assets::Stage::load(&root.join("t4/force/stage_12.glb")).unwrap();
        let floor = kumite_sim::Floor { triangles: arena.floor.iter().map(|t| t.map(|v| v * crate::UNITS)).collect(), ..Default::default() };
        let mut f = T4Fight::load(&root, [0, 1], [1, 1], Some(Arc::new(floor)), Arc::default()).unwrap();
        f.set_walls(arena.t4_quads.iter().map(|q| (std::array::from_fn(|k| [q[3 * k], q[3 * k + 1], q[3 * k + 2]]), [q[12], q[13], q[14]])).collect());
        let (stage, kinds) = Force::load(&root, 12).unwrap();
        f.force(stage, kinds);
        f.force_seat(0);
        for id in [3, 6, 9] {
            let (c, l, _) = T4Fight::load_fighter(&root, id, 1, None).unwrap();
            f.force_join(c, l, true);
        }
        let mut inside = vec![];
        for frame in 0..60 * 60 {
            f.step_force(&[Pad::default(); 4]);
            let g = f.force.as_ref().unwrap();
            let (eye, _, _) = f.force_view(g);
            let eye = eye * crate::UNITS;
            for (a, b) in g.melee.actors.iter().enumerate().filter(|(a, b)| b.hips[0] < PARKED - 1000.0 && (*a != 1 || g.boss)) {
                if flat2(b.hips[0] - eye.x, b.hips[2] - eye.z) < 600.0 * 600.0 && eye.y < b.hips[1] + 800.0 {
                    inside.push((frame, a));
                }
            }
            if g.over.is_some() {
                break;
            }
        }
        assert!(inside.is_empty(), "{} frames the eye in a body, first {:?}", inside.len(), inside.first());
    }

    /// `OK_T4_PACK=… cargo test --release doors_hold_until_opened`: stage 1 with the CPU playing 1P: its five doors start
    /// shut with their quads in the walls where the drawn door stands; the script opens some (rising 6 m over 60
    /// frames, then their quads off); and no body crosses a shut door's quads.
    #[test]
    fn doors_hold_until_opened() {
        let Some(p) = std::env::var_os("OK_T4_PACK") else {
            eprintln!("skipped: OK_T4_PACK unset");
            return;
        };
        let root = Path::new(&p).join("assets");
        let arena = kumite_assets::Stage::load(&root.join("t4/force/stage_12.glb")).unwrap();
        let floor = kumite_sim::Floor { triangles: arena.floor.iter().map(|t| t.map(|v| v * crate::UNITS)).collect(), ..Default::default() };
        let mut f = T4Fight::load(&root, [0, 1], [1, 1], Some(Arc::new(floor)), Arc::default()).unwrap();
        f.set_walls(arena.t4_quads.iter().map(|q| (std::array::from_fn(|k| [q[3 * k], q[3 * k + 1], q[3 * k + 2]]), [q[12], q[13], q[14]])).collect());
        let (stage, kinds) = Force::load(&root, 12).unwrap();
        f.force(stage, kinds);
        f.force_seat(0);
        let g = f.force.as_ref().unwrap();
        assert_eq!(g.stage.objects.iter().map(|o| o.id).collect::<Vec<_>>(), [101, 102, 103, 104, 105]);
        assert!(g.doors.iter().all(|d| d.state == 3));
        // (door 101's quads stand by its place, 24 455, 19 185)
        let q = g.stage.objects[0].quads[0];
        assert!((f.walls[q].0[0][0] - 24_455.0).abs() < 3000.0 && (f.walls[q].0[0][2] - 19_185.0).abs() < 3000.0, "{:?}", f.walls[q]);
        let (mut opened, mut rise, mut heard) = (vec![], 0.0f32, 0);
        let mut was: Vec<[f32; 3]> = f.force.as_ref().unwrap().melee.actors.iter().map(|a| a.hips).collect();
        for frame in 0..60 * 300 {
            f.step_force(&[Pad::default()]);
            // (1P kept up, so the CPU gets through the rooms)
            f.force.as_mut().unwrap().melee.actors[0].health = 165;
            let g = f.force.as_ref().unwrap();
            heard += f.sounds.iter().filter(|s| s.file.ends_with("t4/force/door_0.flac")).count();
            for (k, (o, d)) in g.stage.objects.iter().zip(&g.doors).enumerate() {
                if d.state == 2 && !opened.contains(&k) {
                    opened.push(k);
                    rise = rise.max(d.shift[1]);
                    assert!(o.quads.iter().all(|&q| f.walls[q].1 == [0.0; 3]), "door {} open with its walls on", o.id);
                }
                if d.state != 3 {
                    continue;
                }
                // (each body's hips' path this frame against the shut door's quads, at the wall test's height)
                for (a, now) in g.melee.actors.iter().map(|a| a.hips).enumerate() {
                    let then = was.get(a).copied().unwrap_or(now);
                    if flat2(now[0] - then[0], now[2] - then[2]) > 1000.0 * 1000.0 {
                        continue;
                    }
                    for &q in &o.quads {
                        let (c, n) = f.walls[q];
                        let side = |p: [f32; 3]| (p[0] - c[0][0]) * n[0] + (p[2] - c[0][2]) * n[2];
                        let (lo, hi) = c.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(l, h), p| ([l[0].min(p[0]), l[1].min(p[2])], [h[0].max(p[0]), h[1].max(p[2])]));
                        let within = now[0] >= lo[0] - 1.0 && now[0] <= hi[0] + 1.0 && now[2] >= lo[1] - 1.0 && now[2] <= hi[1] + 1.0;
                        assert!(!(within && side(then) > 0.0 && side(now) < 0.0), "frame {frame}: actor {a} through door {}'s quad {q}", o.id);
                    }
                }
            }
            was = g.melee.actors.iter().map(|a| a.hips).collect();
            if g.over.is_some() {
                break;
            }
        }
        assert!(!opened.is_empty(), "no door opened");
        // (each door heard as it starts to move: SE 0x110C)
        assert!(heard >= opened.len(), "{} doors opened, {heard} heard", opened.len());
        assert!((rise - 6000.0).abs() < 1.0, "door rose {rise}");
    }

    /// `OK_T4_PACK=… cargo test --release coop_four`: 1P idle and 2P..4P the CPU's on stage 1, twice the same; all four
    /// in, their bodies drawn (two more pairs), the CPU players fighting (soldiers fall), the stage over only once all
    /// four are down or the time is up.
    #[test]
    fn coop_four() {
        let Some(p) = std::env::var_os("OK_T4_PACK") else {
            eprintln!("skipped: OK_T4_PACK unset");
            return;
        };
        let root = Path::new(&p).join("assets");
        let run = || {
            let mut f = T4Fight::load(&root, [0, 1], [1, 1], None, Arc::default()).unwrap();
            let (stage, kinds) = Force::load(&root, 12).unwrap();
            f.force(stage, kinds);
            for id in [3, 6, 9] {
                let (c, l, _) = T4Fight::load_fighter(&root, id, 1, None).unwrap();
                f.force_join(c, l, true);
            }
            let (mut trace, mut close) = (Vec::new(), 0);
            for _ in 0..60 * 90 {
                let g = f.force.as_ref().unwrap();
                let was = (g.kills, g.chain, g.score, g.taken);
                f.step_force(&[Pad::default(); 4]);
                let g = f.force.as_ref().unwrap();
                // (a step felling none, linking no CHAIN and taking no item scores 10 a foe struck unguarded only; stage
                // 1's soldiers seldom guard: levels 0-2 have no guard chance +0x356 in Force's table 0x2B4658)
                let foe = |a: usize| if a == 1 { g.boss } else { g.enemies.get(a.wrapping_sub(2)).is_some_and(|e| e.as_ref().is_some_and(|e| e.placed)) };
                let clean = (0..g.melee.actors.len()).filter(|&a| foe(a) && g.melee.hits.iter().any(|h| h.1 == a && !h.3)).count() as u32;
                if (g.kills, g.taken) == (was.0, was.3) && g.chain <= was.1 {
                    assert_eq!(g.score - was.2, 10 * clean, "hits {:?}", g.melee.hits);
                }
                // (each scored hit pops its 10, twenty at most with the TIME BONUS ones)
                assert!(clean == 0 || g.popups.iter().any(|p| p.kind == 0 && p.left == 30), "no popup for a hit");
                assert!(g.popups.iter().filter(|p| p.kind < 2).count() <= 20);
                trace.push(format!("{:?}", g.melee.actors.iter().map(|a| (a.hips, a.health)).collect::<Vec<_>>()));
                // (two standing bodies out of a throw with their hips 200 mm apart: through each other; not the phantom foe)
                let up = |a: usize| (a != 1 || g.boss) && g.melee.actors[a].health > 0 && g.melee.actors[a].hips[0] < PARKED - 1000.0 && !g.melee.links.iter().any(|l| l.0 == a || l.1 == a);
                let x = |a: usize| g.melee.actors[a].hips;
                close += (0..g.melee.actors.len())
                    .flat_map(|a| (a + 1..g.melee.actors.len()).map(move |b| (a, b)))
                    .filter(|&(a, b)| up(a) && up(b) && flat2(x(a)[0] - x(b)[0], x(a)[2] - x(b)[2]) < 200.0 * 200.0 && (x(a)[1] - x(b)[1]).abs() < 400.0)
                    .count();
                if g.over.is_some() {
                    break;
                }
            }
            let g = f.force.take().unwrap();
            (trace, g.players.clone(), g.pairs.len(), (g.kills, g.score, close), g.over, g.players.iter().all(|&a| g.melee.actors[a].health <= 0), g.timer)
        };
        let (a, players, pairs, kills, over, all_down, timer) = run();
        let (b, ..) = run();
        assert!(a == b, "the runs part at frame {:?}", a.iter().zip(&b).position(|(x, y)| x != y));
        assert_eq!(players, vec![0, 2 + RECORDS, 3 + RECORDS, 4 + RECORDS]);
        assert_eq!(pairs, RECORDS / 2 + 2);
        let (kills, score, close) = kills;
        assert_eq!(close, 0, "bodies through each other");
        assert!(kills > 0, "the CPU players felled no soldier");
        // (each fallen gives its event's whole score, 50 at least on stage 1, falling only by its +0x10; 10 a hit)
        assert!(score >= 50 * kills + 10, "score {score} for {kills} fallen");
        if over == Some(false) {
            assert!(all_down || timer == 0, "over with a player standing and time left");
        }
    }
}
