//! What a stage's own draw code shows of it by the camera (drawing only: nothing here is fought with).

use crate::vmath::{normalize, sin16, Mat};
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

/// Stage 9's draw code 0x325578's state: its clock [6530E8], the clock 0x329F20 placed the shaft by (a replay's record
/// sets the clock after it), its turn [6530F8] (0x8000 in the intro's second side's turn), the moving object's place
/// [67FA08] (0..8) and the camera's yaw [64E46C].
#[derive(Clone, Copy, Debug)]
pub struct Nine {
    pub t: i32,
    pub shaft: i32,
    pub turn: i32,
    pub pick: i32,
    pub yaw: i32,
}

impl Nine {
    /// The fight's after its step, the clock `before` it: in a replay ([64E4E1] 3) the clock is the record's, set after
    /// 0x329F20 placed the shaft by the one before. shortcut: the moving object's place [67FA08] taken as 1 (not drawn;
    /// the game's is 0 an eighth of the time): keeping it in the Fight needs its RAM fixtures made again (their hash is
    /// the Fight's every field); upgrade with their next making.
    pub fn of(f: &crate::commands::Fight, before: i32) -> Nine {
        let turn = if f.x3100[0] == 2 && f.x3100[1] != 2 { 0x8000 } else { 0 };
        Nine { t: f.x30e8, shaft: if f.e4e1 == 3 { before } else { f.x30e8 }, turn, pick: 1, yaw: f.cam.e46c }
    }
}

/// 0x5E7828 / 0x5E7838 / 0x5E7848 / 0x5E7858: where the shaft is at the clock's 0x5DB, 0x707 and 0x77F, and the
/// moving object's start.
const STOP: [[f32; 3]; 4] = [[0.0, 20.0, 71.0], [0.0, 45.0, 121.0], [0.0, 70.0, 171.0], [63.0, 26.75, 79.5]];

/// 0x329F20: where the shaft has gone by clock `t` ([67F9C0]: down 20 by 0x3BF, along by 0x5DB, then on and on) and
/// the moving object's place ([67F9D0], from 0x707).
fn travel(t: i32) -> ([f32; 3], [f32; 3]) {
    let [a, b, c, e] = STOP;
    let p = match t {
        ..0x21B => [0.0; 3],
        0x21B..0x3BF => [0.0, 20.0 / 420.0 * (t - 0x21B) as f32, 0.0],
        0x3BF..0x3FB => [0.0, 20.0, 0.0],
        0x3FB..0x5DB => {
            let s = (t - 0x3FB) as f32;
            [a[0] / 480.0 * s, (a[1] - 20.0) / 480.0 * s + 20.0, a[2] / 480.0 * s]
        }
        0x5DB..0x617 => a,
        0x617..0x707 => {
            let s = (t - 0x617) as f32;
            let s = s * s / 57600.0;
            std::array::from_fn(|k| (b[k] - a[k]) * s + a[k])
        }
        _ => {
            let (s, d) = ((t - 0x707) as f32, std::array::from_fn::<f32, 3, _>(|k| (c[k] - b[k]) / 120.0));
            return (std::array::from_fn(|k| d[k] * s + b[k]), [e[0], d[1] * 3.5 * s + e[1], d[2] * 3.5 * s + e[2]]);
        }
    };
    (p, e)
}

/// 0x5E71F8 / 0x5E71B8 / 0x5E7178 / 0x5E72C0 / 0x5E7258 / 0x5E7278 / 0x5E7370 / 0x5E73F8 / 0x5E7410: stage 9's chunk
/// lists (table numbers).
const L71F8: [u32; 24] = [18, 20, 21, 22, 23, 24, 28, 73, 74, 75, 76, 86, 87, 88, 89, 139, 140, 160, 161, 162, 163, 178, 185, 186];
const L71B8: [u32; 15] = [19, 29, 26, 27, 56, 57, 78, 146, 147, 148, 149, 150, 187, 188, 189];
const L7178: [u32; 15] = [60, 61, 62, 63, 81, 151, 152, 153, 159, 164, 165, 179, 180, 182, 183];
const L72C0: [u32; 43] = [
    77, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 6, 7, 8, 9, 10, 11, 171, 173, 176, 80, 30, 31,
    32, 141,
];
const L7258: [u32; 8] = [129, 130, 131, 132, 133, 167, 170, 175];
const L7278: [u32; 17] = [124, 120, 121, 122, 123, 125, 126, 127, 128, 154, 155, 156, 157, 158, 168, 174, 177];
const L7370: [u32; 32] = [34, 35, 36, 37, 38, 39, 45, 46, 47, 52, 55, 119, 124, 129, 130, 131, 132, 133, 114, 115, 116, 117, 118, 170, 171, 175, 176, 80, 30, 31, 32, 141];
const L73F8: [u32; 5] = [4, 3, 2, 1, 0];

