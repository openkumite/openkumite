//! The action state machines (SLUS_200.71 0x2C8BB0, the fight frame's after the hits): per player by its state +0x33
//! the handler that takes the next action +0x30 the input step picked, or ends the move (0x2CE1C8: the action it
//! ends in), and sets an action (0x2BF750: the action, its state, "a move starts"); then the move start 0x2CE0F8.
//! Read op by op from the executable (doa2core RE.md "The action state machines"); `bNN` / `fNNN` / `xNNNN` fields
//! are commands::Side's.

use crate::chooser::{Common, Fighter};
use crate::commands::{Fight, Side, NONE};

pub(crate) struct Ac<'a> {
    pub(crate) f: &'a mut Fight,
    pub(crate) d: [&'a Fighter; 2],
    pub(crate) c: &'a Common,
}

/// 0x2C8BB0: a frame of both players' state machines (fighter tables `d` by bin slot, = side in a 1v1).
pub fn frame(f: &mut Fight, d: [&Fighter; 2], c: &Common) {
    let mut a = Ac { f, d, c };
    a.f.x2eb2 = 0;
    // shortcut: 0x2C4078 (tag-ins, [64FC00] 1 / 2) and 0x2BFCA8 (0x2BA150 turning both around a hold's middle) are
    // not ported; they do nothing in a 1v1 outside holds; port with tag / holds
    for s in a.f.sides.iter_mut().filter(|s| s.fc00 != 0) {
        s.next = NONE;
    }
    for p in 0..2 {
        let s = a.f.sides[p];
        if (10..=11).contains(&s.state) && s.fc10 != 0 {
            a.frames_of(s.action, p ^ 1);
        }
    }
    for p in 0..2 {
        a.f.sides[p].fbf0 = 0;
        let s = a.f.sides[p];
        // shortcut: +0x30 0xC3 runs 0x2C2FC8 (tag) and [64FBB0] 0x2BC250; port with tag
        if s.next == 0xC3 || s.fbb0 != 0 {
            continue;
        }
        match s.state {
            0 => a.neutral(p),
            1 | 2 => a.stepping(p),
            3 => a.moving(p),
            8 | 9 => a.hit(p),
            12 => a.down(p),
            // shortcut: 4 / 6 / 10 / 11 (holds, throws: 0x2C9B48), 7 (guard: 0x2CA140), 14 (0x2CA978) are not ported
            4 | 6 | 7 | 10 | 11 | 14 => {}
            _ => a.other(p),
        }
        if a.f.x2eb2 == 1 {
            break;
        }
    }
    for p in 0..2 {
        a.combo_watch(p);
    }
    // shortcut: [64EF5C] runs 0x2C6B50 per side (not in VERSUS); port with the modes that set it
}

