//! The walls (SLUS_200.71 0x2949E8, the motion task's after the skeletons): eight body points against the stage's
//! walls (crate::ground's 0x305E90), the way and depth of the deepest, the push off them (0x2A1B08: the skeleton's
//! nudge) and a fighter backing onto the foe near a wall (0x2A0EC8). Read op by op from the executable (doa2core RE.md
//! "Session 14").

use super::Ac;
use crate::commands::NONE;
use crate::ground::{Ground, Wall};
use crate::vmath::{atan2, cos16, sin16};

/// 0x52F730: the bones the body points hang on, 0x52F740 their offsets, 0x52F7C0 their flags (+0x52)
const POINT_BONES: [usize; 8] = [2, 1, 9, 3, 13, 7, 14, 8];
const POINT_AT: [[f32; 3]; 8] = [[0.0, -0.1, -0.1], [0.0, 0.3, 0.1], [-0.05, -0.1, -0.05], [0.05, -0.1, -0.05], [0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3]];
const POINT_FLAGS: [u8; 8] = [8, 4, 2, 1, 8, 8, 4, 4];

impl Ac<'_> {
    /// 0x2949E8: both players against the walls (not with [64E452]; with [64EF60] and not [64EF62] only +0x40 cleared).
    /// shortcut: the stages' own
    /// walls of 0x2BAA00 (holds against a wall with [64FBA0] 2 / 4, [64FBE0] with [64F108], the falls and danger zones
    /// of stages 1, 10, 12, 13, 15, 19, 20, 21, 30, 31, 33, 34, 37, 40 and those 0x2BAA00's first switch takes with
    /// [64FBB0]), the stage objects (0x306940, 0x2BCF00, 0x307D58: stages 1, 13, 15, 19, 34, 41, 42), the special walls
    /// of stages 8 / 12 (0x2BC970 / 0x2BC6D8), [4898F0] (0x23FC78) and 0x2B7CF8's danger zones (+0x63 2, +0x40 4) are
    /// not ported; port them with a trace that reaches a wall.
    pub(crate) fn walls(&mut self, g: &Ground) {
        if self.f.e452 != 0 {
            return;
        }
        if self.f.ef60 != 0 && self.f.ef62 == 0 {
            for s in &mut self.f.sides {
                s.b40 = 0;
            }
            return;
        }
        self.f.f0e2 = 0;
        for s in &mut self.f.sides {
            (s.sk.nudged, s.f0e8, s.f0f0, s.fbc8) = (0, 0, 0, 0);
        }
        let mut join = 0;
        for p in 0..2 {
            self.me(p).b40 = 0;
            let (me, foe) = (self.s(p), self.s(p ^ 1));
            if ((me.state == 0xA && foe.state == 4) || (me.state == 0xB && foe.state == 6)) && me.sc.f100 == 0 {
                join = 1;
            }
        }
        if join == 0 && (self.s(0).b3f == 1 || self.s(1).b3f == 1) {
            // 0x2B95D8
            join = if self.s(0).fbb0 == 1 || self.s(1).fbb0 == 1 { 0 } else { 2 };
        }
        let (mut ang, mut dist) = ([0u32; 2], [0.0f32; 2]);
        for p in 0..2 {
            self.me(p).fc88 = -1;
            if self.no_walls(p) {
                continue;
            }
            let (mut flags, mut acc, mut through) = (0u8, [0.0f32; 2], false);
            // 0x2BAA00's first case: held ([64FBA0] 2 / 4, [64FC10] 1, 0x2A00B8) and moving not away from the place
            // kept (0x5AE750), the wall it was thrown at ([64FC28], [64FC18]) at depth 0: [64FBC8] 1, the first point's
            // flag; kind 0x12 lets it through the points
            let s = self.s(p);
            if (s.fba0 == 2 || s.fba0 == 4) && s.fc10 == 1 && self.held_back(p) && !(s.vel[0] == 0.0 && s.vel[2] == 0.0) {
                let (dx, dz) = (s.x750[0] - s.pos[0], s.x750[2] - s.pos[2]);
                let kind = u32::from(s.fc28);
                if s.vel[0] * dx + s.vel[2] * dz <= 0.0 && kind >= 8 {
                    if kind == 0x12 {
                        through = true;
                    } else {
                        let m = self.me(p);
                        (m.f0f0, m.fbc8, m.f0e8) = (s.fc18.wrapping_sub(0x4000), 1, kind);
                        flags = POINT_FLAGS[0];
                    }
                    let met = self.wall_met(p, kind);
                    self.me(p).sk.nudged = i8::from(met);
                }
            }
            for k in 0..8 {
                let at = self.s(p).sk.bones[POINT_BONES[k]].point(POINT_AT[k]);
                let w = self.wall_at(g, at);
                if w.kind < 8 {
                    continue;
                }
                if through {
                    flags |= POINT_FLAGS[k];
                    continue;
                }
                if flags == 0 {
                    let m = self.me(p);
                    (m.f0e8, m.f0f0) = (w.kind, w.angle.wrapping_sub(0x4000));
                    let met = self.wall_met(p, w.kind);
                    self.me(p).sk.nudged = i8::from(met);
                }
                flags |= POINT_FLAGS[k];
                if dist[p] < w.dist {
                    (dist[p], ang[p]) = (w.dist, w.angle);
                }
                acc = [acc[0] + w.dist * sin16(w.angle as i32), acc[1] + w.dist * cos16(w.angle as i32)];
            }
            self.me(p).b52 = flags;
            if !through && self.s(p).sk.nudged != 0 {
                // 0x2BB840: held ([64FBA0] 2 / 4, [64FC10] 1, 0x2A00B8) and moving more than 0.2 ([64B58C]) deep, the
                // wall it was thrown at ([64FC28], [64FC18])
                let s = self.s(p);
                if (s.fba0 == 2 || s.fba0 == 4) && s.fc10 == 1 && self.held_back(p) && !(s.vel[0] == 0.0 && s.vel[2] == 0.0) && 0.2 < dist[p] && s.fc28 >= 8 {
                    let (kind, way) = (u32::from(s.fc28), s.fc18);
                    let m = self.me(p);
                    (m.f0e8, m.f0f0) = (kind, way.wrapping_sub(0x4000));
                    let met = self.wall_met(p, kind);
                    self.me(p).sk.nudged = i8::from(met);
                }
                ang[p] = atan2(acc[0], acc[1]).into();
            }
            let s = self.s(p);
            if (s.b40 == 1 || s.b40 == 4) && (0xA..=0xB).contains(&s.state) && !self.stage_holds(p) && s.b56 == 0 {
                let m = self.me(p);
                m.sc.f240 = m.sc.f240.wrapping_add(1);
                m.b56 = m.sc.f240;
            }
        }
        let [e0, e1] = [0, 1].map(|p| self.s(p).sk.nudged);
        if join == 1 || (join == 2 && (e0 == 1) != (e1 == 1)) {
            let v = ((e0 as u8) | (e1 as u8)) as i8;
            self.f.f0e2 = v;
            for s in &mut self.f.sides {
                s.sk.nudged = v;
            }
            let k = usize::from(dist[0] < dist[1]);
            (dist, ang) = ([dist[k]; 2], [ang[k]; 2]);
        }
        for p in 0..2 {
            self.backed(p, &mut dist[p], &mut ang[p], g);
        }
        for p in 0..2 {
            // 0x2A1B08: the push off the wall into the skeleton's nudge
            let off = !(0.0 < dist[p]) || self.no_walls(p);
            let (sn, cs) = (sin16(ang[p] as i32), cos16(ang[p] as i32));
            self.me(p).sk.nudge = if off { [0.0; 3] } else { [-sn * dist[p], 0.0, -cs * dist[p]] };
        }
        for p in 0..2 {
            self.zone_held(p);
        }
    }

    /// 0x2B7CF8's +0x40 4 (held by a wall 0xC / 0xD / 0x18): kept only for a blow into it ([64FBA0] 2 / 4, [64FC10] 1,
    /// [64FC40] 0, [64FC20] at most 3) on a stage whose walls hold (0x2BBDC0's list) and not in phase 4 for the side
    /// [64E4E4] or on stages 0xC / 0x29 then, the foe not held so nor [64FBB0]; stages 9, 2, 0xD, 0x14, 0x18, 0x25,
    /// 0x2A (5 with [64E32D] 1) keep it, 0xD / 0x2A (0x29 by its wall 0x18) but thrown (0xA / 0xB); else 1.
    /// shortcut: its +0x63 2 part (0x306940, 0x2BA4B0), 0x30BDC0 (stages 0x13 / 0x21 / 0x24) and 0x274CC0 (the stage
    /// below loaded in the other slot: always so in VERSUS) are not ported.
    fn zone_held(&mut self, p: usize) {
        let (st, e32d, s, foe) = (self.f.e2e0, self.f.e32d, self.s(p), self.s(p ^ 1));
        if s.b40 != 4 {
            return;
        }
        let thrown_only = matches!(st, 0xD | 0x2A) || st == 0x29 && s.f0e8 == 0x18;
        let keep = if thrown_only {
            !(0xA..=0xB).contains(&s.state)
        } else if matches!(st, 9 | 2 | 0x14 | 0x18 | 0x25) || st == 5 && e32d == 1 {
            true
        } else {
            let holds = matches!(st, 0xA..=0xC | 0xF | 1 | 0x22 | 0x10 | 0x1A | 0x23 | 8 | 0x15 | 0x28 | 0x29) || st == 0x13 && e32d == 0;
            let open = st == 0x13 && e32d == 0;
            holds
                && matches!(s.fba0, 2 | 4)
                && s.fc10 == 1
                && (s.fc40 == 0 || open)
                && (f64::from(s.fc20) <= 3.0 || open && s.fc40 != 0)
                && !(self.f.e4e1 == 4 && (usize::from(self.f.e4e4) == p || matches!(st, 0xC | 0x29)))
                && foe.b40 != 4
                && foe.fbb0 == 0
        };
        if !keep {
            self.me(p).b40 = 1;
        }
    }

    /// 0x2B8478: `p` meets a wall of `kind`; +0x40: 1 held by it (the hit walls 0xA..0xD, 0x10, 0x11, 0x14, 0x15,
    /// 0x18; 4 on 0xC / 0xD / 0x18), 2 stopped, 3 passing through (0x2B8340: [64FBB0] 1 unless [64E312] or kind 0x12;
    /// 0xE with [64FB80]); whether the wall pushes it off ([64F0E0]).
    fn wall_met(&mut self, p: usize, kind: u32) -> bool {
        let s = self.s(p);
        if kind != 0x12 && self.f.e312 == 0 && s.fbb0 == 1 {
            self.me(p).b40 = 3;
            return false;
        }
        // moves 0x202C / 0x2211..0x2213 down (+0x4B 2) facing the wall are held early on (0x5A7E30 / 0x5A7E50 / 0x5A7E68)
        if matches!(s.b2c, 0x202C | 0x2211..=0x2213) && kind != 0xE && !(0x16..=0x17).contains(&kind) && s.b4b == 2 && !self.bedc0(p, s.b1c.wrapping_sub(s.f0f0.wrapping_sub(0x8000)), 3) {
            let early = match s.b2c {
                0x202C => 0x44,
                0x2211 => 0x31,
                0x2213 => 0x1E,
                _ => 0,
            };
            if s.fac8 < early {
                self.me(p).b40 = 1;
                return true;
            }
        }
        if !matches!(kind, 0xA..=0xD | 0x10 | 0x11 | 0x14 | 0x15 | 0x18) {
            let through = kind == 0xE && self.wall_flags(p).0 == 1;
            self.me(p).b40 = if through { 3 } else { 2 };
            return !through;
        }
        if self.wall_flags(p).1 != 1 {
            self.me(p).b40 = 2;
            return true;
        }
        let s = self.s(p);
        let mut off = false;
        if s.fbc8 == 0 && self.held_back(p) && !(s.vel[0] == 0.0 && s.vel[2] == 0.0) {
            off = self.bedc0(p, s.fc18.wrapping_sub(s.f0f0.wrapping_add(0x4000)), 2);
            if !off {
                let (dx, dz) = (s.x750[0] - s.pos[0], s.x750[2] - s.pos[2]);
                off = 1.0 < (dx * dx + dz * dz).sqrt();
            }
        }
        self.me(p).b40 = if off {
            2
        } else if matches!(kind, 0xC | 0xD | 0x18) {
            4
        } else {
            1
        };
        true
    }

    /// 0x2B5358: [64FB80] (a wall of kind 0xE lets `p` through) and [64FB88] (a hit wall holds it): [64FBB0] 1; the
    /// foe getting up with [64FC60] 1 (0x2B9600); falling (9) with [64FC60] 1 and [64FB61] 0 (holding with [64FBA0] 2 /
    /// 4); thrown (0xA / 0xB) on its first frames, +0x4A 0, +0x4B 2 / 3 (holding by the record's byte 0xC, 0x2BFE00) or
    /// with [64FBE0] and [64F108] 1; none with [64FB90], [64E312], [64FC00], the copy's +0x4B 1, [64FB80] none with
    /// [64FBA0] 2 / 4, the foe's [64FBB0] or in [64E4E1] 4 the side [64E4E4] without [64FBB0].
    fn wall_flags(&mut self, p: usize) -> (u8, u8) {
        let s = self.s(p);
        let (mut a, mut b) = (u8::from(s.fbb0 == 1), 0);
        if s.fc60 == 1 && self.foe_rising(p) && self.f.e312 == 0 {
            a = 1;
        }
        if s.state == 9 && s.fb61 == 0 && s.fc60 == 1 {
            a = 1;
            if s.fba0 == 2 || s.fba0 == 4 {
                b = 1;
            }
        }
        if (0xA..=0xB).contains(&s.state) {
            if s.sc.f108 == 0 && s.sc.f100 == 1 && s.b4a == 0 && (2..=3).contains(&s.b4b) {
                a = 1;
                if self.thrown_byte(p, 0xC) == 1 {
                    b = 1;
                }
            }
            if s.fbe0 == 1 && s.sc.f108 == 1 {
                b = 1;
            }
        }
        if s.fb90 == 1 || s.was2.b4b == 1 || self.f.e312 == 1 || s.fc00 == 1 {
            (a, b) = (0, 0);
        }
        if s.fba0 == 2 || s.fba0 == 4 || self.s(p ^ 1).fbb0 != 0 || (self.f.e4e1 == 4 && usize::from(self.f.e4e4) == p && s.fbb0 == 0) {
            a = 0;
        }
        let m = self.me(p);
        (m.fb80, m.fb88) = (a, b);
        (a, b)
    }

    /// 0x2B8378: `p` skips the walls: with [64E312] 1 unless [64FBB0] 2, with [64FBD8], getting up from a wall (0xD on
    /// 0xC4 / 0xC5), on 0x35 in 1, with [64FC00] 1 on a foe out of 0xA / 0xB or whose [64F100] is 1, or under test 0x14.
    fn no_walls(&self, p: usize) -> bool {
        let (s, foe) = (self.s(p), self.s(p ^ 1));
        (self.f.e312 == 1 && s.fbb0 != 2)
            || s.fbd8 == 1
            || (s.state == 0xD && s.action.wrapping_sub(0xC4) < 2)
            || (s.state == 1 && s.action == 0x35)
            || (s.fc00 == 1 && (!(0xA..=0xB).contains(&foe.state) || foe.sc.f100 as i8 == 1))
            || self.test(p, 0x14)
    }

    /// 0x2BCA68: the wall at body point `at` (x, z; 0x305E90). shortcut: stages 8 / 12's own (0x2BC970 / 0x2BC6D8) are
    /// not ported.
    fn wall_at(&self, g: &Ground, at: [f32; 3]) -> Wall {
        g.wall(at[0], at[2])
    }

    /// 0x2B5A50 (the fight frame's after the hits): 0x2B5F48: per player held by a wall (+0x40 1 / 4) its wall reaction:
    /// +0x36 1 when the pelvis's y axis is below bone 2's height (0x531170 + 16p, 0x531B80 + 0x20p), +0x1C its way
    /// (from the place 0x531B80 to 0x531150), 0x2BEDC0 kind 1; with [64FBA0] 2 / 4 the reaction 0x2BA4F8 of kind 5
    /// after a blow into the wall ([64FC10] 1, [64FC40] set), 7 on a wall 0x2BBDC0 breaks, else 0; else by its move
    /// (0x2BA5C8); then (not with [64FBB0]) after the blow its side by [64FC40], its yaw to the wall and the place it
    /// met it (0x5AE750), else turned by [652E70]; [64FBD0] 0, [64FBA8] 1, [64FB90] 1. On +0x40 4 (walls 0xC / 0xD /
    /// 0x18) a blow on a danger zone's stage falls (`zone_hit`; stage 0x13 with [64E32D] 0 and [64FC40]: kind 5), no
    /// damage. shortcut: 0x2B5D00 (the raised floors, 0x2B9288 / 0x2B6860 / 0x2B6988), [64FBCA] / [64FBBA]
    /// (0x2B5AA8..), 0x2B4D68 and the stage objects (0x30A9A0, stages 13, 41, 42) are not ported.
    pub(crate) fn walled(&mut self, g: &Ground) {
        for p in 0..2 {
            let s = self.s(p);
            let st = self.f.e2e0;
            if !matches!(s.b40, 1 | 4) {
                continue;
            }
            if matches!(st, 0xD | 0x29 | 0x2A) && !(st == 0x29 && s.f0e8 != 0x18) && (0xA..=0xB).contains(&s.state) {
                continue;
            }
            let b36 = u8::from(!(0.0 <= s.sk.up[1] - s.place[0][1]));
            let pl = s.place[0];
            let mut way = u32::from(atan2(-(s.sk.fwd[2] - pl[2]), s.sk.fwd[0] - pl[0]));
            if b36 == 1 {
                way = (way + 0x8000) & 0xFFFF;
            }
            (self.me(p).b36, self.me(p).b1c) = (b36, way);
            self.bedc0(p, way.wrapping_sub(s.f0f0), 1);
            let blow = s.fc10 == 1 && s.fc40 != 0;
            let danger = matches!(s.fba0, 2 | 4);
            let thirteen = st == 0x13 && self.f.e32d == 0;
            // 0x2B61C4 / 0x2B6220
            let zone = s.b40 == 4
                && danger
                && !(thirteen && blow)
                && (matches!(st, 1 | 8 | 0xA..=0xC | 0xF | 0x10 | 0x15 | 0x1A | 0x22 | 0x23 | 0x28) || thirteen || st == 0x29 && s.f0e8 != 0x18);
            let a = if zone {
                self.zone_hit(p, g)
            } else if danger {
                self.wall_reaction(
                    p,
                    if blow {
                        5
                    } else if !self.breaks(s.fc28) {
                        7
                    } else {
                        0
                    },
                )
            } else if matches!(s.b2c, 0x202C | 0x2211 | 0x2213) {
                // 0x2BA5C8: by the move's frames [64FAC8 + 2p]
                let list: &[(u16, u16)] = match s.b2c {
                    0x202C => &[(0x44, 0x253), (0x33, 0x252), (0x2A, 0x251), (0x24, 0x253), (0x1C, 0x252), (1, 0x251)],
                    0x2211 => &[(0x31, 0x252), (0x2A, 0x251), (0x23, 0x253), (0x1D, 0x252), (1, 0x251)],
                    _ => &[(0x1E, 0x252), (0x15, 0x251), (0xD, 0x253), (7, 0x252), (1, 0x251)],
                };
                list.iter().find(|e| s.fac8 >= e.0).map_or(NONE, |e| e.1)
            } else {
                self.wall_reaction(p, if s.b2c == 0x2212 { 6 } else { 0 })
            };
            self.fall(a, p);
            let s = self.s(p);
            // 0x2B654C: on +0x40 4 the blow's damage by 0x5A7790's row [64E5A8] (always 2): [64FBA0] 4 0.16 x
            // [64FBD0] + 4, 2 10
            if s.b40 == 4 && !zone && !(thirteen && blow) {
                match s.fba0 {
                    4 => self.me(p).fce8 = (f32::from(s.fbd0) * f32::from_bits(0x3E23_F141) + 4.0) as i32 as u16,
                    2 => self.me(p).fce8 = 10,
                    _ => {}
                }
            }
            if s.fbb0 == 0 {
                let m = self.me(p);
                if matches!(s.fba0, 2 | 4) && s.fc10 == 1 {
                    match s.fc40 {
                        1 => m.b3a = 0,
                        2 => m.b3a = 1,
                        _ => {}
                    }
                    let behind = matches!(s.b45, 1 | 4 | 6 | 9 | 0xB);
                    m.b14 = if behind { s.fc18.wrapping_sub(0x4000) } else { s.fc18.wrapping_add(0x4000) };
                    (m.pos[0], m.pos[2]) = (s.x750[0], s.x750[2]);
                } else {
                    m.b14 = if s.x2e70 == 1 { s.f0f0.wrapping_add(0x8000) } else { s.f0f0 };
                }
                m.b1c = m.b14;
            }
            let m = self.me(p);
            if m.fba0 != 4 {
                m.fbd0 = 0;
            }
            (m.fba8, m.fb90) = (1, 1);
        }
    }

    /// 0x2B62DC: a blow into a danger zone's wall: [64FBB0] 1, the place it falls from (0x2BBFC0); its way +0x14 off
    /// the wall's (turned round unless hit from behind: +0x45 1 / 4 / 6 / 9 / 0xB), at most 0x1555 (0xAAA on stage
    /// 0xC) off [64F0F0], turned back; reaction kind 2 (1 on stages 0xB / 0xC, 8 on 0x29, those with [64FCA8] 1).
    /// shortcut: with [64FBE0] 1 +0x45 by the hold record [64FC48] (0x2BF360; 0x2BEF30 is not ported, so never 1
    /// here), and 0x2B5A50's slot set to `p` on stages 0xC / 0x29, are not ported.
    fn zone_hit(&mut self, p: usize, g: &Ground) -> u16 {
        let st = self.f.e2e0;
        self.me(p).fbb0 = 1;
        self.falls_from(p, g);
        let behind = matches!(self.s(p).b45, 1 | 4 | 6 | 9 | 0xB);
        let m = self.me(p);
        if m.fbe0 == 1 {
            m.b14 = m.fc18.wrapping_sub(0x4000);
        } else if !behind {
            m.b14 = m.b14.wrapping_add(0x8000);
        }
        let lim: i32 = if st == 0xC { 0xAAA } else { 0x1555 };
        let off = (m.b14.wrapping_sub(m.f0f0).wrapping_add(0x8000) & 0xFFFF) as i32 - 0x8000;
        if lim < off {
            m.b14 = m.f0f0.wrapping_add(lim as u32);
        } else if off < -lim {
            m.b14 = m.f0f0.wrapping_sub(lim as u32);
        }
        if !behind {
            m.b14 = m.b14.wrapping_add(0x8000);
        }
        if matches!(st, 0xB | 0xC | 0x29) {
            m.fca8 = 1;
        }
        self.wall_reaction(p, match st {
            0xB | 0xC => 1,
            0x29 => 8,
            _ => 2,
        })
    }

    /// 0x2BBFC0: the first side to fall ([64FBEA] -1) sets the place it falls from (0x5AE740): its place on its floor
    /// (0x2A02F0), moved to 0.5 off the nearest wall (0x307D18 = 0x306090 mode 3) when there is one; [64FBEA] = `p`.
    fn falls_from(&mut self, p: usize, g: &Ground) {
        if self.f.fbea != -1 {
            return;
        }
        let s = self.s(p);
        let mut at = [s.pos[0], self.floor(p, g), s.pos[2]];
        let w = g.nearest(at[0], at[2], 3);
        if w.kind >= 8 {
            let d = w.dist - 0.5;
            at[0] -= d * sin16(w.angle as i32);
            at[2] -= d * cos16(w.angle as i32);
        }
        (self.f.x740, self.f.fbea) = (at, p as i8);
    }

    /// 0x2BA4F8: the wall reaction of `kind` (0x5A7D30: front, behind, lifted front, lifted behind).
    fn wall_reaction(&self, p: usize, kind: usize) -> u16 {
        const WALL: [[u16; 4]; 9] = [
            [0x227, 0x228, 0x235, 0x236],
            [0x20E, 0x20F, 0x210, 0x211],
            [0x180, 0x181, 0x16A, 0x16B],
            [0x216, 0x217, 0x219, 0x21A],
            [0x218, 0x217, 0x219, 0x21A],
            [0x237, 0x238, 0x239, 0x23A],
            [0x251, 0x251, 0x252, 0x252],
            [0x24D, 0x24E, 0x24F, 0x250],
            [0x212, 0x213, 0x214, 0x215],
        ];
        let s = self.s(p);
        let behind = matches!(s.b45, 1 | 4 | 6 | 9 | 0xB);
        WALL.get(kind).map_or(NONE, |r| r[2 * usize::from(s.b36 == 1) + usize::from(behind)])
    }

    /// 0x2BBDC0: whether a wall of `kind` breaks on this stage (the walls 0xC / 0xD / 0x18 but on stages 0xC, 0x29,
    /// 0x13 and 0x15's 0xD where some stages keep them; 0x10 / 0x11 on stages 0xA / 0xB; never 0x14 / 0x15; all others).
    fn breaks(&self, kind: u8) -> bool {
        let st = self.f.e2e0;
        match kind {
            0xC | 0xD | 0x18 => {
                if matches!(st, 0x12 | 0x25) {
                    return false;
                }
                let kept = matches!(st, 0xA..=0xC | 0xF | 1 | 0x22 | 0x10 | 0x1A | 0x23 | 8 | 0x15 | 0x28 | 0x29) || st == 0x13 && self.f.e32d == 0;
                !kept || matches!(st, 0xC | 0x29 | 0x13) || st == 0x15 && kind == 0xD
            }
            0x10 | 0x11 => matches!(st, 0xA | 0xB),
            0x14 | 0x15 => false,
            _ => true,
        }
    }

    /// 0x2BD690: the stages whose walls hold a thrown fighter: 13 and 42, 41 with [64FC28] 0x18.
    fn stage_holds(&self, p: usize) -> bool {
        match self.f.e2e0 {
            0xD | 0x2A => true,
            0x29 => self.s(p).fc28 == 0x18,
            _ => false,
        }
    }

    /// 0x2A0EC8: `p` stepping (2 / 3) within 0.6 ([64B4E0]) of the foe (0.25 once against a wall), the foe not getting
    /// up (0x2C1658), [64FBB0] of the foe not 1, `p` not turned away (0x2C05E0): a wall a unit along its way (half
    /// width 0x2000, mode 1) behind the foe pushes it back by what is left of 0.6.
    fn backed(&mut self, p: usize, dist: &mut f32, ang: &mut u32, g: &Ground) {
        let (me, foe) = (self.s(p), self.s(p ^ 1));
        let (dx, dz) = (foe.pos[0] - me.pos[0], foe.pos[2] - me.pos[2]);
        let d = (dx * dx + dz * dz).sqrt();
        if !(d < 0.6) || !matches!(me.state, 2 | 3) || (me.sk.nudged != 0 && !(d < 0.25)) {
            return;
        }
        if foe.fbb0 == 1 || self.foe_rising(p) || self.turned(p) {
            return;
        }
        let w = g.ray((1.0, 0x2000, 0), foe.pos[0], foe.pos[2], self.yaw(p).wrapping_add(0x4000), 1);
        if w.kind >= 8 {
            (*ang, *dist) = (w.angle, 0.6 - d);
            self.me(p).sk.nudged = 1;
        }
    }
}