/// The matrix 0x325578 draws with and what it has drawn: (chunk table number, matrix).
struct Pen {
    m: Mat,
    out: Vec<(u32, Mat)>,
}

impl Pen {
    fn draw(&mut self, k: &[u32]) {
        self.out.extend(k.iter().map(|&k| (k, self.m)));
    }

    /// 0x325CB0 / 0x325B20's end / 0x325A90's: the shaft's rungs 80 and 141 up a tile, 5 by 10 apart.
    fn rungs(&mut self, n: usize, both: bool) {
        for _ in 0..n {
            self.m.translate([0.0, 5.0, 10.0]);
            self.draw(if both { &[80, 141] } else { &[141] });
        }
    }

    /// 0x325B20: a shaft tile (the lists the camera's yaw `yaw` faces; `top`: without its rungs).
    fn tile(&mut self, yaw: i32, top: bool) {
        self.draw(&[119]);
        self.draw(&L72C0);
        let v = yaw as u32;
        if v.wrapping_sub(0x9000) >= 0x3001 {
            self.draw(&L7258);
        }
        if v.wrapping_sub(0x7000) >= 0x5001 {
            self.draw(&L7278);
        }
        if v.wrapping_sub(0x2001) <= 0xBFFE && !top {
            self.rungs(4, true);
            self.m.translate([0.0, -20.0, -40.0]);
        }
    }
}

