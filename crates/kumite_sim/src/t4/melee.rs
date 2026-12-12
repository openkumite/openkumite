//! TAG BRAWL in Tekken 4 (OpenKumite's own mode, not in the original; Tekken 3's and Tekken Tag's is
//! [`crate::melee`]): four of Tekken 4's fighters on the stage at once, in two teams or each for themselves. Each one
//! fights its target, the nearest standing foe (its thrower while thrown, its hitter once struck), by [`Fight`]'s frame
//! (0x19ABE0) run per fighter against its target, the push-out and the hit tests per pair.
//!
//! shortcut: the event cameras (throws', K.O.'s) are left out and the camera frames the living as a group
//! ([`Melee::frame_group`]); the TARGET lock of Tekken 3's brawl is left out. Upgrade when the brawl goes online.

use super::*;

/// A retarget waits until another foe is this much nearer (mm).
const RETARGET_MARGIN: f32 = 500.0;
/// Nobody strays further than this from the group's middle (mm): the fight camera keeps all four in view.
pub const LEASH: f32 = 2200.0;

/// The squared distance across the floor (mm²): products and sums only, as `sqrt`, the same bits on every platform
/// (`powi` is not; online needs both sides' brawls to stay identical).
fn flat_dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (x, z) = (a[0] - b[0], a[2] - b[2]);
    x * x + z * z
}

/// Does a brawl camera's eye at `place`, looking at `at` (mm), stand where Tekken 4's fight camera does: over the
/// arena's camera polygons (group flag 0x8000, where its event cameras may stand; past them its model is open; else
/// over its floor) and not over ground a step above its look-at's (Jungle's banks: four roam onto them, two hardly)?
pub fn eye_fits(fl: &crate::Floor, place: [f32; 3], at: [f32; 3]) -> bool {
    let (p, a) = (crate::Vec3::from_array(place), crate::Vec3::from_array(at));
    (if fl.cam.is_empty() { fl.top(p).is_some() } else { fl.over_cam(p) }) && fl.top(p).zip(fl.top(a)).is_none_or(|(e, a)| e - a < RAISED)
}

/// A step of ground (mm).
const RAISED: f32 = 300.0;

/// The group camera's turn at most (radians a frame): 6 degrees a second among three or more, 45 between the last two;
/// none while it looks within HOLD of across the group's main axis, all past twice that.
const TURN: [f32; 2] = [0.1 * std::f32::consts::PI / 180.0, 0.75 * std::f32::consts::PI / 180.0];
const HOLD: f32 = 10.0 * std::f32::consts::PI / 180.0;

/// A round of the brawl.
#[derive(Clone, Debug, Default)]
pub struct Melee {
    /// The rules the fighters share (the frame count, rand(), the walls and breakable objects, GUARD DAMAGE, the fight
    /// camera); its two slots hold the camera's pair between the steps.
    pub fight: Fight,
    pub actors: Vec<Fighter>,
    /// Each one's team (two teams 0, 0, 1, 1; each for themselves 0, 1, 2, 3) and target.
    pub team: Vec<usize>,
    pub target: Vec<usize>,
    /// The throws under way: thrower, partner.
    pub links: Vec<(usize, usize)>,
    /// Each one's CPU (its side 0), taken while `cpu_control`; the game's mode for its rules.
    pub cpu: Vec<Option<cpu::Cpu>>,
    pub cpu_control: bool,
    pub cpu_mode: i32,
    /// Hits of the last step: attacker, victim, damage, guarded.
    pub hits: Vec<(usize, usize, u32, bool)>,
    /// Damage each took in the last step (the hits' and the throws').
    pub taken: Vec<i32>,
    /// The camera's pair.
    pub framed: (usize, usize),
    /// The group camera's place and look-at (mm; None: the fight camera's, TEKKEN FORCE's).
    pub group: Option<([f32; 3], [f32; 3])>,
    /// No leash (TEKKEN FORCE: its stage is walked through, its records wait off it).
    pub free: bool,
}

impl Melee {
    /// `actors` of `team` with the rules of `fight` (its fighters are left out); each starts on the nearest foe.
    pub fn new(mut fight: Fight, actors: Vec<Fighter>, team: Vec<usize>) -> Self {
        let n = actors.len();
        fight.p = Default::default();
        let mut m = Melee { fight, team, target: (0..n).collect(), cpu: vec![None; n], taken: vec![0; n], actors, ..Default::default() };
        m.retarget(&[]);
        m.framed = m.furthest();
        m
    }

