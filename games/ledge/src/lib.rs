//! Ledge: two round fellows on a narrow roof push each other off. Left and right walk, any attack dashes. Player 2 is
//! the computer until somebody moves there. An original game, and the smallest whole example of a pak: its rules are
//! in `assets/rules.json`, its wins are saved.
use kumite_sdk::{button, Align, Draw, Game, Input, Key, Row};

const RADIUS: f32 = 28.;
const COLORS: [[u8; 4]; 2] = [[255, 176, 59, 255], [92, 200, 190, 255]];

#[derive(serde::Deserialize)]
struct Rules {
    rounds: u32,
    half_width: f32,
    push: f32,
    dash: f32,
    rest: u32,
    friction: f32,
}

#[derive(Clone, Copy, Default)]
struct Fellow {
    x: f32,
    speed: f32,
    fall: f32,
    rest: u32,
    wins: u32,
}

pub struct Ledge {
    rules: Rules,
    fellows: [Fellow; 2],
    human: bool,
    paused: bool,
    tick: u32,
    /// Frames since somebody fell.
    over: u32,
    /// Matches player 1 won, ever.
    trophies: u32,
    held: [u16; 2],
}

/// A short falling tone.
fn beep(from: f32) {
    let mut phase = 0.;
    let samples: Vec<f32> = (0..6000)
        .flat_map(|i| {
            let k = 1. - i as f32 / 6000.;
            phase = (phase + from * k / 48000.) % 1.;
            [(phase - 0.5) * 0.3 * k; 2]
        })
        .collect();
    kumite_sdk::sound(&samples);
}

impl Ledge {
    fn place(&mut self) {
        for (i, f) in self.fellows.iter_mut().enumerate() {
            *f = Fellow { x: [-100., 100.][i], wins: f.wins, ..Fellow::default() };
        }
        self.over = 0;
    }

    fn computer(&self) -> u16 {
        let [a, b] = &self.fellows;
        let toward = if a.x > b.x { button::RIGHT } else { button::LEFT };
        // near its own edge it runs for the middle, else it comes and dashes in reach
        if b.x.abs() > self.rules.half_width * 0.75 {
            return if b.x > 0. { button::LEFT } else { button::RIGHT };
        }
        let dash = (a.x - b.x).abs() < 130. && self.tick.is_multiple_of(40);
        toward | if dash { button::ATTACKS[0] } else { 0 }
    }

    fn step(&mut self, pads: [u16; 2]) {
        let attacks: u16 = button::ATTACKS.iter().sum();
        for (i, f) in self.fellows.iter_mut().enumerate() {
            let dir = f32::from(u8::from(pads[i] & button::RIGHT != 0)) - f32::from(u8::from(pads[i] & button::LEFT != 0));
            f.speed = (f.speed + dir * self.rules.push) * self.rules.friction;
            f.rest = f.rest.saturating_sub(1);
            if pads[i] & !self.held[i] & attacks != 0 && f.rest == 0 && dir != 0. {
                f.speed += dir * self.rules.dash;
                f.rest = self.rules.rest;
                beep(330.);
            }
            f.x += f.speed;
        }
        self.held = pads;
        let [a, b] = &mut self.fellows;
        let gap = b.x - a.x;
        if gap.abs() < 2. * RADIUS {
            let side = if gap < 0. { -1. } else { 1. };
            let out = (2. * RADIUS - gap.abs()) / 2.;
            a.x -= side * out;
            b.x += side * out;
            // (equal weights: they swap speeds)
            if (a.speed - b.speed) * side > 0. {
                std::mem::swap(&mut a.speed, &mut b.speed);
                beep(180.);
            }
        }
        let off = [a, b].map(|f| f.x.abs() > self.rules.half_width);
        if off[0] != off[1] {
            let winner = usize::from(off[0]);
            self.fellows[winner].wins += 1;
            if winner == 0 && self.fellows[0].wins == self.rules.rounds {
                self.trophies += 1;
                kumite_sdk::save("trophies", &self.trophies.to_le_bytes());
            }
        }
        if off[0] || off[1] {
            self.over = 1;
            beep(90.);
        }
    }

    fn hash(&self) -> u32 {
        let state = self.fellows.iter().flat_map(|f| [f.x.to_bits(), f.speed.to_bits(), f.rest, f.wins]);
        state.fold(2166136261, |h, v| (h ^ v).wrapping_mul(16777619))
    }
}

impl Game for Ledge {
    fn new() -> Self {
        let rules = kumite_sdk::file("assets/rules.json").and_then(|b| serde_json::from_slice(&b).ok());
        let trophies = kumite_sdk::saved("trophies").and_then(|b| Some(u32::from_le_bytes(b.try_into().ok()?)));
        let rules = rules.unwrap_or(Rules { rounds: 3, half_width: 240., push: 0.55, dash: 9., rest: 45, friction: 0.93 });
        let mut game = Self { rules, fellows: Default::default(), human: false, paused: false, tick: 0, over: 0, trophies: trophies.unwrap_or(0), held: [0; 2] };
        kumite_sdk::share_keyboard(true);
        game.place();
        game
    }

