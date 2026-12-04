//! The fight camera, as Evolution's `calc_rob_camera` (SLUS_206.16 0x215960) runs it in the normal case: the
//! fighters' places 11 frames old (`get_rob_cam_work` 0x217650 keeps 12), the look-at eased to their midpoint and
//! raised with the camera's distance (`calc_rc_view_pos` 0x217430), the eye at a distance from the fighters'
//! separation and turned toward the side of their line (`calc_rc_camera_pos` 0x216fb0, `rot_2DR` 0x2ed770), level
//! with the look-at. Angles s16 (65536 a turn). The throw / K.O. / replay cases (+0x20 & 0x300000, 0x563 flags) are
//! not here yet.

use glam::Vec3;
use libm::{atan2f, cosf, fabsf, sinf, sqrtf};

/// 0x43ac90..0x43acb0
const MIN_DIST: f32 = 3.45;
const DIST_MUL: f32 = 1.45;
const HEIGHT_BASE: f32 = 1.45;
const HEIGHT_MUL: f32 = 1.45;
const DIST_EASE: f32 = 0.32;
/// the frames of the fighters' places the camera is behind
const DELAY: usize = 11;

fn s16(a: f32) -> i32 {
    (a / core::f32::consts::TAU * 65536.0) as i32 as i16 as i32
}

fn rad(a: i32) -> f32 {
    a as i16 as f32 / 65536.0 * core::f32::consts::TAU
}

/// dkAtan2 (0x222cd0): an s16 angle.
fn atan2(y: f32, x: f32) -> i32 {
    s16(atan2f(y, x))
}

#[derive(Clone, Debug)]
pub struct Camera {
    /// +0xc, +0x18: the eye and the look-at (metres)
    pub eye: Vec3,
    pub target: Vec3,
    /// +0x3a: the eye's angle about the look-at
    yaw: i32,
    /// the fighters' places, newest first (0x736018, 0x736138)
    history: Vec<[Vec3; 2]>,
    /// 0x736010: the separation, kept within 0.05 m
    sep: f32,
    /// the field of view (degrees, 0x736384)
    pub fov: f32,
}

impl Camera {
    /// At the round's start, on the fighters `a`, `b` (hips heights `hips`) over the floor at `floor`: eased at once
    /// (flag 0x40: k = 1).
    pub fn new(a: Vec3, b: Vec3, hips: [f32; 2], floor: f32) -> Self {
        let mut c = Self { eye: Vec3::ZERO, target: (a + b) * 0.5, yaw: 0, history: vec![[a, b]; DELAY + 1], sep: (a - b).length(), fov: 45.0 };
        // (init_rob_camera's own place: the side of the fighters' line, as the step would turn to)
        let d = b - a;
        c.yaw = 0x8000 - (atan2(d.x, -d.z) + 0x4000);
        c.target.y = floor + 1.0;
        c.eye = c.target + Vec3::new(0.0, 0.0, 1.0);
        c.step(a, b, hips, floor, 1.0);
        c.step(a, b, hips, floor, 1.0);
        c
    }

    /// One frame with the fighters at `a`, `b` (F+0x98: the hips over the floor, in the air the root), their hips'
    /// heights now `hips` (F+0x90) and the floor at `floor`; `k` the ease (0.1 in a fight).
    pub fn step(&mut self, a: Vec3, b: Vec3, hips: [f32; 2], floor: f32, k: f32) {
        // (the first the one further left on the screen: +0xc8, its projected x)
        let right = (self.target - self.eye).cross(Vec3::Y);
        let (a, b) = if (a - b).dot(right) <= 0.0 { (a, b) } else { (b, a) };
        self.history.rotate_right(1);
        if let Some(h) = self.history.first_mut() {
            *h = [a, b];
        }
        let [pa, pb] = self.history.get(DELAY).copied().unwrap_or([a, b]);
        let snap = fabsf(k - 1.0) < 1.2e-7;
        let d = (self.eye - self.target).length();
        // calc_rc_view_pos: the look-at toward the midpoint, raised with the camera's distance
        let want = pa * 0.5 + pb * 0.5;
        self.target = if snap { want } else { want * k + self.target * (1.0 - k) };
        let y = 0.009_471 + 0.285_714 * d + floor;
        self.target.y = if fabsf(self.target.y - y) > 0.005 { y } else { self.target.y };
        self.target.y = self.target.y.max(floor + 1.0);
        // calc_rc_camera_pos: the distance from the separation (and the heights apart), the angle eased to the side
        let v = Vec3::new(pb.x - pa.x, 0.0, pb.z - pa.z);
        let sep = sqrtf(v.x * v.x + v.z * v.z);
        if fabsf(sep - self.sep) >= 0.05 {
            self.sep = sep;
        }
        // (the heights apart: the fighters' hips now, F+0x90, not the places kept: PCSX2, a launched Brad's 0x98 is 1.25 m
        // up, the camera stays at 3.45)
        let dh = fabsf(hips[1].max(floor) - hips[0].max(floor));
        let dist = (HEIGHT_BASE + dh * HEIGHT_MUL).max(self.sep) * DIST_MUL;
        let dist = dist.max(MIN_DIST);
        let s4 = (0x8000 - self.yaw) as i16 as i32;
        let ang = (atan2(v.x, -v.z) + 0x4000) as i16 as i32;
        let diff = (ang - s4) as i16 as i32;
        let mut s3 = if (-0x7ff..0x800).contains(&diff) {
            (diff as f32 * 0.05) as i32
        } else if diff > 0 {
            diff - 0x800
        } else {
            diff + 0x800
        };
        let f2 = (DIST_EASE * fabsf(d - dist)).min(1.0);
        s3 += (f2 * (diff - s3) as f32) as i32;
        let a0 = (s4 + s3) as i16 as i32;
        // rot_2DR: the eye `dist` from the look-at at the angle a0
        let r = rad(a0);
        let want = Vec3::new(self.target.x + sinf(r) * dist, self.target.y, self.target.z - cosf(r) * dist);
        self.eye = if snap { want } else { want * k + self.eye * (1.0 - k) };
        self.eye.y = self.target.y;
        self.yaw = atan2(self.eye.x - self.target.x, self.eye.z - self.target.z);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PCSX2 (training, save state 16: Akira at x -0.99, Brad at 1.006 on the floor at 4 m): the eye (0, 5, 3.45),
    /// the look-at (0, 5, 0), the field of view 45.
    #[test]
    fn the_round_starts_as_on_the_ps2() {
        let c = Camera::new(Vec3::new(-0.99, 4.0, 0.0), Vec3::new(1.006, 4.0, 0.0), [5.0, 5.03], 4.0);
        assert!((c.eye - Vec3::new(0.0, 5.0, 3.45)).length() < 0.01, "{}", c.eye);
        assert!((c.target - Vec3::new(0.0, 5.0, 0.0)).length() < 0.01, "{}", c.target);
        assert_eq!(c.fov, 45.0);
    }
}
