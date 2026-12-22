//! The choice of fighters and arena: the picture grid, and the same as rows (`rows`), a page of ten entries, which
//! keeps large rosters reachable on small windows.
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Pos2, Rect, Stroke};
use kumite_catalog::Game;
use kumite_sdk::gpu::{Camera, Renderer};
use kumite_sdk::Touch;
use kumite_settings::{controls::PadButton, KeyCode};
use std::path::PathBuf;
use std::time::Instant;
use tekken_pak::gamepad::Gamepads;
mod art;
mod feedback;
mod paint;
mod picks;
mod rows;
use picks::{Op, Phase, Picker, MAX};
use rows::{Row, Rows};

const GOLD: Color32 = Color32::from_rgb(242, 193, 78);

// Controller cycling, pointer hit targets and stage matching share the same order.
const ARENA_TABS: &[(&str, &str)] = &[("ALL", ""), ("T4", "t4:"), ("TAG", "ttt:"), ("VF4", "vf4:"), ("DOA2", "doa2:"), ("TOBAL 2", "tobal2:")];
const PER_PAGE: usize = 10;
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Field {
    Game(usize),
    Fighter(usize),
    Costume(usize),
    Arena,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Leave,
    Back,
    Edit(Field),
    Pick(usize),
    Next(usize),
    Control(usize),
    Swap,
    Start,
    Online,
    EditRoom(bool),
    Key(char),
    Delete,
    Clear,
    Connect(bool),
}

/// What the player wants next.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Next {
    Leave,
    /// A match, by its arguments.
    Fight(Vec<String>),
}

pub(crate) struct Character {
    pub label: String,
    pub choices: Vec<String>,
}
pub(crate) struct Roster {
    pub game: Game,
    pub fighters: Vec<Character>,
}
#[derive(Clone, Copy, Default)]
struct Seat {
    game: usize,
    fighter: usize,
    costume: usize,
    cpu: bool,
}
const KEYS: &str = "1234567890qwertyuiopasdfghjkl:zxcvbnm.-/";
const COLUMNS: usize = 10;

#[derive(Default)]
pub(crate) struct Menu {
    pub games: Vec<Roster>,
    pub stages: Vec<(String, String)>,
    seats: [Seat; MAX],
    picker: Picker,
    stage: usize,
    editing: Option<Field>,
    start: usize,
    online: bool,
    editing_server: Option<bool>,
    room: String,
    signal: String,
    rows: Rows,
}