    fn tick(&mut self, input: &Input) {
        self.paused |= input.blurred;
        for (_, key) in &input.keys {
            match key {
                Key::Back => kumite_sdk::exit(""),
                Key::Start => self.paused = !self.paused,
                _ => {}
            }
        }
        if self.paused {
            return;
        }
        self.tick += 1;
        if self.over > 0 {
            self.over += 1;
            for f in self.fellows.iter_mut().filter(|f| f.x.abs() > self.rules.half_width) {
                f.fall += self.over as f32 * 0.3;
                f.x += f.speed;
            }
            if self.over > 90 {
                if self.fellows.iter().any(|f| f.wins >= self.rules.rounds) {
                    self.fellows = Default::default();
                }
                self.place();
            }
            return;
        }
        self.human |= input.pads[1] != 0;
        let second = if self.human { input.pads[1] } else { self.computer() };
        self.step([input.pads[0], second]);
        if self.tick.is_multiple_of(300) {
            kumite_sdk::log(&format!("tick {} state {:08x}", self.tick, self.hash()));
        }
    }

    fn draw(&mut self, [w, h]: [f32; 2]) {
        let k = (w / 640.).min(h / 480.);
        let at = |x: f32, y: f32| [w / 2. + x * k, h / 2. + y * k];
        let rect = |x: f32, y: f32, rw: f32, rh: f32, round: f32, color| {
            let [px, py] = at(x, y);
            Draw::Rect { at: [px, py, rw * k, rh * k], round: round * k, color }
        };
        let text = |x, y, size: f32, align, color, text: String| Draw::Text { text, at: at(x, y), size: size * k, align, row: Row::Middle, mono: false, color };
        let half = self.rules.half_width;
        let mut out = vec![Draw::Rect { at: [0., 0., w, h], round: 0., color: [27, 30, 58, 255] }, rect(110., -200., 90., 90., 45., [246, 239, 210, 255])];
        for i in 0..7 {
            out.push(rect(-300. + 90. * i as f32, 90. - (i * 37 % 60) as f32, 70., 240., 0., [38, 43, 79, 255]));
        }
        out.push(rect(-half, 40., 2. * half, 200., 0., [70, 58, 84, 255]));
        out.push(rect(-half - 8., 40., 2. * half + 16., 12., 3., [128, 104, 128, 255]));
        for (i, f) in self.fellows.iter().enumerate() {
            let (y, look) = (40. - RADIUS + f.fall, f.speed.clamp(-6., 6.));
            out.push(rect(f.x - RADIUS, y - RADIUS, 2. * RADIUS, 2. * RADIUS, RADIUS, COLORS[i]));
            for eye in [-9., 9.] {
                out.push(rect(f.x + eye + look - 3., y - 8., 6., 11., 3., [27, 30, 58, 255]));
            }
            for n in 0..self.rules.rounds {
                let x = [-290. + 24. * n as f32, 274. - 24. * n as f32][i];
                out.push(rect(x, -215., 16., 16., 8., if n < f.wins { COLORS[i] } else { [58, 62, 98, 255] }));
            }
        }
        let white = [255; 4];
        if self.paused {
            out.push(text(0., -80., 34., Align::Center, white, "PAUSED".into()));
        } else if self.over > 0 {
            let line = match self.fellows.iter().position(|f| f.fall == 0. && f.x.abs() <= half) {
                Some(i) if self.fellows[i].wins >= self.rules.rounds => format!("PLAYER {} WINS", i + 1),
                Some(i) => format!("POINT FOR PLAYER {}", i + 1),
                None => "BOTH FELL".into(),
            };
            out.push(text(0., -80., 30., Align::Center, white, line));
        }
        out.push(text(0., 222., 13., Align::Center, [170, 174, 210, 255], format!("Left / Right  walk     Attack  dash     Trophies  {}", self.trophies)));
        kumite_sdk::draw(out);
    }
}

kumite_sdk::game!(Ledge);

#[cfg(test)]
mod tests {
    use super::*;
    use kumite_sdk::Call;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn a_match_is_played_to_its_end_and_saved() {
        let saved = Rc::new(RefCell::new(Vec::new()));
        let s = saved.clone();
        kumite_sdk::set_handler(move |call| {
            if let Call::SaveWrite { data, .. } = call {
                *s.borrow_mut() = data.to_vec();
            }
            (!matches!(call, Call::FileSize(_) | Call::SaveRead(_))).then(Vec::new)
        });
        let mut g = Ledge::new();
        // the second player walks off three times
        for _ in 0..3000 {
            g.tick(&Input { pads: [0, button::RIGHT, 0, 0], ..Input::default() });
            assert!(g.fellows.iter().all(|f| f.wins <= g.rules.rounds));
        }
        assert!(g.trophies > 0);
        assert_eq!(*saved.borrow(), g.trophies.to_le_bytes());
    }
}
