//! The skeleton task (SLUS_200.71 0x2995E8, per player each frame after the motion task): a position jump drawn out,
//! the body's matrix from the position and yaw, the limbs' ends through it set on the ground's slope (0x299A80), the
//! pelvis, chest and head bones from the pose (0x299E48), the feet's tilt, the limbs' roots, their bones by two-bone
//! IK (0x29CED8), and the body's hit shape 15 (0x292440). Read op by op from the executable (doa2core RE.md "Session
//! 10"); the VU0 maths as crate::vmath.

use crate::chooser::{Common, Fighter};
use crate::commands::Fight;
use crate::ground::Ground;
use crate::vmath::{acos, atan2, cos16, div, normalize, sin16, Mat};

/// A player's skeleton: what 0x2995E8 builds and keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Body {
    /// [64F1B0 + 4p] the yaw the body is drawn at
    pub yaw: i32,
    /// [64F118 + p] (the feet tilt the body: +0x4B == 1 and not state 0xA unless [64F100] == 1), [64F158 + 4p] the
    /// tilt and [64F15A + 4p] its heading
    pub f118: i8,
    pub tilt: i16,
    pub tilt_at: i16,
    /// [64F348 + p] (1: the hit shapes mirrored)
    pub mirror: u8,
    /// 0x52FE20 + 0x1Cp: a position jump drawn out (x, z where it was, the step, what is left; its frames +0x18 and
    /// mode +0x1A are crate::script::Script's x2fe38 / x2fe3a) and +0x19 the frame
    pub shift: [f32; 6],
    pub shift_k: u8,
    /// 0x52FEC4 + 16p: the root's height step (0x52FEA4) kept
    pub rise: f32,
    /// 0x48C3E0 + 0x40p the body's matrix, 0x48C4E0 + 0x5C0p the 23 bones (0 chest, 1 head, 2 pelvis; the limbs' in
    /// `LIMB_BONES`)
    pub root: Mat,
    pub bones: [Mat; 23],
    /// 0x530D50 + 0x200p: the limbs (right arm, left arm, right leg, left leg)
    pub limbs: [Limb; 4],
    /// 0x531150 + 16p / 0x531170 + 16p: the pelvis's z and y axes (0x2921B8)
    pub fwd: [f32; 4],
    pub up: [f32; 4],
    /// the hit shapes 0x292440 puts: spheres 0x48B360 + 0x100p (x, y, z, w) with radii 0x48B560 + 0x40p, capsules
    /// 0x48B7B0 + 0x200p (two ends) with radii 0x48BBB0 + 0x40p
    pub spheres: [[f32; 4]; 16],
    pub radius: [f32; 16],
    pub capsules: [[[f32; 4]; 2]; 16],
    pub cap_radius: [f32; 16],
    /// f32 [48F304 + 0x110p] (the tilt's side compares the pelvis's z axis's y with it)
    pub x8f304: f32,
}

/// A limb's IK record (0x80 bytes): the end's distance from the root (+4) and its square (+8), the two bones' lengths
/// (+0xC, +0x10), the reach (+0x14) and its square (+0x18), the lengths' squares (+0x1C, +0x20), the root (+0x30),
/// the reference skeleton's root turned with the body (+0x40), the end (+0x50) and the hinge's direction (+0x70).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Limb {
    pub len: f32,
    pub len2: f32,
    pub upper: f32,
    pub lower: f32,
    pub reach: f32,
    pub reach2: f32,
    pub upper2: f32,
    pub lower2: f32,
    pub root: [f32; 4],
    pub fix: [f32; 4],
    pub end: [f32; 4],
    pub dir: [f32; 4],
}

/// 0x531B40: per limb its bones (upper, end, -, lower).
const LIMB_BONES: [[usize; 4]; 4] = [[14, 11, 6, 10], [8, 5, 4, 4], [12, 9, 5, 13], [6, 3, 3, 7]];
/// per limb the bone offset its root is at (0x299E48: +0xE0, +0x80, +0xC0, +0x60) and the bone it hangs from
const LIMB_ROOTS: [(usize, usize); 4] = [(14, 0), (8, 0), (12, 2), (6, 2)];
/// 0x52ED30, 0x52ECD0, 0x52ED10, 0x52ECB0: the reference skeleton's shoulders and hips
const REFERENCE_ROOTS: [[u32; 3]; 4] = [[0xBE1D_B22D, 0x3E87_AE14, 0], [0x3E1D_B22D, 0x3E87_AE14, 0], [0xBD9B_DA51, 0xBC89_A027, 0xBCD2_88CE], [0x3D9B_DA51, 0xBC89_A027, 0xBCD2_88CE]];

