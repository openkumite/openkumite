//! Tobal 2 as a game pak: menus, matches, Quest, the party modes and the picture. The match's rules are
//! `kumite_game::tobal2`; the disc's data is the pak's `assets`.
mod art;
pub mod backdrop;
pub mod frame;
mod hud;
mod menu;
mod paint;
mod party;
pub mod raster;
mod session;
mod view;
use anyhow::{Context, Result};
use kumite_game::tobal2::fight::{catalog, Fight};
use kumite_sdk::{button, Game, Input, Key};
use kumite_sim::input::Pad;
use menu::{Action, Menu, Mode, Screen};
use std::path::Path;
use view::Scene;

const ROOT: &str = "assets";
const PROGRESS: &str = "progress";

pub(crate) fn bits(p: Pad) -> u16 {
    let flags = [p.up, p.down, p.left, p.right, p.start];
    flags.iter().enumerate().fold(u16::from(p.buttons & 15), |bits, (i, on)| bits | u16::from(*on) << (4 + i))
}
pub(crate) fn pad(bits: u16) -> Pad {
    let on = |b| bits & b != 0;
    Pad { up: on(button::UP), down: on(button::DOWN), left: on(button::LEFT), right: on(button::RIGHT), buttons: (bits & 15) as u8, start: on(button::START) }
}

// Temporary impact cues until the original sound bank events are mapped.
// The mixer accepts interleaved stereo at 48 kHz on all hosts.
fn impact(block: bool) -> Vec<f32> {
    let mut phase = 0.0;
    let mut noise = 234515_u32;
    (0..7680)
        .flat_map(|i| {
            let t = i as f32 / 48000.;
            let pitch = if block { 530. } else { 83. };
            phase += std::f32::consts::TAU * (pitch + 191. * (-51. * t).exp()) / 48000.;
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            let transient = (noise as i32 as f32 / i32::MAX as f32) * (-56. * t).exp();
            let tone = phase.sin() * (-36. * t).exp();
            [0.26 * transient + 0.22 * tone; 2]
        })
        .collect()
}

