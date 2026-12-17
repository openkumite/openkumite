//! Adapt the disc controller to the common match. Coordinates are metres.
use super::{collision::Pose, Action, Actor, Pad, Vec3, LIFE};
use crate::crossover::Phase;
use anyhow::Result;
use kumite_sim::crossover::{Attack, Contact, Level, Sweep, View};
use std::{path::Path, sync::Arc};

#[derive(Clone)]
pub struct Guest {
    pub actor: Actor,
    start: Arc<Actor>,
    previous: Option<Pose>,
    pub tick: u32,
    health: i32,
}
impl Guest {
    pub fn load(root: &Path, slot: usize) -> Result<Self> {
        let actor = Actor::new(root, slot, slot + 3, 0)?;
        Ok(Self { start: Arc::new(actor.clone()), actor, previous: None, tick: 0, health: 10000 })
    }
    pub fn position(&self) -> Vec3 {
        self.actor.position.with_y(self.actor.elevation)
    }
    pub fn shift(&mut self, d: Vec3) {
        self.actor.position += d.with_y(0.);
        self.actor.elevation += d.y;
    }
    pub fn pose(&mut self, at: Vec3, forward: Vec3, winner: bool) -> u32 {
        self.previous = None;
        let actor = &mut self.actor;
        actor.position = at.with_y(0.);
        actor.elevation = at.y;
        actor.yaw = forward.x.atan2(forward.z);
        actor.paired = None;
        actor.set(Action::Idle);
        actor.frame = 0;
        self.tick = 0;
        let clips = if winner { &actor.style.victories } else { &actor.style.entrances };
        clips.first().map_or(60, |c| c.ticks as u32)
    }
    pub fn reset(&mut self, at: Vec3, other: Vec3) {
        self.actor = self.start.as_ref().clone();
        self.health = 10000;
        self.pose(at, other - at, false);
    }
    pub fn matrices(&self) -> Vec<glam::Mat4> {
        self.actor.pose().joint_matrices(&self.actor.style.rig, self.actor.world()).unwrap_or_default()
    }
    pub fn step(&mut self, mut pad: Pad, other: &View, axis: Vec3, phase: Phase) {
        self.tick = self.tick.wrapping_add(1);
        let p = &mut self.actor;
        self.previous = Pose::sample(p, true);
        if matches!(phase, Phase::Intro | Phase::Result) {
            let clips = if phase == Phase::Result { &p.style.victories } else { &p.style.entrances };
            p.paired = clips.first().map(|clip| clip.sample((self.tick as usize).min(clip.ticks - 1)));
            return;
        }
        p.paired = None;
        if phase == Phase::Ready {
            p.frame = (p.frame + 1) % p.style.idle.ticks;
            return;
        }
        if self.health == 0 {
            if p.action != Action::Down {
                p.knockout();
                p.frame += 1;
                p.step_response(Pad::default(), Vec3::X);
            }
            return;
        }
        // Common guard, punch, kick and fourth map to G, A, K and B.
        pad.buttons = (pad.buttons & 1) << 3 | (pad.buttons & 2) >> 1 | pad.buttons & 4 | (pad.buttons & 8) >> 2;
        let d = other.position.with_y(0.) - p.position;
        let direction = d.try_normalize().unwrap_or(Vec3::X);
        p.step_relative(pad, direction, (d.length() * 1000.) as u16, direction.dot(axis));
        p.sample_swing();
    }
    pub fn body(&self) -> Vec<Sweep> {
        if self.actor.airborne() || self.actor.downed() {
            return vec![];
        }
        let at = self.position() + Vec3::Y * 0.82;
        vec![Sweep { from: at, to: at, radius: 0.325 }]
    }
    pub fn free(&self) -> bool {
        matches!(self.actor.action, Action::Idle | Action::Advance | Action::Retreat | Action::Crouch | Action::Guard)
    }
    pub fn view(&self) -> View {
        let p = &self.actor;
        let pose = Pose::sample(p, true);
        let sweep = |mask| pose.as_ref().map_or_else(Vec::new, |now| now.volumes(p, self.previous.as_ref(), mask));
        let mut v = View {
            position: self.position(),
            forward: Vec3::new(p.yaw.sin(), 0., p.yaw.cos()),
            health: self.health,
            guard: matches!(p.action, Action::Guard | Action::Crouch),
            crouch: p.action == Action::Crouch,
            down: self.health == 0 || p.downed(),
            air: p.airborne(),
            attacking: matches!(p.action, Action::Strike(_)),
            hurt: sweep(None),
            head: self.matrices().get(3).map(|m| m.w_axis.truncate()),
            ..Default::default()
        };
        if let Action::Strike(i) = p.action {
            let a = &p.style.strikes[i];
            if p.landed || a.damage == 0 || p.frame > a.end {
                return v;
            }
            let damage = a.damage * 10000 / LIFE;
            let attack = Attack {
                name: self.motion(),
                damage,
                native_damage: a.damage,
                level: match a.level {
                    super::data::Level::High => Level::High,
                    super::data::Level::Low => Level::Low,
                    _ => Level::Mid,
                },
                knockdown: a.blow.knocks_down(false, p),
                counter_knockdown: a.blow.knocks_down(true, p),
                impulses: None,
                turn: None,
                limb: 0,
                kick: None,
                stun: 14,
                counter_stun: 18,
                rise: None,
                guard_stun: 5,
                counter_damage: damage,
                unblockable: false,
                volumes: if p.active().is_some() { sweep(Some(a.mask)) } else { vec![] },
            };
            if p.frame < a.start {
                v.windup = Some((attack, (a.start - p.frame) as u32));
            } else if !attack.volumes.is_empty() {
                v.attack = Some(attack);
            }
        }
        v
    }
    pub fn motion(&self) -> String {
        match self.actor.action {
            Action::Strike(i) => format!("sc2_{}_{}", self.actor.style.owner, self.actor.style.strikes[i].row),
            action => format!("sc2_{action:?}"),
        }
    }
    pub fn connected(&mut self, _: &Contact) {
        self.actor.landed = true;
    }
    pub fn hit(&mut self, h: &Contact, source: &View) {
        let away = (self.position() - source.position).with_y(0.).normalize_or_zero();
        self.shift(away * if h.blocked { 0.09 } else { 0.22 });
        if !h.blocked {
            self.health = (self.health - h.attack.damage).max(0);
            self.actor.foreign_hit(self.health == 0 || h.attack.knockdown || h.counter && h.attack.counter_knockdown);
        }
    }
    pub fn release(&mut self, v: &View) {
        self.pose(v.position, v.forward, false);
        self.health = v.health;
        self.actor.foreign_hit(v.down);
    }
}
