//! The round task 0x2D4E18 (SLUS_200.71; it runs after the main loop, before the input task): the combo damage shown
//! per side, the damage +0x22 / health +0x24 taken into the health (0x2D56F0), the round timer (0x2D5598).
//! shortcut: the K.O. (a health at 0: 0x2D51E0.. / 0x2D52B4..), time over ([64FD63] 1: 0x2D5430..), the round's start
//! ([64E4ED] 1, [64E4DC] 1: 0x2D4CC0, [64E4EC] copies 0x2D4FEC..), the modes [64E2E2] 0 / 9 / 0xA / 0xF and
//! [64E4DB] 1 (0x2D554C..) are not ported.

use crate::commands::Fight;

/// One frame of the round task.
pub fn frame(f: &mut Fight) {
    for p in 0..2 {
        let (s, q) = (f.sides[p], p ^ 1);
        // the combo's damage moves to the damage before on the side `p` hits
        let flush = |f: &mut Fight| {
            let o = &mut f.sides[q];
            (o.fd80, o.fd78) = (o.fd80.wrapping_add(o.fd78), 0);
        };
        if s.b5f == 1 {
            flush(f);
        }
        if s.b5d == 1 {
            if i32::from(s.b5e) < f.sides[p].fd88 as i32 {
                flush(f);
            }
            f.sides[p].fd88 = s.b5e.into();
        } else {
            if f.sides[p].fd90 == 1 {
                flush(f);
            }
            f.sides[p].fd88 = 0;
        }
        f.sides[p].fd90 = s.b5d.into();
    }
    for s in &mut f.sides {
        let a = s.fd80 as i32;
        if a != 0 {
            (s.b2a, s.fd68) = (0, 0);
            s.fd80 = if a < 3 { 0 } else { (a - 3) as u32 };
            s.b28 = (s.fd78 as u16).wrapping_add(s.fd80 as u16);
        } else if s.b2a != 0 {
            if s.fd68 != 0 {
                s.fd68 -= 1;
            } else {
                s.b28 = s.fd78 as u16;
                s.b2a = if s.b2a < 3 { 0 } else { s.b2a - 2 };
            }
        }
    }
    if f.fd70 == 0 && f.e4ec != 0 {
        // shortcut: the round start's copies (0x2D4FEC..0x2D5050) are not ported
    }
    if f.e4dc == 1 && f.fd62 == 0 {
        // shortcut: the round's set up 0x2D4CC0 is not ported
    }
    (f.fd70, f.fd62) = (f.e4ec.into(), f.e4dc);
    if f.e4ed == 1 || f.fd53 == 0 || f.fd63 == 1 || f.e2e2 == 0 {
        // shortcut: the round's start (0x2D5088..), time over (0x2D53C0..) and mode 0 (0x2D50D4) are not ported
        return;
    }
    health(f);
    if matches!(f.e2e2, 9 | 0xA | 0xF) {
        // shortcut: the modes 9 / 0xA / 0xF (0x2D511C / 0x2D5134..) are not ported
        return;
    }
    let [a, b] = [f.sides[0].health, f.sides[1].health];
    if a == 0 || b == 0 {
        // shortcut: the K.O. (0x2D51E0.., 0x2D52B4..) is not ported
        return;
    }
    if f.fdab != 1 && !matches!(f.e2e2, 7 | 0xC | 0xD | 0x11 | 0x12) {
        timer(f);
    }
}

/// 0x2D56F0: per player the damage +0x22 taken off the health (all of it when it is less; kept in the modes 7 / 0xC /
/// 0xD / 0x11, with [64FDAB] 1 or [64E5B0] 0) and counted into the side's combo damage (while the foe's +0x5D) or the
/// damage before; else the health +0x24 gained up to the full [64E4E8] (+0x2A, [64FD68] 20).
fn health(f: &mut Fight) {
    let (fdab, e2e2) = (f.fdab, f.e2e2);
    for p in 0..2 {
        let foe = f.sides[p ^ 1].b5d;
        let s = &mut f.sides[p];
        if s.b22 != 0 {
            (s.b2a, s.fd68) = (0, 0);
            let all = s.health < s.b22;
            if all {
                s.fd80 = s.fd80.wrapping_add(s.health.into());
            } else if foe == 1 {
                s.fd78 = s.fd78.wrapping_add(s.b22.into());
            } else {
                (s.fd80, s.fd78) = (s.fd80.wrapping_add(s.fd78).wrapping_add(s.b22.into()), 0);
            }
            s.b28 = (s.fd78 as u16).wrapping_add(s.fd80 as u16);
            if fdab != 1 && !matches!(e2e2, 7 | 0xC | 0xD | 0x11 | 0x12) {
                if all {
                    s.health = 0;
                } else if s.e5b0 != 0 {
                    s.health -= s.b22;
                }
            }
            s.b22 = 0;
        } else if s.b24 != 0 {
            s.b28 = s.fd78 as u16;
            s.fd80 = 0;
            if i32::from(s.e4e8) < i32::from(s.health) + i32::from(s.b24) {
                s.b24 = s.e4e8.wrapping_sub(s.health);
            }
            s.b2a = s.b24;
            s.health = s.health.wrapping_add(s.b24);
            s.fd68 = if s.b24 != 0 { 0x14 } else { 0 };
            s.b24 = 0;
        }
    }
}

/// 0x2D5598: the round timer: [64FD50] counts the frames of a second ([64E456]); each second [64E453] one less
/// (not with [64E5A6] 5 or [64E4E0] 4), at 0 [64FD63] 1 (time over); [64E454] the hundredths shown.
/// shortcut: with [64E4E0] 0 its 0x2D5634.. (the last seconds' sounds) are not ported.
fn timer(f: &mut Fight) {
    f.fd50 = f.fd50.wrapping_add(1);
    if f.fd50 >= f.e456 {
        f.fd50 = 0;
        if f.e453 == 0 {
            f.fd63 = 1;
        } else if f.e5a6 != 5 && f.e4e0 != 4 {
            f.e453 -= 1;
        }
    }
    let n = i32::from(f.e456);
    if n != 0 {
        f.e454 = ((n - i32::from(f.fd50) - 1) * 100 / n) as u8;
    }
}