/// 0x2995E8: player `p`'s skeleton for the frame on ground `g`.
pub fn frame(f: &mut Fight, d: [&Fighter; 2], c: &Common, g: &Ground, p: usize) {
    if f.e4e1 != 3 {
        if f.e4df != 0 {
            if f.e452 == 0 {
                shift(f, p);
            }
            let s = &f.sides[p];
            let t = &mut f.trails[p];
            if t.b12 == 2 {
                t.b12 = 3;
            } else if t.b12 == 3 {
                t.w[0] = (f32::from_bits(t.w[0]) - s.mp.delta[0]).to_bits();
                t.w[2] = (f32::from_bits(t.w[2]) - s.mp.delta[2]).to_bits();
                t.h10 = t.h10.wrapping_add(1);
            }
        }
        let s = &mut f.sides[p];
        (s.mp.delta[0], s.mp.delta[2], s.sk.rise) = (0.0, 0.0, s.mp.delta[1]);
    }
    let s = &mut f.sides[p];
    let mut m = Mat::IDENTITY;
    m.translate(s.pos);
    m.rot_y(s.sk.yaw);
    if f.e4e1 == 3 {
        // 0x299D88: the hinges' directions only, unturned
        let pose = s.mp.poses[usize::from(s.mp.cur)];
        for (l, pl) in s.sk.limbs.iter_mut().zip(pose.limbs) {
            let [x, y, z] = hinge(pl.hinge);
            (l.dir[0], l.dir[1], l.dir[2]) = (x, y, z);
        }
    } else {
        ends(f, g, p, &m);
    }
    let (e452, s) = (f.e452, &mut f.sides[p]);
    m.translate([0.0, s.mp.delta[1], 0.0]);
    let sc = &mut s.sc;
    if sc.f2c0 != 0 {
        m.scale([sc.f2c8, 1.0, sc.f2c8]);
        if e452 == 0 {
            sc.f2c8 += sc.f2d0;
            if 1.0 < sc.f2c8 {
                (sc.f2c8, sc.f2c0, sc.f2d0) = (1.0, 0, 0.0);
            }
            if sc.f2c8 < 0.0 {
                (sc.f2d0, sc.f2c0, sc.f2c8) = (0.0, 1, 0.0);
            }
        }
    }
    s.sk.root = m;
    bones(f, c, g, p, m);
    if (1..=2).contains(&f.e4df) && f.e4e1 != 5 && f.e4e1 != 3 {
        let sk = &f.sides[p].sk;
        let mut m = sk.root;
        if sk.f118 != 0 {
            m.rot_x(if 0.0 < sk.fwd[1] - sk.x8f304 { sk.tilt.into() } else { -i32::from(sk.tilt) });
        }
        hit_shape(f, d[p], p, 15, &m);
    }
}

/// The jump of 0x52FE20 (mode 1 starts it: the player goes back to where it was, [64E570] / [64E574] added to that,
/// and covers what is left in +0x18 frames, a share of it each frame).
fn shift(f: &mut Fight, p: usize) {
    let (e570, e574) = (f.e570, f.e574);
    let s = &mut f.sides[p];
    let (n, mode) = (s.sc.x2fe38, s.sc.x2fe3a);
    let (pos, sh) = (&mut s.pos, &mut s.sk.shift);
    if mode == 0 || n == 0 {
        (sh[1], sh[0], sh[3], sh[2]) = (pos[2], pos[0], 0.0, 0.0);
        return;
    }
    if mode == 1 {
        if e570 != 0.0 {
            sh[0] += e570;
        }
        if e574 != 0.0 {
            sh[1] += e574;
        }
        let (x, z) = (pos[0], pos[2]);
        let (dx, dz) = (x - sh[0], z - sh[1]);
        (sh[0], sh[1], s.sk.shift_k) = (x, z, 1);
        (pos[0], pos[2], sh[4], sh[5]) = (x - dx, z - dz, dx, dz);
    }
    s.sc.x2fe3a = mode.wrapping_add(1);
    let (k, n) = (f32::from(s.sk.shift_k), f32::from(n));
    let (dz, dx) = (sh[5] * k / n, sh[4] * k / n);
    pos[2] += dz;
    pos[0] += dx;
    (sh[3], sh[2]) = (dz, dx);
    sh[4] -= dx;
    sh[5] -= dz;
    if s.sk.shift_k < s.sc.x2fe38 {
        s.sk.shift_k += 1;
    } else {
        s.sc.x2fe3a = 0;
    }
}

