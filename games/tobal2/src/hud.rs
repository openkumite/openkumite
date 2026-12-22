use super::paint::{Painter, Rect, BLACK, WHITE};
use super::{
    menu::{Menu, Mode, DUMMIES},
    raster::{Frame, Page},
    session::Round,
};
use kumite_game::tobal2::fight::{Fight, HEALTH};
use kumite_sdk::Align;
use ok_tobal2_converter::vram::Vram;
pub fn controls(p: &mut Painter, f: &Fight, menu: &Menu, paused: bool, r: Rect) {
    let s = (r.w / 1280.).min(r.h / 720.);
    let [cx, cy] = r.center();
    let label = if paused {
        "PAUSED".to_string()
    } else if f.ended > 75 || f.ring_out || f.timed_out() {
        let reason = if f.ring_out {
            "RING OUT"
        } else if f.timed_out() {
            "TIME"
        } else {
            "K.O."
        };
        f.winner.map_or("DRAW".to_string(), |i| format!("{reason}    {} WINS", f.players[i].name))
    } else {
        return;
    };
    p.rect(Rect::centered([cx, cy], r.w, 126. * s), 0., [0, 0, 0, 196]);
    p.text([cx, cy - 17. * s], Align::Center, label, 40. * s, WHITE);
    p.text(
        [cx, cy + 30. * s],
        Align::Center,
        if paused && menu.training() {
            "Left / Right   Opponent     Attack 1   Reset     START   Resume"
        } else if menu.mode == Mode::Quest {
            "START   Continue     BACK   Quest menu"
        } else if matches!(menu.mode, Mode::Replay | Mode::Demo) {
            "START   Continue     BACK   Exit"
        } else if paused {
            "START   Resume      BACK   Character select"
        } else if f.winner.is_none_or(|i| f.wins[i] + 1 < f.sets) {
            "START   Next round     BACK   Character select"
        } else if menu.versus() {
            "START   Character select"
        } else if f.winner == Some(0) {
            "START   Continue      BACK   Character select"
        } else {
            "START   Retry      BACK   Character select"
        },
        19. * s,
        WHITE,
    );
}

// The match atlas uses 4-bit pages at (768,256) and (832,256).
pub fn draw(out: &mut Frame, mem: &Vram, f: &Fight, ready: bool) {
    let letters = Page { page: 28, clut: 349 * 64 + 51 };
    let white = [128; 3];
    let atlas = |x: u16, y: u16| Page { page: 29, clut: y * 64 + x / 16 };
    for (i, player) in f.players.iter().enumerate() {
        let x = 22 + 270 * i;
        for j in 0..4 {
            out.rect([x + j, 50 + j, 198 - 2 * j, 1], [49; 3]);
            out.rect([x + j, 51 + j, 1, 18 - 2 * j], [99; 3]);
            out.rect([x + 197 - j, 51 + j, 1, 18 - 2 * j], [123; 3]);
            out.rect([x + j, 69 - j, 198 - 2 * j, 1], [206; 3]);
        }
        let x = x as i32 + 4;
        let max = if i == 0 { f.quest.as_ref().map_or(HEALTH, |stats| i32::from(stats.max_hp)) } else { HEALTH };
        let health = player.hp.clamp(0, max) * 190 / max;
        // The PS1 repeats a 16-pixel texture window across each strip.
        let trail = (health + i32::from(player.stun)).min(190);
        for (width, u, clut) in [(trail, 96, 279), (health, 144, 276)] {
            let gap = if i == 1 { 0 } else { 190 - width };
            for dx in (0..width).step_by(16) {
                out.sprite(mem, atlas(880, clut), [x + gap + dx, 54], [u, 32], [16.min(width - dx), 12], white);
            }
        }

        for (x, u, v, w) in [(0, 44, 40, 16), (17, 144, 75, 20), (32, 132, 56, 8), (38, 232, 56, 16)] {
            out.sprite(mem, letters, [160 + i as i32 * 140 + x, 34], [u, v], [w, 16], white)
        }
    }
    for (i, p) in f.players.iter().enumerate() {
        name(out, mem, &p.name, if i == 0 { 26 } else { 486 }, 72, i == 1, [255, 93, 13]);
    }
    for i in 0..2 {
        for j in 0..i32::from(f.sets) {
            let x = if i == 0 { 200 - 18 * j } else { 296 + 18 * j };
            let won = j < i32::from(f.wins[i]) || (j == i32::from(f.wins[i]) && f.winner == Some(i));
            out.sprite(mem, atlas(880, 288), [x, if f.sets > 2 { 91 } else { 72 }], [176, 0], [16, 16], if won { [255, 201, 18] } else { white });
        }
    }
    let time = (f.limit.saturating_sub(f.ticks).div_ceil(60) as usize).min(99);
    if f.limit != 0 {
        for (x, n) in [(226, time / 10), (258, time % 10)] {
            let uv = [[16, 48], [44, 48], [64, 48], [92, 48], [120, 48], [148, 48], [176, 48], [204, 48], [0, 88], [28, 88]][n];
            let w = if n == 1 { 20 } else { 28 };
            let x = x + (28 - w) / 2;
            for (dx, dy, tint) in [(1, 2, [157, 45, 49]), (0, 0, [255, 167, 0])] {
                out.sprite(mem, atlas(784, 349), [x + dx, 38 + dy], uv, [w, 40], tint);
            }
        }
    }
    let caption: &[[i32; 5]] = if !ready {
        // READY
        &[[187, 29, 56, 212, 28], [215, 29, 0, 128, 28], [241, 29, 56, 88, 28], [269, 29, 212, 88, 28], [297, 28, 28, 0, 28]]
    } else if f.ended != 0 && f.ended <= 75 && !f.ring_out && !f.timed_out() {
        if f.players.iter().any(|p| p.hp == HEALTH) {
            // PERFECT
            &[[162, 29, 228, 168, 28], [190, 29, 0, 128, 28], [216, 29, 56, 212, 28], [244, 29, 40, 128, 28], [270, 29, 0, 128, 28], [296, 29, 184, 88, 28], [322, 29, 136, 212, 28]]
        } else {
            // K.O.
            &[[214, 29, 28, 168, 32], [246, 29, 104, 168, 12], [258, 29, 200, 168, 28], [286, 29, 104, 168, 12]]
        }
    } else {
        &[]
    };
    for &[x, page, u, v, w] in caption {
        out.sprite(mem, Page { page: page as u16, ..atlas(784, 349) }, [x, 216], [u as u8, v as u8], [w, 40], [55, 137, 255]);
    }
}

