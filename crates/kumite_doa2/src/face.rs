//! The voice task 0x2381A0 (SLUS_200.71; 0x235D18's, after the stage task): per player the voice requested
//! (0x23B090) taken (0x23B1F0), and in state 0 without one the idle voice (kind 7) every 60..239 frames.
//! shortcut: the sound itself, the faces' morphs (0x23B130, 0x23B850, 0x23BB48, 0x237ED0), the third record (the
//! announcer), [64EF60] and the record's +0x24 (1 in the traces) are not ported; the record's +0xC is taken as
//! +0x53 now (the task copies it at its end for the next frame; it does not change in a fight).

use crate::commands::Fight;

/// One frame of the voice task.
pub fn frame(f: &mut Fight) {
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
}
