//! Experimental crossover-v1 contract. World coordinates are metres, damage is in
//! basis points of full health. The match resolves both attacks from one snapshot.
//! Native command/motion drivers retain ownership of their fighter's animation.
use super::*;

pub use ok_pak_common::versus::*;

fn level(mask: u32) -> Level {
    if mask & posture::STAND_GUARD != 0 && mask & posture::CROUCH_GUARD != 0 {
        Level::SpecialLow
    } else if mask & posture::CROUCH_GUARD != 0 {
        Level::Low
    } else if mask & posture::CROUCHING == 0 {
        Level::High
    } else {
        Level::Mid
    }
}

impl Fight {
    pub fn crossover_grab(&self, body: &BodyVolumes) -> Option<Grab> {
        let f = &self.fighters[0];
        let m = f.current_move(&self.data);
        if m.damage_type != 1 || f.connected {
            return None;
        }
        let mut segments = f.attack_segments(&self.data);
        segments.extend(f.pair_segments(&self.data, &body.bones));
        (!segments.is_empty()).then(|| Grab { low: false, name: m.anim.clone(), volumes: segments.into_iter().map(|(from, to)| Sweep { from: from / 1000.0, to: to / 1000.0, radius: 0.0 }).collect() })
    }

    pub fn crossover_begin_throw(&mut self, other: &View) {
        let f = &mut self.fighters[1];
        let mut partner = Fighter::new(f.moveset.clone(), f.max_health, other.position.with_y(0.0) * 1000.0, other.forward.x.atan2(other.forward.z), 1);
        partner.floor = other.position.y * 1000.0;
        partner.health = ((i64::from(other.health) * i64::from(partner.max_health) + 9999) / 10000) as i32;
        partner.guard_input = true;
        partner.grabbed = Some(other.position * 1000.0);
        *f = partner;
        self.fighters[0].connected = true;
        self.fighters[0].opponent.unthrowable = false;
    }

    pub fn crossover_pair_recovered(&self) -> bool {
        self.fighters.iter().all(|f| !f.locked && !f.thrown && f.air.is_none() && f.current_move(&self.data).damage_type != 1)
    }

    pub fn crossover_release(&mut self, position: Vec3, facing: Vec3, health: i32, down: bool) {
        let f = &mut self.fighters[0];
        let mut released = Fighter::new(f.moveset.clone(), f.max_health, position.with_y(0.0) * 1000.0, facing.x.atan2(facing.z), f.side);
        released.floor = position.y * 1000.0;
        released.health = ((i64::from(health) * i64::from(released.max_health) + 9999) / 10000) as i32;
        if down {
            if let Some((index, _)) = self
                .data
                .common
                .moves
                .iter()
                .enumerate()
                .find(|(index, m)| m.posture.raw & posture::LYING != 0 && m.damage == 0 && released.resolve(m.next.alias).is_some_and(|c| c.bank == Bank::Common && c.index == *index))
            {
                released.play(Current { bank: Bank::Common, index });
            }
        }
        *f = released;
    }

    /// Advance only seat zero's native controller. The other game's fighter is
    /// observed through a value snapshot, never advanced as a second match.
    pub fn crossover_step(&mut self, pad: Pad, other: &View, anim: &dyn Animations) {
        self.frame += 1;
        self.hits.clear();
        let gd = self.data.clone();
        let f = &mut self.fighters[0];
        let before = f.root();
        // Several views can be requested within a tick (walls, grabs, hit
        // reactions). Only advancing the controller may change the start
        // of a Tag pair whose first bone is the previous-frame endpoint.
        let mut body = anim.volumes(f, &gd).unwrap_or_default();
        f.last_bones = std::mem::take(&mut body.bones);
        f.opponent = Opponent {
            root: other.position * 1000.0,
            position: other.position * 1000.0,
            yaw: other.forward.x.atan2(other.forward.z),
            posture: if other.down {
                posture::LYING
            } else if other.crouch {
                posture::CROUCHING
            } else {
                posture::STANDING
            },
            airborne: other.air,
            unthrowable: other.invulnerable || other.air,
            mask: if other.attacking { 0x17 } else { 0 },
            ..Default::default()
        };
        f.pair_dist = Some(before.distance(f.opponent.root) as i32);
        f.step(&gd, Pad { buttons: pad.buttons & !input::TAG, ..pad }, (other.position * 1000.0 - before).dot(self.screen_right) > 0.0, anim, &mut self.objects);
        f.push_back();
        let basis = f.root_yaw;
        f.track(&gd, Some([before, other.position * 1000.0]), false);
        if f.rebase_root || basis != f.root_yaw {
            f.root_motion(&gd, anim);
        }
        f.struck_last = false;
        (f.struck, f.whiffed, f.pushed, f.grabbed) = (false, false, false, None);

        // The other seat belongs to a different controller. Run just this
        // fighter's native object pool, once per tick, even when the referee
        // resamples a pose after separation, a wall correction or a hit.
        let struck = std::mem::take(&mut self.fighters[1].struck);
        self.objects.field = self.frame & 1 == 0;
        step_objects(&mut self.objects, &gd, &self.fighters[..1], &[&body], &[anim], &[struck], !gd.tag_moves);
        self.step_pending_objects();
    }