    /// Who `i` faces: its throw's other one, else its target.
    pub fn facing(&self, i: usize) -> usize {
        self.links
            .iter()
            .find_map(|&(a, b)| {
                if a == i {
                    Some(b)
                } else if b == i {
                    Some(a)
                } else {
                    None
                }
            })
            .unwrap_or(self.target[i])
    }

    fn linked(&self, i: usize) -> bool {
        self.links.iter().any(|&(a, b)| a == i || b == i)
    }

    pub fn standing(&self, i: usize) -> bool {
        self.actors[i].health > 0
    }

    /// The nearest standing foe for each one free to turn (not in a throw nor playing another's list), its hitter
    /// of the last step first.
    fn retarget(&mut self, struck: &[(usize, usize)]) {
        let n = self.actors.len();
        let d = |m: &Self, i: usize, j: usize| {
            let (a, b) = (m.actors[i].hips, m.actors[j].hips);
            flat_dist2(a, b).sqrt()
        };
        for i in 0..n {
            let f = &self.actors[i];
            if self.linked(i) || f.borrowed || f.pair != 0 {
                continue;
            }
            if let Some(&(by, _)) = struck.iter().find(|h| h.1 == i && self.team[h.0] != self.team[i]) {
                self.target[i] = by;
                continue;
            }
            let foes: Vec<usize> = (0..n).filter(|&j| self.team[j] != self.team[i]).collect();
            let up: Vec<usize> = foes.iter().copied().filter(|&j| self.standing(j)).collect();
            let pool = if up.is_empty() { &foes } else { &up };
            let Some(&best) = pool.iter().min_by(|&&a, &&b| d(self, i, a).total_cmp(&d(self, i, b))) else { continue };
            let cur = self.target[i];
            if !pool.contains(&cur) || d(self, i, best) + RETARGET_MARGIN < d(self, i, cur) {
                self.target[i] = best;
            }
        }
    }

