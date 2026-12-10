//! The motion task (SLUS_200.71 0x29AA40, per player each frame): when a move starts (+0x3C) it sets the move's motion
//! and script (0x28D820), then runs the script on to the motion's frame and counts the frames. Read op by op from the
//! executable (doa2core RE.md "Session 8"); fields as crate::script's.

use crate::action::Ac;
use crate::chooser::{Common, Fighter};
use crate::commands::Fight;
use crate::script::{self, At};

/// 0x28D820: player `p`'s move (+0x2C) starts: the motion clock restarts, 0x28E800 points the script at the move's,
/// and the frames the move's start is drawn out over (slow frames [64F1A0 + 2p], counted by the mode [64F318 + p])
/// by the move, the action and the action before.
pub fn set(f: &mut Fight, d: [&Fighter; 2], c: &Common, p: usize) {
    let s = &mut f.sides[p];
    let sc = &mut s.sc;
    (sc.f3b0, sc.f3b8) = (sc.e440, sc.f1f0);
    (sc.m8, sc.m2c, sc.f318, sc.m0, sc.m4, sc.mc, sc.m10, sc.m30) = (1.0, 0, 0, 1.0, 1.0, 1, 1, 0);
    (sc.m14, sc.m1c, sc.m18, sc.m20, sc.m22, sc.f160) = (1, 1, 1, 0, 0, 0);
    script_set(f, d, c, p);
    let sc = &mut f.sides[p].sc;
    (sc.f260, sc.f3c0) = (0, 0);
    let n = waits(f, c, p);
    let (f0d2, foe) = (f.f0d2, f.sides[p ^ 1].chr);
    let s = &mut f.sides[p];
    let sc = &mut s.sc;
    sc.f1a0 = n as u16;
    if f0d2 != 0 {
        (sc.f1a0, sc.f220, sc.f380) = (0, 0, 0);
    }
    if sc.f220 == 0 && sc.f1a0 != 0 {
        sc.f338 = sc.f210 as u16;
        let n = sc.f1a0 as i16;
        sc.f160 = u8::from(n >= 0);
        if n < 0 {
            sc.f1a0 = n.wrapping_neg() as u16;
        }
        sc.f210 = sc.f210.wrapping_add(sc.f1a0 as i16).wrapping_sub(1);
        if s.action == 3 && sc.f2e0 == 3 {
            sc.f210 = 9;
        }
        (sc.f328, sc.f318) = (sc.f210 as u16, 2);
    }
    sc.f378 = 0;
    if sc.f380 != 0 {
        (sc.f1a0, sc.f378, sc.f368, sc.f380) = (sc.f380, sc.f370, sc.f370, 0);
    }
    let (chr, state, action, foe) = (s.chr, s.state, s.action, foe);
    // slow frames by kind: (frames [64F1A0], the frame [64F210] / [64F328] the waits run to, the count mode)
    let slow = |sc: &mut script::Script, n: u16, at: i16, mode: u8| {
        (sc.f338, sc.f328, sc.f318, sc.f160, sc.f1a0) = (sc.f210 as u16, at as u16, mode, 1, n);
        sc.f210 = at;
    };
    if chr == 4 && action == 0xE4 && state == 0 && (0xE9..=0xEB).contains(&sc.f2e0) {
        let at = sc.f210;
        slow(sc, 7, at, 2);
    }
    // shortcut: state 9 actions 0x200..0x203 ask 0x2BC0B0 (the camera's?) and then restart the motion object 0x28E688;
    // never seen in VERSUS, port with the throws' reactions
    if state == 0xD && (0x12..=0x13).contains(&action) {
        slow(sc, 3, 4, 2);
    }
    // 0x2C6088: the foe's character's action + 1
    if state == 0xA && c.script.action_2c6088.get(usize::from(foe)).is_some_and(|&a| action == a.wrapping_add(1)) {
        let k = c.script.slow_frames.get(usize::from(foe)).copied().unwrap_or(0);
        (sc.f320, sc.f160, sc.f340, sc.f1a0, sc.f330) = (sc.f1d0, 1, k.into(), k.into(), k.into());
        (sc.f338, sc.f328, sc.f318) = (sc.f210 as u16, sc.f210 as u16, 1);
        sc.f210 = sc.f210.wrapping_add((f32::from(k) * sc.f1d0 - 1.0) as i32 as i16);
    }
    let s = &mut f.sides[p];
    let sc = &mut s.sc;
    if state == 3 && (0xA4..=0xA5).contains(&action) {
        slow(sc, 2, 3, 2);
        sc.m22 = -2;
    }
    if state == 0xD && action == 0xD1 {
        slow(sc, 0xA, 0xB, 2);
    }
    if sc.f2e8 != 4 && state == 4 && sc.fcb0 == 0 {
        (sc.x2fe38, sc.x2fe3a) = (0xA, 1);
    }
    if let Some(t) = f.trails.get_mut(p).filter(|t| t.b12 != 0) {
        if [4, 6, 0xA, 0xB].contains(&state) && t.h10 != 0 {
            (s.sc.f1a0, s.sc.f160) = (5, 1);
        } else {
            t.b12 = 0;
        }
        s.sc.f138 = 0;
    }
    let sc = &mut s.sc;
    if s.b3b == 3 && sc.f138 == 3 {
        f.f35b = 1;
        s.b3a = sc.f130 as u8 as i8;
        if sc.f128 == 1 {
            sc.f1c8 = 1;
        }
    }
    (s.b3b, sc.f138, sc.f128) = (0, 0, 0);
    if state == 0 && (action == 0 || action == 0xA) && sc.f308 != 0 {
        sc.f1a0 = if sc.f308 == 1 { 7 } else { 0xE };
    }
    if state == 1 {
        if sc.f2e0 == 0x31 && (action == 0x30 || action == 0x38) {
            let at = sc.f3b8 as i16;
            slow(sc, 3, at.wrapping_add(3), 4);
            sc.f338 = at as u16;
        } else if (0x30..=0x32).contains(&action) || action == 0x38 {
            slow(sc, 3, 4, 4);
        }
    }
    // 0x28F438: from neutral into a step, a move or states 5 / 0xE / 0x10 the move's frame data says the frames
    if sc.f2e8 == 0 && ((2..=3).contains(&state) || [5, 0xE, 0x10].contains(&state)) {
        sc.f338 = sc.f210 as u16;
        f.f35a = 1;
        Ac { f, d, c }.frames_of(action, p);
        let at = if f.e51[3] == 0 { 1 } else { f.e51[3] as i16 };
        let sc = &mut f.sides[p].sc;
        sc.f210 = at;
        (sc.f1a0, sc.f328, sc.f318, sc.f160) = ((at as u16).wrapping_sub(sc.f338), at as u16, 2, 1);
        if (0xC8..=0xC9).contains(&sc.f2e0) {
            sc.f1c8 = 1;
        }
    }
}