    /// A Tekken 4 arena (TTT fighters in Tekken 4, OpenKumite's own): seat zero's root kept off the walk grid's cells it
    /// moved into from `before`, on the floor under it, and a reaction against a wall played as Tekken 4's wall
    /// reaction (`struck`: the damage of a hit taken this frame), as [`Fight::step_with`] does both.
    /// shortcut: its walls break no breakable object; upgrade with the T4 fight's breaks.
    pub fn crossover_arena(&mut self, before: Vec3, struck: Option<i32>, anim: &dyn Animations) {
        if let Some(w) = self.walls.clone() {
            let f = &mut self.fighters[0];
            let now = f.root();
            if w.crosses_wall(before, now) {
                f.shift_on_stage(Vec3::new(before.x - now.x, 0.0, before.z - now.z));
            }
        }
        if let Some(floor) = self.floor.clone() {
            let f = &mut self.fighters[0];
            f.floor = floor.under(f.position + f.offset, f.floor);
        }
        if let Some(w) = self.walls.clone().filter(|w| !w.segments.is_empty()) {
            let frame = self.frame;
            self.fighters[0].t4_wall(&w, struck.is_some(), struck.unwrap_or(0), &|_| false, frame, &|n, f| anim.root(n, f, false, false));
        }
    }

    pub fn crossover_view(&self, body: &BodyVolumes) -> View {
        self.crossover_view_at(body, 0)
    }

    pub fn crossover_view_at(&self, body: &BodyVolumes, side: usize) -> View {
        let gd = &self.data;
        let f = &self.fighters[side];
        let m = f.current_move(gd).clone();
        let segments = self.strike_segments(side, body);
        let p = f.posture(gd);
        let crouched = usize::from(f.opponent.posture & posture::CROUCHING != 0);
        let reaction = |slot| gd.reactions.entries.get(m.reaction.index).and_then(|e| e.victims.get(slot)).and_then(|a| f.resolve(*a)).and_then(|c| f.moves(gd, c.bank).moves.get(c.index));
        let falls = |r: Option<&Move>| r.is_some_and(|r| r.bytes_18.jump_start != 0 || r.posture.raw & posture::LYING != 0);
        let lock = |slot| reaction(slot).map_or(12, |r| r.frames.max(1));
        let knockdown = falls(reaction(crouched));
        View {
            position: f.root() / 1000.0,
            forward: Vec3::new(f.yaw.sin(), 0.0, f.yaw.cos()),
            health: ((i64::from(f.health.max(0)) * 10000) / i64::from(f.max_health.max(1))) as i32,
            crouch: p & posture::CROUCHING != 0,
            guard: p & posture::GUARDS != 0,
            down: p & posture::LYING != 0 && f.air.is_none(),
            air: f.air.is_some() || f.airborne_flag(gd),
            attacking: m.damage > 0 && m.active[0] > 0 && f.frame <= m.active[1],
            invulnerable: f.invulnerable > 0,
            hurt: body.hurt.iter().map(|s| Sweep { from: s.centre / 1000.0, to: s.centre / 1000.0, radius: s.radius / 1000.0 }).collect(),
            attack: (!segments.is_empty() && m.damage_type != 1 && m.damage > 0).then(|| Attack {
                name: m.anim.clone(),
                // (the hit mask's low bits against the victim's posture, 0x800442A4: a lying one's too)
                level: if f.opponent.posture & posture::LYING != 0 && m.attack_mask.mask & posture::LYING != 0 { Level::Ground } else { level(m.attack_mask.mask) },
                damage: m.damage * 10000 / (f.max_health / ONE).max(1),
                native_damage: m.damage,
                impulses: None,
                // (its reaction entry's angle turns the push off straight away, as crossover_hit's: -angle about +Y)
                turn: gd.reactions.entries.get(m.reaction.index).map(|e| [-(e.params.first().copied().unwrap_or(0) as f32) * std::f32::consts::TAU / 65536.0; 3]),
                limb: m.attack.as_ref().and_then(|a| a.header_bytes.first()).copied().unwrap_or(0),
                stun: lock(crouched),
                knockdown,
                counter_knockdown: falls(reaction(2 + crouched)),
                rise: None,
                counter_stun: lock(2 + crouched),
                guard_stun: lock(10 + crouched),
                kick: None,
                counter_damage: m.damage * 10000 / (f.max_health / ONE).max(1) * 120 / 100,
                unblockable: m.attack_mask.mask & posture::GUARDS == 0,
                volumes: segments.into_iter().map(|(from, to)| Sweep { from: from / 1000.0, to: to / 1000.0, radius: 0.0 }).collect(),
            }),
            // the first push sphere is the head's
            head: body.push.first().map(|s| s.centre / 1000.0),
            windup: None,
        }
    }

