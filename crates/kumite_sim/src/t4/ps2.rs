//! The PS2's FPU as PCSX2 runs it: each operation rounded toward zero, and newlib's sinf / cosf on it (ok_tekken4_converter's
//! `fight::ps2`): the pose's root matrix, where an ulp of the hips flips 0x1A5660's integer angle.

/// `x` (an exact result, or `s` with its error `e`) rounded toward zero to f32.
fn chop(s: f64, e: f64) -> f32 {
    let y = s as f32;
    let over = if f64::from(y) == s { e != 0.0 && (e < 0.0) == (s > 0.0) } else { f64::from(y).abs() > s.abs() };
    if over {
        f32::from_bits(y.to_bits() - 1)
    } else {
        y
    }
}
pub fn mul(a: f32, b: f32) -> f32 {
    chop(f64::from(a) * f64::from(b), 0.0)
}
pub fn add(a: f32, b: f32) -> f32 {
    let (a, b) = (f64::from(a), f64::from(b));
    let s = a + b;
    let v = s - a;
    chop(s, (a - (s - v)) + (b - v))
}
pub fn sub(a: f32, b: f32) -> f32 {
    add(a, -b)
}
fn ksin(x: f32, y: f32, iy: bool) -> f32 {
    const S: [u32; 6] = [0xBE2A_AAAB, 0x3C08_8889, 0xB950_0D01, 0x3638_EF1B, 0xB2D7_2F34, 0x2F2E_C9D3];
    let s = S.map(f32::from_bits);
    if x.to_bits() & 0x7FFF_FFFF < 0x3200_0000 && x as i32 == 0 {
        return x;
    }
    let z = mul(x, x);
    let v = mul(z, x);
    let r = add(s[1], mul(z, add(s[2], mul(z, add(s[3], mul(z, add(s[4], mul(z, s[5]))))))));
    if !iy {
        return add(x, mul(v, add(s[0], mul(z, r))));
    }
    sub(x, sub(sub(mul(z, sub(mul(0.5, y), mul(v, r))), y), mul(v, s[0])))
}
fn kcos(x: f32, y: f32) -> f32 {
    const C: [u32; 6] = [0x3D2A_AAAB, 0xBAB6_0B61, 0x37D0_0D01, 0xB493_F27C, 0x310F_74F6, 0xAD47_D74E];
    let c = C.map(f32::from_bits);
    let ix = x.to_bits() & 0x7FFF_FFFF;
    if ix < 0x3200_0000 && x as i32 == 0 {
        return 1.0;
    }
    let z = mul(x, x);
    let r = mul(z, add(c[0], mul(z, add(c[1], mul(z, add(c[2], mul(z, add(c[3], mul(z, add(c[4], mul(z, c[5])))))))))));
    if ix < 0x3E99_999A {
        return sub(1.0, sub(mul(0.5, z), sub(mul(z, r), mul(x, y))));
    }
    let qx = if ix > 0x3F48_0000 { 0.28125 } else { f32::from_bits(ix - 0x0100_0000) };
    sub(sub(1.0, qx), sub(sub(mul(0.5, z), qx), sub(mul(z, r), mul(x, y))))
}
/// newlib's __ieee754_rem_pio2f for |x| up to 2^7 pi / 2 (the turns' angles): n and x - n pi / 2 as two floats.
fn rem_pio2(x: f32) -> (i32, f32, f32) {
    let [p1, p1t, p2, p2t, p3, p3t] = [0x3FC9_0F80u32, 0x3735_4443, 0x3735_4400, 0x2E85_A308, 0x2E85_A300, 0x248D_3132].map(f32::from_bits);
    let ix = x.to_bits() & 0x7FFF_FFFF;
    let neg = x.is_sign_negative();
    if ix < 0x4016_CBE4 {
        let (z, t, n) = if neg { (add(x, p1), -1.0, -1) } else { (sub(x, p1), 1.0, 1) };
        let (z, c) = if ix & 0xFFFF_FFF0 != 0x3FC9_0FD0 { (z, p1t) } else { (sub(z, mul(t, p2)), p2t) };
        let y0 = sub(z, mul(t, c));
        return (n, y0, sub(sub(z, y0), mul(t, c)));
    }
    let t = x.abs();
    let n = add(mul(t, f32::from_bits(0x3F22_F984)), 0.5) as i32;
    let f = n as f32;
    let (mut r, mut w) = (sub(t, mul(f, p1)), mul(f, p1t));
    let mut y0 = sub(r, w);
    let high = [0x3FC9_0F00u32, 0x4049_0F00].get((n - 1) as usize).copied();
    if n >= 32 || high.is_none_or(|h| ix & 0xFFFF_FF00 == h) {
        let j = (ix >> 23) as i32;
        let e = |y: f32| j - (y.to_bits() >> 23 & 0xFF) as i32;
        if e(y0) > 8 {
            let t = r;
            (r, w) = (sub(t, mul(f, p2)), mul(f, p2));
            w = sub(mul(f, p2t), sub(sub(t, r), w));
            y0 = sub(r, w);
            if e(y0) > 25 {
                let t = r;
                w = mul(f, p3);
                r = sub(t, w);
                w = sub(mul(f, p3t), sub(sub(t, r), w));
                y0 = sub(r, w);
            }
        }
    }
    let y1 = sub(sub(r, y0), w);
    if neg {
        (-n, -y0, -y1)
    } else {
        (n, y0, y1)
    }
}
/// newlib's sinf (0x298770) on the PS2's FPU.
pub fn sin(x: f32) -> f32 {
    if x.to_bits() & 0x7FFF_FFFF <= 0x3F49_0FD8 {
        return ksin(x, 0.0, false);
    }
    let (n, y0, y1) = rem_pio2(x);
    match n & 3 {
        0 => ksin(y0, y1, true),
        1 => kcos(y0, y1),
        2 => -ksin(y0, y1, true),
        _ => -kcos(y0, y1),
    }
}
/// newlib's cosf (0x2985C8) on the PS2's FPU.
pub fn cos(x: f32) -> f32 {
    if x.to_bits() & 0x7FFF_FFFF <= 0x3F49_0FD8 {
        return kcos(x, 0.0);
    }
    let (n, y0, y1) = rem_pio2(x);
    match n & 3 {
        0 => kcos(y0, y1),
        1 => -ksin(y0, y1, true),
        2 => -kcos(y0, y1),
        _ => ksin(y0, y1, true),
    }
}
/// A turn (65536 a turn) as the pose takes it (0x1837F0): its negative as an s16, times 2 pi / 65536.
pub fn angle(t: u16) -> f32 {
    mul(f32::from(t.wrapping_neg() as i16), f32::from_bits(0x38C9_0FDB))
}

#[cfg(test)]
mod tests {
    /// Christie's stance turned 16383 (the converter's row 13 of `t4_turns21_christie.json`): sinf / cosf and their sums
    /// rounded toward zero as PCSX2's hips show them.
    #[test]
    fn the_ps2_fpu_rounds_toward_zero() {
        use super::{add, angle, cos, sin};
        let a = angle(16383);
        assert_eq!((sin(a), cos(a)), (-0.99999994, 9.5919764e-5));
        assert_eq!(add(1.0, -1.0 / 1073741824.0), 0.99999994);
        assert_eq!(add(-1.0, 1.0 / 1073741824.0), -0.99999994);
    }
}
