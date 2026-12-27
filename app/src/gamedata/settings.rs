//! The settings every game shares (the picture, the sound's volume, the keyboards, the gamepads): pages of the
//! [`Screen`], from the Game data list and, in a game, over it.
use super::{Act, Command, Page, Row, Screen, GOLD, GREY};
use kumite_settings::{
    controls::{key_label, reserved, Command as Does, Controls, PadButton, KEY_COMMANDS},
    graphics::{Display, Graphics, Setting},
    KeyCode,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    List,
    Picture,
    Keyboard(usize),
    Gamepad(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Picture(Setting),
    Volume,
    Key(usize, Does),
    Keys(usize),
    Button(usize, PadButton),
    Vibration(usize),
    Buttons(usize),
}

/// The settings as the pages show them; each change is saved at once.
#[derive(Default)]
pub struct Shared {
    pub controls: Controls,
    pub graphics: Graphics,
    pub display: Display,
    pub volume: f32,
    /// The command whose next key is waited for.
    waiting: Option<(usize, Does)>,
    /// Over a game: there is no Game data list behind.
    alone: bool,
}

const LIST: [(&str, Part); 5] = [
    ("PICTURE", Part::Picture),
    ("KEYBOARD, PLAYER 1", Part::Keyboard(0)),
    ("KEYBOARD, PLAYER 2", Part::Keyboard(1)),
    ("GAMEPAD, PLAYER 1", Part::Gamepad(0)),
    ("GAMEPAD, PLAYER 2", Part::Gamepad(1)),
];

fn does(c: Does) -> String {
    let names = serde_json::json!(["1", "2", "3", "4", "1+2", "3+4", "1+3", "2+4", "1+4", "2+3", "SIDESTEP UP", "SIDESTEP DOWN", "NOTHING"]);
    match c {
        Does::Buttons(b) if b.count_ones() == 1 && b < 16 => format!("BUTTON {}", c.label(&names)),
        _ => c.label(&names),
    }
}

fn button(b: PadButton) -> &'static str {
    match b {
        PadButton::South => "CROSS / A",
        PadButton::East => "CIRCLE / B",
        PadButton::West => "SQUARE / X",
        PadButton::North => "TRIANGLE / Y",
        PadButton::L1 => "L1",
        PadButton::R1 => "R1",
        PadButton::L2 => "L2",
        PadButton::R2 => "R2",
        _ => "",
    }
}

/// What this window's screen and graphics card can show.
pub fn display(window: &winit::window::Window, renderer: &kumite_render::Renderer) -> Display {
    let mut display = Display::query(window.current_monitor().or_else(|| window.primary_monitor()), renderer.max_texture());
    display.gpu = kumite_settings::graphics::Gpu::of(renderer.device_type());
    if cfg!(target_os = "android") {
        display = display.on_phone(renderer.size());
    }
    display
}

impl Shared {
    pub fn load(display: Display, alone: bool) -> Self {
        let mut r = crate::save::Records::load();
        if display.phone {
            r.graphics = display.fit(r.graphics);
        }
        Self { controls: r.controls, graphics: r.graphics, volume: r.volume.0, display, waiting: None, alone }
    }

    fn save(&self) {
        let mut r = crate::save::Records::load();
        (r.controls, r.graphics, r.volume.0) = (self.controls.clone(), self.graphics.clone(), self.volume);
        r.save();
    }

    pub fn title(part: Part) -> &'static str {
        LIST.iter().find(|l| l.1 == part).map_or("SETTINGS", |l| l.0)
    }

    pub fn about(&self, part: Part) -> &'static str {
        match part {
            _ if self.waiting.is_some() => "Press the new key. ESC keeps the old one.",
            Part::List | Part::Picture => "For every game. A game that is made for one look keeps it.",
            Part::Keyboard(_) => "Choose a command, then press its key. It keeps its last two keys.",
            Part::Gamepad(_) => "What each button does in a fight. In menus the buttons stay as they are.",
        }
    }

    pub(super) fn rows(&self, part: Part) -> Vec<Row> {
        let row = |text: &str, act, right: Option<String>| Row { text: text.into(), on: true, act, right: right.map(|r| (r, GOLD)) };
        let on = |b| Some(if b { "ON" } else { "OFF" }.to_owned());
        let mut v = Vec::new();
        match part {
            Part::List => {
                v.push(row("VOLUME", Act::Set(Item::Volume), Some(format!("{:.0} %", self.volume * 100.))));
                v.extend(LIST.map(|(name, part)| row(name, Act::Settings(part), None)));
                if self.alone && cfg!(target_os = "android") {
                    v.push(row("TOUCH BUTTONS", Act::Touch, None));
                }
                if self.alone {
                    v.push(row("GAME DATA", Act::Leave, None));
                }
            }
            // (the stages are one game's)
            Part::Picture => v.extend(Setting::ALL.into_iter().filter(|s| *s != Setting::Stages).map(|s| row(s.label(), Act::Set(Item::Picture(s)), s.value(&self.graphics, &self.display)))),
            Part::Keyboard(p) => {
                for c in KEY_COMMANDS {
                    let right = if self.waiting == Some((p, c)) {
                        ("PRESS A KEY".into(), GOLD)
                    } else {
                        (self.controls.keyboard[p].keys_of(c).iter().map(|k| key_label(*k)).collect::<Vec<_>>().join("  "), GREY)
                    };
                    v.push(Row { right: Some(right), ..row(&does(c), Act::Set(Item::Key(p, c)), None) });
                }
                v.push(row("DEFAULT", Act::Set(Item::Keys(p)), None));
            }
            Part::Gamepad(p) => {
                let pad = &self.controls.pads[p];
                v.extend(PadButton::CONFIGURABLE.map(|b| row(button(b), Act::Set(Item::Button(p, b)), Some(does(pad.command(b))))));
                v.push(row("VIBRATION", Act::Set(Item::Vibration(p)), on(pad.vibration)));
                v.push(row("DEFAULT", Act::Set(Item::Buttons(p)), None));
            }
        }
        v.push(row("BACK", Act::Back, None));
        v
    }

    /// To the next value, or (`right` false) the one before. True: it is another now.
    fn set(&mut self, item: Item, right: bool) -> bool {
        let defaults = Controls::default();
        match item {
            Item::Picture(s) => return s.change(&mut self.graphics, &self.display, right),
            Item::Volume => {
                let step = (self.volume * 10.).round() as i32 + if right { 1 } else { -1 };
                self.volume = step.rem_euclid(11) as f32 / 10.;
            }
            Item::Key(p, c) => {
                self.waiting = Some((p, c));
                return false;
            }
            Item::Keys(p) => self.controls.keyboard[p] = defaults.keyboard[p].clone(),
            Item::Button(p, b) => {
                let n = Does::PAD.len();
                let at = Does::PAD.iter().position(|c| *c == self.controls.pads[p].command(b)).unwrap_or(0);
                self.controls.pads[p].set(b, Does::PAD[(at + if right { 1 } else { n - 1 }) % n]);
            }
            Item::Vibration(p) => self.controls.pads[p].vibration ^= true,
            Item::Buttons(p) => self.controls.pads[p] = defaults.pads[p].clone(),
        }
        true
    }

    /// The key a command waits for. None: none does.
    fn key(&mut self, key: KeyCode) -> Option<bool> {
        let (p, c) = self.waiting?;
        if key == KeyCode::Escape {
            self.waiting = None;
        }
        if reserved(key) {
            return Some(false);
        }
        let keys = &mut self.controls.keyboard[p];
        let old = keys.keys_of(c).first().copied();
        keys.bind(c, 0, key);
        if let Some(old) = old.filter(|o| *o != key) {
            keys.bind(c, 1, old);
        }
        self.waiting = None;
        Some(true)
    }
}