impl Ac<'_> {
    fn me(&mut self, p: usize) -> &mut Side {
        &mut self.f.sides[p]
    }
    fn s(&self, p: usize) -> Side {
        self.f.sides[p]
    }
    /// The fighter tables of bin slot `slot` (= its side in a 1v1).
    fn bin(&self, slot: usize) -> &Fighter {
        self.d[slot & 1]
    }
    /// The bin of player `p`'s action records: the foe's when `p` is thrown (+0x32 == 1).
    fn own_or_thrower(&self, p: usize) -> usize {
        if self.s(p).b32 == 1 {
            p ^ 1
        } else {
            p
        }
    }
    fn record(&self, bin: usize, a: u16) -> [u16; 7] {
        self.bin(bin).actions.get(usize::from(a)).copied().unwrap_or_default()
    }
    /// 0x2BDA40: the state of action `a` for player `p` (byte 3 of its record).
    fn state_of(&self, a: u16, p: usize) -> u8 {
        self.record(self.own_or_thrower(p), a)[2] as u8
    }
    /// 0x2BD998: the state of `p`'s action.
    fn state_now(&self, p: usize) -> u8 {
        self.state_of(self.s(p).action, p)
    }
    /// 0x2BD8F0: the attack record index of `p`'s action (byte 4).
    fn attack(&self, p: usize) -> u8 {
        self.record(self.own_or_thrower(p), self.s(p).action)[3] as u8
    }
    /// 0x2C0490 / 0x2C3688: the 16-byte record of action `a` (the executable's for 0x1E..0x25C, else bin `bin`'s [8]).
    fn record16(&self, bin: usize, a: u16) -> [u8; 16] {
        if (0x1E..0x25D).contains(&a) {
            return self.c.fight.actions.get(usize::from(a - 0x1E)).copied().unwrap_or_default();
        }
        let i = if a >= 0x25D { a - 0x23F } else { a };
        self.bin(bin).actions_b.get(usize::from(i)).copied().unwrap_or_default()
    }
    /// 0x2BD9F8 / 0x2BD950: the 16-byte record of `p`'s action (the thrower's when thrown).
    fn record16_now(&self, p: usize) -> [u8; 16] {
        self.record16(self.own_or_thrower(p), self.s(p).action)
    }
    /// 0x2C07F8: the frame data of action `a` in `p`'s bin into [64E510..].
    pub(crate) fn frames_of(&mut self, a: u16, p: usize) {
        self.f.e51 = self.bin(p).frames.get(usize::from(a)).copied().unwrap_or_default();
    }

    /// 0x2BDED8: test `kind` of player `p` against the executable's lists (0x2BE1C8: character, state, action).
    fn test(&self, p: usize, kind: usize) -> bool {
        let (me, foe) = (self.s(p), self.s(p ^ 1));
        let listed = |k: usize, chr: &Side, of: &Side| self.c.fight.state_tests.get(k).is_some_and(|l| l.iter().any(|&(c, st, a)| (c == 0xFF || c == chr.chr) && st == of.state && a == of.action));
        match kind {
            0 => listed(0, &foe, &foe) || self.foe_rising(p),
            1 => listed(1, &me, &foe),
            2 => listed(2, &me, &me) || me.state == 7 || (me.state == 0 && (0x15..0x2D).contains(&me.action)),
            3 => listed(3, &me, &me) || me.x2ea0 == 1,
            5 => {
                listed(5, &me, &me)
                    || (me.state == 3 && (0x8A..0x90).contains(&me.action))
                    || (me.state == 0xD && me.action.wrapping_sub(0x12) < 2)
                    || (me.state == 5 && me.action.wrapping_sub(0x74) < 2)
            }
            7 | 11 | 14 | 15 | 16 | 18 => listed(kind, &foe, &me),
            4 | 6 | 8 | 9 | 10 | 12 | 17 | 20 | 21 | 22 => listed(kind, &me, &me),
            _ => false,
        }
    }
    /// 0x2C1658: the foe is in state 0xD on action 0xB1..0xBA (or Kasumi's 0x18B / 0x18C).
    fn foe_rising(&self, p: usize) -> bool {
        let foe = self.s(p ^ 1);
        foe.state == 0xD && (foe.action.wrapping_sub(0xB1) < 10 || (foe.chr == 5 && foe.action.wrapping_sub(0x18B) < 2))
    }
    /// 0x2C05E0 (0x2BEDC0 kind 1): `p` turned away from the camera's way ([652E70 + p]; [652E78 + p] = 0).
    fn turned(&mut self, p: usize) -> bool {
        let yaw = self.s(p).b1c.wrapping_sub(if p == 0 { 0 } else { 0x8000 }).wrapping_sub(u32::from(self.f.e460));
        let t = (yaw.wrapping_add(0x4000) & 0xFFFF) > 0x8000;
        let m = self.me(p);
        (m.x2e78, m.x2e70) = (0, u8::from(t));
        t
    }
    /// 0x2C0B50: `p` in state 2 / 3 / 0xE on an action of its character's list 0x5A81D0 with the fighters closer than
    /// its distance (the first when `near`, else the second).
    fn close(&mut self, p: usize, near: bool) -> bool {
        let s = self.s(p);
        if !((2..=3).contains(&s.state) || s.state == 0xE) {
            return false;
        }
        let c = self.c;
        let mut hit = false;
        for &(a, d1, d0) in c.fight.near.get(usize::from(s.chr)).into_iter().flatten().take(21) {
            if s.action == a {
                self.turned(p ^ 1);
                if self.f.e45c <= if near { d1 } else { d0 } {
                    hit = true;
                }
            }
        }
        hit
    }

    /// 0x2BF750: player `p` takes action `a` (+0x3B = `b3b`), its state from its record; "a move starts" (+0x3C).
    fn set_action(&mut self, a: u16, p: usize, b3b: u8) {
        let s = self.s(p);
        if s.was.b3b != 1 && s.fb68 < 3 && self.test(p, 5) {
            self.me(p).b14 = if s.was.state == 1 && s.was.action == 0x32 { s.was.b1c & 0xFFFF } else { s.was.b14.wrapping_sub(0x8000) & 0xFFFF };
        }
        let m = self.me(p);
        (m.b3b, m.action, m.next, m.b32) = (b3b, a, NONE, 0);
        let st = self.state_now(p);
        let m = self.me(p);
        (m.state, m.b3c) = (st, 1);
        if self.close(p, true) {
            self.me(p).fb08 = 1;
        }
    }

    /// 0x2C35F0: the move-end table's index of `p`'s action (byte 2 of its record: the 16-byte one in states 7..9 / 15).
    pub(crate) fn end_index(&self, p: usize) -> u8 {
        let s = self.s(p);
        let slot = usize::from(if s.b32 == 1 { s.fbf8 } else { s.b61 });
        if (7..=9).contains(&s.state) || s.state == 15 {
            self.record16(slot, s.action)[2]
        } else {
            self.record(slot, s.action)[1] as u8
        }
    }
    /// 0x2BDAD0: the action `p`'s move ends in (0x5B1A18 by the record's index; neutral 0 / crouch 0xA turn to the
    /// guards 0xC6 / 0xC7 while F is held); returns the table's other half.
    fn after_move(&mut self, p: usize) -> u16 {
        let mut i = self.end_index(p);
        if self.s(p).fca0 == 1 {
            if let Some(&(_, to)) = self.c.fight.move_end_remap.iter().find(|r| r.0 == i) {
                i = to;
            }
        }
        // shortcut: entries past 251 are game state, not the table; none seen
        let (ret, a) = self.c.fight.move_ends.get(usize::from(i)).copied().unwrap_or_default();
        self.me(p).action = a;
        if i == 0x49 && self.down_held(p) {
            self.me(p).action = 0xA;
        }
        if self.s(p).action == 0 && self.f_held(p) && self.s(p).x2e80 == 0 {
            self.me(p).action = 0xC6;
        } else if self.s(p).action == 0xA && self.f_held(p) && self.s(p).x2e80 == 0 {
            self.me(p).action = 0xC7;
        }
        if i == 0xAA {
            let fa70 = self.f.fa70;
            let m = self.me(p);
            if m.fa80 >= fa70 && m.chr == 0x11 {
                m.action = 0x11B;
            }
            m.fa80 = m.fa80.wrapping_add(1);
        } else {
            self.me(p).fa80 = 0;
        }
        ret
    }
    /// 0x203910: a human's down was held within the last 15 frames ([64DB98] = 1).
    fn down_held(&mut self, p: usize) -> bool {
        let s = self.s(p);
        if s.health == 0 || s.next != NONE {
            return false;
        }
        // shortcut: the CPU's / demo's side (+0 == 0, [64EF60], [64DB90]: 0x372FC0, 0x3B8288) is not ported
        if s.b0 == 0 || self.f.ef60 != 0 || self.f.db90 != 0 {
            return false;
        }
        let r = &s.ring;
        let (mut i, mut n) = (i32::from(r.newest), 0u32);
        loop {
            let e = r.at[(i & 15) as usize];
            if e.held & 0x10 != 0 {
                self.me(p).gb98 = 1;
                return true;
            }
            i -= 1;
            if i < 0 {
                i = 15;
            }
            n += u32::from(e.frames);
            if n >= 15 {
                return false;
            }
        }
    }
    /// 0x203AE0: a human holds F in the fight (newest ring entry).
    fn f_held(&self, p: usize) -> bool {
        let s = self.s(p);
        s.health != 0 && self.f.e4e1 == 1 && self.f.ef60 == 0 && self.f.db90 == 0 && s.b0 != 0 && s.ring.at[usize::from(s.ring.newest & 15)].held & 1 != 0
    }
    /// 0x2C12F0: where `p` faces against the camera's way: 0 / 1 / 2 / 3 by quarter (0 / 1 swapped when +0x35 == 1).
    fn facing_quarter(&self, p: usize) -> u8 {
        let s = self.s(p);
        let cam = if p == 0 { u32::from(self.f.e460).wrapping_sub(0x8000) & 0xFFFF } else { u32::from(self.f.e460) };
        let a = cam.wrapping_sub(s.b14) & 0xFFFF;
        let mut q = if a.wrapping_sub(0x238F) < 0x38E2 {
            2
        } else if a.wrapping_sub(0x5C71) < 0x471E {
            1
        } else if 0x38E1 < a.wrapping_add(0xFFFF_5C71) {
            0
        } else {
            3
        };
        if s.b35 == 1 && q < 2 {
            q ^= 1;
        }
        q
    }

    /// 0x2CE1C8: `p`'s move ends: the action it ends in (the attack's 0x1C when it hit, else 0x2BDAD0's), its state.
    fn move_end(&mut self, p: usize) {
        let m = self.me(p);
        (m.fbf0, m.b3b) = (1, 0);
        // shortcut: [64FC10] with states 10 / 11 stores 0x2CDED8 into [64FBD0] (holds); port with holds
        let s = self.s(p);
        let mut to = NONE;
        if (2..=3).contains(&s.state) && s.fae8 == 1 {
            let atk = self.bin(p).attacks.get(usize::from(self.attack(p))).map_or(NONE, |r| r.r1c);
            to = atk;
            if s.chr == 2 && atk == 0xDF {
                if self.turned(p) {
                    to = 0x12;
                } else if self.s(p ^ 1).fbb8 == 1 && self.s(p ^ 1).health != 0 {
                    to = NONE;
                }
            }
        }
        if to != NONE {
            self.set_action(to, p, 0);
        } else {
            let r = self.after_move(p);
            self.me(p).b32 = 0;
            let st = if r == 0 { self.state_now(p) } else { self.record16_now(p)[3] };
            let m = self.me(p);
            (m.state, m.next, m.b3c, m.b3b) = (st, NONE, 1, 0);
        }
        if self.s(p).state == 0xC {
            let q = self.facing_quarter_after_b35(p);
            self.me(p).b37 = q;
        }
        if self.s(p).state == 9 {
            let who = if self.s(p).action < 0x25D { p } else { p ^ 1 };
            let r = self.record16(who, self.s(p).action)[0xC];
            // shortcut: with [64FC10] == 1 (holds) the fall turns along 0x28D210 (atan2); port with holds
            self.me(p).b46 = u8::from(r != 0xFF);
        }
    }
    /// +0x35 = (action == 0x69), then +0x37 = 0x2C12F0 (on entering the down state).
    fn facing_quarter_after_b35(&mut self, p: usize) -> u8 {
        let b35 = u8::from(self.s(p).action == 0x69);
        self.me(p).b35 = b35;
        self.facing_quarter(p)
    }

    /// 0x2C8D70 (state 0): take the next action, its stance details by its state; else return to stance.
    fn neutral(&mut self, p: usize) {
        let s = self.s(p);
        if s.b3b == 2 {
            if s.next != NONE {
                self.set_action(s.next, p, 3);
            }
            return;
        }
        if s.next == NONE {
            return self.neutral_idle(p);
        }
        let mode = self.state_of(s.next, p);
        let mut skip = false;
        if (1..=2).contains(&mode) {
            let m = self.me(p);
            m.b42 = 0;
            m.b43 = if m.chr == 0x11 { 1 } else { 2 };
            m.b44 = match m.next {
                0x38 | 0x94 | 0x95 => 2,
                0x30 | 0x90 | 0x91 => 0,
                _ => 1,
            };
        } else if mode == 0xE {
            self.me(p).b42 = 0;
            self.me(p).x2eb8 = 0;
            self.turn_to_camera(p);
        } else if mode == 0xD && s.chr == 9 && s.next == 0xE0 && self.s(p ^ 1).chr == 1 {
            self.me(p).next = 0xE1;
        }
        let s = self.s(p);
        if mode != 0 {
            if !(s.chr == 7 && (s.action == 0xE6 || s.action == 0xE8) && (s.next.wrapping_sub(0xEB) < 2 || s.next == 0xF1)) {
                self.set_action(s.next, p, 0);
            }
            return self.neutral_end(p);
        }
        if s.action == s.next && s.state == 0 && (s.b48 == 0 || !self.test(p, 4)) {
            skip = true;
        }
        if !skip && s.state == 0 && (s.action == 4 || s.action == 0x11) && s.b48 == 0 && (s.next == 4 || s.next == 0x11) {
            skip = true;
        }
        if skip {
            return self.neutral_end(p);
        }
        if s.state != 0 {
            self.me(p).action = if s.b34 == 0 { 0 } else { 0xA };
        }
        let mut go = self.may_change(p);
        let s = self.s(p);
        if s.chr == 0xD && s.action == 0xE2 && s.next == 0xE7 {
            go = false;
        }
        if s.chr == 7 {
            match s.action {
                0xE6 | 0xE8 if s.next.wrapping_sub(0xE9) < 2 => go = false,
                0xED if s.next == 0xF2 => go = false,
                0xEE if s.next == 0xE9 => go = false,
                0xEF if s.next == 0xEA => go = false,
                _ => {}
            }
        }
        if !go {
            return self.neutral_end(p);
        }
        // standing guard / crouch pairs: 0xA..0xC from 7..9 only, else 7..9; 1 / 2 out of a guard become 0xE / 0xF
        let guarded = |a: u16| a.wrapping_sub(7) < 10 || a == 0xC7 || a == 0xC9;
        let (a, n) = (s.action, s.next);
        match n {
            0xA..=0xC => {
                let from = n - 3;
                if a != from && a.wrapping_sub(0xA) >= 3 && !matches!(a, 0x10 | 0xC7 | 0xC9) {
                    self.me(p).next = from;
                }
            }
            1 if a != 0xE && guarded(a) => self.me(p).next = 0xE,
            2 if a != 0xF && guarded(a) => self.me(p).next = 0xF,
            _ => {}
        }
        let s = self.s(p);
        if s.b34 == 0 && s.next == 0xC7 {
            self.rush_speed(p);
        }
        let n = self.s(p).next;
        self.set_action(n, p, 0);
        if self.close(p, true) {
            self.me(p).fb08 = 1;
        }
        self.neutral_end(p)
    }
    /// 0x2C9000..0x2C91F8: whether the stance action may change to the next (the walk / step actions 3..0x11 keep
    /// going into their own continuations).
    fn may_change(&mut self, p: usize) -> bool {
        let s = self.s(p);
        let n = s.next;
        match s.action {
            3 => !(n == 1 || n == 0x14),
            4 | 15 => n != 2,
            5 => {
                if n == 1 || n == 0x14 {
                    let dist = self.f.e45c;
                    if (s.b3f == 1 && !self.turned(p)) || (5.0 <= dist && self.turned(p)) {
                        self.me(p).next = 6;
                        true
                    } else {
                        false
                    }
                } else {
                    true
                }
            }
            6 => !(n == 1 || n == 0x14 || n == 3),
            7..=9 => {
                if n == s.action + 3 {
                    self.rush_speed(p);
                    false
                } else {
                    true
                }
            }
            14 => !(n == 1 || n == 0x14),
            16 => !matches!(n, 0xB | 1 | 0x14 | 0xA),
            17 => !matches!(n, 0xC | 2 | 0xA),
            _ => true,
        }
    }
    /// +0x10 = 2.0 when the foe steps (state 2 / 3) with +0x4E below 2.
    fn rush_speed(&mut self, p: usize) {
        let foe = self.s(p ^ 1);
        if (2..=3).contains(&foe.state) && foe.b4e < 2 {
            self.me(p).f10 = 2.0;
        }
    }
    /// An action of state 0xE whose attack's bin [4] byte 1 is 1 turns to the camera's way.
    fn turn_to_camera(&mut self, p: usize) {
        let a = usize::from(self.attack(p));
        if self.bin(p).attack_turns.get(a) == Some(&1) {
            let cam = u32::from(self.f.e460);
            self.me(p).b14 = if p == 0 { cam } else { cam.wrapping_sub(0x8000) & 0xFFFF };
        }
    }
    /// 0x2C948C: a move whose +0x3B is 1 ends; the next action is used up.
    fn neutral_end(&mut self, p: usize) {
        if self.s(p).b3b == 1 {
            self.move_end(p);
        }
        self.me(p).next = NONE;
    }
    /// 0x2C94AC: state 0 without a next action: back to the stance (0 / crouch 0xA), the walks end.
    fn neutral_idle(&mut self, p: usize) {
        let s = self.s(p);
        if s.state != 0 {
            self.me(p).action = if s.b34 == 0 { 0 } else { 0xA };
        }
        if s.b3b == 1 {
            return self.move_end(p);
        }
        let a = self.s(p).action;
        if a == 0 || a == 6 || self.test(p, 4) {
            return;
        }
        if s.chr == 0xD && a == 0xE7 {
            return self.set_action(0, p, 0);
        }
        if s.chr == 7 {
            if a == 0xF2 {
                return self.set_action(0, p, 0);
            }
            if a.wrapping_sub(0xE9) < 2 {
                return self.set_action(0xE4, p, 0);
            }
        }
        if a.wrapping_sub(0xD) < 3 {
            return;
        }
        if a == 0xC7 {
            // shortcut: 0x29B3E0 (then +0x10 = 2.0 by the foe's step) is not ported; port with the motions
            return;
        }
        if a >= 0x15 {
            return;
        }
        let n = if a == 5 {
            6
        } else if a.wrapping_sub(7) < 10 {
            0xD
        } else {
            0
        };
        self.me(p).next = n;
        self.set_action(n, p, 0);
    }

    /// 0x2C9700 (states 1 / 2: steps, dashes).
    fn stepping(&mut self, p: usize) {
        let s = self.s(p);
        if s.b3b == 1 {
            return self.move_end(p);
        }
        if s.state == 2 && s.b3b == 2 {
            if s.next != NONE {
                self.set_action(s.next, p, 3);
            }
            return;
        }
        if s.b42 == 3 {
            if s.action.wrapping_sub(0x30) < 9 {
                let m = self.me(p);
                if (m.chr == 4 && (m.next == 0xEE || m.next == 0x12A)) || (m.chr == 0x11 && m.next.wrapping_sub(0x104) < 3) {
                    m.next = NONE;
                }
                let s = self.s(p);
                if s.action == 0x35 || s.next == NONE {
                    return self.move_end(p);
                }
                return self.set_action(s.next, p, 0);
            }
            if s.action.wrapping_sub(0x96) < 4 {
                self.move_end(p);
            }
            return;
        }
        if s.state != 1 || s.next == NONE || s.action == 0x35 {
            return;
        }
        if s.b42 == 0 {
            if s.next.wrapping_sub(0x96) < 4 {
                return;
            }
            if s.action == 0x31 {
                match s.next {
                    0x30 => self.me(p).b44 = 0,
                    0x38 => self.me(p).b44 = 2,
                    _ => {}
                }
            }
            self.set_action(s.next, p, 0);
            if self.s(p).state == 0xE {
                self.me(p).x2eb8 = 0;
                self.turn_to_camera(p);
            }
            return;
        }
        if self.state_of(s.next, p) == 2 {
            if s.chr == 0x11 && s.next.wrapping_sub(0x104) < 3 {
                if s.b3b == 2 {
                    self.set_action(s.next, p, 3);
                }
                return;
            }
            // shortcut: Ryu's 0xEE / 0x12A run 0x2BBB18 (not ported); port with it
            if s.chr == 4 && (s.next == 0xEE || s.next == 0x12A) {
                return;
            }
            if u32::from(s.next).wrapping_sub(0x9A) < 6 {
                return;
            }
            return self.set_action(s.next, p, 0);
        }
        if s.next.wrapping_sub(0x15) < 0x1B || s.next.wrapping_sub(0x6C) < 6 {
            self.set_action(s.next, p, 0);
        }
        // shortcut: else 0x2BBB18 (not ported); port with it
    }

    /// 0x2C9AF0 (state 3: a move): +0x3B 1 ends it, 2 takes the next action at once.
    fn moving(&mut self, p: usize) {
        let s = self.s(p);
        if s.b3b == 1 {
            self.move_end(p);
        } else if s.b3b == 2 && s.next != NONE {
            self.set_action(s.next, p, 3);
        }
    }

    /// 0x2CAC50 (state 12: down): a next action is taken unless the foe is tagging in; else +0x35 / +0x37.
    fn down(&mut self, p: usize) {
        let s = self.s(p);
        if s.next != NONE && self.s(p ^ 1).fc00 == 0 {
            self.set_action(s.next, p, 0);
            self.me(p).fb78 = 1;
            return;
        }
        let q = self.facing_quarter_after_b35(p);
        self.me(p).b37 = q;
    }

    /// 0x2CACF8 (the other states).
    fn other(&mut self, p: usize) {
        let s = self.s(p);
        // shortcut: state 0xD actions 0xC4 / 0xC5 ending (+0x3B 1, or [64FAC8] >= 0x23 with +0x3C 0) run 0x2853E8 and
        // 0x2C31C0 (a side's reset); port with the round flow
        if s.b3b == 1 && !self.rising_again(p) {
            self.me(p).fb58 = 0;
            self.move_end(p);
        }
        let s = self.s(p);
        if s.next == NONE {
            return;
        }
        if s.b3b == 2 {
            self.set_action(s.next, p, 3);
        } else if s.state == 5 {
            self.set_action(s.next, p, 0);
        }
    }
    /// 0x2C76E8: state 0xD with [64FCF0] set on the action [64FD00].
    fn rising_again(&self, p: usize) -> bool {
        let s = self.s(p);
        s.state == 0xD && s.fcf0 == 1 && s.action == s.fd00
    }

    /// 0x2CA318 (states 8 / 9: hit, falling): the next action after a hit, the fall's end, the reaction's speed.
    fn hit(&mut self, p: usize) {
        let foe = p ^ 1;
        let s = self.s(p);
        let mut handled = false;
        if s.action.wrapping_sub(0x23B) < 2 && s.health != 0 && s.fac8 >= 10 {
            if s.next == NONE {
                self.move_end(p);
            } else {
                self.set_action(s.next, p, 0);
            }
            handled = true;
        }
        if !handled {
            let s = self.s(p);
            if s.b3b == 1 || s.b46 == 4 {
                self.me(p).b46 = 0;
                self.move_end(p);
            }
            // shortcut: [64FBA0] 2 / 4 with [64FC10] 1 (holds) runs 0x2A00B8 and a distance test (0x3A4C78); port
            // with holds
        }
        let s = self.s(p);
        if s.b48 == 1 && s.next != NONE {
            let m = self.me(p);
            (m.b60, m.b32) = (1, 0);
            self.neutral(p);
        }
        let s = self.s(p);
        if s.state == 8 && s.next != NONE && self.state_of(s.next, p) == 5 {
            if s.e310 != 0 {
                self.me(p).next = NONE;
            } else {
                let b = self.record16_now(p)[4];
                let wait = if b != 0xFF { u16::from(b) } else { 7 };
                if s.fac8 >= wait && !self.turned(p) {
                    let m = self.me(p);
                    (m.b32, m.fb58) = (0, 1);
                    self.neutral(p);
                }
            }
        }
        let s = self.s(p);
        if s.b54 == 1 {
            // shortcut: a K.O.'s fall (+0x54 1 with the damage reaching the health) turns along 0x28D210 (atan2) and
            // sets 0x1A4..0x1A7 (0x2BF908); port with K.O.
            if self.f.e5a9 != 0 || s.b22 >= s.health {
                return;
            }
        } else if s.b4b == 1 && s.state != 0xC && s.b52 != 0xF && s.fc98 == 1 {
            self.me(p).fc98 = 0;
            let kept = |a: u16| self.c.fight.keep_hit.contains(&a);
            let b5b = if kept(s.was2.b2c) || (s.was2.b2c != s.was.b2c && kept(s.was.b2c)) || s.b22 >= s.health { 0 } else { s.b5b };
            self.me(p).b5b = b5b;
            // shortcut: +0x5B & 0x80 turns along 0x28D210 (atan2) and wakes up (0x2C0928); port with the positions
            if b5b & 0x80 != 0 {
                return;
            }
        }
        let s = self.s(p);
        if s.state != 9 || s.action >= 0xE6 || s.b48 != 0 {
            return;
        }
        let b = self.record16_now(p)[4];
        let goal = if b != 0xFF { f32::from(b) } else { 15.0 };
        let fs = self.bin(foe).frames.get(usize::from(self.s(foe).faa8)).copied().unwrap_or_default();
        self.f.e51[..4].copy_from_slice(&fs[..4]);
        let cut = self.bin(foe).attacks.get(usize::from(self.s(foe).fae0)).map_or(0, |r| r.r1e[2] as i8);
        let mut n = (i32::from(self.f.e51[1]) + i32::from(self.f.e51[2]) - 1) as f32;
        if s.fb18 != 0 {
            n += self.f.fd08;
        }
        n -= f32::from(cut);
        self.me(p).f10 = if 2.0 < n { (goal - 1.0) / (n - 1.0) } else { goal };
    }

    /// 0x2CECC8: [64FB28] / [64FB58] by the hit state, and a combo's start (health, 40 frames) on the first hit.
    fn combo_watch(&mut self, p: usize) {
        let m = self.me(p);
        if m.fb58 == 0 && m.state != 8 {
            m.fb28 = 0;
        } else if m.state == 8 && m.action >= 0xE6 {
            m.fb28 = 2;
        }
        if m.state != 5 {
            m.fb58 = 0;
        }
        if m.fb28 == 0 && m.action < 0xE6 && m.state == 8 {
            (m.fb28, m.fb38, m.fb40, m.fb48, m.fb30) = (1, m.health, 0x28, 0xFF, 0);
        }
    }
}

