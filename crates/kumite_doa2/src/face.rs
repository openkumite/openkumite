//! The voice task 0x2381A0 (SLUS_200.71; 0x235D18's, after the stage task): per player the voice requested
//! (0x23B090) taken (0x23B1F0), and in state 0 without one the idle voice (kind 7) every 60..239 frames.
//! shortcut: the sound itself, the faces' morphs (0x23B130, 0x23B850, 0x23BB48, 0x237ED0), the third record (the
//! announcer), [64EF60] and the record's +0x24 (1 in the traces) are not ported; the record's +0xC is taken as
//! +0x53 now (the task copies it at its end for the next frame; it does not change in a fight).

use crate::commands::Fight;

/// 0x23BEB0: the script's effect `k` started in `p`'s slot (+0x61): 4 runs as 3, 9 again as 0xA.
/// shortcut: only the slot's kind and start are kept (no place, side or character); 7 / 0x10 by the stage are not
/// ported.
pub fn start(f: &mut Fight, p: usize, k: i16) {
    let Some(e) = f.effects.get_mut(usize::from(f.sides[p].b61)) else { return };
    let k = k.unsigned_abs() as u8;
    e.kind = match k {
        4 => 3,
        9 if e.kind == 9 => 0xA,
        _ => k,
    };
    (e.on, e.start) = (2, 1);
}

/// 0x23C090 (0x235D18's after the voice task, per player): its slot's effect run; kinds 1..4 (0x23CEB0) put out 16
/// particles at the start, drawing 3 / 2 / 2 / 0 random numbers each; kind 3 counts its frames (0x23D6D0).
/// shortcut: the particles (0x23D2F0, 0x23C218), the effect's end when all are gone (0x23D6D0), the kinds 5..16 and
/// the slot's owner check (0x466448) are not ported; the traces' effects last past their end.
pub fn effects(f: &mut Fight) {
    for p in 0..2 {
        let i = usize::from(f.sides[p].b61);
        let Some(&e) = f.effects.get(i) else { continue };
        if !(1..=2).contains(&e.on) || !(1..=4).contains(&e.kind) {
            continue;
        }
        if e.start == 1 {
            for _ in 0..16 * [3, 2, 2, 0][usize::from(e.kind - 1)] {
                f.rand();
            }
            (f.effects[i].start, f.effects[i].frames) = (2, 0);
        }
        let e = &mut f.effects[i];
        e.on = 1;
        if f.e452 == 0 && e.kind == 3 {
            e.frames = e.frames.wrapping_add(1);
        }
    }
}

/// One frame of the voice task.
pub fn frame(f: &mut Fight) {
    set_up(f);
    // 0x23B700: a pending request's frames
    for s in f.sides.iter_mut().filter(|s| s.voice.is_some()) {
        s.voice_age = s.voice_age.wrapping_add(1);
    }
    if f.e452 != 0 {
        return;
    }
    // 0x23B1F0: the request taken
    for s in f.sides.iter_mut().filter(|s| s.b53 != 0) {
        if let Some(k) = s.voice.take() {
            s.face = if k == 7 { 0 } else { k as i16 as u32 };
        }
    }
    for p in 0..2 {
        let s = f.sides[p];
        if s.b53 == 0 || s.state != 0 || s.face != 0 {
            continue;
        }
        let mut t = s.idle;
        if t <= 0 {
            f.sides[p].voice(7);
            t = if f.rand() == 0 { 0x10 } else { i32::from(f.rand()) % 180 + 0x3C };
        } else if t >= 0x259 {
            t = 0x258;
        }
        f.sides[p].idle = t - 1;
    }
    // the task's end: the phase and +0x53 kept for the next frame
    let e4e1 = f.e4e1;
    for s in &mut f.sides {
        if s.face_c != 0 {
            s.face_e = e4e1.into();
        }
        s.face_c = s.b53;
    }
}

/// 0x237ED0 (per player, before the rest): the face set up again (the morph taken 0) when the player comes on
/// (+0x53 newly, not with [64E4E0] 2), on a round's start ([64E4E1] 0 newly), the replay's start or jump, or when the
/// win pose is newly held (0x2C76E8). shortcut: the morphs themselves (the records +0x64.., their functions 0x4799F8)
/// and the changes of character, costume, slot or stage (none in a fight) are not ported.
fn set_up(f: &mut Fight) {
    let (e4e1, e4e0, f400) = (f.e4e1, f.e4e0, f.replay.f400);
    for p in 0..2 {
        let held = crate::skeleton::story_hold(f, p);
        let s = &mut f.sides[p];
        let replay = e4e1 == 3 && (f400 != 0 || s.face_e != 3);
        let again = s.face_c == 0 && e4e0 != 2 || e4e1 == 0 && s.face_e != 0 || replay || held && !s.face_1a;
        (s.face_1a, s.face_c) = (held, s.b53);
        if s.b53 != 0 && again {
            s.face = 0;
        }
    }
}