impl Menu {
    pub fn new(games: Vec<Roster>, stages: Vec<(String, String)>) -> Self {
        let seats = std::array::from_fn(|i| Seat { game: i % games.len().max(1), cpu: i == 1, ..Default::default() });
        Self { games, stages, seats, signal: kumite_net::online::DEFAULT_SIGNAL.into(), ..Default::default() }
    }
    fn fighter(&self, s: Seat) -> &Character {
        &self.games[s.game].fighters[s.fighter]
    }
    fn count(&self) -> usize {
        self.picker.count.max(2)
    }
    fn pick(&self, i: usize) -> &str {
        let seat = self.seats[i];
        &self.fighter(seat).choices[seat.costume]
    }
    fn ready(&self) -> bool {
        self.games.len() >= 2 && !self.stages.is_empty()
    }
    fn selected(&self, field: Field) -> usize {
        match field {
            Field::Game(i) => self.seats[i].game,
            Field::Fighter(i) => self.seats[i].fighter,
            Field::Costume(i) => self.seats[i].costume,
            Field::Arena => self.stage,
        }
    }
    fn choose(&mut self, field: Field, value: usize) {
        match field {
            Field::Game(i) => {
                if self.seats[1 - i].game == value {
                    self.swap();
                } else if self.seats[i].game != value {
                    self.seats[i] = Seat { game: value, cpu: self.seats[i].cpu, ..Seat::default() };
                }
            }
            Field::Fighter(i) => {
                self.seats[i].fighter = value;
                self.seats[i].costume = 0;
            }
            Field::Costume(i) => self.seats[i].costume = value,
            Field::Arena => self.stage = value,
        }
    }
    fn swap(&mut self) {
        let cpu = self.seats.map(|s| s.cpu);
        self.seats.swap(0, 1);
        for (s, control) in self.seats.iter_mut().zip(cpu) {
            s.cpu = control;
        }
    }
    fn args(&self, host: Option<bool>) -> Vec<String> {
        let [a, b] = [0, 1].map(|i| self.pick(i).to_owned());
        let mut args = vec!["--player".into(), a, "--opponent".into(), b, "--stage".into(), self.stages[self.stage].1.clone()];
        if let Some(host) = host {
            args.extend(["--online".into(), self.room.clone(), "--signal".into(), self.signal.clone()]);
            if host {
                args.push("--host-room".into());
            }
            return args;
        }
        for i in 2..self.count() {
            args.extend([format!("--player{}", i + 1), self.pick(i).to_owned()]);
        }
        if self.count() == MAX && self.picker.teams {
            args.push("--teams".into())
        }
        let ai: Vec<_> = self.seats[..self.count()].iter().enumerate().filter(|(_, s)| s.cpu).map(|(i, _)| (i + 1).to_string()).collect();
        if !ai.is_empty() {
            args.extend(["--ai".into(), ai.join(",")]);
        }
        args
    }
    fn entry(&mut self) -> Option<&mut String> {
        Some(if self.editing_server? { &mut self.signal } else { &mut self.room })
    }
    fn type_char(&mut self, c: char) {
        match self.editing_server {
            Some(false) if self.room.len() < kumite_net::lockstep::webrtc::MAX_ROOM && c.is_ascii_alphanumeric() => self.room.push(c.to_ascii_uppercase()),
            Some(true) if self.signal.len() < 256 && c.is_ascii_graphic() && !matches!(c, '?' | '#' | '@' | '\\') => self.signal.push(c),
            _ => {}
        }
    }
    pub(super) fn keyboard(&self) -> bool {
        self.editing_server.is_some()
    }
    pub(super) fn input(&self) -> Option<String> {
        if !self.online {
            return None;
        }
        let s = match self.editing_server {
            Some(true) => &self.signal,
            Some(false) => &self.room,
            None => return None,
        };
        let end = s.get(s.len().saturating_sub(39)..).unwrap_or_default();
        Some(format!("{end}_"))
    }
    fn typed(&mut self, text: &str) {
        text.chars().for_each(|c| self.type_char(c));
    }
    pub(super) fn prompt(&self) -> &'static str {
        if self.games.len() < 2 {
            "This pak holds fighters of fewer than two games."
        } else if self.stages.is_empty() {
            "This pak holds no arena."
        } else if let Some(server) = self.editing_server {
            if server {
                "Enter the Matchbox server URL. Use wss:// on HTTPS."
            } else {
                "Enter a shared room code of up to 16 letters or digits."
            }
        } else if self.online {
            "Choose identical fighters, outfits and arena on both devices. Each player controls one fighter."
        } else if self.editing.is_some() {
            "Choose an entry. Selecting the other player's game swaps the fighters."
        } else {
            "Choose fighters and an arena. Play locally or join an online room."
        }
    }
    fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut push = |text: String, act: Action, note: Option<String>| rows.push(Row { text, on: true, act, right: note.map(|s| (s, GOLD)) });
        if let Some(server) = self.editing_server {
            for c in KEYS.chars() {
                push(if server { c } else { c.to_ascii_uppercase() }.to_string(), Action::Key(c), None);
            }
            push("DELETE".into(), Action::Delete, None);
            push("CLEAR".into(), Action::Clear, None);
            rows.push(Row { text: "DONE".into(), on: true, act: Action::Back, right: None });
            if !server {
                for r in &mut rows {
                    if let Action::Key(c) = r.act {
                        r.on = c.is_ascii_alphanumeric();
                    }
                }
            }
            return rows;
        } else if self.online {
            push("ROOM CODE".into(), Action::EditRoom(false), Some(if self.room.is_empty() { "ENTER CODE".into() } else { self.room.clone() }));
            let signal = if self.signal.len() > 28 { format!("{}...", self.signal.get(..25).unwrap_or_default()) } else { self.signal.clone() };
            push("SERVER".into(), Action::EditRoom(true), Some(signal));
            let ready = kumite_net::lockstep::webrtc::Room::new(&self.signal, &self.room).is_ok();
            for (host, text) in [(true, "HOST AS P1"), (false, "JOIN AS P2")] {
                rows.push(Row { text: text.into(), on: ready, act: Action::Connect(host), right: None });
            }
        } else if let Some(field) = self.editing {
            let count = match field {
                Field::Game(_) => self.games.len(),
                Field::Fighter(i) => self.games[self.seats[i].game].fighters.len(),
                Field::Costume(i) => self.fighter(self.seats[i]).choices.len(),
                Field::Arena => self.stages.len(),
            };
            for n in self.start..(self.start + PER_PAGE).min(count) {
                let label = match field {
                    Field::Game(_) => self.games[n].game.part().name().to_uppercase(),
                    Field::Fighter(i) => self.games[self.seats[i].game].fighters[n].label.to_uppercase(),
                    Field::Costume(_) => format!("COSTUME {}", n + 1),
                    Field::Arena => self.stages[n].0.to_uppercase(),
                };
                push(label, Action::Pick(n), (self.selected(field) == n).then(|| "SELECTED".into()));
            }
            if count > PER_PAGE {
                let pages = count.div_ceil(PER_PAGE);
                let page = self.start / PER_PAGE;
                push("NEXT PAGE".into(), Action::Next((page + 1) % pages), Some(format!("{} / {}", page + 1, pages)));
                push("PREVIOUS PAGE".into(), Action::Next((page + pages - 1) % pages), None);
            }
        } else if self.ready() {
            for (i, s) in self.seats[..2].iter().copied().enumerate() {
                let key = format!("P{}", i + 1);
                push(format!("{key} GAME"), Action::Edit(Field::Game(i)), Some(self.games[s.game].game.part().name().into()));
                push(format!("{key} FIGHTER"), Action::Edit(Field::Fighter(i)), Some(self.fighter(s).label.to_uppercase()));
                if self.fighter(s).choices.len() > 1 {
                    push(format!("{key} COSTUME"), Action::Edit(Field::Costume(i)), Some((s.costume + 1).to_string()));
                }
                push(format!("{key} CONTROL"), Action::Control(i), Some(if s.cpu { "CPU" } else { "PLAYER" }.into()));
            }
            push("ARENA".into(), Action::Edit(Field::Arena), Some(self.stages[self.stage].0.clone()));
            push("SWAP FIGHTERS".into(), Action::Swap, None);
            push("FIGHT".into(), Action::Start, None);
            push("ONLINE".into(), Action::Online, None);
        }
        rows.push(Row { text: "BACK".into(), on: true, act: Action::Back, right: None });
        rows
    }
}