/// 0x28E800: the move's script and its header; the move's flags in the player struct and the gp block cleared.
fn script_set(f: &mut Fight, d: [&Fighter; 2], c: &Common, p: usize) {
    let (e4e2, e4e4) = (f.e4e2, f.e4e4);
    let s = &mut f.sides[p];
    (s.sc.f340, s.sc.f0d8) = (0, 0);
    // 0x28EF58: a reaction stops the player's sounds
    if (e4e2 == 0 || usize::from(e4e4) != p ^ 1) && ((8..=0xB).contains(&s.state) || s.state == 0xF) {
        // shortcut: 0x2B0F28 stops the sound engine's voices; the sound phase adds it
        (s.sc.s4, s.sc.e590, s.sc.f0f8) = (1, 0, 0);
    }
    clear(f, p);
    hit_parts(f, d, c, p);
    let foe = f.sides[p ^ 1].b18;
    let s = &mut f.sides[p];
    s.sc.f218 = 0;
    (s.b39, s.b48, s.b49, s.b65, s.b56, s.b4b, s.b35, s.b36, s.b63) = (0, 0, 0, 0, 0, 0, 0, 0, 0);
    s.b4a = u8::from(s.state == 0xC || s.state == 0xF || (s.state == 9 && (0x1DC..0x1FD).contains(&s.action)));
    let sc = &mut s.sc;
    (sc.f3e8, sc.f3f0, sc.f1d8) = ([0; 2], [0; 2], 0);
    let bin = if s.b2c >= 0x2000 {
        2
    } else if s.b32 == 1 {
        (p ^ 1) as u8
    } else {
        p as u8
    };
    sc.at = At { bin, id: s.b2c & 0x3FF, word: 0 };
    let w = |sc: &script::Script, k| script::word(d, c, sc.at, k);
    if w(sc, 0) == 0x6666 {
        sc.at.word = 1;
    }
    (sc.f228, sc.f220, sc.f238) = (sc.f220, 0, 0.0);
    let (mut header, mut guard) = (false, false);
    match w(sc, 0) {
        0 => {
            (sc.f200, sc.m10, sc.f210) = (w(sc, 1) as u16, w(sc, 2).into(), w(sc, 2));
            sc.at.word += 3;
        }
        0x1E => {
            (sc.f200, sc.m10, sc.f210) = (w(sc, 2) as u16, w(sc, 3).into(), w(sc, 3));
            sc.at.word += 4;
            header = true;
        }
        0x7777 => {
            sc.f200 = w(sc, 2) as u16;
            sc.at.word += 4;
            guard = true;
        }
        _ => {}
    }
    if guard {
        s.sc.f220 = guard_kind(s);
    }
    s.b3c = 0;
    if s.state == 0 && matches!((s.action, s.b34), (0xC6 | 0xC8, 1) | (0xC7 | 0xC9, 0)) {
        s.sc.f220 = guard_kind(s);
    }
    let sc = &mut s.sc;
    if !header {
        sc.e440 = if s.b3a != 0 { -1 } else { 1 };
    } else {
        if f.e3c8 != 0 && sc.f3e0[2] != 0 {
            s.b3a ^= 1;
        }
        sc.e440 = sc.f3b0;
    }
    let sc = &mut s.sc;
    sc.f3e0[2] = 0;
    // shortcut: with [64E4E1] 2 / 4 character 0's voice (0x23BE28 / 0x23BEB0 / 0x29CAA0) is the sound phase's
    sc.f140 = 0;
    if s.chr == 5 && s.b2c == 0x101 && s.b32 == 0 {
        (sc.f140, sc.f148) = (1, foe as u16);
        s.b14 = s.b14.wrapping_add(0x8000);
    }
    if s.state == 3 && (0xA4..=0xA5).contains(&s.action) {
        // shortcut: the actions before past the table (0x40..0x67) turn by 0
        let t = c.script.turns_a4.get(usize::from(s.sc.f2e0.wrapping_sub(0x40))).copied().unwrap_or(0);
        let t = if s.sc.e440 == 1 { u32::from(t) } else { u32::from(t).wrapping_neg() };
        // shortcut: 0x28EDA8 / 0x28EEA8 turn the motion object's matrices too; port with motion playback
        s.b14 = s.b14.wrapping_add(t);
    }
    (s.b18, s.b1c) = (s.b14, s.b14);
}