    pub fn crossover_rebound(&mut self) {
        let f = &mut self.fighters[0];
        f.set_pushback(&self.data, None);
        if let Some(air) = &mut f.air {
            air.drift = 0.0;
            air.step = [0; 2];
        }
    }

    pub fn crossover_connected(&mut self, blocked: bool, counter: bool) {
        let f = &mut self.fighters[0];
        f.connected = true;
        f.landed = Some(!blocked);
        f.landed_counter = counter;
        // The native object runner consumes the opponent's hit flag on the
        // next tick. A foreign victim has no Tekken controller to set it.
        self.fighters[1].struck = !blocked;
    }

    /// Map an external strike to the closest native reaction family. This is an
    /// explicit crossover policy; no VF4 reaction identifier is a Tekken alias.
    pub fn crossover_hit(&mut self, hit: &Contact, attacker: Vec3) {
        let gd = &self.data;
        let f = &mut self.fighters[0];
        let crouch = f.posture(gd) & posture::CROUCHING != 0;
        let slot = if hit.blocked {
            10
        } else if hit.counter {
            2
        } else {
            0
        } + usize::from(crouch);
        let damage = (i64::from(hit.attack.damage) * i64::from(f.max_health) / 10000) as i32;
        if !hit.blocked {
            f.health = f.health.saturating_sub(damage).max(0);
        }
        let native_damage = damage / ONE;
        let candidate = gd
            .common
            .moves
            .iter()
            .filter(|m| m.damage > 0 && m.damage_type != 1 && level(m.attack_mask.mask) == hit.attack.level)
            .filter_map(|m| {
                let alias = *gd.reactions.entries.get(m.reaction.index)?.victims.get(slot)?;
                let to = f.resolve(alias)?;
                let reaction = f.moves(gd, to.bank).moves.get(to.index)?;
                let down = reaction.bytes_18.jump_start != 0 || reaction.posture.raw & posture::LYING != 0;
                Some(((m.damage - native_damage).abs() + if down != hit.attack.knockdown && !hit.blocked { 1000 } else { 0 }, alias, to, m.reaction.index, m.hitstop))
            })
            .min_by_key(|c| c.0);
        let airborne = f.air.is_some() || f.airborne_flag(gd);
        if let Some((_, alias, to, reaction, hitstop)) = candidate {
            f.start_reaction(to, alias);
            f.new_motion = true;
            f.freeze = if f.health == 0 { 1 } else { hitstop.max(1) };
            f.held = f.health != 0 && hitstop > 0;
            let entry = &gd.reactions.entries[reaction];
            let curve = entry
                .params
                .get(if hit.blocked {
                    6
                } else if hit.counter {
                    3
                } else {
                    1
                })
                .copied()
                .unwrap_or(-1);
            // (a foreign blow's own push turn, when its game gives one, not the stand-in move's)
            let own = |t: [f32; 3]| -t.get(if hit.blocked { 2 } else { usize::from(hit.counter) }).copied().unwrap_or(0.0);
            let angle = hit.attack.turn.map_or(entry.params.first().copied().unwrap_or(0) as f32 * std::f32::consts::TAU / 65536.0, own);
            let away = (f.root() - attacker * 1000.0).with_y(0.0).normalize_or_zero();
            let direction = glam::Vec2::from_angle(angle).rotate(glam::Vec2::new(away.x, away.z));
            let push = gd.reactions.pushback_curves.entries.iter().find(|c| c.index as i32 == curve).map(|curve| Pushback { curve: curve.clone(), frame: 0, direction, tag: None });
            f.set_pushback(gd, push);
            if hit.blocked || hit.counter {
                f.mode = 7;
            }
        }
        if f.health == 0 {
            let alias = f.moveset.fixed.ko_collapse;
            if let Some(to) = f.resolve(alias) {
                f.start_reaction(to, alias);
            }
        }
        f.invulnerable = 4;
        f.hit_flash = if hit.blocked { 0 } else { 8 };
        if !hit.blocked {
            f.stun = (native_damage.unsigned_abs() + f.stun / 2).min(0x42);
            f.stun_timer = 0;
        }
        f.struck_in_move = true;
        f.struck_last = true;
        f.reacting = true;
        f.crossover_impact = Impact::from_hit(hit);
        // Air hits use Tekken's own pop/landing controller and gravity.
        if airborne && !hit.blocked && f.health > 0 {
            let gd = self.data.clone();
            let strike_down = hit.attack.volumes.first().map_or(0.0, |s| (s.from.y - s.to.y) * 1000.0);
            self.fighters[1].position = attacker * 1000.0;
            self.fighters[1].floor = 0.0;
            self.fighters[1].offset = Vec3::ZERO;
            self.juggle_hit(&gd, AirHit { victim: 0, attacker: 1, damage: native_damage, quadrant: 0, strike_down, angle: 0 });
        }
    }
}