/// A hinge (elevation, azimuth) as a direction.
fn hinge(h: [i32; 2]) -> [f32; 3] {
    let ce = cos16(h[0]);
    [ce * sin16(h[1]), -sin16(h[0]), ce * cos16(h[1])]
}

/// 0x299A80: the limbs' ends and hinge directions through the body's matrix `m`, then set on the ground's slope
/// (the legs' ends' heights about the body's; not when [64FBB0] is 1, nor with [64E312] 1 and [64FBB0] 0; in state 9
/// lying on the floor the ends kept 0.1 above it).
fn ends(f: &mut Fight, g: &Ground, p: usize, m: &Mat) {
    let (e312, e4e1) = (f.e312, f.e4e1);
    let story = e4e1 == 4 && story_hold(f, p);
    let s = &mut f.sides[p];
    let pose = s.mp.poses[usize::from(s.mp.cur)];
    for (l, pl) in s.sk.limbs.iter_mut().zip(pose.limbs) {
        l.end = m.apply(pl.pos, 1.0);
        l.dir = m.apply(hinge(pl.hinge), 0.0);
    }
    let ls = &mut s.sk.limbs;
    if s.fbb0 != 1 && (e312 != 1 || s.fbb0 != 0) {
        let h = g.height(s.pos[0], s.pos[2]);
        let (x2, z2) = (ls[2].end[0], ls[2].end[2]);
        let d2 = g.height(x2, z2) - h;
        let (x3, z3) = (ls[3].end[0], ls[3].end[2]);
        let d3 = g.height(x3, z3) - h;
        let (dx, dz) = (x2 - x3, z2 - z3);
        let n = dx * dx + dz * dz;
        let (dz, dx) = (div(dz, n), div(dx, n));
        let d = d2 - d3;
        // (0x2C76E8 in the story: only the legs)
        for l in &mut ls[if story { 2 } else { 0 }..] {
            let t = dx * (l.end[0] - x3) + dz * (l.end[2] - z3);
            l.end[1] += d * t + d3;
        }
    }
    if s.state == 9 && s.b4b != 0 && s.b46 != 0 && s.fbb0 != 1 {
        for l in ls.iter_mut() {
            // [64B488]
            let h = g.height(l.end[0], l.end[2]) + f32::from_bits(0x3DCC_CCCD);
            if l.end[1] < h {
                l.end[1] = h;
            }
        }
    }
}

/// 0x2C76E8: state 0xD with [64FCF0 + p] 1 and the action [64FD00 + 2p].
fn story_hold(f: &Fight, p: usize) -> bool {
    let s = &f.sides[p];
    s.state == 0xD && s.fcf0 == 1 && s.action == s.fd00
}

/// 0x299E48: the pelvis (pose rotation C) and chest (A, at the bone offset 0) bones, the head (0x295A90), the tilt of
/// the feet's ground, the limbs' roots (with the reference skeleton's turned along when a move's first frame turned
/// the body, [64F110]), then the limbs' bones (0x29CED8).
fn bones(f: &mut Fight, c: &Common, g: &Ground, p: usize, mut m: Mat) {
    let (e4e1, e452) = (f.e4e1, f.e452);
    let s = &mut f.sides[p];
    let off = c.bones.get(usize::from(s.chr)).copied().unwrap_or_default();
    let cur = usize::from(s.mp.cur);
    let rot = s.mp.poses[cur].rot;
    m.rot_z(rot[2][2]);
    m.rot_y(rot[2][1]);
    m.rot_x(rot[2][0]);
    s.sk.bones[2] = m;
    // 0x2921B8
    (s.sk.fwd, s.sk.up) = (m.apply([0.0, 0.0, 1.0], 1.0), m.apply([0.0, 1.0, 0.0], 1.0));
    m.translate(off[0]);
    m.rot_z(rot[0][2]);
    m.rot_y(rot[0][1]);
    m.rot_x(rot[0][0]);
    s.sk.bones[0] = m;
    // shortcut: the head 0x295A90 (bone 1 and the eyes 15 / 16, the look record 0x52FC90) is not ported yet: next.
    let tilts = if e4e1 == 3 {
        s.sk.f118
    } else {
        s.sk.f118 = i8::from(s.b4b == 1 && (s.state != 0xA || s.sc.f100 == 1));
        s.sk.f118
    };
    if tilts != 0 {
        tilt(s, g);
    }
    let pose = &mut s.mp.poses[cur];
    let turn = e4e1 != 3 && e452 == 0 && s.sc.f110 as i8 != 0 && s.sc.f1a0 == 0 && pose.frame > 0;
    let (sn, cs) = if turn {
        s.sc.f110 = 1;
        pose.frame = 0;
        (sin16(s.sk.yaw & 0xFFFF), cos16(s.sk.yaw & 0xFFFF))
    } else {
        (0.0, 0.0)
    };
    for (k, &(at, bone)) in LIMB_ROOTS.iter().enumerate() {
        let m = s.sk.bones[bone];
        let l = &mut s.sk.limbs[k];
        l.root = m.apply(off[at], 1.0);
        if turn {
            l.fix = m.apply(REFERENCE_ROOTS[k].map(f32::from_bits), 1.0);
            let (dx, dz) = (l.root[0] - l.fix[0], l.root[2] - l.fix[2]);
            l.end[0] += dx;
            l.end[2] += dz;
            let pl = &mut pose.limbs[k];
            pl.pos[2] += dz * cs + dx * sn;
            pl.pos[0] += dx * cs - dz * sn;
        }
    }
    ik(f, g, p);
}

