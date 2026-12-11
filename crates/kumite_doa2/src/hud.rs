//! The fight HUD: the HUD task 0x2500F8's frame 0x248D98 as the sprites it gives the queue 0x260500 (SLUS_200.71):
//! the timer 0x24A708, the health bars, portraits and names 0x249518, the rounds won 0x24A908 and the round's message
//! 0x24D760 (its big letters 0x251B00). A sprite's x is in the 640-pixel frame, its y in the 448-line frame (the
//! game's field line x 2).
//!
//! shortcut: the VS HUD only: the tag battles' slide-ins (0x249518's states 2..8, 0x24ADD0), the small-font texts
//! (combos, CRITICAL HIT, COUNTER BLOW: 0x24B220.., 0x2517B0), the arcade's (0x24D6D8, CONTINUE, DANGER REACH 0x24D040)
//! and the training modes' 0x3730F8 are not ported; port them with those modes.

use crate::commands::Fight;

/// What a sprite shows: a sprite id (the definitions 0x499F10) or player `p`'s portrait (0) / name (1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pic {
    Id(u16),
    Fighter(usize, usize),
}

/// The screen edge a sprite keeps its distance to when the screen is wider than 4:3.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    Left,
    Centre,
    Right,
}

/// One queued sprite (0x260500's descriptor): its place, layer +8 (higher in front; in a layer the first queued in
/// front), anchor +9 (low nibble x, high y: 0 the left / top at the place, 1 the centre, 2 the right / bottom), scale
/// +0xC / +0x10 (negative: mirrored) and alpha +0x18 (1.0 the texture's own, PS2 0x80).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    pub pic: Pic,
    pub x: f32,
    pub y: f32,
    pub layer: u8,
    pub anchor: u8,
    pub sx: f32,
    pub sy: f32,
    pub alpha: f32,
    pub edge: Edge,
}

/// The message letters' alpha [64B240] and the big pictures' [64B1E8] (1.995: twice the texture's).
const BRIGHT: f32 = 1.995;

/// The HUD's own state: [669FF8..] the message shown, its frames left and frames shown; per side the rounds-won record
/// 0x669BA8 + 0x10p (+4 the wins at the round's start, +8 the wins, +0xC the newest win's blink count) and the combo
/// flash's [652970 - 0x3DF0 + p] (on) and [.. - 0x3DD0 + 2p] ([64FB40] the frame before);
/// [64E4E1] the frame before (+0x2A). `widths`: the sprites' widths by id (1/16 pixels, the definitions' +8; the big
/// letters' places); `sprites`: its last frame's, in the queue's order.
#[derive(Clone, Debug)]
pub struct Hud {
    pub msg: u8,
    pub count: i32,
    pub age: i32,
    pub wins: [(u8, u8, i32); 2],
    pub flash: [(bool, u16); 2],
    pub was: u8,
    pub widths: Vec<i32>,
    pub sprites: Vec<Sprite>,
}

impl Default for Hud {
    fn default() -> Self {
        Hud { msg: 0xFF, count: -1, age: 0, wins: [(0, 0, 0); 2], flash: [(false, 0); 2], was: 0xFF, widths: Vec::new(), sprites: Vec::new() }
    }
}

/// The English messages (0x4A91A0 + 0x14 n) by [64E4F1].
fn text(msg: u8) -> Option<&'static str> {
    Some(match msg {
        3 | 0x18 => "GAME OVER",
        4 => "GET READY",
        7 | 0x10 => "TIME UP",
        8 => "WINNER",
        9 => "YOU LOSE",
        0xA => "REPLAY",
        0xB => "DRAW",
        0xC => "DOUBLE K.O.",
        0x14 => "FIGHT !!",
        0x15 => "SEMI FINAL",
        0x16 => "FINAL MATCH",
        0x17 => "HIGHLIGHT",
        _ => return None,
    })
}

/// The big font's sprite of a letter (0x4A7420: digits 341.., letters 351.. but Q 631, '!' 376, '?' 377, else 378).
fn letter(c: u8) -> u16 {
    match c.to_ascii_uppercase() {
        c @ b'0'..=b'9' => 341 + u16::from(c - b'0'),
        b'Q' => 631,
        c @ b'A'..=b'Z' => 351 + u16::from(c - b'A') - u16::from(c > b'Q'),
        b'!' => 376,
        b'?' => 377,
        _ => 378,
    }
}