    /// The two furthest apart (the camera frames them).
    fn furthest(&self) -> (usize, usize) {
        let n = self.actors.len();
        let d = |i: usize, j: usize| flat_dist2(self.actors[i].hips, self.actors[j].hips);
        (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j))).max_by(|a, b| d(a.0, a.1).total_cmp(&d(b.0, b.1))).unwrap_or((0, 1.min(n.saturating_sub(1))))
    }

    /// Actors `a`, `b` into the fight's slots 0, 1 and back (called again).
    fn swap_in(&mut self, a: usize, b: usize) {
        let [s0, s1] = &mut self.fight.p;
        std::mem::swap(s0, &mut self.actors[a]);
        std::mem::swap(s1, &mut self.actors[b]);
    }

    /// The fight camera started again on the pair it frames (a round's start), as [`Fight::restart_camera`].
    pub fn restart_camera(&mut self, l: [&MoveList; 2], under: impl Fn([f32; 3], f32) -> f32) {
        let (a, b) = self.framed;
        self.swap_in(a, b);
        self.fight.restart_camera(l, under);
        self.swap_in(a, b);
        self.group = None;
        self.frame_group();
    }

    /// The camera of the living (OpenKumite's own: Tekken 4's frames two): the look-at their middle at the fight
    /// camera's height, the eye the fight camera's distance and height off it, across their main axis on the side it
    /// stands (never the other but by a cut), turned at most [`TURN`] a frame by how much the group lies along that axis,
    /// eased by the fight camera's 0.06; off the arena's camera polygons turned at the most toward the nearest bearing
    /// that fits, or cut to it past a quarter turn. Placed at once when there is none (a round's start).
    fn frame_group(&mut self) {
        use crate::detmath::DetMath;
        use std::f32::consts::{FRAC_PI_2, PI, TAU};
        let live: Vec<[f32; 3]> = self.actors.iter().filter(|f| f.health > 0).map(|f| f.hips).collect();
        // (a round's end: kept)
        if live.len() < 2 {
            return;
        }
        let n = live.len() as f32;
        let (mx, mz) = live.iter().fold((0.0, 0.0), |m, p| (m.0 + p[0] / n, m.1 + p[2] / n));
        let (sxx, szz, sxz) = live.iter().fold((0.0, 0.0, 0.0), |s, p| {
            let (x, z) = (p[0] - mx, p[2] - mz);
            (s.0 + x * x, s.1 + z * z, s.2 + x * z)
        });
        // the main axis' bearing (x by its sine, z by its cosine) and how much the group lies along it (0 round, 1 a line)
        let axis = 0.5 * (2.0 * sxz).datan2(szz - sxx);
        let long = ((szz - sxx) * (szz - sxx) + 4.0 * sxz * sxz).sqrt() / (sxx + szz).max(1.0);
        let (fp, fa) = (self.fight.cam.place, self.fight.cam.at);
        let (want_at, want_d, want_h) = ([mx, fa[1], mz], flat_dist2(fp, fa).sqrt(), fp[1] - fa[1]);
        let wrap = |a: f32| (a + PI).rem_euclid(TAU) - PI;
        let bearing = |p: [f32; 3], a: [f32; 3]| (p[0] - a[0]).datan2(p[2] - a[2]);
        let (at, d, h, b) = match self.group {
            Some((p, a)) => {
                let (d, h, w) = (flat_dist2(p, a).sqrt(), p[1] - a[1], 0.06);
                (mix(a, want_at, w), d + (want_d - d) * w, h + (want_h - h) * w, bearing(p, a))
            }
            None => (want_at, want_d, want_h, bearing(fp, fa)),
        };
        let mut off = wrap(axis + FRAC_PI_2 - b);
        if off.abs() > FRAC_PI_2 {
            off = wrap(off + PI);
        }
        let most = if live.len() > 2 { TURN[0] * long } else { TURN[1] };
        let turn = if self.group.is_some() { off.abs().min(most * ((off.abs() - HOLD) / HOLD).clamp(0.0, 1.0)).copysign(off) } else { off };
        let eye = |b: f32| {
            let (s, c) = b.dsin_cos();
            [at[0] + d * s, at[1] + h, at[2] + d * c]
        };
        let fits = |b: f32| self.fight.camera_events.floor.as_deref().filter(|fl| !fl.cam.is_empty()).is_none_or(|fl| eye_fits(fl, eye(b), at));
        let mut b = b + turn;
        // (an eye off the arena's camera polygons turns toward the nearest bearing that fits, by 5 degrees; one past a
        // quarter turn away is cut to)
        if !fits(b) {
            if let Some(to) = (1..=36).flat_map(|k| [k as f32, -(k as f32)]).map(|k| b + k * 5.0 * PI / 180.0).find(|&x| fits(x)) {
                let off = wrap(to - b);
                b = if off.abs() > FRAC_PI_2 || self.group.is_none() { to } else { b + off.abs().min(TURN[1]).copysign(off) };
            }
        }
        let place = eye(b);
        self.group = Some((place, at));
    }

    /// The arena's walls moved (TEKKEN FORCE's doors, 0x201D50): every actor's, their paths kept.
    pub fn set_walls(&mut self, walls: std::sync::Arc<[super::Wall]>) {
        self.fight.walls = walls;
        self.stand_walls();
    }

    /// Every actor's walls the fight's, less the broken objects' (0x206D28).
    fn stand_walls(&mut self) {
        let n = self.actors.len();
        for k in 0..n {
            self.swap_in(k, k.wrapping_add(1) % n);
            self.fight.stand_walls();
            self.swap_in(k, k.wrapping_add(1) % n);
        }
    }

    /// The fight camera's place and look-at (mm).
    pub fn camera(&self) -> ([f32; 3], [f32; 3]) {
        self.group.unwrap_or((self.fight.cam.place, self.fight.cam.at))
    }

    /// Two mutable fighters `i` != `j`.
    fn two(&mut self, i: usize, j: usize) -> (&mut Fighter, &mut Fighter) {
        if i < j {
            let (x, y) = self.actors.split_at_mut(j);
            (&mut x[i], &mut y[0])
        } else {
            let (x, y) = self.actors.split_at_mut(i);
            (&mut y[0], &mut x[j])
        }
    }

    /// One frame: `own` each one's list, `lent(i, j)` the list `i` plays as `j`'s ([`MoveList::lent`]), each player's
    /// pad (a CPU's is its own). Returns the frame's hits (also [`Melee::hits`]).
    pub fn step<'a>(&mut self, own: &[&'a MoveList], lent: &dyn Fn(usize, usize) -> &'a MoveList, pads: &[crate::input::Pad]) {
        let n = self.actors.len();
        // (nobody without a foe: one team alone has no brawl)
        if n < 2 || own.len() < n || (0..n).any(|i| self.facing(i) == i) {
            return;
        }
        let fc = &mut self.fight;
        fc.count = fc.count.wrapping_add(1);
        for f in &mut self.actors {
            f.sparks.clear();
            f.named.clear();
            f.floor.clone_from(&self.fight.camera_events.floor);
        }
        let struck: Vec<(usize, usize)> = self.hits.iter().map(|h| (h.0, h.1)).collect();
        self.links.retain(|&(a, b)| [a, b].iter().any(|&k| self.actors[k].pair != 0 || self.actors[k].thrown));
        self.retarget(&struck);
        let list = |m: &Self, i: usize| if m.actors[i].borrowed { lent(i, m.facing(i)) } else { own[i] };
        // the fight camera on the two furthest apart (0x217268 before the move steps), each one's screen side by it
        // (0x216E30, the pelvis b13 against its foe's)
        let (a, b) = self.furthest();
        self.framed = (a, b);
        self.swap_in(a, b);
        // (TEKKEN FORCE frames its own: the player and the point ahead)
        if !self.free {
            let (la, lb) = (list(self, a), list(self, b));
            let f = &mut self.fight;
            f.cam.step((&f.p[0], la), (&f.p[1], lb), false, None);
            // (four roam where two do not: an eye off the arena's camera polygons (group flag 0x8000, where its event
            // cameras may stand; past them its model is open) cuts to the pair's other side when that one is on them)
            if let Some(fl) = f.camera_events.floor.as_deref().filter(|fl| !fl.cam.is_empty()) {
                let c = &mut f.cam;
                let other = [2.0 * c.at[0] - c.place[0], c.place[1], 2.0 * c.at[2] - c.place[2]];
                if !eye_fits(fl, c.place, c.at) && eye_fits(fl, other, c.at) {
                    (c.place, c.yaw, c.side, c.cut) = (other, c.yaw.wrapping_add(0x8000), !c.side, true);
                }
            }
        }
        self.swap_in(a, b);
        if !self.free {
            self.frame_group();
        }
        let view = self.camera();
        let mirror = |p: u16| p & !0xA000 | (p & 0x2000) << 2 | (p & 0x8000) >> 2;
        let mut bits = vec![0u16; n];
        for i in 0..n {
            let o = self.facing(i);
            let right = Camera::right(view, self.actors[i].bone(13), self.actors[o].bone(13));
            let f = &mut self.actors[i];
            if f.right != right {
                f.prev = mirror(f.prev);
            }
            f.right = right;
            let p = pad_bits(pads.get(i).copied().unwrap_or_default(), true);
            bits[i] = if right { mirror(p) } else { p };
        }
        // the throws due: a class 0x1800 entry links the thrower with its target (one throw a fighter)
        let due: Vec<Option<u32>> = (0..n).map(|i| self.actors[i].throw_due(list(self, i))).collect();
        let mut throwing = Vec::new();
        for i in (0..n).filter(|&i| due[i].is_some()) {
            let j = self.facing(i);
            if !throwing.iter().any(|&(a, b)| [a, b].contains(&i) || [a, b].contains(&j)) {
                throwing.push((i, j));
                self.links.retain(|&(a, b)| ![a, b].contains(&i) && ![a, b].contains(&j));
                self.links.push((i, j));
                // (the thrown one plays the thrower's list: on it after the link, as [`Self::facing`] during it)
                self.target[j] = i;
            }
        }
        let places: Vec<([f32; 3], OppPlace)> = (0..n)
            .map(|i| {
                let f = &self.actors[i];
                (f.hips, (f.root, f.anchor, f.facing, f.pair, f.yaw, f.taken(list(self, i), due[i])))
            })
            .collect();
        // the move steps, a throw's partner before its thrower (as the pair's 0x1A6B50)
        let partners: Vec<usize> = throwing.iter().map(|t| t.1).collect();
        let order = partners.iter().copied().chain((0..n).filter(|i| !partners.contains(i)));
        for i in order {
            let o = self.facing(i);
            let (li, lo) = (list(self, i), list(self, o));
            let throws = [throwing.contains(&(i, o)), throwing.contains(&(o, i))];
            let lent_i = lent(i, o);
            let (f, of) = self.two(i, o);
            move_step(f, of, [li, lo], own[i], lent_i, places[o], throws, due[o]);
        }
        let l: Vec<&MoveList> = (0..n).map(|i| list(self, i)).collect();
        // the updates in order, each reading its foe's hips as the foe's update left them (0x1B0E78)
        for k in 0..n {
            let o = self.facing(k);
            let p = &self.actors[o];
            let (hips, head, evade) = (if o < k { p.before } else { p.hips }, p.bone(3), p.evade);
            let f = &mut self.actors[k];
            (f.opp_head, f.opp_evade, f.opp_height) = (head, evade, aim_height(l[o]));
            f.no_push = false;
            f.timed_effects(l[k]);
            f.update(l[k], hips);
        }
        for (k, lk) in l.iter().enumerate() {
            let o = self.facing(k);
            let (f, of) = self.two(k, o);
            give(f, of, own[o], lk);
        }
        let hips: Vec<[f32; 3]> = (0..n).map(|k| self.actors[self.facing(k)].hips).collect();
        for (k, f) in self.actors.iter_mut().enumerate().filter(|(_, f)| f.switched) {
            if let Some((to, opt, _)) = f.walk_list(l[k], f.mv, f.frame, false, true) {
                f.frame = 1;
                f.take(l[k], to, opt, 1);
                f.timed_effects(l[k]);
                f.update(l[k], hips[k]);
            }
        }
        // the walls (0x1B8F00; a throw's pair by the larger correction), and the leash back toward the group's middle
        for &(a, b) in &self.links.clone() {
            let (a, b) = self.two(a, b);
            if (a.pair != 0 || b.pair != 0) && a.with_pair.0 && b.with_pair.0 || a.with_pair.1 || b.with_pair.1 {
                let len = |o: [f32; 2]| o[0] * o[0] + o[1] * o[1];
                let o = if len(b.wall_off) < len(a.wall_off) { a.wall_off } else { b.wall_off };
                (a.wall_off, b.wall_off) = (o, o);
            }
        }
        let mid = self.actors.iter().fold([0.0; 2], |m, f| [m[0] + f.hips[0] / n as f32, m[1] + f.hips[2] / n as f32]);
        let free: Vec<usize> = (0..n).filter(|&k| !self.free && !self.linked(k)).collect();
        for k in free {
            let f = &mut self.actors[k];
            let d = [f.hips[0] + f.wall_off[0] - mid[0], f.hips[2] + f.wall_off[1] - mid[1]];
            let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
            if len > LEASH {
                let k = (len - LEASH) / len;
                f.wall_off = [f.wall_off[0] - d[0] * k, f.wall_off[1] - d[1] * k];
            }
        }
        for f in &mut self.actors {
            let o = std::mem::take(&mut f.wall_off);
            f.root = [f.root[0] + o[0], f.root[1] + o[1]];
            f.hips = [f.hips[0] + o[0], f.hips[1], f.hips[2] + o[1]];
            f.bones.iter_mut().for_each(|b| (b[0], b[2]) = (b[0] + o[0], b[2] + o[1]));
            f.mats.iter_mut().for_each(|m| (m[3][0], m[3][2]) = (m[3][0] + o[0], m[3][2] + o[1]));
        }
        // the breakable objects (0x1B7AB0, 0x20D6F8, 0x206D28)
        for f in &mut self.actors {
            for (o, frames) in std::mem::take(&mut f.brk_hits) {
                self.fight.breaks.hit(o, frames);
            }
        }
        let broken = |b: &crate::breaks::Breaks| (0..b.records.len()).filter(|&k| b.ended(k)).count();
        let was = broken(&self.fight.breaks);
        self.fight.breaks.step();
        if broken(&self.fight.breaks) != was {
            self.stand_walls();
        }
        for f in &mut self.actors {
            (f.rise, f.was_y) = (f.hips[1] - f.was_y, f.hips[1]);
        }
        // each one sees its foe (0x1A4FA0, 0x1B4E40)
        let seen: Vec<(u16, u32)> = self.actors.iter().map(|f| (f.side, f.state())).collect();
        for k in 0..n {
            let o = self.facing(k);
            let (f, p) = self.two(k, o);
            f.dist = flat_dist2(f.hips, p.hips).sqrt();
            (f.opp_side, f.opp_state) = seen[o];
            f.see(p, l[o]);
            f.end_points(l[k]);
        }
        // the push-out (0x1A59A0) between every two
        for f in &mut self.actors {
            f.pushed = false;
        }
        for a in 0..n {
            for b in a + 1..n {
                let attacking = [a, b].iter().all(|&k| l[k].word(self.actors[k].mv, 12).unwrap_or(0) & 0xFF != 0);
                let (x, y) = self.two(a, b);
                if [&*x, &*y].iter().any(|f| f.no_push || f.thrown) {
                    continue;
                }
                let push = push_out(&x.body(), &y.body(), attacking);
                for (f, p) in [(x, push.0), (y, push.1)] {
                    f.pushed |= p != [0.0; 2];
                    f.root = [f.root[0] + p[0], f.root[1] + p[1]];
                    f.hips = [f.hips[0] + p[0], f.hips[1], f.hips[2] + p[1]];
                }
            }
        }
        for (k, f) in self.actors.iter_mut().enumerate() {
            f.mist_step(l[k]);
        }
        // the hit tests between the teams, outside the throws (0x1A6F80 -> 0x1A5C08 each way)
        for f in &mut self.actors {
            (f.struck_now, f.strong, f.late, f.reversal) = (false, false, false, 0);
        }
        self.hits.clear();
        self.taken = vec![0; n];
        let gd = self.fight.guard_damage;
        for a in 0..n {
            for b in a + 1..n {
                if self.team[a] == self.team[b] || self.linked(a) || self.linked(b) {
                    continue;
                }
                for (s, o) in [(a, b), (b, a)] {
                    let (ls, lo) = (l[s], l[o]);
                    let (sf, of) = self.two(s, o);
                    if let Some((d, guarded, _)) = strike(sf, of, ls, lo, gd) {
                        self.hits.push((s, o, d, guarded));
                        self.taken[o] += d as i32;
                        // (its reaction is a move of the hitter's list (0x1A6588), taken by this step's walk against
                        // the one it faces: the hitter at once, not at the next retarget)
                        self.target[o] = s;
                    }
                }
            }
        }
        // the throws' damage (0x1A5F68 -> 0x1A4880)
        let amount = |f: &Fighter| if f.throw_dmg.1 != 0 { u32::from(f.throw_dmg.1) } else { f.dmg };
        let thrown: Vec<i32> = (0..n)
            .map(|k| {
                let (s, o) = (&self.actors[k], &self.actors[self.facing(k)]);
                let mut d = match s.throw_dmg.0 {
                    2 => amount(s) as i32,
                    3 => -(amount(s) as i32),
                    _ => 0,
                };
                if s.thrown && o.throw_dmg.0 == 1 {
                    d += amount(o) as i32;
                }
                d
            })
            .collect();
        for (k, d) in thrown.into_iter().enumerate() {
            self.actors[k].health -= d;
            self.taken[k] += d;
        }
        // the CPU's pads (0x1C3D90, each against its foe)
        for k in 0..n {
            let o = self.facing(k);
            let Some(mut c) = self.cpu[k].take() else { continue };
            let p = c.pad(&mut self.fight.rand, 0, [&self.actors[k], &self.actors[o]], [l[k], l[o]], self.fight.count, self.cpu_mode);
            bits[k] = if self.cpu_control { p } else { 0 };
            self.cpu[k] = Some(c);
        }
        // the walks (0x1A6970), in order on odd frames, the other way on even; a reaction by the hitter's list as it
        // struck (a trade: not as the hitter's own walk this step left it, its reaction then the other's list's index)
        let struck_by: Vec<bool> = self.actors.iter().map(|f| f.borrowed).collect();
        let order: Vec<usize> = if self.fight.count & 1 == 1 { (0..n).collect() } else { (0..n).rev().collect() };
        for i in order {
            let o = self.facing(i);
            let (own2, lent2) = ([own[i], own[o]], [lent(i, o), lent(o, i)]);
            let (s, of) = self.two(i, o);
            walk(s, of, own2, lent2, bits[i], struck_by[o]);
        }
    }
}