impl Screen {
    /// The settings, over a game (`alone`) or from the list.
    pub fn open_settings(&mut self, display: Display, alone: bool) {
        self.shared = Shared::load(display, alone);
        self.page = Page::Settings(Part::List);
        self.focus = 0;
        self.went = true;
    }

    pub(super) fn set(&mut self, item: Item, right: bool) {
        if self.shared.set(item, right) {
            self.changed(matches!(item, Item::Picture(_)));
        }
    }

    /// True: a command waited for this key.
    pub(super) fn bind(&mut self, key: KeyCode) -> bool {
        let taken = self.shared.key(key);
        if taken == Some(true) {
            self.changed(false);
        }
        taken.is_some()
    }

    fn changed(&mut self, picture: bool) {
        self.shared.save();
        self.commands.push(Command::Changed { picture });
    }

    /// One page up. None: out of the settings.
    pub(super) fn settings_up(&mut self, part: Part) -> Option<(Page, Act)> {
        if self.shared.waiting.take().is_some() {
            return Some((self.page, self.acts.get(self.focus).copied().unwrap_or(Act::Back)));
        }
        match part {
            Part::List if self.shared.alone => {
                self.commands.push(Command::Close);
                None
            }
            Part::List => Some((Page::Home, Act::OpenSettings)),
            _ => Some((Page::Settings(Part::List), Act::Settings(part))),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_new_key_comes_first_and_leaves_its_old_command() {
        let mut s = Shared { controls: Controls::default().complete(), volume: 1., ..Default::default() };
        let (up, down) = (Does::Up, Does::Down);
        let was = s.controls.keyboard[0].keys_of(up)[0];
        assert_eq!(s.key(KeyCode::KeyZ), None);
        assert!(!s.set(Item::Key(0, up), true));
        assert_eq!(s.key(KeyCode::Enter), Some(false), "a system key is refused and still waited for");
        assert_eq!(s.key(KeyCode::KeyZ), Some(true));
        assert_eq!(s.controls.keyboard[0].keys_of(up), [KeyCode::KeyZ, was]);
        s.set(Item::Key(0, down), true);
        s.key(KeyCode::KeyZ);
        assert_eq!(s.controls.keyboard[0].keys_of(up), [was]);
        s.set(Item::Key(0, down), true);
        assert_eq!(s.key(KeyCode::Escape), Some(false));
        assert_eq!(s.key(KeyCode::KeyX), None, "Escape stops the wait");
        assert!(s.set(Item::Keys(0), true));
        assert_eq!(s.controls.keyboard[0], Controls::default().keyboard[0]);
    }

    #[test]
    fn the_game_data_list_is_a_row_over_a_game_only() {
        let leaves = |alone| Shared { alone, ..Default::default() }.rows(Part::List).iter().any(|r| r.act == Act::Leave);
        assert!(leaves(true) && !leaves(false));
    }

    #[test]
    fn values_go_round_both_ways() {
        let mut s = Shared { volume: 1., ..Default::default() };
        s.set(Item::Volume, true);
        assert_eq!(s.volume, 0.);
        s.set(Item::Volume, false);
        assert_eq!(s.volume, 1.);
        let b = PadButton::L1;
        let was = s.controls.pads[0].command(b);
        for _ in 0..Does::PAD.len() {
            s.set(Item::Button(0, b), true);
        }
        assert_eq!(s.controls.pads[0].command(b), was);
        for part in [Part::List, Part::Picture, Part::Keyboard(1), Part::Gamepad(1)] {
            assert_eq!(s.rows(part).last().unwrap().act, Act::Back);
        }
    }
}
