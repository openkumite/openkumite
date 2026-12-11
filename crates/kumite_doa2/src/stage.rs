//! What a stage's own draw code shows of it by the camera (drawing only: nothing here is fought with).

use crate::vmath::normalize;
use serde_json::Value;

/// A wall chunk 0x32E568 (stage 12's draw) shows by the eye: its point and outward normal (the stage's frame, the
/// floor at y 0), and whether it fades in (record +0xB == 0).
#[derive(Clone, Debug, PartialEq)]
pub struct Wall {
    pub chunk: u32,
    pub point: [f32; 3],
    pub normal: [f32; 3],
    pub fade: bool,
}

/// A stage's walls (stage_data/index.json's "walls"; none, or not that shape: none).
pub fn walls(v: &Value) -> Vec<Wall> {
    let f3 = |v: &Value| Some([v[0].as_f64()? as f32, v[1].as_f64()? as f32, v[2].as_f64()? as f32]);
    let wall = |w: &Value| Some(Wall { chunk: u32::try_from(w["chunk"].as_u64()?).ok()?, point: f3(&w["point"])?, normal: f3(&w["normal"])?, fade: w["fade"].as_bool()? });
    v.as_array().map(|a| a.iter().filter_map(wall).collect()).unwrap_or_default()
}

impl Wall {
    /// 0x32E6E8..: d = normalize(eye - point) . normal (0x379648, 0x3793F0); a fading wall is drawn whole at d >= 0.5,
    /// by 2 d through 0x2A9308 above 0, else not; the others whole at d >= 0. None: not drawn.
    pub fn alpha(&self, eye: [f32; 3]) -> Option<f32> {
        let v = normalize([eye[0] - self.point[0], eye[1] - self.point[1], eye[2] - self.point[2], 0.0]);
        let d = (v[0] * self.normal[0] + v[1] * self.normal[1]) + v[2] * self.normal[2];
        match self.fade {
            true if d < 0.5 && 0.0 < d => Some(d + d),
            true => (0.5 <= d).then_some(1.0),
            false => (0.0 <= d).then_some(1.0),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // tests: a failure stops them
mod tests {
    use super::*;

    #[test]
    fn a_wall_shows_to_an_eye_in_front_and_fades_at_a_slant() {
        let w = |fade| Wall { chunk: 0, point: [0.0, 0.0, -8.0], normal: [0.0, 0.0, 1.0], fade };
        assert_eq!(w(false).alpha([0.0, 1.0, 0.0]), Some(1.0));
        assert_eq!(w(false).alpha([0.0, 1.0, -9.0]), None);
        assert_eq!(w(true).alpha([0.0, 0.0, -7.0]), Some(1.0));
        let a = w(true).alpha([4.0, 0.0, -7.0]).unwrap();
        assert!((a - 2.0 / 17f32.sqrt()).abs() < 1e-6);
        assert_eq!(w(true).alpha([4.0, 0.0, -8.0]), None);
    }
}