/// The tilt of 0x299E48: the ground's heights under the head and the pelvis (their bones' origins) give a tilt about
/// a heading; within [64B48C] / [64B490] of the height between them, faded out past [64B494] / [64B49C] over [64B498]
/// / [64B4A0]; bones 0, 1, 2, 15, 16 turned by it about the pelvis's ground point.
fn tilt(s: &mut crate::commands::Side, g: &Ground) {
    let sk = &mut s.sk;
    let ([x1, y1, z1, _], [x2, y2, z2, _]) = (sk.bones[1].0[3], sk.bones[2].0[3]);
    let (h1, h2) = (g.height(x1, z1), g.height(x2, z2));
    let (mut t, mut at) = (0, 0);
    if h1 != h2 {
        let (dx, dz) = (x1 - x2, z1 - z2);
        at = i32::from(atan2(dx, dz));
        let (sn, cs) = (sin16(at), cos16(at));
        let (fz, fx) = (dz * cs, dx * sn);
        t = i32::from(atan2(h1 - h2, fx + fz));
        if t > 0x7FFF {
            t -= 0x10000;
        }
        let dy = y1 - y2;
        let k = |b: u32| f32::from_bits(b);
        // [64B48C] 0.3, [64B490] -0.3, [64B494] 0.1 over [64B498] 0.2, [64B49C] -0.1 over [64B4A0] -0.2
        if k(0x3E99_999A) < dy || dy < k(0xBE99_999A) {
            (t, at) = (0, 0);
        } else if k(0x3DCC_CCCD) < dy {
            t = (t as f32 * (-(dy - k(0x3DCC_CCCD)) / k(0x3E4C_CCCE))) as i32;
        } else if dy < k(0xBDCC_CCCD) {
            t = (t as f32 * (-(dy - k(0xBDCC_CCCD)) / k(0xBE4C_CCCE))) as i32;
        }
    }
    (sk.tilt, sk.tilt_at) = (t as i16, at as i16);
    if t == 0 {
        return;
    }
    let mut m = Mat::IDENTITY;
    m.translate([x2, h2, z2]);
    m.rot_y(at);
    m.rot_x(-t);
    m.rot_y(-at);
    m.translate([-x2, -h2, -z2]);
    for b in [0, 1, 2, 15, 16] {
        sk.bones[b] = sk.bones[b].mul(&m);
    }
}