/// 0x28F0F0: the gp block's move flags cleared (Leon's [64E258 / 260] by op 0x53's 0, 0x14).
fn clear(f: &mut Fight, p: usize) {
    let s = &mut f.sides[p];
    let sc = &mut s.sc;
    sc.f358 = 1;
    let keep = s.state == 0 && ([0, 0xA, 2, 0xC, 0xC6, 0xC7].contains(&s.action) || ((s.chr == 4 || s.chr == 7) && s.action == 0xE4));
    if !keep {
        (sc.f368, sc.f380) = (0, 0);
    }
    if s.state == 0xC || s.state == 0 {
        f.trails.iter_mut().for_each(|t| t.b12 = 0);
    }
    let s = &mut f.sides[p];
    let sc = &mut s.sc;
    (sc.x2fe3a, sc.f300, sc.f398, sc.f360, sc.f3a0, sc.f388, sc.f160) = (0, [0; 2], 0, 0xFFFF, 0, 0, 0);
    // shortcut: 0x23B738 (p, 2, 0, -1) stops the voice; the sound phase adds it
    (sc.f2c8, sc.f2f0, sc.f2f8, sc.f2a0, sc.f178, sc.f100, sc.f108, sc.f2b8, sc.f2a8) = (1.0, 0, 0, 0.0, 0, 0, 0, 0, 0);
    (sc.f258, sc.f240, sc.f350, sc.f288, sc.f390, sc.f2c0, sc.f2d0) = (0, 0, 0, 0, 0, 0, 0.0);
    if sc.f0f8 == 0 {
        // shortcut: the voice request 0x23B090 (p, 0) is the sound phase's
        sc.f310 = 0;
    }
    if s.chr == 0x11 && (s.state != 0 || !(0x15..0x30).contains(&s.action)) {
        script::op_53(f, p, 0, 0x14);
    }
}