// The attack atlas stores a 16x16 spark. The disc draws multiple additive
// copies around contact. Use a stable spread so captures and replays agree.
pub fn impact(out: &mut Frame, mem: &Vram, x: i32, y: i32, blocked: bool, life: u8) {
    let age = 10 - life.min(10);
    for i in 0..32 {
        let angle = i as f32 * 2.39996;
        let r = (2. + f32::from(age) * 6.) * (0.35 + ((i * 17) % 11) as f32 * 0.065);
        let size = if i % 5 == 0 { 16 } else { 8 };
        let cx = x + (angle.cos() * r) as i32 - size / 2;
        let cy = y + (angle.sin() * r) as i32 - size / 2;
        let intensity = life.saturating_mul(12);
        let color = if blocked { [intensity / 2, intensity, intensity] } else { [intensity; 3] };
        out.spark(mem, [cx, cy], size, color);
    }
}

pub fn name(out: &mut Frame, mem: &Vram, name: &str, x: i32, y: i32, right: bool, tint: [u8; 3]) {
    let glyph = |c| match c {
        'A' => (204, 40, 12, 12),
        'B' => (220, 40, 16, 11),
        'C' => (0, 56, 16, 10),
        'D' => (16, 56, 16, 11),
        'E' => (32, 56, 16, 11),
        'F' => (56, 56, 16, 10),
        'G' => (72, 56, 16, 10),
        'H' => (88, 56, 16, 11),
        'I' => (132, 56, 8, 6),
        'J' => (140, 56, 16, 10),
        'K' => (156, 56, 16, 11),
        'L' => (172, 56, 16, 10),
        'M' => (204, 56, 20, 15),
        'N' => (232, 56, 16, 11),
        'O' => (0, 75, 16, 11),
        'P' => (16, 75, 16, 11),
        'Q' => (36, 75, 24, 15),
        'R' => (60, 75, 16, 12),
        'S' => (76, 75, 16, 11),
        'T' => (104, 75, 12, 9),
        'U' => (116, 75, 16, 11),
        'V' => (132, 75, 12, 10),
        'W' => (144, 75, 20, 15),
        'X' => (164, 75, 16, 12),
        'Y' => (180, 75, 12, 10),
        'Z' => (196, 75, 16, 10),
        '1' => (60, 40, 16, 11),
        '2' => (76, 40, 16, 11),
        '3' => (92, 40, 16, 11),
        _ => (0, 0, 0, 6),
    };
    let mut x = if right { x - name.chars().map(|c| glyph(c).3).sum::<i32>() - 1 } else { x };
    for c in name.chars() {
        let (u, v, w, step) = glyph(c);
        out.sprite(mem, Page { page: 28, clut: 349 * 64 + 51 }, [x, y], [u, v], [w, 16], tint);
        x += step;
    }
}

pub fn status(p: &mut Painter, view: [f32; 2], m: &Menu, round: &Round, f: &Fight, paused: bool) {
    let scale = (view[1] / 480.).min(view[0] / 640.);
    let r = Rect::centered(view.map(|v| v / 2.), scale * 640., scale * 480.);
    let mut label = |x: f32, y: f32, t: &str| {
        for (d, c) in [(1.3, BLACK), (0., WHITE)] {
            p.mono([r.x + (x + d) * scale, r.y + (y + d) * scale], t, 15. * scale, c);
        }
    };
    match m.mode {
        Mode::Training => {
            label(33., 30., &format!("Motion  {:03}   Frame {:02}", f.players[0].id, f.players[0].frame));
            label(33., 53., &format!("Damage  {}   Total {}", round.damage, round.total));
            label(33., 76., &format!("Combo   {}   Buttons {:04b}", round.combo, round.input.buttons & 15));
            label(446., 32., DUMMIES[m.dummy]);
            if !paused {
                label(33., 432., "START   Training controls");
            }
        }
        Mode::Quest => {
            if let Some(q) = &m.progress.quest {
                if round.captured {
                    label(250., 393., "CAPTURED");
                }
                if f.ended == 0 {
                    label(43., 412., &format!("Guard + Low   Purple stone   x{}", q.stones()));
                    label(467., 412., &format!("HP  {}", f.players[1].hp));
                }
            }
        }
        Mode::Tournament => label(267., 430., &format!("STAGE  {}", m.round + 1)),
        Mode::Replay => label(275., 432., "REPLAY"),
        Mode::Demo => label(256., 432., "PRESS START"),
        Mode::Vs => {}
    }
}