/// 0x29CED8: each limb's bones by two-bone IK: the end pulled in to the reach, the angles at the root and the joint
/// by the law of cosines (negated for the right limbs), the plane by the hinge's direction; the end bone at the end
/// (the legs' turned to the ground's normal), with the body's yaw and the pose's limb rotation.
fn ik(f: &mut Fight, g: &Ground, p: usize) {
    let s = &mut f.sides[p];
    let (yaw, scaled, sx) = (s.sk.yaw, s.sc.f2c0 != 0, s.sc.f2c8);
    let pose = s.mp.poses[usize::from(s.mp.cur)];
    // [64B4AC]
    let eps = f32::from_bits(0x3A7E_4799);
    let body = |m: &mut Mat, root: [f32; 4]| {
        *m = Mat::IDENTITY;
        m.translate([root[0], root[1], root[2]]);
        if scaled {
            m.scale([sx, 1.0, sx]);
        }
    };
    for (i, bones) in LIMB_BONES.iter().enumerate() {
        let l = &mut s.sk.limbs[i];
        let d = [l.end[0] - l.root[0], l.end[1] - l.root[1], l.end[2] - l.root[2]];
        l.len2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2] + eps;
        l.len = l.len2.abs().sqrt();
        let r2 = normalize([d[0], d[1], d[2], 0.0]);
        let (mut a, mut b);
        if l.reach < l.len {
            (a, b) = (0, 0);
            let k = div(l.reach, l.len);
            for j in 0..3 {
                l.end[j] = l.root[j] + (l.end[j] - l.root[j]) * k;
            }
            (l.len, l.len2) = (l.reach, l.reach2);
        } else if eps < l.len {
            a = i32::from(acos(div(l.len2 + l.upper2 - l.lower2, (l.len + l.len) * l.upper)));
            b = i32::from(acos(div(l.len2 + l.lower2 - l.upper2, (l.len + l.len) * l.lower)));
        } else {
            (a, b) = (0x4000, 0x4000);
        }
        if i == 0 || i == 2 {
            (a, b) = (-a & 0xFFFF, -b & 0xFFFF);
        }
        let mut m = Mat::IDENTITY;
        body(&mut m, l.root);
        let mut r1 = [l.dir[0], l.dir[1], l.dir[2]];
        let dot = r1[0] * r2[0] + r1[1] * r2[1] + r1[2] * r2[2];
        r1[2] -= dot * r2[2];
        r1[0] -= dot * r2[0];
        r1[1] -= dot * r2[1];
        let r1 = normalize([r1[0], r1[1], r1[2], 0.0]);
        let r0 = [r1[1] * r2[2] - r1[2] * r2[1], r1[2] * r2[0] - r1[0] * r2[2], r1[0] * r2[1] - r1[1] * r2[0], 0.0];
        m = Mat([r0, r1, r2, [0.0, 0.0, 0.0, 1.0]]).mul(&m);
        m.rot_y(a);
        s.sk.bones[bones[0]] = m;
        m.translate([0.0, 0.0, l.upper]);
        m.rot_y(-a - (b - 0x8000));
        s.sk.bones[bones[3]] = m;
        body(&mut m, l.root);
        m.translate([l.end[0] - l.root[0], l.end[1] - l.root[1], l.end[2] - l.root[2]]);
        if i >= 2 {
            let [nx, ny, nz] = g.normal(l.end[0], l.end[2]);
            if nx != 0.0 || nz != 0.0 {
                let h = (nx * nx + nz * nz).abs().sqrt();
                let (turn, lean) = (i32::from(atan2(nx, nz)), i32::from(atan2(h, ny)));
                m.rot_y(turn);
                m.rot_x(lean);
                m.rot_y(-turn);
            }
        }
        m.rot_y(yaw);
        let r = pose.limbs[i].rot;
        m.rot_z(r[2]);
        m.rot_y(r[1]);
        m.rot_x(r[0]);
        s.sk.bones[bones[1]] = m;
    }
}

/// 0x292440 (the player's hit-shape pair `slot` (0x48C290 + 0x20p): kind 1 a sphere 0x292488, 3 a capsule 0x292538,
/// by its index into bin [16] / [14]): the shape through `m` (x mirrored by [64F348], z negated).
fn hit_shape(f: &mut Fight, d: &Fighter, p: usize, slot: usize, m: &Mat) {
    let s = &mut f.sides[p];
    let [kind, at] = s.sc.hp20[slot];
    let mirror = s.sk.mirror != 0;
    let sk = &mut s.sk;
    match kind {
        1 => {
            let Some(&[x, y, z, r]) = d.spheres.get(usize::from(at)) else { return };
            sk.spheres[slot] = m.apply([if mirror { -x } else { x }, y, -z], 1.0);
            sk.radius[slot] = r;
        }
        3 => {
            let Some(&[x, y, z, x2, y2, z2, r]) = d.capsules.get(usize::from(at)) else { return };
            let (x, x2) = if mirror { (0.0 - x, 0.0 - x2) } else { (x, x2) };
            sk.capsules[slot] = [m.apply([x, y, -z], 1.0), m.apply([x2, y2, -z2], 1.0)];
            sk.cap_radius[slot] = r;
        }
        _ => {}
    }
}