/// 0x291BF0: the hit parts a move starts with (0x291E80's list by the state, the action and the character).
fn hit_parts(f: &mut Fight, d: [&Fighter; 2], c: &Common, p: usize) {
    let s = f.sides[p];
    // the character's list in table `t` (0x52CD68 + 0x20 t)
    let by_chr = |t: usize| c.script.start_hit_parts.get(t).and_then(|v| v.get(usize::from(s.chr))).map_or(-1, |&k| i16::from(k));
    let k = match s.state {
        0 => by_chr(0),
        0xC => 0x3F + i16::from(s.b35 != 0),
        0xD if (0x40..0x68).contains(&s.action) => by_chr(2),
        9 => {
            // 0x2C0860: the move ends in neutral / crouching (0x5B1A18 by 0x2C35F0's index)
            let i = usize::from(Ac { f, d, c }.end_index(p));
            let ends = c.fight.move_ends.get(i).is_some_and(|&(r, a)| r == 0 && (a == 0 || a == 0xA));
            by_chr(if ends { 1 } else { 3 })
        }
        5 if (0x6A..0x76).contains(&s.action) => by_chr(0),
        8 if (0x38..=0x39).contains(&s.action) => 0x3C,
        3 if s.action == 0xA5 => 1,
        _ => by_chr(1),
    };
    let s = &mut f.sides[p];
    s.e310 = u8::from(k == 0);
    script::hit_parts(&mut s.sc.hp20, c.script.hit_parts_20.get(usize::from(k as u16)));
    s.sc.f3a8 = 0;
}

/// 0x28E6E8: in neutral, the guard's kind (1, or 2: 0xC6 / 0xC8 and the actions 0xD..0xF) and the frames it turns
/// over ([64F230 + 2p], by [64F228]'s kind and [64F1F0] before the set); 0 elsewhere.
fn guard_kind(s: &mut crate::commands::Side) -> u8 {
    if s.state != 0 {
        return 0;
    }
    let sc = &mut s.sc;
    (sc.f210, sc.f380) = (0xA, 0);
    let kind = match s.action {
        0xC6 | 0xC8 => {
            sc.f210 = 1;
            2
        }
        0xC7 | 0xC9 => {
            sc.f210 = 1;
            1
        }
        a if a.wrapping_sub(0xD) <= 2 => 2,
        _ => 1,
    };
    let n = if sc.f3b8 < 0xB { sc.f3b8 as i16 } else { 0xA };
    sc.f230 = if sc.f228 == 0 {
        0xA
    } else if sc.f228 == kind {
        if n > 0 {
            0xB - n
        } else {
            0
        }
    } else if n > 0 {
        n
    } else {
        0xA
    } as u16;
    kind
}