/// 0x2CE0F8 (the fight frame's after 0x2C8BB0): per player [64FAC0] counts the move's frames; when a move starts
/// (+0x3C == 1) it sets the move +0x2C of the action and what the move starts with (turning, the hit record).
pub fn move_start(f: &mut Fight, d: [&Fighter; 2], c: &Common) {
    let mut a = Ac { f, d, c };
    for p in 0..2 {
        a.me(p).fac0 = a.s(p).fac0.wrapping_add(1);
        if a.s(p).b3c == 1 {
            a.me(p).fac0 = 1;
            let s = a.me(p);
            (s.x2e90, s.x2e98) = (s.x2e80, s.x2e88);
            a.action_fixes(p);
            a.me(p).b2c = a.move_of(p);
            a.turn_around(p);
            a.move_swaps(p);
            a.turn_at_start(p);
            a.hit_record(p);
        }
        a.me(p).fac8 = a.s(p).fac0;
    }
}

impl Ac<'_> {
    /// 0x2C0638: the move of `p`'s action (its record's, the thrower's when thrown; the 16-byte one's in states 7..9 /
    /// 15; state 5's 0x72 / 0x73 take the next / the one before by the side it faces).
    fn move_of(&self, p: usize) -> u16 {
        let s = self.s(p);
        let who = if s.b32 == 1 { p ^ 1 } else { p };
        if (7..=9).contains(&s.state) || s.state == 15 {
            let r = self.record16(who, s.action);
            return u16::from_le_bytes([r[0], r[1]]);
        }
        let m = self.record(who, s.action)[0];
        if s.state != 5 || !(0x72..=0x73).contains(&s.action) {
            return m;
        }
        let side = (p == 0) ^ (self.f.e45a == 0) ^ (s.b3a == 0);
        match (side == (s.x2e98 != 0), s.action) {
            (true, 0x72) => m.wrapping_add(1),
            (true, _) => m.wrapping_sub(1),
            _ => m,
        }
    }
    /// 0x2C27A8: the action's fixes and the move's globals.
    fn action_fixes(&mut self, p: usize) {
        let s = self.s(p);
        if s.chr == 8 && s.state == 0x10 && s.action == 0x119 && s.x12d0 == 4 {
            self.me(p).action = 0x11C;
        }
        // 0x2C2518: in state 0xF the character's swaps by the foe's character
        let s = self.s(p);
        if self.c.fight.swap_by_character.get(usize::from(s.chr)).is_some_and(|&b| b != 0) && s.state == 0xF {
            let foe = self.s(p ^ 1).chr;
            if let Some(r) = self.c.fight.swaps.iter().find(|r| (r[0] == 0xFF || r[0] == u16::from(foe)) && r[2] == s.action) {
                self.me(p).action = r[3];
            }
        }
        if self.s(p).state == 7 {
            if self.s(p ^ 1).fb68 < 2 {
                self.me(p).fc58 = 0;
            } else if self.s(p).fc58 != 0 {
                self.me(p).action = self.s(p).action.wrapping_add(0xF);
            }
            self.me(p).fc58 ^= 1;
        }
        self.throw_kind(p);
        let st = self.s(p).state;
        let x2ea0 = u8::from(st == 0xD && self.attack(p) == 1);
        let b62 = if st == 0 { self.attack(p) } else { 0xFF };
        let s = self.me(p);
        (s.x2ea0, s.b62) = (x2ea0, b62);
        if s.fbf0 == 0 || s.fba0 == 2 || s.fba0 == 4 || s.state == 0 {
            s.fba0 = 0;
        }
        if s.fba8 != 0 {
            s.fba0 = s.fba8;
        }
        if s.state == 0x10 {
            (s.x770, s.h24) = (s.pos, 0);
        }
        if s.was.state != 0xE {
            s.fc90 = 0;
        }
        if s.fbf0 == 0 {
            self.f.sides[p].fbf8 = self.f.sides[p ^ 1].b61;
        }
    }
    /// 0x2BF630: a throw's / hold's kind +0x4E, +0x38, +0x58 (states 2 / 3 / 0x10).
    fn throw_kind(&mut self, p: usize) {
        let st = self.s(p).state;
        if st == 0x10 {
            let k = self.b32_action(0xF, p);
            let s = self.me(p);
            (s.b4e, s.b38) = (k, 0);
        } else if (2..=3).contains(&st) {
            let at = self.bin(p).attacks.get(usize::from(self.attack(p))).cloned().unwrap_or_default();
            let s = self.me(p);
            (s.b4e, s.b38) = (u16::from(at.level & 3), at.level >> 2);
            // 0x2C1EB0: the hold class by u16 0x18
            let h = at.hold as u16;
            let b58 = match (h, s.b4e) {
                (0xFFFF, _) => 0xFF,
                (0xFFF5.., 2) => 2,
                (0xFFF5.., 3) => 4,
                (0xFFF5.., _) => 0,
                (0xFFEB.., 2) => 3,
                (0xFFEB.., 3) => 5,
                (0xFFEB.., _) => 1,
                _ => h as u8,
            };
            (s.b58, s.fae8, s.fa90) = (b58, 0, u32::from(s.was.state == 3));
        }
        self.me(p).fb70 = 0;
    }
    /// 0x2C11E8: action `k` of bin [32]'s 17 for `p`'s attack.
    fn b32_action(&self, k: u16, p: usize) -> u16 {
        if k == 0xFFFF {
            return 0xFFFF;
        }
        let i = usize::from(self.attack(p)) * 17 + usize::from(k);
        self.bin(p).b32.get(i).copied().unwrap_or(0xFFFF)
    }
    /// 0x2C1060: action `k` of bin [3]'s 6 for `p`'s attack (0x6E / 0x6F take the other one's attack's when the
    /// human's side has [48F9A2] clear).
    fn b3_action(&self, k: u16, p: usize) -> u16 {
        if k == 0xFF {
            return 0xFFFF;
        }
        let at = |a: u8| self.bin(p).b3.get(usize::from(a) * 6 + usize::from(k)).copied().unwrap_or(0xFFFF);
        let v = at(self.attack(p));
        if v != 0xFFFF {
            return v;
        }
        let s = self.s(p);
        // shortcut: the tag modes' (9 / 0xB / 0xD / 0xF with [64E3A8]) 0x203B68 side pick is not ported; port with tag
        let who = if s.b0 == 0 { p ^ 1 } else { p };
        if self.s(who).f9a2 != 0 || !(0x6E..=0x6F).contains(&s.action) {
            return v;
        }
        let other = if s.action == 0x6F { 0x6E } else { 0x6F };
        at(self.record(p, other)[3] as u8)
    }
    /// 0x2C4500: in state 9 a move of 0x5AC060 turns the player around (+0x45 remapped by 0x634830).
    fn turn_around(&mut self, p: usize) {
        self.me(p).fca0 = 0;
        let s = self.s(p);
        if s.state != 9 || ![1, 4, 6, 9, 0xB].contains(&s.b45) || !self.c.fight.turned_moves.contains(&s.b2c) {
            return;
        }
        let s = self.me(p);
        s.b45 = match s.b45 {
            1 => 0,
            4 => 3,
            6 => 5,
            9 => 8,
            _ => 0xA,
        };
        s.b14 = (s.b14 + 0x8000) & 0xFFFF;
        s.b18 = (s.b18 + 0x8000) & 0xFFFF;
        s.b1c = (s.b1c + 0x8000) & 0xFFFF;
        s.fca0 = 1;
    }
    /// 0x2C5B50: moves swapped at the start (0x2C4BF0: another action's move).
    fn move_swaps(&mut self, p: usize) {
        let s = self.s(p);
        let who = if s.b32 == 1 { p ^ 1 } else { p };
        let other = |a: u16| self.record(who, a)[0];
        let m = match (s.state, s.action) {
            (1, 0x35) if s.e350 != 0 => other(0x36),
            (1, 0x33) if self.f.e2e0 == 3 => other(0x34),
            (0xD, 0xC5) => other(0xBB),
            _ => return,
        };
        self.me(p).b2c = m;
    }
    /// 0x2C4290: turning to the foe at a move's start ([64FB68] 0 / 1 / 2: when it turns).
    fn turn_at_start(&mut self, p: usize) {
        let s = self.s(p);
        if s.x2ea0 == 1 {
            self.me(p).fb68 = 2;
        } else if (2..=3).contains(&s.state) || s.state == 0x10 {
            if s.fb68 != 0 {
                self.me(p).fb68 = 2;
                return;
            }
            self.frames_of(s.action, p);
            if self.f.e51[0] == 0 {
                self.turn_to_foe(p);
            } else {
                self.half_turn(p);
            }
            self.me(p).fb68 = 1;
        } else if [1, 0xE, 5, 0xD].contains(&s.state) {
            if s.fb68 == 0 || s.fb58 == 1 {
                self.turn_to_foe(p);
                self.me(p).fb68 = 1;
            } else {
                self.me(p).fb68 = 2;
            }
        } else if s.state != 0 {
            let s = self.me(p);
            (s.fb78, s.fb68) = (0, 2);
        } else {
            if self.test(p, 4) || self.test(p, 8) {
                self.turn_to_foe(p);
            } else if !self.test(p, 3) {
                self.half_turn(p);
            }
            let s = self.me(p);
            (s.fb68, s.fb78) = (0, 0);
        }
    }
    /// 0x2BEB70: turn by 0x2BE948 (the camera yaw [64E460], + 0x8000 for player 1, against 0x2BE8D8's yaw).
    fn turn_to_foe(&mut self, p: usize) {
        if self.s(p).x2e98 == 1 {
            self.me(p).b3a ^= 1;
        }
        let mut to = self.f.e460 as u32;
        if p == 1 {
            to += 0x8000;
        }
        let s = self.s(p);
        let from = if s.fb70 == 1 {
            s.b18
        } else if s.fb68 < 2 && s.x2e90 == 1 {
            s.b14 + 0x8000
        } else {
            s.b14
        };
        self.turn_by(p, to.wrapping_sub(from) as u16 as i16);
    }
    /// 0x2BEA48: when [652E98] is set (and [652E90] is not), turn by the character's 0x52F0C8 angle.
    fn half_turn(&mut self, p: usize) {
        if self.s(p).x2e90 == 1 {
            self.me(p).x2e98 = 0;
        }
        let s = self.s(p);
        if s.x2e98 != 1 {
            return;
        }
        let t = self.c.fight.turn_by_character.get(usize::from(s.chr)).map_or(0, |t| t[usize::from(s.b34 == 1)]);
        let mut by = i32::from(t) * 2 - 0x8000;
        if s.b3a == 1 {
            by = -by;
        }
        self.me(p).b3a ^= 1;
        self.turn_by(p, by as u16 as i16);
    }
    /// The three yaws += `by` (u16).
    fn turn_by(&mut self, p: usize, by: i16) {
        let s = self.me(p);
        for y in [&mut s.b14, &mut s.b18, &mut s.b1c] {
            *y = y.wrapping_add(by as u32) & 0xFFFF;
        }
        // shortcut: 0x28EDA8 / 0x28EEA8 turn the motion object's matrices too; port with motion playback
    }
    /// 0x2C2358: the hit record 0x4FADC8 + 0x30 p of a throw / hold starting (+0x16 the damage, +0 its kind).
    fn hit_record(&mut self, p: usize) {
        match self.s(p).state {
            2 | 3 => self.me(p).h16 = self.throw_damage(p, 9),
            0xE => {
                self.me(p).h00 = 4;
                self.me(p).h16 = self.throw_damage(p, 0xF);
                self.me(p).h2c = 0xFF;
            }
            0x10 => {
                let m = (0..14).fold(0, |m, k| m << 1 | u32::from(self.b32_action(k, p) != 0xFFFF));
                let h00 = match m {
                    0x3C00 => 1,
                    0x3C0 => 3,
                    0x3F => 4,
                    _ => 0xFF,
                };
                let s = self.me(p);
                (s.h00, s.h2c, s.h16) = (h00, 0xFF, 0);
            }
            5 => {
                let m = (0..6).fold(0, |m, k| m << 1 | u32::from(self.b3_action(k, p) != 0xFFFF));
                let h00 = match m {
                    0x3C => 0,
                    0x30 => 1,
                    3 => 3,
                    8 => 5,
                    4 => 6,
                    0xC => 2,
                    _ => 0xFF,
                };
                let s = self.me(p);
                (s.h00, s.h2c, s.h16) = (h00, 0xFF, 0);
            }
            _ => {}
        }
        // 0x2C2088
        self.me(p).h28 = u8::from(self.end_index(p) == 0x49);
    }
    /// 0x2C1F90: 0x2BFEB0 for the foe as if in state `st`, its hit count 1, `p`'s attack alone.
    fn throw_damage(&mut self, p: usize, st: u8) -> u16 {
        let q = p ^ 1;
        let (state, fad0) = (self.s(q).state, self.s(q).fad0);
        let (fae0, fc50) = (self.s(p).fae0, self.s(p).fc50);
        (self.f.sides[q].state, self.f.sides[q].fad0) = (st, 1);
        (self.f.sides[p].fae0, self.f.sides[p].fc50) = (self.attack(p), 0xFF);
        let v = self.damage(q);
        (self.f.sides[q].state, self.f.sides[q].fad0) = (state, fad0);
        (self.f.sides[p].fae0, self.f.sides[p].fc50) = (fae0, fc50);
        u16::from(v)
    }
    /// 0x2BFEB0: the damage `q` takes from a throw / hold (states 7..9 by [64FBA0], 0xF by the thrower's list).
    fn damage(&self, q: usize) -> u8 {
        let (me, r) = (self.s(q), self.s(q ^ 1));
        let list = || {
            let l = self.bin(q ^ 1).throw_damage.get(usize::from(r.fae0)).map_or(&[][..], |l| &l[..]);
            // shortcut: a count of 0 reads the byte before the list; the move start always counts 1
            match usize::from(me.fad0).checked_sub(1) {
                Some(i) if l.len() < 0x1F => l.get(i).copied().unwrap_or(0),
                _ => 0,
            }
        };
        let blocked = me.was.b64 == 4 && me.fbe0 != 0;
        match me.state {
            7..=9 => match me.fba0 {
                1 if blocked => 0,
                1 => me.fbd0.wrapping_add(if me.fc10 == 1 {
                    if me.fc40 != 0 {
                        5
                    } else {
                        10
                    }
                } else {
                    0
                }),
                4 => 0,
                3 => {
                    let v = u16::from(me.fbd0) + self.throw_bonus();
                    if u16::from(me.fbd0) >= me.health || v < me.health {
                        v as u8
                    } else {
                        (me.health as u8).wrapping_sub(1)
                    }
                }
                5 => me.fbd0,
                _ if r.state == 0xE => list(),
                _ => {
                    let at = |i: u8| self.bin(q ^ 1).attacks.get(usize::from(i)).map_or(0, |a| a.damage);
                    let d = at(r.fae0);
                    if r.fc50 != 0xFF {
                        d.wrapping_add(at(r.fc50))
                    } else {
                        d
                    }
                }
            },
            0xF => list(),
            // shortcut: 0xA / 0xB (0x2BFCA8's lists) are not ported; the move start never asks
            _ => 0,
        }
    }
    /// 0x2B46D8: the extra damage by the round rule [64E2E0 + [64E34E]] (jump table 0x6342A0).
    fn throw_bonus(&self) -> u16 {
        match self.f.e2e0 {
            3 => 0x32,
            13 | 16 | 26 | 33 | 35 => 0x28,
            11 | 20 | 42 => 0x1E,
            19 | 40 => 0xA,
            30 => 0x3C,
            21 if (2..=3).contains(&self.f.e32d) => 0x28,
            _ => 0x14,
        }
    }
}
