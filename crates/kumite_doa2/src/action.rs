//! The action state machines (SLUS_200.71 0x2C8BB0, the fight frame's after the hits): per player by its state +0x33
//! the handler that takes the next action +0x30 the input step picked, or ends the move (0x2CE1C8: the action it
//! ends in), and sets an action (0x2BF750: the action, its state, "a move starts"). Read op by op from the executable
//! (doa2core RE.md "The action state machines"); `bNN` / `fNNN` / `xNNNN` fields are commands::Side's.

use crate::chooser::{Common, Fighter};
use crate::commands::{Fight, Side, NONE};

struct Ac<'a> {
    f: &'a mut Fight,
    d: [&'a Fighter; 2],
    c: &'a Common,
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
    fn frames_of(&mut self, a: u16, p: usize) {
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
    fn end_index(&self, p: usize) -> u8 {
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