/// 0x251B00: string `s` in the big font at (x, y) (the descriptor's: (pixel - 320 + 2048) x 16, (field line - 112 +
/// 2048) x 16) with the anchor's nibbles, the
/// letters' height scaled by `scale`; `w`: a sprite's width (1/16 pixels). An A next to T, Y or V moves 8 pixels in.
fn big(out: &mut Vec<Sprite>, s: &str, (x, y): (i32, i32), anchor: u8, scale: f32, edge: Edge, w: &dyn Fn(u16) -> i32) {
    let kern = |a: u8, b: u8| {
        let (a, b) = (a.to_ascii_uppercase(), b.to_ascii_uppercase());
        (a == b'A' && matches!(b, b'T' | b'Y' | b'V')) || (b == b'A' && matches!(a, b'T' | b'Y' | b'V'))
    };
    let s = s.as_bytes();
    let mut width = 0i32;
    let mut was = b' ';
    for &c in s {
        if width != 0 {
            width -= 0x20;
        }
        if c == b' ' {
            width += 0xC0;
        } else {
            width += w(letter(c));
            if kern(was, c) {
                width -= 0x80;
            }
        }
        was = c;
    }
    width *= 2;
    let mut x = match anchor & 15 {
        1 => x - width / 2,
        2 => x - width,
        _ => x,
    };
    let y = match anchor >> 4 {
        0 => y + 216,
        2 => y - 216,
        _ => y,
    };
    was = b' ';
    for (k, &c) in s.iter().enumerate() {
        if k != 0 {
            x -= 0x40;
        }
        if c == b' ' {
            x += 0x180;
        } else {
            if kern(was, c) {
                x -= 0x80;
            }
            let id = letter(c);
            out.push(Sprite { pic: Pic::Id(id), x: x as f32 / 16.0 - 1728.0, y: (y as f32 / 16.0 - 1936.0) * 2.0, layer: 8, anchor: 0x10, sx: 2.0, sy: 2.0 * scale, alpha: BRIGHT, edge });
            x += 2 * w(id);
        }
        was = c;
    }
}

impl Hud {
    /// One frame of the HUD task (crate::frame runs it after the fight's part, before the round task's): `sprites`.
    pub fn frame(&mut self, f: &Fight) {
        let mut out = std::mem::take(&mut self.sprites);
        out.clear();
        // 0x249048 ([64E4E1] newly 5; shortcut: not on a change of [64EF60], none in a fight) and 0x249168 (newly 0):
        // 0x24D728 (no message shown), 0x24A818 (the rounds-won records)
        if (f.e4e1 == 5 || f.e4e1 == 0) && self.was != f.e4e1 {
            (self.msg, self.count, self.age) = (0xFF, -1, 0);
            self.wins = [0, 1].map(|p| (f.sides[p].b3, f.sides[p].b3, 0));
        }
        self.was = f.e4e1;
        // +0x30: not in the phases 3..5 nor scenes [64E4DF] 3 / 4 (the replay, the win)
        if !(3..=5).contains(&f.e4e1) && !matches!(f.e4df, 3 | 4) && !matches!(f.mode, 0x11 | 0x12) {
            self.timer(f, &mut out);
            for p in 0..2 {
                self.side(f, p, &mut out);
            }
            self.rounds(f, &mut out);
        }
        self.message(f, &mut out);
        self.sprites = out;
    }

    /// 0x24A708: the seconds [64E453] in big digits, the hundredths [64E454] in small ones, then ' and " (all nines
    /// with [64E5A6] 5: no time limit).
    fn timer(&self, f: &Fight, out: &mut Vec<Sprite>) {
        let (s, h) = if f.e5a6 == 5 { (99, 99) } else { (u16::from(f.e453), u16::from(f.e454)) };
        let at = |id: u16, x: f32, y: f32| Sprite { pic: Pic::Id(id), x, y, layer: 5, anchor: 0, sx: 1.0, sy: 1.0, alpha: 1.0, edge: Edge::Centre };
        out.extend([at(227 + s / 10 % 10, 276.0, 20.0), at(227 + s % 10, 304.0, 20.0), at(237 + h / 10 % 10, 332.0, 32.0), at(237 + h % 10, 348.0, 32.0), at(247, 332.0, 24.0), at(248, 356.0, 24.0)]);
    }