impl Menu {
    /// A match begins: its lineup stays for when the players come back, nothing else does.
    pub fn close(&mut self) {
        self.picker.clear_session();
        self.online = false;
        self.rows = Rows::default();
        if self.show_picker() {
            self.picker.phase = Phase::Fighters;
            self.picker.ready.fill(false);
        }
    }
    /// Back to the grid, or out of one of the rows' pages.
    fn back_row(&mut self) -> Option<Next> {
        if let Some(server) = self.editing_server.take() {
            self.rows.go(Some(Action::EditRoom(server)));
        } else if self.online {
            self.online = false;
            self.rows.go(Some(Action::Online));
        } else if let Some(f) = self.editing.take() {
            self.rows.go(Some(Action::Edit(f)));
        } else if self.picker.list {
            self.picker.list = false;
            self.rows.go(None);
        } else {
            return Some(Next::Leave);
        }
        None
    }
    fn select(&mut self, a: Action) -> Option<Next> {
        match a {
            Action::Leave => return Some(Next::Leave),
            Action::Back => return self.back_row(),
            Action::Edit(f) => {
                self.editing = Some(f);
                let n = self.selected(f);
                self.start = n / PER_PAGE * PER_PAGE;
                self.rows.go(Some(Action::Pick(n)));
            }
            Action::Pick(n) => {
                if let Some(f) = self.editing {
                    self.choose(f, n);
                    return self.back_row();
                }
            }
            Action::Next(n) => {
                self.start = n * PER_PAGE;
                self.rows.go(None);
            }
            Action::Control(i) => self.seats[i].cpu ^= true,
            Action::Swap => self.swap(),
            Action::Online => {
                self.online = true;
                self.rows.go(None);
            }
            Action::EditRoom(server) => {
                self.editing_server = Some(server);
                self.rows.go(None);
            }
            Action::Key(c) => self.type_char(c),
            Action::Delete => {
                if let Some(s) = self.entry() {
                    s.pop();
                }
            }
            Action::Clear => {
                if let Some(s) = self.entry() {
                    s.clear();
                }
            }
            Action::Start | Action::Connect(_) => {
                let host = if let Action::Connect(host) = a { Some(host) } else { None };
                return self.ready().then(|| Next::Fight(self.args(host)));
            }
        }
        None
    }

    /// The pads, once a tick.
    pub fn tick(&mut self, pads: &mut Gamepads) {
        if self.show_picker() {
            self.poll(pads);
        } else {
            self.poll_rows(pads);
        }
    }
    pub fn key(&mut self, code: KeyCode, repeat: bool, text: Option<&str>) {
        if self.show_picker() {
            self.key_press(code, repeat);
        } else {
            self.key_row(code, text);
        }
    }
    /// The mouse, or the finger of this number: each chooses in the panel where it started.
    pub fn pointer(&mut self, finger: Option<u64>, at: Option<Pos2>, touch: Touch) {
        // (a finger is heard again as the pointer, until it is gone)
        let again = finger.is_none() && self.picker.touched;
        self.picker.touched = finger.is_some() || again && touch != Touch::Gone;
        if finger.is_none() {
            self.rows.pointer = at;
        }
        if self.show_picker() {
            if !again {
                self.gesture(finger, at, touch);
            }
        } else if finger.is_none() {
            self.point_row(touch);
        }
    }