struct Play {
    scene: Scene,
    fight: Fight,
    party: Option<Box<party::Party>>,
    server: String,
    menu: Menu,
    round: session::Round,
    tick: u32,
    paused: bool,
    countdown: u8,
    impacts: [Vec<f32>; 2],
    stereo: [[Vec<f32>; 2]; 2],
}
impl Play {
    fn new() -> Result<Self> {
        let root = Path::new(ROOT);
        let wanted = kumite_sdk::preferences();
        let mut menu = Menu::new(false);
        menu.roster = catalog(root)?;
        menu.adventure = menu::adventure::Adventure::open(root);
        menu.unlock_all = wanted.unlock_all;
        menu.progress = kumite_sdk::saved(PROGRESS).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        // (the save is the player's file, edited or broken any way)
        menu.progress.sanitize();
        let impacts = [impact(false), impact(true)];
        let stereo = std::array::from_fn(|side| {
            std::array::from_fn(|i| {
                let mut samples = impacts[i].clone();
                for pair in samples.as_chunks_mut::<2>().0 {
                    pair[1 - side] *= 0.58;
                }
                samples
            })
        });
        let fight = Fight::load(root)?;
        Ok(Self { scene: Scene::new(root, &fight)?, fight, party: None, server: wanted.server, menu, round: session::Round::default(), tick: 0, paused: false, countdown: 0, impacts, stereo })
    }
    fn persist(&mut self) -> Result<()> {
        if std::mem::take(&mut self.menu.dirty) {
            kumite_sdk::save(PROGRESS, &serde_json::to_vec(&self.menu.progress)?);
        }
        Ok(())
    }
    fn load_match(&mut self) -> Result<()> {
        let root = Path::new(ROOT);
        let mut fight = Fight::matchup(root, self.menu.picks)?;
        self.round.start(&mut fight, &self.menu);
        self.scene.select(root, &fight, self.menu.arena)?;
        self.scene.field(root, &self.menu)?;
        self.fight = fight;
        self.countdown = if self.menu.training() { 0 } else { 45 };
        Ok(())
    }
    /// A menu key. True: the menu took it, and the keys held with it.
    fn command(&mut self, side: usize, key: Key) -> Result<bool> {
        let direction = matches!(key, Key::Up | Key::Down | Key::Left | Key::Right);
        if let Some(party) = &mut self.party {
            if key == Key::Back {
                party.back();
            } else if key == Key::Start && party.editing {
                party.editing = false;
            }
            return Ok(false);
        }
        if side >= 2 || (self.menu.walking() && direction) {
            return Ok(false);
        }
        if side == 0 && self.menu.screen == Screen::Title && self.menu.title == 5 && matches!(key, Key::Start | Key::Button(0..=2)) {
            self.party = Some(Box::new(party::Party::new(&self.server)));
            self.menu.idle = 0;
            return Ok(true);
        }
        let action = if self.menu.screen != Screen::Battle {
            self.menu.seed = self.tick;
            // Both players steer 1P outside versus.
            self.menu.input(if direction && !self.menu.versus() { 0 } else { side }, key)
        } else {
            match key {
                Key::Back => {
                    self.menu.leave();
                    Action::None
                }
                _ if self.menu.mode == Mode::Demo => {
                    self.menu.leave();
                    Action::None
                }
                Key::Start if self.fight.ended > 0 => self.menu.result(self.fight.winner, self.fight.players.each_ref().map(|p| p.hp)),
                Key::Left | Key::Right if self.paused && self.menu.training() => {
                    self.menu.dummy = (self.menu.dummy + if key == Key::Left { 3 } else { 1 }) % 4;
                    return Ok(true);
                }
                Key::Button(0) if self.paused && self.menu.training() => Action::Load,
                Key::Start => {
                    if self.countdown > 0 {
                        self.countdown = 0;
                    } else {
                        self.paused = !self.paused;
                    }
                    return Ok(false);
                }
                _ => return Ok(self.paused && self.menu.training()),
            }
        };
        self.persist()?;
        self.paused = false;
        match action {
            Action::Exit => kumite_sdk::exit(""),
            Action::Load | Action::Preview => self.load_match().context("The match could not be loaded")?,
            Action::None => {}
        }
        Ok(true)
    }
    fn update(&mut self, input: &Input) -> Result<()> {
        if input.blurred {
            self.paused = self.menu.screen == Screen::Battle && self.countdown == 0 && self.fight.ended == 0;
        }
        if let Some(party) = self.party.as_mut().filter(|p| p.editing) {
            input.text.chars().for_each(|c| party.text(c));
        }
        let mut pads = input.pads.map(pad);
        for &(side, key) in &input.keys {
            if self.command(usize::from(side), key)? {
                kumite_sdk::release_keys();
                pads = Default::default();
            }
        }
        self.step(pads)?;
        kumite_sdk::typing(self.party.as_ref().is_some_and(|p| p.editing));
        kumite_sdk::share_keyboard(self.party.is_some() || (self.menu.screen == Screen::Battle && (self.menu.versus() || (self.menu.training() && self.menu.dummy == 3))));
        Ok(())
    }
    fn step(&mut self, pads: [Pad; 4]) -> Result<()> {
        self.tick = self.tick.wrapping_add(1);
        if let Some(party) = &mut self.party {
            party.update(Path::new(ROOT), &self.menu, pads, self.tick);
            if let Some(guard) = party.sound() {
                kumite_sdk::sound(&self.impacts[usize::from(guard)]);
            }
            if party.exit {
                self.party = None;
                kumite_sdk::release_keys();
            }
            return Ok(());
        }
        if self.menu.screen == Screen::Explore {
            let action = self.menu.field_tick(pads[0]);
            if matches!(action, Action::Load | Action::Preview) {
                self.load_match()?;
                kumite_sdk::release_keys();
            }
            if self.menu.screen == Screen::Explore
                && let Some(q) = &self.menu.progress.quest
            {
                self.fight.players[0].explore(glam::Vec2::from_array(q.face.map(|v| v as f32)), q.moving, self.tick);
                self.fight.players[1].preview(self.tick);
            }
            return self.persist();
        }
        if self.menu.screen != Screen::Battle {
            if self.menu.attract(Path::new(ROOT))? == Action::Load {
                self.load_match()?;
            }
            if self.menu.screen == Screen::Select {
                for (player, locked) in self.fight.players.iter_mut().zip(self.menu.locked) {
                    if locked {
                        player.preview(self.tick);
                    }
                }
            }
            return Ok(());
        }
        if self.countdown > 0 {
            self.countdown -= 1;
            return Ok(());
        }
        if self.paused {
            return Ok(());
        }
        self.round.step(&mut self.fight, &mut self.menu, [pads[0], pads[1]]);
        self.persist()?;
        if self.fight.ended > 120 && matches!(self.menu.mode, Mode::Demo | Mode::Replay) {
            self.menu.leave();
        }
        if let Some((point, blocked, 10)) = self.fight.flash {
            let cues = if self.menu.progress.mono { &self.impacts } else { &self.stereo[usize::from(point.x > 0.)] };
            kumite_sdk::sound(&cues[usize::from(blocked)]);
        }
        Ok(())
    }
    fn paint(&mut self, view: [f32; 2]) -> Result<()> {
        let mut p = paint::Painter::default();
        if let Some(party) = &self.party {
            self.scene.party(&mut p, view, Path::new(ROOT), party, &self.menu)?;
        } else {
            self.scene.paint(&mut p, view, &self.fight, &self.menu, self.paused, self.countdown == 0, self.tick);
            if self.menu.screen == Screen::Battle {
                hud::status(&mut p, view, &self.menu, &self.round, &self.fight, self.paused);
            }
        }
        kumite_sdk::draw(p.0);
        Ok(())
    }
}

/// None: it could not start, and said so.
pub struct Tobal(Option<Box<Play>>);
fn told<T>(r: Result<T>) -> Option<T> {
    r.map_err(|e| kumite_sdk::exit(&format!("Tobal 2 stopped. {e:#}"))).ok()
}
impl Game for Tobal {
    fn new() -> Self {
        kumite_fs::set_source(|path| kumite_sdk::file(path.to_str()?), |path| kumite_sdk::file_size(path.to_str()?));
        Self(told(Play::new()).map(Box::new))
    }
    fn tick(&mut self, input: &Input) {
        if let Some(play) = &mut self.0 {
            told(play.update(input));
        }
    }
    fn draw(&mut self, size: [f32; 2]) {
        if let Some(play) = &mut self.0 {
            told(play.paint(size));
        }
    }
}
// (the engine also links this crate, for Cross-fight: only a pak exports the game)
#[cfg(target_os = "wasi")]
kumite_sdk::game!(Tobal);