/// What stage 9's draw code 0x325578 draws: the shaft moving past by the clock (0x329F20), from its tiles 25 up and 50
/// along apart, then the lift standing (its doors and lamps). shortcut: the clock's first 0x21B (the intro's opening
/// doors, 0x325FC4's and 0x3267A0's tables), the flare 0x32A748 (chunk 233, by the camera), the lamps' states
/// (0x328908; all lit, 0x23 0), the door shown [6530F0] (all, -1: the only one seen) and the draws' colours and blending (0x2A9EA8, 0x30AC98) are not ported.
pub fn nine(n: &Nine) -> Vec<(u32, Mat)> {
    let t = n.t;
    let (p, q) = travel(n.shaft);
    let mut s0 = Mat::IDENTITY;
    s0.translate([-p[0], 1.0 - p[1], -p[2]]);
    s0.rot_y(n.turn);
    let mut d = Pen { m: s0, out: Vec::new() };
    // 0x327BA8: the lift's shaft walls, the cage going down (till 0x437) and its two wheels turning
    let walls = |d: &mut Pen| {
        d.m = s0;
        if t >= 0x1F {
            d.draw(&[25]);
        }
        d.draw(&L71F8);
        d.draw(&L71B8);
        if t < 0x437 {
            let y = (t - 0x21B) as f32 * -0.047_619_05;
            d.m.translate([0.0, y, 0.0]);
            d.draw(&[79]);
            for (x, a) in [(-4.125, t << 9), (4.125, (-t) << 9)] {
                d.m = s0;
                d.m.translate([x, y + 33.5, 15.5]);
                d.m.rot_y(a);
                d.draw(&[82, 90]);
            }
        }
    };
    // 0x327DE8: the gates sliding open (0x3BF..0x437) and shut (0x5DB..0x653)
    let gates = |d: &mut Pen| {
        d.m = s0;
        d.draw(&L7178);
        let x = match t {
            ..0x3BF => 0.0,
            0x3BF..0x437 => (t - 0x3BF) as f32 * -0.25,
            0x437..0x5DB => -30.0,
            0x5DB..0x653 => (t - 0x5DB) as f32 * 0.25 + -30.0,
            _ => 0.0,
        };
        d.m.translate([x, 0.0, 0.0]);
        d.draw(&[58]);
        d.m.translate([x * -2.0, 0.0, 0.0]);
        d.draw(&[59]);
    };
    // 0x325A90: the tile's top
    let top = |d: &mut Pen| {
        d.draw(&[80, 141, 170, 171, 77]);
        d.rungs(2, false);
    };
    let up = [0.0, 25.0, 50.0];
    match t {
        // shortcut: 0x3267A0 (the pit's machinery before 0x437) is not ported
        ..0x437 => {
            walls(&mut d);
            gates(&mut d);
        }
        0x437..0x514 => {
            walls(&mut d);
            gates(&mut d);
            d.m = s0;
            // 0x325CB0: the shaft's foot
            d.draw(&L7370);
            d.draw(&[53, 54]);
            d.rungs(4, true);
            d.m.translate([0.0, -20.0, -40.0]);
            d.m.translate(up);
            top(&mut d);
        }
        0x514..0x653 => {
            walls(&mut d);
            gates(&mut d);
            d.m = s0;
            d.tile(n.yaw, false);
            d.m.translate(up);
            top(&mut d);
        }
        0x653..0x707 => {
            gates(&mut d);
            d.m = s0;
            d.tile(n.yaw, false);
            d.m.translate(up);
            d.tile(n.yaw, false);
        }
        _ => {
            if n.pick == 0 {
                d.m.translate(q);
                d.draw(&[83]);
            }
            d.m = s0;
            d.tile(n.yaw, true);
            for _ in 0..2 {
                d.m.translate(up);
                d.tile(n.yaw, false);
            }
            d.m.translate(up);
            top(&mut d);
        }
    }
    // the lift (0x3259AC..): it stands
    let mut s0 = Mat::IDENTITY;
    s0.translate([0.0, 1.0, 0.0]);
    s0.rot_y(n.turn);
    if t >= 0x21B {
        // 0x326334: the floor, the four doors (0x325D88 their five lamps each, 0x3265A0 / 0x325E58 drawn) and corners
        d.m = s0;
        d.draw(&[48, 49, 50, 51]);
        let mut lamps = Vec::new();
        for k in 0..4 {
            d.m = s0;
            d.m.rot_y(k << 14);
            d.m.translate([0.0, 0.0, -16.0]);
            let door = d.m;
            for o in [[-4.0, 1.096, 5.1], [2.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 0.0, 0.0]] {
                d.m.translate(o);
                lamps.push(d.m);
            }
            d.m = door;
            d.draw(&[40, 41, 42, 43]);
            d.draw(&L73F8);
        }
        for (x, z, a) in [(-8.25, 8.25, 0x2000), (-8.25, -8.25, 0xE000), (8.25, 8.25, 0x6000), (8.25, -8.25, 0xA000)] {
            d.m = s0;
            d.m.translate([x, 0.5, z]);
            d.m.rot_y(a);
            d.draw(&[44, 84]);
        }
        for m in lamps {
            d.m = m;
            d.draw(&[134, 135]);
        }
    }
    d.out
}

/// 0x5E9350 / 0x5E9370: stage 14's two 32-frame flip-books (chunk table numbers).
const BOOKS: [[u32; 32]; 2] = [
    [5, 16, 27, 31, 32, 33, 34, 35, 36, 6, 7, 8, 9, 10, 11, 8, 16, 14, 15, 17, 14, 19, 20, 21, 9, 23, 24, 25, 26, 28, 29, 30],
    [37, 48, 59, 63, 64, 65, 66, 67, 68, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 60, 61, 62],
];

/// What stage 14's draw code 0x330E98 draws on its `n`th call ([6508D4]): the stage at 3/4 size (0x378B28), lifted 1 m:
/// list 0x5E9330 and a frame of each flip-book (n / 10, of 32), then chunk 75 at (0.2, 1.26, 0.8) turned about x by
/// [6508C8] (0x7C00; [64EE39] 1). shortcut: [64EE39]'s other case (chunk 75 at (0.2, 1, 0)) and 0x331440 / 0x331720 /
/// 0x331980 (chunk 74's and 75's vertices and colours) are not ported.
pub fn fourteen(n: u32) -> Vec<(u32, Mat)> {
    let mut m = Mat::IDENTITY;
    m.translate([0.0, 1.0, 0.0]);
    let lifted = m;
    m.scale([0.75; 3]);
    let frame = (n / 10 % 32) as usize;
    let mut out: Vec<(u32, Mat)> = [0, 1, 2, 3, 4, 71, 72, 73, BOOKS[0][frame], BOOKS[1][frame]].map(|k| (k, m)).to_vec();
    m = lifted;
    m.translate([0.2, 1.26, 0.8]);
    m.rot_x(0x7C00);
    out.push((75, m));
    out
}