    /// One picture: what was pressed since the last one, then the page. `message`: why the last match did not start.
    pub fn frame(&mut self, ctx: &egui::Context, message: Option<&str>) -> Option<Next> {
        install_fonts(ctx);
        if !self.show_picker() {
            return self.frame_rows(ctx, message);
        }
        let layout = paint::Layout::new(ctx.content_rect(), self.count());
        let before = (self.picker.phase, self.count(), self.picker.settings);
        let next = self.interact(&layout).and_then(|a| self.select(a));
        if before != (self.picker.phase, self.count(), self.picker.settings) || !self.show_picker() {
            self.picker.pressed.clear();
        }
        if self.show_picker() {
            self.paint(ctx, self.rows.pointer, message);
        }
        next
    }
    /// The arena behind the grid.
    pub fn backdrop(&mut self, r: &mut Renderer) -> anyhow::Result<()> {
        if self.show_picker()
            && self.picker.phase != Phase::Fighters
            && let Some(root) = self.picker.root.as_deref()
        {
            let id = &self.stages[self.stage].1;
            return crate::preview::Preview::show(&mut self.picker.art.preview, r, root, id, self.picker.fx.still);
        }
        self.picker.art.preview = None;
        r.render_with(&Camera::new(glam::Vec3::Z, glam::Vec3::ZERO, 1.), &[], &[], &[], None, &[], None)?;
        Ok(())
    }
}

fn install_fonts(ctx: &egui::Context) {
    let id = egui::Id::unique("ok_cross_fonts");
    if ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        return;
    }
    let mut fonts = egui::FontDefinitions::default();
    let base = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for (name, bytes) in
        [("ok-display", &include_bytes!("../../../../app/fonts/BigShouldersDisplay-ExtraBold.ttf")[..]), ("ok-text", &include_bytes!("../../../../app/fonts/BigShouldersDisplay-Medium.ttf")[..])]
    {
        fonts.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_static(bytes)));
        fonts.families.insert(FontFamily::Name(name.into()), std::iter::once(name.to_owned()).chain(base.iter().cloned()).collect());
    }
    ctx.set_fonts(fonts);
    ctx.data_mut(|d| d.insert_temp(id, true));
}
fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("ok-display".into()))
}
fn text(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("ok-text".into()))
}

pub(crate) fn color(i: usize) -> Color32 {
    let [r, g, b] = [[100, 203, 255], [255, 115, 89], [97, 231, 176], [198, 153, 255]][i];
    Color32::from_rgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_page_swap_and_keep_controls_with_the_seat() {
        use Action::*;
        let select = |m: &mut Menu, all: &[Action]| all.iter().filter_map(|&a| m.select(a)).last();
        assert_eq!(select(&mut Menu::default(), &[Start]), None);
        let roster =
            |game: Game| Roster { game, fighters: (0..12).map(|i| Character { label: i.to_string(), choices: (1..=2).map(|j| format!("{}:{i}:{j}", game.part().kind())).collect() }).collect() };
        let mut m = Menu::new(vec![roster(Game::T4), roster(Game::Br3)], vec![("Cage".into(), "doa2:stage36".into())]);
        let fight = |m: &mut Menu, all: &[Action]| match select(m, all) {
            Some(super::Next::Fight(args)) => args,
            other => panic!("{other:?}"),
        };
        let args = fight(&mut m, &[Edit(Field::Fighter(0)), Next(1), Pick(11), Edit(Field::Costume(0)), Pick(1), Edit(Field::Game(1)), Pick(0), Start]);
        assert_eq!(args.join(" "), "--player br3:0:1 --opponent t4:11:2 --stage doa2:stage36 --ai 2");
        select(&mut m, &[Online, EditRoom(false), Key('x'), Key('0'), Delete, Key('7'), Back]);
        for host in [true, false] {
            let online = fight(&mut m, &[Connect(host)]);
            assert!(online.windows(2).any(|w| w == ["--online", "X7"]));
            assert_eq!(online.iter().any(|s| s == "--host-room"), host);
            assert!(!online.iter().any(|s| s == "--ai"));
        }
        m.close();
        assert_eq!(fight(&mut m, &[Start]), args);
        assert_eq!(fight(&mut m, &[Control(1), Swap, Start]).join(" "), "--player t4:11:2 --opponent br3:0:1 --stage doa2:stage36");
        assert_eq!(select(&mut m, &[Back]), Some(super::Next::Leave));
    }
}