/// 0x28F4B0: the slow frames of the move's start (negative: [64F160] stays 0); with a guard's turn [64F220] its
/// frames [64F230] (count mode 3).
fn waits(f: &mut Fight, c: &Common, p: usize) -> i16 {
    let s = &mut f.sides[p];
    let sc = &mut s.sc;
    if sc.f220 != 0 {
        if sc.f230 != 0 {
            (sc.f338, sc.f328, sc.f318, sc.f160) = (0xBu16.wrapping_sub(sc.f230), sc.f210 as u16, 3, 1);
        }
        return sc.f230 as i16;
    }
    let (was, was_state, a, state) = (sc.f2e0, sc.f2e8, s.action, s.state);
    if state == 0 {
        if was_state == 0 {
            return neutral_waits(s, c);
        }
        if was_state == 7 {
            return 7;
        }
        if (0xC6..=0xC7).contains(&a) && sc.f380 == 0 {
            return 5;
        }
        if was_state == 0xD && (0x40..0x68).contains(&was) && a.wrapping_sub(0x1D) < 8 {
            return 7;
        }
        if was_state == 1 && ((0x30..=0x31).contains(&was) || was == 0x38) && a.wrapping_sub(0x1D) < 8 {
            return 3;
        }
    }
    match (s.chr, state, a) {
        (0xD, 0xD, 0xEA) | (7, 0xD, 0xF1) => 5,
        (7, 0xD, 0xF5) | (9, 0xD, 0xE8) => 3,
        _ => 0,
    }
}

/// 0x28F4B0 from neutral to neutral: by the action before `was` and the action.
fn neutral_waits(s: &crate::commands::Side, c: &Common) -> i16 {
    let (was, a) = (s.sc.f2e0, s.action);
    if was == 0xA6 {
        return 4;
    }
    match a {
        0xC6 => return if was.wrapping_sub(0x25) < 8 { 3 } else { 5 },
        0xC7 => return 5,
        0xC8 => return 3,
        _ => {}
    }
    if (0xC6..=0xC7).contains(&was) {
        return 5;
    }
    // one of the two is action `x`: (only the action, only the one before) -> the frames
    let one = |x: u16| (a == x) != (was == x);
    if s.chr == 0xD && ((a == 0xE2 && was == 0xE2) || one(0xE7)) {
        return 3;
    }
    if s.chr == 7 {
        if (a == 0xED && was == 0xED) || one(0xF2) {
            return 3;
        }
        if one(0xE9) {
            return if a == 0xE9 { 3 } else { 7 };
        }
        if one(0xEA) {
            return 3;
        }
    }
    if a.wrapping_sub(0x1D) < 8 {
        return 3;
    }
    if a.wrapping_sub(0x15) < 8 {
        if was == a + 8 {
            return 0;
        }
        if a != was {
            return 3;
        }
    }
    if a.wrapping_sub(0x25) < 8 || was.wrapping_sub(0x25) < 8 {
        return 7;
    }
    if one(0x14) {
        return 3;
    }
    if was < 0x12 && a < 0x12 {
        return c.script.start_waits.get(usize::from(was)).and_then(|r| r.get(usize::from(a))).map_or(0, |&n| i16::from(n));
    }
    0
}

/// 0x2930B8 (the motion task's while slow frames [64F1A0] run): the motion's time [64F3D0] goes on by the game speed
/// [64E3CC] (by the player's speed +0x10 in a guard's turn, its fraction kept in [64F238]); per whole step passed the
/// wait step runs (crate::script::step) while the slow frames last.
pub fn steps(f: &mut Fight, d: [&Fighter; 2], c: &Common, p: usize) {
    let speed = f.e3cc;
    let s = &mut f.sides[p];
    let sc = &mut s.sc;
    let mut n = if sc.f220 != 0 {
        let k = s.f10 * speed;
        sc.f3d0 += k;
        let x = k + sc.f238;
        // 0x371AA8: the fraction
        sc.f238 = x - (x as i32) as f32;
        (x + 0.5) as i32
    } else {
        let was = sc.f3d0 as i32;
        // [64B430]: 1e-5
        sc.f3d0 += speed + f32::from_bits(0x3727_C5AC);
        (sc.f3d0 as i32).wrapping_sub(was)
    };
    while n > 0 && f.sides[p].sc.f1a0 as i16 > 0 {
        script::step(f, d, c, p);
        n -= 1;
    }
    // shortcut: the tail 0x2931E8 (the pose 0x297E58 at [64F3D0] / [64F3C8], the root's step into 0x52FEA0 + 16p,
    // [64F368]'s turn by [64E440]) is the motion playback's; port with it
}