/// The near and far clip distances DOA2 is drawn with: its skies are domes up to ~1150 m out (stage 18's chunk 90).
// shortcut: the game's own culling distance is not read; upgrade: read it from its projection / VU cull code
pub const CLIP: (f32, f32) = (0.05, 2000.0);

/// What stage 18's draw code 0x3338F8 draws on its `n`th call (0 first; the scene timers [653228] / [65322C] are 0 at the
/// stage's start 0x333660 and add 0x888 / 0x2D8 a call) with the camera's yaw [64E46C] `yaw`, in a fight ([64EF60] 0:
/// 0x3347E0 sets [653234] 1, [653240] stays 0): all lifted 1 m. Lists 0x5E9A30, 0x5E9B18, 0x5E9B58; 0x5E9A00 (through
/// 0x2A9668); chunk 90; chunks 103 and 104 while the yaw is 0x1801..=0xDFFF; lists 0x5E9AD8 and 0x5E9AC0 (0x2A9668);
/// list 0x5E9A20 bobbing (0, sin [653228] * 0.004 - 0.004, 0); chunk 10; list 0x5E9AF0 (its first only while the yaw
/// is 0x8001..=0xEFFF); chunk 89 at 0x5E97E8 turned z, y, then x by 1441 + sin [65322C] * 1456.
/// shortcut: the vertex animation 0x30B3F0 (0x5E9A00's, chunk 90's), the texture scroll 0x30A380 and the replay's
/// cases ([64EF60] set) are not ported.
pub fn eighteen(n: u32, yaw: i32) -> Vec<(u32, Mat)> {
    let mut base = Mat::IDENTITY;
    base.translate([0.0, 1.0, 0.0]);
    let list = |l: &[u32]| l.iter().map(|&k| (k, base)).collect::<Vec<_>>();
    let mut out = list(&[65, 66, 67, 68, 69, 70, 71, 72]);
    out.extend(list(&[37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 77, 78, 79, 80]));
    out.extend(list(&[19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 63, 64, 96, 97, 99, 100, 101, 102, 98]));
    out.extend(list(&[48, 50, 49, 52, 51, 53, 90]));
    if (yaw as u32).wrapping_sub(0x1801) <= 0xC7FE {
        out.extend(list(&[103, 104]));
    }
    out.extend(list(&[91, 92, 93, 94, 95, 14, 15, 16, 17, 18]));
    let mut m = base;
    m.translate([0.0, sin16(0x888_u32.wrapping_mul(n) as i32) * 0.004 + -0.004, 0.0]);
    out.extend([73, 74, 75, 76].map(|k| (k, m)));
    out.push((10, base));
    let gate = (yaw as u32).wrapping_sub(0x8001) < 0x6FFF;
    out.extend(list(&[54, 55, 56, 57, 58, 59, 60, 61, 62, 105][usize::from(!gate)..]));
    let mut m = base;
    m.translate([1.538, 1.066, 8.78]);
    m.rot_z(218);
    m.rot_y(2266);
    m.rot_x(1441 + (sin16(0x2D8_u32.wrapping_mul(n) as i32) * 1456.0) as i32);
    out.push((89, m));
    out
}

/// The blending a stage's draw code gives chunk `chunk` (None: its strips' own): 3 (alpha) through 0x2A9308 (stage
/// 12's glass 38..45, stage 14's flip-books; 0x2A9668's at 0.99: stage 18's), 1 (added) for stage 14's chunk 75 (ALPHA (1, 2, 2, 0, 0x60): its colour
/// plus 3/4 of what is behind; shortcut: drawn as added).
pub fn blend(stage: u8, chunk: u32) -> Option<u8> {
    match (stage, chunk) {
        (12, 38..=45) | (14, 5..=68) | (18, 14..=18 | 48..=53 | 73..=76 | 91..=95) => Some(3),
        (14, 75) => Some(1),
        _ => None,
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