    /// 0x249518 (a side in its state 1, the VS fight's): the combo's flash, the bar's damage (red 253) and health (green
    /// 252) in 4-pixel pieces over its frame 249, the name and the portrait in its frame 250. The bar is 260 pixels
    /// long; P1's runs left of x 268, P2's right of 372.
    fn side(&mut self, f: &Fight, p: usize, out: &mut Vec<Sprite>) {
        let s = &f.sides[p];
        let edge = if p == 0 { Edge::Left } else { Edge::Right };
        let (x0, y0) = (if p == 0 { 6.0f32 } else { 634.0 }, 12.0f32);
        let max = f32::from(s.e4e8.max(1));
        let mut shown = s.health;
        if s.e5b0 != 0 && s.e4e8 < s.health.wrapping_add(s.b28) {
            shown = s.e4e8.wrapping_sub(s.b28);
        }
        let len = |v: u16| f32::from(v) * 260.0 / max;
        let bar = |id: u16, x: f32, anchor: u8, sx: f32| Sprite { pic: Pic::Id(id), x, y: 2.0 * (y0 + 0.5), layer: 7, anchor, sx, sy: 1.0, alpha: 1.0, edge };
        let end = if p == 0 { (x0 + 262.0) as i16 } else { (x0 - 262.0) as i16 };
        // the flash: 0x2CEC38 / 0x2CEC70 ([64FB40] / [64FB38] while [64FB28] is 1, the combo's start); on when it
        // changes with two hits or more (+0x5E), then every other frame while it is not 0 (and the side has health)
        let now = if s.fb28 == 1 { s.fb40 } else { 0 };
        let from = if s.fb28 == 1 { s.fb38 } else { 0 };
        let fl = &mut self.flash[p];
        if fl.1 != now && s.b5e >= 2 {
            fl.0 = true;
        }
        fl.1 = now;
        if s.health != 0 {
            fl.0 = now != 0 && !fl.0;
            if fl.0 {
                let w = f32::from(now as i16) * 260.0 / (max * 4.0);
                let (x, anchor, sx) = if p == 0 {
                    let x = (f32::from(end) - len(from)) as i16;
                    let sx = if f32::from(end) < f32::from(x) + w * 4.0 { f32::from(end - x) * 0.25 } else { w };
                    (x, 0, sx)
                } else {
                    let x = (f32::from(end) + len(from)) as i16;
                    let sx = if f32::from(x) - w * 4.0 < f32::from(end) { f32::from(x - end) * 0.25 } else { w };
                    (x, 2, sx)
                };
                out.push(Sprite { pic: Pic::Id(253), x: f32::from(x), y: 2.0 * y0, layer: 7, anchor, sx, sy: 1.0, alpha: 0.5, edge });
            }
        }
        if s.e5b0 != 0 {
            let x = if p == 0 { f32::from(end) - len(shown) } else { f32::from(end) + len(shown) };
            out.push(bar(253, x as i32 as f32, if p == 0 { 2 } else { 0 }, len(s.b28) / 4.0));
        }
        out.push(bar(252, f32::from(end), if p == 0 { 2 } else { 0 }, len(shown) / 4.0 + if p == 0 { 0.125 } else { 0.0 }));
        out.push(Sprite { pic: Pic::Id(249), x: x0, y: 2.0 * y0, layer: 7, anchor: if p == 0 { 0 } else { 2 }, sx: 1.0, sy: 1.0, alpha: 1.0, edge });
        // the name: not in the modes [64E2E2] 3 / 5 (but with [64E4E0] 1 and [64E4EC] 0)
        let field = |v: f32| 2.0 * (v * 224.0 / 480.0);
        if (f.e4e0 == 1 && f.e4ec == 0) || !matches!(f.e2e2, 3 | 5) {
            let (x, anchor) = if p == 0 { (76.0, 0) } else { (564.0, 2) };
            out.push(Sprite { pic: Pic::Fighter(p, 1), x, y: field(40.0), layer: 5, anchor, sx: 1.0, sy: 1.0, alpha: 1.0, edge });
        }
        let (x, sx) = if p == 0 { (x0 - 1.0, 1.0) } else { (x0, -1.0) };
        out.push(Sprite { pic: Pic::Fighter(p, 0), x, y: field(41.0), layer: 6, anchor: 0, sx, sy: 1.0, alpha: 1.0, edge });
        let x = if p == 0 { x } else { x + 1.0 };
        out.push(Sprite { pic: Pic::Id(250), x, y: field(41.0) - 1.0, layer: 6, anchor: 0, sx, sy: 1.0, alpha: 1.0, edge });
    }

    /// 0x24A908: with two rounds or more to win ([64E4E5]) a slot 254 a round, P1's leftwards from x 253, P2's
    /// rightwards from 387; a round won 255 in it, the newest blinking 8 frames on, 8 off from its win until its 40th
    /// frame (the tag modes' second row: [64E54D] 9 / 0xB / 0xD / 0xF / 0x12 from the fourth slot on).
    fn rounds(&mut self, f: &Fight, out: &mut Vec<Sprite>) {
        let n = i32::from(f.e4e5);
        if n < 2 {
            return;
        }
        for p in 0..2 {
            let won = f.sides[p].b3;
            let r = &mut self.wins[p];
            if r.1 != won {
                (r.1, r.2) = (won, 8);
            }
            if (1..40).contains(&r.2) {
                r.2 += 1;
            }
            let (step, base) = if p == 0 { (-20, 0xF5) } else { (20, 0x17B) };
            let edge = if p == 0 { Edge::Left } else { Edge::Right };
            for i in 0..n {
                let (mut x, mut y) = (i * step + base + 8, 25);
                if matches!(f.mode, 9 | 0xB | 0xD | 0xF | 0x12) && i >= 3 {
                    (x, y) = (x - 3 * step, y + 8);
                }
                let at = |id: u16, layer: u8| Sprite { pic: Pic::Id(id), x: x as f32, y: 2.0 * y as f32, layer, anchor: 0x11, sx: 1.0, sy: 1.0, alpha: 1.0, edge };
                out.push(at(254, 4));
                if i < i32::from(r.0) || ((r.2 >> 3) & 1 == 1 && i + 1 == i32::from(r.1)) {
                    out.push(at(255, 5));
                }
            }
        }
    }

    /// 0x24D760: the message [64E4F1]: a new one starts its frames ([64E3D0] for most, x 4 GAME OVER, x 0.75 GET READY,
    /// x 0.4 FIGHT, else until the next); its big letters (or picture: K.O. 379, GREAT 380, GREATEST 381, NEW
    /// CHALLENGER 382) at the centre, squashed in its last 8 frames; WINNER / YOU LOSE lower, REPLAY at the bottom
    /// right blinking 6 frames on, 6 off for [64E3D0] frames.
    fn message(&mut self, f: &Fight, out: &mut Vec<Sprite>) {
        let widths = &self.widths;
        let w = |id: u16| widths.get(usize::from(id)).copied().unwrap_or(0);
        let fps = i32::from(f.e3d0);
        if f.e4f1 != self.msg {
            self.msg = f.e4f1;
            self.age = 0;
            let ever = 0x4000_0000;
            self.count = match self.msg {
                3 | 0x18 => fps * 4,
                4 | 0xD => (fps as f32 * 0.75) as i32,
                0x14 => (fps as f32 * 0.4) as i32,
                5 | 6 | 7 | 0xB | 0xC | 0xE | 0xF | 0x10 | 0x15 | 0x16 => fps,
                0xFF => self.count,
                _ => ever,
            };
        }
        let count = self.count;
        if count > 0 {
            let pic = |id: u16| {
                let sy = if count < 8 { count as f32 * 0.25 } else { 2.0 };
                // (no wider than the frame)
                let wide = (w(id) / 16) as f32 * 2.0;
                let sx = if wide > 640.0 { 2.0 * 640.0 / wide } else { 2.0 };
                Sprite { pic: Pic::Id(id), x: 320.0, y: 224.0, layer: 8, anchor: 0x11, sx, sy, alpha: BRIGHT, edge: Edge::Centre }
            };
            let scale = if count < 8 { count as f32 * 0.125 } else { 1.0 };
            match self.msg {
                1 | 0x11..=0x13 => out.push(pic(382)),
                5 => out.push(pic(379)),
                0xE => out.push(pic(380)),
                0xF => out.push(pic(381)),
                8 | 9 => big(out, text(self.msg).unwrap_or(""), (0x8000, 0x8380), 0x11, scale, Edge::Centre, &w),
                0xA => {
                    if self.age >= fps || (self.age / 6) & 1 == 1 {
                        big(out, "REPLAY", (0x9200, 0x8600), 0x22, scale, Edge::Right, &w);
                    }
                }
                m => {
                    if let Some(s) = text(m) {
                        big(out, s, (0x8000, 0x8000), 0x11, scale, Edge::Centre, &w);
                    }
                }
            }
        }
        if ((count - 1) as u32) <= 0x3FFF_FFFE {
            self.count = count - 1;
        }
        if self.count > 0 {
            self.age += 1;
        } else {
            (self.age, self.count) = (0, -1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_big_letters_lay_out_as_the_game() {
        // the big font's widths (the definitions 0x499F10 + 8): F G H L P R E 432, I ! 160, T 448, A 528, Y 512
        let w = |id: u16| match id {
            359 | 376 => 160,
            369 => 448,
            351 => 528,
            374 => 512,
            _ => 432,
        };
        let at = |s: &str, xy: (i32, i32), anchor: u8| {
            let mut out = Vec::new();
            big(&mut out, s, xy, anchor, 1.0, Edge::Centre, &w);
            out.iter().map(|s| (s.x, s.y)).collect::<Vec<_>>()
        };
        // the ee run's queue: FIGHT !! at frame 3890, REPLAY at 3283
        let fight = at("FIGHT !!", (0x8000, 0x8000), 0x11);
        assert_eq!(fight.iter().map(|p| p.0).collect::<Vec<_>>(), [183.0, 233.0, 249.0, 299.0, 349.0, 421.0, 437.0]);
        assert_eq!(fight[0].1, 224.0);
        let replay = at("REPLAY", (0x9200, 0x8600), 0x22);
        assert_eq!(replay.iter().map(|p| p.0).collect::<Vec<_>>(), [298.0, 348.0, 398.0, 448.0, 498.0, 552.0]);
        assert_eq!(replay[0].1, 389.0);
    }
}
