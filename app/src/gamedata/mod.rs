//! The Game data screen, one for every platform (the desktops' datascreen.rs, Android's android.rs, the browser's
//! web.rs host it): where the player converts their own copies, drawn in OpenKumite's own look (its logo and
//! colours: packaging/openkumite.svg, web/index.html), the games to choose from as a table of tiles.
//!
//! The screen knows nothing of the platform: each frame its host gives the game data's [`Status`] (the games that can
//! be added, the paks here, the job running and its log, the last job's outcome) and does the [`Command`]s the player
//! gave (pick a copy, convert, cancel, remove, play). Nor does it know a game: what there is to say of one, and which
//! copies it is made of, comes from its pak builder ([`Game`]). Its input comes from the
//! window's events as they are on every platform (keys, the mouse and a touchpad, touches, files dropped) and from the
//! gamepads (`crate::gamepad`), not through egui (the browser build feeds egui no input), and egui only paints.
//!
//! Pages: the games (HOME), a game's own (choose its copy, remove it), one of its copies' when it takes several, the
//! removal's question, the space check, the job (its progress, time left, cancel), its outcome, the log. Back goes up; the job's pages come by themselves.

pub mod progress;
pub mod settings;
#[cfg(target_arch = "wasm32")]
pub mod web;

use crate::controls::{Controls, PadButton};
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Pos2, Rect, Shape, Stroke};
use kumite_builders::packages::{read_url, Package, Release};
use kumite_builders::{Game, Input, InputKind, NOTE};
use progress::clock;
use std::collections::BTreeMap;
use std::path::PathBuf;
use web_time::Instant;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
use winit::keyboard::{KeyCode, NativeKeyCode, PhysicalKey};

/// A game pak as the launcher shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PakView {
    pub id: String,
    pub name: String,
    pub version: String,
    /// The version of its resources.
    pub data: u32,
    pub size: u64,
}
impl PakView {
    /// Whether its game's builder has new logic for it that plays with its resources.
    fn updates_to(&self, game: &Game) -> bool {
        self.version != game.version && self.data == game.data
    }
}

fn builder_name(id: &str) -> String {
    format!("{} BUILDER", id.replace('_', " ").to_uppercase())
}

/// A builder kept here, one that can be downloaded, or both.
struct Builder<'a> {
    id: &'a str,
    here: Option<&'a PakView>,
    package: Option<&'a Package>,
}
impl<'a> Builder<'a> {
    /// The release that is newer than the one here.
    fn newer(&self) -> Option<&'a Release> {
        self.package?.newer(&self.here?.version)
    }
}

/// A builder as the screen shows it.
pub fn builder_view(m: &kumite_builders::Manifest, size: u64) -> PakView {
    PakView { id: m.id.clone(), name: builder_name(&m.id), version: m.version.clone(), data: 0, size }
}

/// A job running.
#[derive(Clone, Debug)]
pub struct JobView {
    pub game: &'static Game,
    /// Seconds since it started.
    pub seconds: f64,
    /// Its log so far.
    pub log: Vec<String>,
    /// Written of what its builder expects.
    pub fraction: f32,
    /// Cancel asked: it stops at its next write.
    pub cancelling: bool,
}

/// A job finished (until the player has seen it).
#[derive(Clone, Debug)]
pub struct Outcome {
    pub game: &'static Game,
    pub ok: bool,
    pub cancelled: bool,
    pub message: String,
    pub log: Vec<String>,
}

/// A job waiting for the player: the device may have too little space for it.
#[derive(Clone, Debug)]
pub struct Pending {
    pub game: &'static Game,
    pub needed: u64,
    pub free: u64,
}

/// An input of a game, by their ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub game: &'static str,
    pub input: &'static str,
}

/// What the platform can do.
#[derive(Clone, Copy, Debug, Default)]
pub struct Abilities {
    /// A Quit row (the desktops; a phone's back leaves, a browser's tab closes).
    pub quit: bool,
    /// A disc image is chosen as the folder it is in, or a .zip (Android's picker).
    pub folders: bool,
    /// The log can be copied.
    pub copy: bool,
    /// Files can be dropped on the window.
    pub drop: bool,
}

/// The game data as the host knows it.
#[derive(Clone, Debug, Default)]
pub struct Status {
    /// The games a pak can be made of.
    pub games: Vec<&'static Game>,
    /// The file or folder chosen for an input, by the input's id.
    pub chosen: BTreeMap<String, String>,
    /// The parts of an input to leave out, by the input's id.
    pub skip: BTreeMap<String, Vec<String>>,
    /// The game paks kept here.
    pub paks: Vec<PakView>,
    /// The pak builders kept here: the games come from them.
    pub builders: Vec<PakView>,
    /// The builders that can be downloaded, and the downloads.
    pub store: crate::packages::View,
    /// The clipboard's text, asked for ([`Command::Paste`]).
    pub pasted: Option<String>,
    /// A pak or a builder is being copied in.
    pub adding_pak: bool,
    /// The game Play starts, by its pak's id (its pak may be gone).
    pub main: Option<String>,
    /// Not known yet (the browser asks its worker).
    pub loading: bool,
    pub job: Option<JobView>,
    pub outcome: Option<Outcome>,
    pub pending: Option<Pending>,
    /// The system's picker is open (or its files are being copied: Android), for this input.
    pub picking: Option<Slot>,
    /// The picked files being copied: bytes done, all (Android).
    pub copy: Option<(u64, u64)>,
    /// Files dropped on the page, waiting for a game (the browser).
    pub dropped: bool,
    /// Files dragged over the page (the browser; natively the window says so itself).
    pub hovering: bool,
    /// A message for the player (a pick that failed, ...), until the next command.
    pub message: Option<String>,
    pub can: Abilities,
}

impl Status {
    fn pak(&self, id: &str) -> Option<&PakView> {
        self.paks.iter().find(|p| p.id == id)
    }

    /// The builders by id: those here and those that can be downloaded.
    fn all_builders(&self) -> Vec<Builder<'_>> {
        let mut all: Vec<Builder> = self.store.packages.iter().map(|p| Builder { id: &p.id, here: self.builders.iter().find(|b| b.id == p.id), package: Some(p) }).collect();
        all.extend(self.builders.iter().filter(|b| self.store.packages.iter().all(|p| p.id != b.id)).map(|b| Builder { id: &b.id, here: Some(b), package: None }));
        all.sort_by_key(|b| b.id);
        all
    }

    fn pinned(&self, id: &str) -> bool {
        self.store.settings.pinned.contains(id)
    }

    /// The main game's pak is here.
    fn playable(&self) -> bool {
        self.main.as_ref().is_some_and(|id| self.pak(id).is_some())
    }

    fn launch_hint(&self) -> Option<&'static str> {
        match (self.playable(), self.paks.is_empty()) {
            (true, _) => None,
            _ if self.paks.is_empty() && self.games.is_empty() && !self.store.packages.is_empty() => Some("Choose your game: what makes its pak is downloaded, then it asks for your own copy."),
            _ if self.paks.is_empty() && self.games.is_empty() && self.store.checking => Some("Looking for games…"),
            _ if self.paks.is_empty() && self.games.is_empty() => Some("Get the builder of your game in PAK BUILDERS to begin, or add a game pak in GAME PAKS."),
            (_, true) => Some("Choose a game to add it from your own copy."),
            _ => Some("Choose the MAIN GAME to play."),
        }
    }

    /// Games to choose the main one of: those a pak can be made of, then the other paks.
    fn mains(&self) -> Vec<(&str, String)> {
        let other = self.paks.iter().filter(|p| self.games.iter().all(|g| g.id != p.id));
        self.games.iter().map(|g| (g.id, title(g))).chain(other.map(|p| (&*p.id, p.name.to_uppercase()))).collect()
    }

    fn main_title(&self) -> String {
        let id = self.main.as_deref().unwrap_or_default();
        self.mains().into_iter().find(|m| m.0 == id).map_or("NOT CHOSEN".into(), |m| m.1)
    }

    fn left_out(&self, input: &Input) -> Vec<String> {
        self.skip.get(input.id).cloned().unwrap_or_default()
    }

    /// Everything the game cannot do without is chosen.
    fn complete(&self, game: &Game) -> bool {
        let has = |i: &Input| self.chosen.contains_key(i.id);
        game.inputs.iter().all(|i| has(i) || !i.required) && game.inputs.iter().any(has)
    }

    /// The input a file for this game is for: the first not chosen, what it needs before what it can do without.
    fn next_input(&self, game: &'static Game) -> Slot {
        let open = || game.inputs.iter().filter(|i| !self.chosen.contains_key(i.id));
        let next = open().find(|i| i.required).or(open().next()).unwrap_or(&game.inputs[0]);
        Slot { game: game.id, input: next.id }
    }
}

/// What the player asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Open the system's picker for a game pak or a pak builder.
    PickPak,
    /// By their ids.
    PlayPak(String),
    RemovePak(String),
    RemoveBuilder(String),
    /// Read again which builders can be downloaded.
    CheckBuilders,
    /// Download a builder: its newest release, or this version.
    GetBuilder(String, Option<String>),
    /// Download the file with this hash.
    GetHash(String),
    /// The builder stays at its version, or is updated again.
    PinBuilder(String, bool),
    /// Update the builders unasked.
    AutoUpdate(bool),
    /// Read the index of the builders from this address; empty: from OpenKumite's own.
    SetIndex(String),
    /// Tell the clipboard's text ([`Screen::paste`], [`Status::pasted`]).
    Paste,
    /// Open the system's picker for an input (`zip`: a .zip of it, where disc images are chosen by their folder).
    Pick {
        slot: Slot,
        zip: bool,
    },
    /// Files dropped for an input, or on none (paths natively; the browser's are in its page).
    Drop(Option<Slot>, Vec<PathBuf>),
    /// The input goes without its copy, by the input's id.
    Forget(&'static str),
    /// What to leave out of an input: ids of its optional parts.
    Skip(&'static str, Vec<String>),
    /// Make the game's pak of the copies chosen.
    Convert(&'static str),
    /// Give the game's pak its builder's logic: no copy is needed.
    Update(&'static str),
    /// Convert though space looks short.
    ConvertAnyway,
    /// Do not.
    DropPending,
    Cancel,
    /// The outcome seen.
    Seen,
    Play,
    Quit,
    /// Copy this text (the log) where the platform can.
    Copy(String),
    /// Make this game the main one, by its pak's id.
    MainGame(String),
    /// Open the settings: the host knows the display ([`Screen::open_settings`]).
    Settings,
    /// The settings were changed and saved.
    Changed {
        picture: bool,
    },
    /// Move the on-screen pad's buttons.
    Touch,
    /// From the game to the Game data list.
    Leave,
    /// Back to the game.
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    Home,
    MainGame,
    Paks,
    /// A pak of the list, and whether its removal is asked.
    Pak(usize, bool),
    Builders,
    /// The same of a builder.
    Builder(usize, bool),
    /// Its releases.
    Versions(usize),
    /// A release by its hash.
    Hash,
    /// The address of the builders' index.
    Index,
    /// A game of the list.
    Game(usize),
    /// An input of it.
    Input(usize, usize),
    Settings(settings::Part),
}

/// A row's action.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    UnlockCharacters,
    Paks,
    Pak(usize),
    PickPak,
    PlayPak(usize),
    AskRemovePak(usize),
    RemovePak(usize),
    Builders,
    Builder(usize),
    AskRemoveBuilder(usize),
    RemoveBuilder(usize),
    GetBuilder(usize),
    /// A game of a builder that is not here.
    Offer(usize, usize),
    Versions(usize),
    /// A release of a builder.
    Version(usize, usize),
    PinBuilder(usize),
    AutoUpdate,
    CheckBuilders,
    Hash,
    Paste,
    GetHash,
    Index,
    SetIndex,
    OwnIndex,
    Game(usize),
    Input(usize, usize),
    Pick(usize, usize, bool),
    Forget(usize, usize),
    /// Keep or leave out an optional part of an input.
    Skip(usize, usize, usize),
    Convert(usize),
    Update(usize),
    Back,
    Play,
    Quit,
    Cancel,
    Details,
    Copy,
    ConvertAnyway,
    DropPending,
    Seen,
    MainGame,
    ChooseMain(usize),
    OpenSettings,
    Settings(settings::Part),
    Set(settings::Item),
    Touch,
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Device {
    Keys,
    Pointer,
    Touch,
    Pad,
}

/// A row: its text, whether it can be chosen, its action, and a note on its right.
struct Row {
    text: String,
    on: bool,
    act: Act,
    right: Option<(String, Color32)>,
}

/// Rows of a list that may be long: they scroll over the page's other rows.
fn listed(a: Act) -> bool {
    matches!(a, Act::Game(_) | Act::Offer(..) | Act::Pak(_) | Act::Builder(_) | Act::Version(..) | Act::ChooseMain(_) | Act::Input(..) | Act::Skip(..))
}

/// Rows shown as a table's tiles: the games to choose from.
fn tiled(a: Act) -> bool {
    matches!(a, Act::Game(_) | Act::Offer(..) | Act::Pak(_) | Act::ChooseMain(_))
}

/// The rows by the line they are drawn on: the tiles `cols` to a line, a long menu after them `after` to a line.
fn lines(rows: &[Row], [cols, after]: [usize; 2]) -> Vec<Vec<usize>> {
    let tiles = rows.iter().take_while(|r| tiled(r.act)).count();
    let after = if tiles > 0 && rows.len() - tiles > 3 { after } else { 1 };
    let all: Vec<usize> = (0..rows.len()).collect();
    all[..tiles].chunks(cols).chain(all[tiles..].chunks(after)).map(<[usize]>::to_vec).collect()
}

const INK: Color32 = Color32::from_rgb(13, 13, 18);
const TILE: Color32 = Color32::from_rgb(30, 30, 38);
const SUN: Color32 = Color32::from_rgb(226, 50, 31);
/// The chosen row: the sun, deep enough for small text on it.
const CHOSEN: Color32 = Color32::from_rgb(200, 38, 24);
const GOLD: Color32 = Color32::from_rgb(255, 209, 102);
const WHITE: Color32 = Color32::from_rgb(245, 240, 230);
const GREY: Color32 = Color32::from_rgb(163, 159, 174);
const DIM: Color32 = Color32::from_rgb(92, 90, 102);
const GREEN: Color32 = Color32::from_rgb(127, 216, 143);
const ORANGE: Color32 = Color32::from_rgb(255, 179, 107);
const RED: Color32 = Color32::from_rgb(255, 107, 107);

/// A game's name in the lists, with how far it is.
fn title(g: &Game) -> String {
    let name = g.name.to_uppercase();
    g.stage.map_or(name.clone(), |stage| format!("{name} ({stage})"))
}

/// What a finished job tells the player: that it worked, with what the copies did not hold (the builder's notes in the
/// log); or (whether the player stopped it, why) it did not.
pub fn outcome(game: &'static Game, result: Result<(), (bool, String)>, log: Vec<String>) -> Outcome {
    let (ok, cancelled, message) = match result {
        Ok(()) => {
            let notes = log.iter().filter_map(|l| l.strip_prefix(NOTE)).map(|n| format!(" {n}"));
            (true, false, format!("{} is ready to play.{}", game.name, notes.collect::<String>()))
        }
        Err((true, _)) => (false, true, format!("{} was not converted. Convert it again whenever you like.", game.name)),
        Err((false, why)) => (false, false, why),
    };
    Outcome { game, ok, cancelled, message, log }
}

pub fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// A pak may be small.
fn pak_size(bytes: u64) -> String {
    if bytes < 100_000_000 {
        format!("{:.1} MB", bytes as f64 / 1e6)
    } else {
        gb(bytes)
    }
}

/// How far a builder's download is. (once it is here its code is checked)
fn getting(share: f32) -> String {
    if share < 1.0 {
        format!("DOWNLOADING {}%", (share * 100.0) as u32)
    } else {
        "CHECKING IT".into()
    }
}

/// The fonts: the game's look (Big Shoulders Display, OFL: app/fonts), egui's own after them for what they lack.
pub fn install_fonts(ctx: &egui::Context) {
    let id = egui::Id::unique("ok_gamedata_fonts");
    if ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        return;
    }
    let mut fonts = egui::FontDefinitions::default();
    let base = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for (name, bytes) in [("ok-display", &include_bytes!("../../fonts/BigShouldersDisplay-ExtraBold.ttf")[..]), ("ok-text", &include_bytes!("../../fonts/BigShouldersDisplay-Medium.ttf")[..])] {
        fonts.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_static(bytes)));
        fonts.families.insert(FontFamily::Name(name.into()), std::iter::once(name.to_string()).chain(base.iter().cloned()).collect());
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

/// The screen is all overlay: the scene behind it is empty.
pub fn camera() -> kumite_render::Camera {
    kumite_render::Camera::new(glam::Vec3::Z, glam::Vec3::ZERO, 1.)
}

pub struct Screen {
    page: Page,
    focus: usize,
    /// The pointer, in points, and whether it moved since the last frame (hovering moves the focus only then).
    pointer: Option<Pos2>,
    moved: bool,
    /// The row a press (mouse, touch) began on, and where.
    pressed: Option<(usize, Pos2)>,
    /// A touch dragging (the log scrolls): its id and last y.
    drag: Option<(u64, f32)>,
    /// The rows' rectangles as last drawn.
    hits: Vec<Rect>,
    /// The cards a drop can land on (the games' rows), as last drawn.
    drop_targets: Vec<(Rect, Slot)>,
    /// The log page open (over the job or its outcome), and its scroll: lines up from the end.
    log: bool,
    scroll: f32,
    /// A long list: its first line shown, the focus it was moved for, and a row's height.
    first: f32,
    first_for: usize,
    row_h: f32,
    /// How many tiles, and how many rows of the menu after them, the window has room for on a line.
    cols: [usize; 2],
    /// The game whose builder is being downloaded, by name: its page opens once it is here.
    wanted: Option<String>,
    /// Window pixels per point (input positions come in pixels), and the host's own scale from input positions to the
    /// screen's points when it knows better (a browser: its canvas's pixels are not always the events' pixels).
    ppp: f32,
    input_scale: Option<f32>,
    device: Device,
    started: Instant,
    /// Files dragged over the window; dropped (natively).
    hovering: bool,
    drops: Vec<PathBuf>,
    /// A pak was being added at the last frame.
    adding_pak: bool,
    /// The rows' actions last frame (another set: the focus on the first), and whether the player's own move
    /// (`go`) set the focus for the new set already.
    acts: Vec<Act>,
    went: bool,
    /// Navigation asked since the last frame.
    nav: Vec<Nav>,
    shift: bool,
    /// Ctrl, or the Mac's Command.
    ctrl: bool,
    /// The hash typed or pasted.
    hash: String,
    /// The index's address typed or pasted.
    address: String,
    /// The games and the builders at the last frame, by id: a page keeps to its own when they change.
    known: [Vec<String>; 2],
    /// How many builders were here at the last frame.
    builders: usize,
    // The launcher hands its live device assignments to the game's window.
    pub(crate) gamepads: Option<crate::gamepad::Gamepads>,
    controls: Controls,
    /// The input whose picker was opened from its page, and the copy it had: a new one leads back to the game.
    asked: Option<(usize, usize, Option<String>)>,
    /// "Copied", for a moment.
    toast: Option<(String, Instant)>,
    commands: Vec<Command>,
    shared: settings::Shared,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Nav {
    Up,
    Down,
    /// A setting's value; elsewhere the row before and after.
    Left,
    Right,
    Go,
    Back,
    PageUp,
    PageDown,
    Top,
    End,
}

impl Default for Screen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen {
    pub fn new() -> Self {
        Self {
            page: Page::Home,
            focus: 0,
            pointer: None,
            moved: false,
            pressed: None,
            drag: None,
            hits: Vec::new(),
            drop_targets: Vec::new(),
            log: false,
            scroll: 0.0,
            first: 0.0,
            first_for: 0,
            row_h: 40.0,
            cols: [1; 2],
            wanted: None,
            ppp: 1.0,
            input_scale: None,
            // (a phone starts with touch: no key hints until a key or a pad is used)
            device: if cfg!(target_os = "android") { Device::Touch } else { Device::Keys },
            started: Instant::now(),
            hovering: false,
            drops: Vec::new(),
            adding_pak: false,
            acts: Vec::new(),
            went: false,
            nav: Vec::new(),
            shift: false,
            ctrl: false,
            hash: String::new(),
            address: String::new(),
            known: Default::default(),
            builders: 0,
            gamepads: None,
            controls: Controls::default(),
            asked: None,
            toast: None,
            commands: Vec::new(),
            shared: Default::default(),
        }
    }

    /// With the gamepads (not in tests: no devices there; Android's come as keys, `key_nav`).
    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub fn with_gamepads(mut self) -> Self {
        self.gamepads = Some(crate::gamepad::Gamepads::new());
        self
    }

    /// A window event (in the window's pixels); true when the screen took it.
    pub fn event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let p = pos2(position.x as f32, position.y as f32) * self.input_scale();
                if self.pointer.is_none_or(|q| (q - p).length() > 0.5) {
                    self.moved = true;
                    if self.device != Device::Touch {
                        self.device = Device::Pointer;
                    }
                }
                self.pointer = Some(p);
            }
            WindowEvent::CursorLeft { .. } => self.pointer = None,
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                self.device = Device::Pointer;
                match state {
                    ElementState::Pressed => self.press(),
                    ElementState::Released => self.release(),
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Back, .. } => self.nav.push(Nav::Back),
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 * self.input_scale() / 18.0,
                };
                self.scroll = (self.scroll + lines * 3.0).max(0.0);
                self.first -= lines;
            }
            WindowEvent::Touch(t) => {
                let p = pos2(t.location.x as f32, t.location.y as f32) * self.input_scale();
                self.device = Device::Touch;
                self.pointer = Some(p);
                match t.phase {
                    TouchPhase::Started => {
                        self.drag = Some((t.id, p.y));
                        self.press();
                    }
                    TouchPhase::Moved => {
                        if let Some((id, y)) = self.drag.filter(|d| d.0 == t.id) {
                            // (a finger that moves is scrolling, not tapping)
                            if self.pressed.is_some_and(|(_, at)| (at - p).length() > 12.0) {
                                self.pressed = None;
                            }
                            if self.log {
                                self.scroll = (self.scroll + (p.y - y) / 16.0).max(0.0);
                            } else {
                                self.first -= (p.y - y) / self.row_h;
                            }
                            self.drag = Some((id, p.y));
                        }
                    }
                    TouchPhase::Ended => {
                        self.release();
                        self.drag = None;
                        self.pointer = None;
                    }
                    TouchPhase::Cancelled => {
                        self.pressed = None;
                        self.drag = None;
                        self.pointer = None;
                    }
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                self.shift = m.state().shift_key();
                self.ctrl = m.state().control_key() || m.state().super_key();
                return false;
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if matches!(self.page, Page::Hash | Page::Index) && self.typed(&event.physical_key, event.text.as_deref().unwrap_or_default()) {
                    return true;
                }
                return self.key(&event.physical_key);
            }
            WindowEvent::HoveredFile(_) => self.hovering = true,
            WindowEvent::HoveredFileCancelled => self.hovering = false,
            WindowEvent::DroppedFile(p) => {
                self.hovering = false;
                self.drops.push(p.clone());
            }
            _ => return false,
        }
        true
    }

    /// Input positions (the window's events') to the screen's points, when it is not egui's pixels per point.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn set_input_scale(&mut self, s: Option<f32>) {
        self.input_scale = s;
    }

    fn input_scale(&self) -> f32 {
        self.input_scale.unwrap_or(1.0 / self.ppp.max(0.01))
    }

    /// On the games' list (the first page), no other over it: a phone's back leaves from here.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn at_home(&self) -> bool {
        self.page == Page::Home && !self.log
    }

    /// A key pressed (or repeating); true when the screen took it.
    pub fn key(&mut self, physical: &PhysicalKey) -> bool {
        if let PhysicalKey::Code(k) = physical
            && self.bind(*k)
        {
            return true;
        }
        let Some(mut n) = key_nav(physical) else { return false };
        if self.shift && *physical == PhysicalKey::Code(KeyCode::Tab) {
            n = Nav::Up;
        }
        self.device = Device::Keys;
        self.nav.push(n);
        true
    }

    /// A key on the hash's or the address's page: a character of it, Backspace, or Ctrl+V.
    fn typed(&mut self, key: &PhysicalKey, text: &str) -> bool {
        let address = self.page == Page::Index;
        let field = if address { &mut self.address } else { &mut self.hash };
        let part = |c: char| if address { c.is_ascii_graphic() } else { c.is_ascii_hexdigit() };
        match key {
            PhysicalKey::Code(KeyCode::KeyV) if self.ctrl => self.commands.push(Command::Paste),
            PhysicalKey::Code(KeyCode::Backspace) if !field.is_empty() => drop(field.pop()),
            _ if self.ctrl || text.is_empty() || !text.chars().all(part) => return false,
            _ if address => field.push_str(text),
            _ => self.add_hash(text),
        }
        true
    }

    fn add_hash(&mut self, text: &str) {
        let room = 64 - self.hash.len().min(64);
        self.hash.extend(text.chars().filter(char::is_ascii_hexdigit).take(room).map(|c| c.to_ascii_lowercase()));
    }

    /// The clipboard's text, asked for: the whole hash, or the whole address.
    pub fn paste(&mut self, text: &str) {
        let text = text.trim();
        if self.page == Page::Index {
            match read_url(text) {
                Some(url) => self.address = url,
                None => self.toast = Some(("NO HTTPS ADDRESS ON THE CLIPBOARD".into(), Instant::now())),
            }
            return;
        }
        self.hash.clear();
        self.add_hash(text.strip_prefix("sha256:").unwrap_or(text));
        if self.hash.is_empty() {
            self.toast = Some(("NO HASH ON THE CLIPBOARD".into(), Instant::now()));
        }
    }

    fn hit(&self) -> Option<usize> {
        let p = self.pointer?;
        self.hits.iter().position(|r| r.contains(p))
    }

    fn press(&mut self) {
        self.pressed = self.hit().map(|k| (k, self.pointer.unwrap_or_default()));
        if let Some((k, _)) = self.pressed {
            self.focus = k;
        }
    }

    fn release(&mut self) {
        if let (Some((k, _)), Some(h)) = (self.pressed.take(), self.hit())
            && k == h
        {
            self.focus = k;
            self.nav.push(Nav::Go);
        }
    }

    /// The game data as it is now drawn, and the player's input acted on; what they asked for.
    pub fn frame(&mut self, ctx: &egui::Context, status: &Status) -> Vec<Command> {
        install_fonts(ctx);
        self.ppp = ctx.pixels_per_point();
        self.follow(status);
        self.pads();
        let rows = self.rows(status);
        let acts: Vec<Act> = rows.iter().map(|r| r.act).collect();
        if acts != self.acts {
            if !self.went {
                self.focus = 0;
            }
            self.acts = acts;
        }
        self.went = false;
        // focus: on a row that can be chosen
        if rows.is_empty() {
            self.focus = 0;
        } else {
            self.focus = self.focus.min(rows.len() - 1);
            if !rows[self.focus].on {
                self.focus = rows.iter().position(|r| r.on).unwrap_or(0);
                // (a tap on a row that cannot be chosen is none on another)
                self.nav.retain(|n| !matches!(n, Nav::Go));
            }
        }
        // the pointer over a row chooses it (as it moves)
        if std::mem::take(&mut self.moved)
            && self.device == Device::Pointer
            && let Some(k) = self.hit().filter(|&k| rows.get(k).is_some_and(|r| r.on))
        {
            self.focus = k;
        }
        // (each key on the rows as the one before left them: a page it opened has its own)
        for n in std::mem::take(&mut self.nav) {
            let rows = self.rows(status);
            self.navigate(n, &rows, status);
        }
        // dropped files: for the row under the pointer, else the game (or its input) of the page, else the one chosen
        if !self.drops.is_empty() || status.dropped {
            let at = self.pointer.and_then(|p| self.drop_targets.iter().find(|(r, _)| r.contains(p)).map(|t| t.1));
            let game = match self.page {
                Page::Game(g) => Some(g),
                Page::Home => rows.get(self.focus).and_then(|r| if let Act::Game(g) = r.act { Some(g) } else { None }),
                _ => None,
            };
            let slot = match self.page {
                Page::Input(g, i) => slot(status, g, i),
                _ => at.or(game.and_then(|g| Some(status.next_input(status.games.get(g)?)))),
            };
            let paths = std::mem::take(&mut self.drops);
            if status.job.is_none() {
                // (the game's page tells which of its copies is still to come)
                let to = slot.and_then(|s| status.games.iter().position(|g| g.id == s.game));
                if let Some(g) = to.filter(|_| self.page == Page::Home) {
                    self.go(Page::Game(g), None, status);
                }
                self.commands.push(Command::Drop(slot, paths));
            }
        }
        let rows = self.rows(status);
        self.draw(ctx, status, &rows);
        std::mem::take(&mut self.commands)
    }

    /// The job's pages come and go by themselves; the log closes with them.
    fn follow(&mut self, status: &Status) {
        if let Some(text) = &status.pasted {
            self.paste(text);
        }
        // (a builder was added there)
        if status.builders.len() > self.builders && self.page == Page::Paks {
            self.go(Page::Builders, None, status);
        }
        self.builders = status.builders.len();
        // the builder of the game the player chose is here (or they went elsewhere)
        self.wanted.take_if(|_| !matches!(self.page, Page::Builder(..)));
        if let Some(g) = self.wanted.as_ref().and_then(|name| status.games.iter().position(|g| g.name == name)) {
            self.wanted = None;
            self.go(Page::Game(g), None, status);
        }
        // the lists changed under a page (a builder was updated or came in): to where its game or builder is now
        let known = [status.games.iter().map(|g| g.id.to_string()).collect(), status.all_builders().iter().map(|b| b.id.to_string()).collect()];
        if known != self.known {
            let [games, builders] = std::mem::replace(&mut self.known, known);
            let now = |was: &[String], list: usize, i: usize| was.get(i).map_or(Some(i), |id| self.known[list].iter().position(|k| k == id));
            self.page = match self.page {
                Page::Game(g) => now(&games, 0, g).map_or(Page::Home, Page::Game),
                Page::Input(g, i) => now(&games, 0, g).map_or(Page::Home, |g| Page::Input(g, i)),
                Page::Builder(b, asked) => now(&builders, 1, b).map_or(Page::Builders, |b| Page::Builder(b, asked)),
                Page::Versions(b) => now(&builders, 1, b).map_or(Page::Builders, Page::Versions),
                other => other,
            };
        }
        // a pak dropped in, or picked: its page tells how it goes (dropped files: a small one is in before the next frame)
        let dropped = |kind: &str| status.job.is_none() && self.drops.first().is_some_and(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case(kind)));
        if dropped("builder") {
            self.go(Page::Builders, None, status);
        } else if dropped("pak") || (status.adding_pak && !self.adding_pak && self.page != Page::Builders) {
            self.go(Page::Paks, None, status);
        }
        self.adding_pak = status.adding_pak;
        if status.job.is_none() && status.outcome.is_none() {
            self.log = false;
        }
        // a copy chosen: back on the game's page, on what it needs next
        if let Some((g, i, before)) = self.asked.take_if(|_| status.picking.is_none() && status.copy.is_none())
            && self.page == Page::Input(g, i)
            && let Some(game) = status.games.get(g)
        {
            let now = status.chosen.get(game.inputs[i].id);
            if now.is_some() && now != before.as_ref() {
                let next = if status.complete(game) { Act::Convert(g) } else { Act::Input(g, game.inputs.iter().position(|i| i.id == status.next_input(game).input).unwrap_or(0)) };
                self.go(Page::Game(g), Some(next), status);
            } else {
                // (the system's dialog may answer a frame later)
                self.asked = Some((g, i, before));
            }
        }
    }

    fn pads(&mut self) {
        let Some(g) = self.gamepads.as_mut() else { return };
        for (_, b, _) in g.poll(&self.controls) {
            self.button(b);
        }
    }

    /// A gamepad's button pressed.
    pub fn button(&mut self, b: PadButton) {
        self.device = Device::Pad;
        self.nav.push(match b {
            PadButton::Up => Nav::Up,
            PadButton::Down => Nav::Down,
            PadButton::Left => Nav::Left,
            PadButton::Right => Nav::Right,
            PadButton::South | PadButton::Start => Nav::Go,
            PadButton::East | PadButton::Select | PadButton::Home => Nav::Back,
            PadButton::L1 | PadButton::L2 => Nav::PageUp,
            PadButton::R1 | PadButton::R2 => Nav::PageDown,
            _ => return,
        });
    }

    fn navigate(&mut self, n: Nav, rows: &[Row], status: &Status) {
        let enabled: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.on).map(|(k, _)| k).collect();
        let at = enabled.iter().position(|&k| k == self.focus);
        match n {
            Nav::Left | Nav::Right if matches!(rows.get(self.focus), Some(Row { act: Act::Set(_), .. })) => {
                if let Some(Row { act: Act::Set(item), .. }) = rows.get(self.focus) {
                    self.set(*item, n == Nav::Right);
                }
            }
            Nav::Up | Nav::Down | Nav::Left | Nav::Right if enabled.is_empty() => {}
            Nav::Up | Nav::Down => {
                let lines: Vec<Vec<usize>> = lines(rows, self.cols).into_iter().map(|l| l.into_iter().filter(|&k| rows[k].on).collect()).filter(|l: &Vec<usize>| !l.is_empty()).collect();
                let at = lines.iter().enumerate().find_map(|(y, l)| Some((y, l.iter().position(|&k| k == self.focus)?)));
                self.focus = at.map_or(enabled[0], |(y, x)| {
                    let to = &lines[(y + if n == Nav::Up { lines.len() - 1 } else { 1 }) % lines.len()];
                    to[x.min(to.len() - 1)]
                });
            }
            Nav::Left => self.focus = enabled[at.map_or(0, |a| (a + enabled.len() - 1) % enabled.len())],
            Nav::Right => self.focus = enabled[at.map_or(0, |a| (a + 1) % enabled.len())],
            Nav::Go => {
                if let Some(r) = rows.get(self.focus).filter(|r| r.on) {
                    self.act(r.act, status);
                }
            }
            Nav::Back => {
                if self.log {
                    self.log = false;
                } else if status.pending.is_some() {
                    self.commands.push(Command::DropPending);
                } else if status.outcome.is_some() && status.job.is_none() {
                    self.commands.push(Command::Seen);
                } else if status.job.is_none() && status.copy.is_none() {
                    match self.page {
                        Page::Home => {}
                        Page::MainGame => self.go(Page::Home, Some(Act::MainGame), status),
                        Page::Paks | Page::Pak(..) | Page::Builders | Page::Builder(..) | Page::Versions(_) | Page::Hash | Page::Index => self.back_pak(status),
                        Page::Game(g) => self.go(Page::Home, Some(Act::Game(g)), status),
                        Page::Input(g, i) => self.go(Page::Game(g), Some(Act::Input(g, i)), status),
                        Page::Settings(part) => self.back_setting(part, status),
                    }
                }
            }
            Nav::PageUp | Nav::PageDown if !self.log => {
                // (whole lines of a table)
                let step = if rows.first().is_some_and(|r| tiled(r.act)) { 8usize.next_multiple_of(self.cols[0]) } else { 8 };
                let to = at.map_or(0, |a| if n == Nav::PageUp { a.saturating_sub(step) } else { (a + step).min(enabled.len() - 1) });
                self.focus = enabled.get(to).copied().unwrap_or(0);
            }
            Nav::PageUp => self.scroll += 12.0,
            Nav::PageDown => self.scroll = (self.scroll - 12.0).max(0.0),
            Nav::Top => self.scroll = f32::MAX,
            Nav::End => self.scroll = 0.0,
        }
    }

    /// To another page, the focus on the row with `on` (else its first).
    fn go(&mut self, page: Page, on: Option<Act>, status: &Status) {
        self.page = page;
        self.focus = 0;
        self.went = true;
        if let Some(a) = on {
            self.focus = self.rows(status).iter().position(|r| r.act == a).unwrap_or(0);
        }
    }

    /// One page up from the paks'.
    fn back_pak(&mut self, status: &Status) {
        match self.page {
            Page::Pak(i, true) => self.go(Page::Pak(i, false), Some(Act::AskRemovePak(i)), status),
            Page::Pak(i, false) => self.go(Page::Paks, Some(Act::Pak(i)), status),
            Page::Builder(i, true) => self.go(Page::Builder(i, false), Some(Act::AskRemoveBuilder(i)), status),
            Page::Builder(i, false) => self.go(Page::Builders, Some(Act::Builder(i)), status),
            Page::Versions(i) => self.go(Page::Builder(i, false), Some(Act::Versions(i)), status),
            Page::Hash => self.go(Page::Builders, Some(Act::Hash), status),
            Page::Index => self.go(Page::Builders, Some(Act::Index), status),
            Page::Builders => self.go(Page::Home, Some(Act::Builders), status),
            _ => self.go(Page::Home, Some(Act::Paks), status),
        }
    }

    fn back_setting(&mut self, part: settings::Part, status: &Status) {
        if let Some((page, on)) = self.settings_up(part) {
            self.go(page, Some(on), status);
        }
    }

    fn act(&mut self, a: Act, status: &Status) {
        let pak = |i: usize| status.paks.get(i).map(|p| p.id.clone());
        let builder = |i: usize| status.all_builders().get(i).map(|b| b.id.to_string());
        match a {
            Act::Paks => self.go(Page::Paks, None, status),
            Act::Pak(i) => self.go(Page::Pak(i, false), None, status),
            Act::PickPak => self.commands.push(Command::PickPak),
            Act::PlayPak(i) => self.commands.extend(pak(i).map(Command::PlayPak)),
            Act::AskRemovePak(i) => self.go(Page::Pak(i, true), Some(Act::Back), status),
            Act::RemovePak(i) => {
                self.commands.extend(pak(i).map(Command::RemovePak));
                self.go(Page::Paks, None, status);
            }
            Act::Builder(i) => self.go(Page::Builder(i, false), None, status),
            Act::AskRemoveBuilder(i) => self.go(Page::Builder(i, true), Some(Act::Back), status),
            Act::RemoveBuilder(i) => {
                self.commands.extend(builder(i).map(Command::RemoveBuilder));
                self.go(Page::Builders, None, status);
            }
            Act::Builders => {
                self.go(Page::Builders, None, status);
                self.commands.push(Command::CheckBuilders);
            }
            Act::GetBuilder(i) => self.commands.extend(builder(i).map(|id| Command::GetBuilder(id, None))),
            Act::Offer(i, k) => {
                self.wanted = status.all_builders().get(i).and_then(|b| b.package?.newest()?.games.get(k).cloned());
                self.go(Page::Builder(i, false), None, status);
                self.act(Act::GetBuilder(i), status);
            }
            Act::Versions(i) => self.go(Page::Versions(i), None, status),
            Act::Version(i, k) => {
                let version = status.all_builders().get(i).and_then(|b| Some(b.package?.releases.get(k)?.version.clone()));
                self.commands.extend(builder(i).zip(version).map(|(id, v)| Command::GetBuilder(id, Some(v))));
                self.go(Page::Builder(i, false), None, status);
            }
            Act::PinBuilder(i) => self.commands.extend(builder(i).map(|id| Command::PinBuilder(id.clone(), !status.pinned(&id)))),
            Act::AutoUpdate => self.commands.push(Command::AutoUpdate(!status.store.settings.auto)),
            Act::CheckBuilders => self.commands.push(Command::CheckBuilders),
            Act::Hash => self.go(Page::Hash, None, status),
            Act::Paste => self.commands.push(Command::Paste),
            Act::GetHash => {
                self.commands.push(Command::GetHash(std::mem::take(&mut self.hash)));
                self.go(Page::Builders, None, status);
            }
            Act::Index => {
                self.address = status.store.settings.index_url().into();
                self.go(Page::Index, None, status);
            }
            Act::SetIndex | Act::OwnIndex => {
                let address = std::mem::take(&mut self.address);
                self.commands.push(Command::SetIndex(if a == Act::SetIndex { address } else { String::new() }));
                self.go(Page::Builders, None, status);
            }
            Act::Game(g) => self.go(Page::Game(g), None, status),
            Act::Input(g, i) => self.go(Page::Input(g, i), None, status),
            Act::Pick(g, i, zip) => {
                if let Some(slot) = slot(status, g, i) {
                    self.asked = Some((g, i, status.chosen.get(slot.input).cloned()));
                    self.commands.push(Command::Pick { slot, zip });
                }
            }
            Act::Forget(g, i) => {
                self.commands.extend(slot(status, g, i).map(|s| Command::Forget(s.input)));
                self.go(Page::Game(g), Some(Act::Input(g, i)), status);
            }
            Act::Update(g) => self.commands.extend(status.games.get(g).map(|g| Command::Update(g.id))),
            Act::Convert(g) => self.commands.extend(status.games.get(g).map(|g| Command::Convert(g.id))),
            Act::Back => match self.page {
                Page::Game(g) => self.go(Page::Home, Some(Act::Game(g)), status),
                Page::Input(g, i) => self.go(Page::Game(g), Some(Act::Input(g, i)), status),
                Page::Home => {}
                Page::MainGame => self.go(Page::Home, Some(Act::MainGame), status),
                Page::Paks | Page::Pak(..) | Page::Builders | Page::Builder(..) | Page::Versions(_) | Page::Hash | Page::Index => self.back_pak(status),
                Page::Settings(part) => self.back_setting(part, status),
            },
            Act::OpenSettings => self.commands.push(Command::Settings),
            Act::Settings(part) => self.go(Page::Settings(part), None, status),
            Act::Set(item) => self.set(item, true),
            Act::Touch => self.commands.push(Command::Touch),
            Act::Leave => self.commands.push(Command::Leave),
            Act::UnlockCharacters => crate::save::toggle_characters(),
            Act::Play => self.commands.push(Command::Play),
            Act::Quit => self.commands.push(Command::Quit),
            Act::Cancel => self.commands.push(Command::Cancel),
            Act::Details => {
                self.log = !self.log;
                self.scroll = 0.0;
            }
            Act::Copy => {
                let log = status.job.as_ref().map(|j| &j.log).or(status.outcome.as_ref().map(|o| &o.log));
                let text = log.map(|l| l.join("\n")).unwrap_or_default();
                self.toast = Some(("COPIED".into(), Instant::now()));
                self.commands.push(Command::Copy(text));
            }
            Act::ConvertAnyway => self.commands.push(Command::ConvertAnyway),
            Act::DropPending => self.commands.push(Command::DropPending),
            Act::Skip(g, i, k) => {
                let Some((input, part)) = status.games.get(g).and_then(|g| g.inputs.get(i)).and_then(|i| Some((i, i.optional.get(k)?))) else { return };
                let mut skip = status.left_out(input);
                if skip.iter().any(|s| s == part.id) {
                    skip.retain(|s| s != part.id);
                } else {
                    skip.push(part.id.into());
                }
                self.commands.push(Command::Skip(input.id, skip));
            }
            Act::MainGame => {
                let now = status.mains().iter().position(|m| Some(m.0) == status.main.as_deref());
                self.go(Page::MainGame, now.map(Act::ChooseMain), status);
            }
            Act::ChooseMain(k) => {
                let Some(id) = status.mains().get(k).map(|m| m.0.to_string()) else { return };
                let here = status.pak(&id).is_some();
                self.commands.push(Command::MainGame(id));
                // (a game that is not here yet: its page adds it)
                if !here && k < status.games.len() {
                    self.go(Page::Game(k), None, status);
                } else {
                    self.go(Page::Home, Some(Act::Play), status);
                }
            }
            Act::Seen => {
                self.log = false;
                self.commands.push(Command::Seen);
                // (back where the player was: the game converted, or the one that failed)
                let game = status.outcome.as_ref().and_then(|o| status.games.iter().position(|g| g.id == o.game.id));
                if let Some(g) = game {
                    self.page = Page::Game(g);
                    self.focus = 0;
                }
            }
        }
    }

    /// The rows of the page shown now.
    fn rows(&self, status: &Status) -> Vec<Row> {
        let row = |text: &str, on: bool, act| Row { text: text.into(), on, act, right: None };
        let busy = status.job.is_some() || status.copy.is_some();
        if self.log {
            let mut v = Vec::new();
            if status.can.copy {
                v.push(row("COPY", true, Act::Copy));
            }
            v.push(row("BACK", true, Act::Details));
            return v;
        }
        if let Some(j) = &status.job {
            return vec![row("DETAILS", true, Act::Details), row(if j.cancelling { "CANCELLING" } else { "CANCEL" }, !j.cancelling, Act::Cancel)];
        }
        if status.copy.is_some() {
            return Vec::new();
        }
        if status.pending.is_some() {
            return vec![row("CONVERT ANYWAY", true, Act::ConvertAnyway), row("BACK", true, Act::DropPending)];
        }
        if let Some(o) = &status.outcome {
            let mut v = Vec::new();
            // (the game named on this screen, whichever is the main one)
            if let Some(k) = status.paks.iter().position(|p| o.ok && p.id == o.game.id) {
                v.push(row("PLAY", true, Act::PlayPak(k)));
            }
            v.push(row("OK", true, Act::Seen));
            v.push(row("DETAILS", true, Act::Details));
            return v;
        }
        let picking = status.picking.is_some();
        match self.page {
            Page::Home => {
                let of = |(k, g): (usize, &&'static Game)| {
                    let right = match status.pak(g.id) {
                        Some(p) if p.updates_to(g) => ("UPDATE READY".into(), ORANGE),
                        Some(p) if p.version != g.version => (format!("{} · OUT OF DATE", pak_size(p.size)), ORANGE),
                        Some(p) => (pak_size(p.size), GREEN),
                        None => ("NOT ADDED".into(), GREY),
                    };
                    Row { text: title(g), on: !status.loading, act: Act::Game(k), right: Some(right) }
                };
                let mut v: Vec<Row> = status.games.iter().enumerate().map(of).collect();
                // (none here yet: what there is to begin with)
                if status.builders.is_empty() {
                    for (i, b) in status.all_builders().iter().enumerate() {
                        let Some(r) = b.package.and_then(|p| p.newest()) else { continue };
                        v.extend(r.games.iter().enumerate().map(|(k, name)| Row {
                            text: name.to_uppercase(),
                            on: !busy && !status.loading,
                            act: Act::Offer(i, k),
                            right: Some((format!("GET · {}", pak_size(r.size)), WHITE)),
                        }));
                    }
                }
                let right = if status.all_builders().iter().any(|b| b.newer().is_some() && !status.pinned(b.id)) {
                    Some(("UPDATE READY".into(), ORANGE))
                } else {
                    (!status.builders.is_empty()).then(|| (status.builders.len().to_string(), GREEN))
                };
                v.push(Row { right, ..row("PAK BUILDERS", !busy && !picking && !status.loading, Act::Builders) });
                v.push(Row { right: (!status.paks.is_empty()).then(|| (status.paks.len().to_string(), GREEN)), ..row("GAME PAKS", !busy && !picking && !status.loading, Act::Paks) });
                // Selection is available before converting any game.
                v.push(row(&format!("MAIN GAME: {}", status.main_title()), !busy && !status.loading, Act::MainGame));
                let unlock = if crate::save::unlock_all_characters() { "ON" } else { "OFF" };
                v.push(row(&format!("UNLOCK ALL CHARACTERS    {unlock}"), !busy && !picking && !status.loading, Act::UnlockCharacters));
                v.push(row("SETTINGS", !busy && !picking, Act::OpenSettings));
                v.push(row("PLAY", status.playable() && !busy && !status.loading, Act::Play));
                if status.can.quit {
                    v.push(row("QUIT", !busy, Act::Quit));
                }
                v
            }
            Page::Paks => {
                let free = !busy && !picking;
                let of = |(i, p): (usize, &PakView)| Row { text: p.name.to_uppercase(), on: free, act: Act::Pak(i), right: Some((pak_size(p.size), GREEN)) };
                let mut v: Vec<Row> = status.paks.iter().enumerate().map(of).collect();
                v.push(row("ADD A PAK OR BUILDER", free, Act::PickPak));
                v.push(row("BACK", true, Act::Back));
                v
            }
            Page::Builders => {
                let free = !busy && !picking;
                let of = |(i, b): (usize, &Builder)| {
                    let right = match (&status.store.getting, b.here, b.package.and_then(|p| p.newest())) {
                        (Some((id, share)), ..) if id == b.id => (getting(*share), GOLD),
                        (_, Some(here), _) => match b.newer() {
                            Some(_) if status.pinned(b.id) => (format!("KEPT AT {}", here.version), GREY),
                            Some(r) => (format!("UPDATE {}", r.version), ORANGE),
                            None => (format!("VERSION {}", here.version), GREEN),
                        },
                        (_, None, Some(r)) => (format!("GET · {}", pak_size(r.size)), WHITE),
                        _ => ("NEEDS A NEWER OPENKUMITE".into(), GREY),
                    };
                    Row { text: builder_name(b.id), on: free, act: Act::Builder(i), right: Some(right) }
                };
                let mut v: Vec<Row> = status.all_builders().iter().enumerate().map(of).collect();
                v.push(row(if status.store.checking { "CHECKING FOR UPDATES" } else { "CHECK FOR UPDATES" }, !status.store.busy, Act::CheckBuilders));
                v.push(row(&format!("AUTOMATIC UPDATES    {}", if status.store.settings.auto { "ON" } else { "OFF" }), true, Act::AutoUpdate));
                v.push(row("INDEX URL", free, Act::Index));
                v.push(row("GET ONE BY ITS HASH", free, Act::Hash));
                v.push(row("ADD ONE FROM A FILE", free, Act::PickPak));
                v.push(row("BACK", true, Act::Back));
                v
            }
            Page::Hash => {
                vec![row("PASTE", true, Act::Paste), row("DOWNLOAD", self.hash.len() == 64 && !status.store.busy, Act::GetHash), row("BACK", true, Act::Back)]
            }
            Page::Index => {
                let new = self.address != status.store.settings.index_url() && (self.address.is_empty() || read_url(&self.address).is_some());
                let own = status.store.settings.index.is_empty();
                vec![row("PASTE", true, Act::Paste), row("SAVE", new, Act::SetIndex), row("USE THE OFFICIAL ONE", !own, Act::OwnIndex), row("BACK", true, Act::Back)]
            }
            Page::Versions(i) => {
                let all = status.all_builders();
                let Some((b, p)) = all.get(i).and_then(|b| Some((b, b.package?))) else { return vec![row("BACK", true, Act::Back)] };
                let of = |(k, r): (usize, &Release)| {
                    let here = b.here.is_some_and(|h| h.version == r.version);
                    let (note, colour) = match (here, r.api == kumite_builders::API) {
                        (true, _) => (format!("HERE · {}", &r.sha256[..8]), GREEN),
                        (_, true) => (r.sha256[..8].to_string(), GREY),
                        _ => ("NEEDS ANOTHER OPENKUMITE".into(), GREY),
                    };
                    Row { text: format!("VERSION {}", r.version), on: !status.store.busy && !here && r.api == kumite_builders::API, act: Act::Version(i, k), right: Some((note, colour)) }
                };
                let mut v: Vec<Row> = p.releases.iter().enumerate().map(of).collect();
                v.push(row("BACK", true, Act::Back));
                v
            }
            Page::Pak(i, true) => vec![row("REMOVE", !busy, Act::RemovePak(i)), row("KEEP IT", true, Act::Back)],
            Page::Pak(i, false) => vec![row("PLAY", !busy, Act::PlayPak(i)), row("REMOVE", !busy, Act::AskRemovePak(i)), row("BACK", true, Act::Back)],
            Page::Builder(i, true) => vec![row("REMOVE", !busy, Act::RemoveBuilder(i)), row("KEEP IT", true, Act::Back)],
            Page::Builder(i, false) => {
                let all = status.all_builders();
                let Some(b) = all.get(i) else { return vec![row("BACK", true, Act::Back)] };
                let free = !status.store.busy;
                let mut v = Vec::new();
                match (b.here, b.newer()) {
                    (Some(_), Some(r)) => v.push(row(&format!("UPDATE TO {}", r.version), free, Act::GetBuilder(i))),
                    (None, _) => v.push(row("DOWNLOAD", free && b.package.is_some_and(|p| p.newest().is_some()), Act::GetBuilder(i))),
                    _ => {}
                }
                if b.package.is_some() {
                    v.push(row("OTHER VERSIONS", true, Act::Versions(i)));
                    if b.here.is_some() {
                        v.push(row(&format!("KEEP THIS VERSION    {}", if status.pinned(b.id) { "ON" } else { "OFF" }), true, Act::PinBuilder(i)));
                    }
                }
                if b.here.is_some() {
                    v.push(row("REMOVE", !busy && free, Act::AskRemoveBuilder(i)));
                }
                v.push(row("BACK", true, Act::Back));
                v
            }
            Page::MainGame => {
                let of = |(k, (id, text)): (usize, (&str, String))| {
                    let (note, colour) = match (Some(id) == status.main.as_deref(), status.pak(id).is_some()) {
                        (true, _) => ("SELECTED", GOLD),
                        (_, true) => ("READY", GREY),
                        _ => ("NOT ADDED", GREY),
                    };
                    Row { text, on: !busy && !status.loading, act: Act::ChooseMain(k), right: Some((note.into(), colour)) }
                };
                let mut rows: Vec<_> = status.mains().into_iter().enumerate().map(of).collect();
                rows.push(row("BACK", !busy, Act::Back));
                rows
            }
            Page::Game(g) => {
                let Some(game) = status.games.get(g) else { return vec![row("BACK", true, Act::Back)] };
                let free = !busy && !picking;
                let here = status.paks.iter().position(|p| p.id == game.id);
                let mut v: Vec<Row> = here.map(|k| row("PLAY", free, Act::PlayPak(k))).into_iter().collect();
                if here.is_some_and(|k| status.paks[k].updates_to(game)) {
                    v.push(row("UPDATE", free, Act::Update(g)));
                }
                if game.inputs.len() == 1 {
                    v.extend(self.input_rows(status, g, 0, free));
                } else {
                    for (i, input) in game.inputs.iter().enumerate() {
                        let right = match status.chosen.get(input.id) {
                            Some(file) => (short(file), GREEN),
                            None if input.required => ("NEEDED".into(), ORANGE),
                            None => ("OPTIONAL".into(), GREY),
                        };
                        v.push(Row { text: input.name.to_uppercase(), on: free, act: Act::Input(g, i), right: Some(right) });
                    }
                    v.push(row(if here.is_some() { "CONVERT AGAIN" } else { "CONVERT" }, free && status.complete(game), Act::Convert(g)));
                }
                if let Some(k) = here {
                    v.push(row("REMOVE", free, Act::AskRemovePak(k)));
                }
                v.push(row("BACK", true, Act::Back));
                v
            }
            Page::Input(g, i) => {
                let mut v = self.input_rows(status, g, i, !busy && !picking);
                v.push(row("BACK", true, Act::Back));
                v
            }
            Page::Settings(part) => self.shared.rows(part),
        }
    }

    /// How a copy is chosen, and what of it is kept.
    fn input_rows(&self, status: &Status, g: usize, i: usize, on: bool) -> Vec<Row> {
        let Some((game, input)) = status.games.get(g).and_then(|g| Some((g, g.inputs.get(i)?))) else { return Vec::new() };
        let row = |text: &str, act| Row { text: text.into(), on, act, right: None };
        let alone = game.inputs.len() == 1;
        let mut v = vec![row(
            match (input.kind, status.can.folders, input.types.is_empty()) {
                _ if alone && status.pak(game.id).is_some() => "CONVERT AGAIN",
                (InputKind::Folder, ..) | (_, true, _) => "CHOOSE FOLDER",
                (_, _, true) => "CHOOSE DISC IMAGE",
                _ => "CHOOSE FILE",
            },
            Act::Pick(g, i, false),
        )];
        if status.can.folders {
            v.push(row("CHOOSE A .ZIP", Act::Pick(g, i, true)));
        }
        if !alone && status.chosen.contains_key(input.id) {
            v.push(row("DO NOT USE IT", Act::Forget(g, i)));
        }
        let skip = status.left_out(input);
        for (k, part) in input.optional.iter().enumerate() {
            let mb = part.bytes / 1_000_000;
            let right = if skip.iter().any(|s| s == part.id) { (format!("SKIP · SAVES {mb} MB"), GREY) } else { (format!("KEEP · {mb} MB"), GREEN) };
            v.push(Row { text: part.name.to_uppercase(), on, act: Act::Skip(g, i, k), right: Some(right) });
        }
        v
    }

    fn draw(&mut self, ctx: &egui::Context, status: &Status, rows: &[Row]) {
        let screen = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::background());
        // the scale: laid out for 640 x 480
        let u = (screen.width() / 640.0).min(screen.height() / 480.0).clamp(0.6, 3.0);
        let t = self.started.elapsed().as_secs_f32();
        backdrop(&painter, screen, u);
        let cx = screen.center().x;
        // (all of it from one left edge; a table takes the whole width, a list less)
        let wide = (screen.width() - 32.0 * u.max(1.0)).min(860.0 * u);
        let left = cx - wide / 2.0;
        let table = rows.first().is_some_and(|r| tiled(r.act));
        let col = if table { wide } else { wide.min(600.0 * u) };
        let mut y = screen.top() + 18.0 * u;
        // the heading
        let head: String = if self.log {
            "DETAILS".into()
        } else if status.job.is_some() {
            "CONVERTING".into()
        } else if status.copy.is_some() {
            "COPYING".into()
        } else if status.pending.is_some() {
            "NOT ENOUGH SPACE?".into()
        } else if let Some(o) = &status.outcome {
            match (o.ok, o.cancelled) {
                (true, _) => "DONE",
                (_, true) => "CANCELLED",
                _ => "IT DID NOT WORK",
            }
            .into()
        } else {
            match self.page {
                Page::Home => "GAME DATA".into(),
                Page::MainGame => "SELECT GAME".into(),
                Page::Paks => "GAME PAKS".into(),
                Page::Pak(_, true) | Page::Builder(_, true) => "REMOVE?".into(),
                Page::Builders => "PAK BUILDERS".into(),
                Page::Hash => "GET BY HASH".into(),
                Page::Index => "INDEX URL".into(),
                Page::Builder(i, false) | Page::Versions(i) => status.all_builders().get(i).map(|b| builder_name(b.id)).unwrap_or_default(),
                Page::Pak(i, false) => status.paks.get(i).map(|p| p.name.to_uppercase()).unwrap_or_default(),
                Page::Game(g) => status.games.get(g).map(|g| title(g)).unwrap_or_default(),
                Page::Input(g, i) => status.games.get(g).and_then(|g| g.inputs.get(i)).map(|i| i.name.to_uppercase()).unwrap_or_default(),
                Page::Settings(part) => settings::Shared::title(part).into(),
            }
        };
        // the engine's name, and the page's beside it
        let bar_h = 44.0 * u;
        logo(&painter, Rect::from_min_size(pos2(left, y), vec2(bar_h, bar_h)));
        let name = painter.text(pos2(left + bar_h + 8.0 * u, y + bar_h / 2.0), Align2::LEFT_CENTER, "OPENKUMITE", display(30.0 * u), WHITE);
        let g = fitted(&painter, &head, 30.0 * u, GOLD, vec2(left + wide - name.right() - 24.0 * u, bar_h));
        painter.galley(pos2(left + wide - g.size().x, y + (bar_h - g.size().y) / 2.0), g, GOLD);
        y += bar_h + 16.0 * u;
        let wrap = |s: &str, size: f32, c: Color32| painter.layout(s.to_string(), text(size), c, col);
        let say = |painter: &egui::Painter, y: &mut f32, s: &str, size: f32, c: Color32| {
            let g = wrap(s, size, c);
            let h = g.size().y;
            painter.galley(pos2(left, *y), g, c);
            *y += h + 6.0 * u;
        };
        let small = (17.0 * u).max(13.0);
        self.drop_targets.clear();
        if self.log {
            let log: &[String] = status.job.as_ref().map(|j| &j.log[..]).or(status.outcome.as_ref().map(|o| &o.log[..])).unwrap_or(&[]);
            let bottom = screen.bottom() - (rows.len() as f32 * 40.0 + 60.0) * u;
            self.log_box(&painter, Rect::from_min_max(pos2(left, y), pos2(left + col, bottom.max(y + 60.0))), log, u);
            y = bottom.max(y + 60.0) + 12.0 * u;
        } else if let Some(j) = &status.job {
            say(&painter, &mut y, &title(j.game), 26.0 * u, WHITE);
            let frac = j.share();
            y += 8.0 * u;
            let pct = painter.text(pos2(left, y), Align2::LEFT_TOP, format!("{}%", (frac * 100.0).floor() as u32), display(64.0 * u), WHITE);
            y = pct.bottom() + 8.0 * u;
            bar(&painter, Rect::from_min_size(pos2(left, y), vec2(col, 12.0 * u)), frac, t, u);
            y += 24.0 * u;
            let times = match j.left() {
                Some(l) => format!("{} elapsed · about {} left", clock(j.seconds), clock(l)),
                None => format!("{} elapsed", clock(j.seconds)),
            };
            say(&painter, &mut y, &times, small, GREY);
            let doing = if j.cancelling { "Stopping at the next safe point…".to_string() } else { j.doing().to_string() };
            say(&painter, &mut y, &doing, small, WHITE);
            say(&painter, &mut y, "Keep OpenKumite open. Nothing is uploaded: it all happens on this device.", small, GREY);
        } else if let Some((done, all)) = status.copy {
            say(&painter, &mut y, "The chosen files are copied to the app first.", small, GREY);
            let frac = if all > 0 { done as f32 / all as f32 } else { 0.0 };
            let pct = painter.text(pos2(left, y), Align2::LEFT_TOP, format!("{}%", (frac * 100.0).floor() as u32), display(64.0 * u), WHITE);
            y = pct.bottom() + 8.0 * u;
            bar(&painter, Rect::from_min_size(pos2(left, y), vec2(col, 12.0 * u)), frac, t, u);
            y += 24.0 * u;
            say(&painter, &mut y, &format!("{} of {}", gb(done), gb(all)), small, GREY);
        } else if let Some(p) = &status.pending {
            // (a browser gives a site an allowance, often less than the disk's free space; rounded so that the space
            // short never reads as enough: the need up, the free space down)
            let place = if cfg!(target_arch = "wasm32") { "this browser lets the game use" } else { "this device has" };
            let need = p.needed.div_ceil(100_000_000) * 100_000_000;
            let free = p.free / 100_000_000 * 100_000_000;
            say(&painter, &mut y, &format!("Converting {} needs about {} free; {place} {}.", p.game.name, gb(need), gb(free)), small + 2.0, WHITE);
            say(&painter, &mut y, "Free some space and convert again, or try anyway: it stops cleanly if the space runs out.", small, GREY);
        } else if let Some(o) = &status.outcome {
            say(
                &painter,
                &mut y,
                &sentence(&o.message),
                small + 2.0,
                if o.ok {
                    WHITE
                } else if o.cancelled {
                    ORANGE
                } else {
                    RED
                },
            );
            if !o.ok && !o.cancelled {
                say(&painter, &mut y, "DETAILS shows the log; it says where it stopped.", small, GREY);
            }
        } else {
            match self.page {
                Page::Home => {
                    // (a message needs its room: the list is long)
                    if status.message.is_none() {
                        say(&painter, &mut y, "OpenKumite plays the games you own. It converts them once, here on this device, and keeps the result. Nothing is uploaded.", small, GREY);
                    }
                    if status.loading {
                        say(&painter, &mut y, "Looking at the game data…", small, WHITE);
                    } else if let Some(hint) = status.launch_hint() {
                        say(&painter, &mut y, hint, small, ORANGE);
                    }
                }
                Page::Paks => {
                    let text = if status.adding_pak { "Adding it…" } else { "A game pak (.pak) is one file with a whole game in it." };
                    say(&painter, &mut y, text, small, GREY);
                }
                Page::Pak(i, asked) => {
                    if let Some(p) = status.paks.get(i) {
                        let text = if asked { format!("{} is removed from this device. Its saves stay.", p.name) } else { format!("Version {}, {}.", p.version, pak_size(p.size)) };
                        say(&painter, &mut y, &text, small, GREY);
                    }
                }
                Page::Builder(i, asked) => {
                    if let Some(b) = status.all_builders().get(i) {
                        let games = b.package.and_then(|p| p.newest().or(p.releases.first())).map(|r| r.games.join(", "));
                        let makes = games.map_or("It makes game paks of your own discs.".into(), |g| format!("It makes game paks of your own copies of: {g}."));
                        let text = match b.here {
                            _ if asked => "The builder is removed from this device. The paks it made stay, and play as before.".into(),
                            Some(h) => format!("Version {}, {}. {makes}", h.version, pak_size(h.size)),
                            None => makes,
                        };
                        say(&painter, &mut y, &text, small, GREY);
                        if let Some((_, share)) = status.store.getting.as_ref().filter(|g| g.0 == b.id) {
                            say(&painter, &mut y, &getting(*share), small, GOLD);
                            bar(&painter, Rect::from_min_size(pos2(left, y), vec2(col, 12.0 * u)), *share, t, u);
                            y += 24.0 * u;
                        }
                    }
                }
                Page::Builders => {
                    let text = match status.store.packages.is_empty() && status.store.checking {
                        _ if status.adding_pak => "Adding it…",
                        true => "Looking for builders…",
                        _ => "A pak builder makes game paks of your own discs. Get the one of your game; it is kept up to date, also while you play.",
                    };
                    say(&painter, &mut y, text, small, GREY);
                }
                Page::Versions(_) => say(&painter, &mut y, "An older version that you choose is kept, until you choose the newest again.", small, GREY),
                Page::Hash => {
                    say(&painter, &mut y, "The SHA-256 of one version of a builder, 64 digits: type or paste it.", small, GREY);
                    let shown = self.hash.as_bytes().chunks(8).map(String::from_utf8_lossy).collect::<Vec<_>>().join(" ");
                    say(&painter, &mut y, if shown.is_empty() { "—" } else { &shown }, small + 2.0, WHITE);
                }
                Page::Index => {
                    say(&painter, &mut y, "Pak builders and their updates come from the list at this address. Use only an address you trust: type or paste it.", small, GREY);
                    say(&painter, &mut y, if self.address.is_empty() { "—" } else { &self.address }, small + 2.0, WHITE);
                }
                Page::Settings(part) => say(&painter, &mut y, self.shared.about(part), small, GREY),
                Page::MainGame => {
                    say(&painter, &mut y, "Choose the game PLAY starts, also when OpenKumite opens. One that is not added yet asks for your copy.", small, GREY);
                }
                Page::Game(g) => {
                    if let Some(game) = status.games.get(g) {
                        match status.pak(game.id) {
                            Some(p) if p.updates_to(game) => {
                                say(&painter, &mut y, &format!("Version {} is ready. It takes a moment, and your disc is not needed.", game.version), small, ORANGE);
                            }
                            Some(p) if p.version != game.version => {
                                say(&painter, &mut y, "Converted by an older builder: it plays as before, without what is new until it is converted again.", small, ORANGE);
                            }
                            Some(p) => say(&painter, &mut y, &format!("On this device: {}.", pak_size(p.size)), small, GREEN),
                            None => {}
                        }
                        match game.inputs {
                            [input] => about(input, status, &painter, &mut y, &say, small),
                            _ => say(&painter, &mut y, "It is made of your own copies of these. Choose each one you have, then CONVERT.", small, GREY),
                        }
                    }
                }
                Page::Input(g, i) => {
                    if let Some(input) = status.games.get(g).and_then(|g| g.inputs.get(i)) {
                        about(input, status, &painter, &mut y, &say, small);
                        if let Some(file) = status.chosen.get(input.id) {
                            say(&painter, &mut y, &format!("Chosen: {file}"), small, GREEN);
                        }
                    }
                }
            }
        }
        let builders = matches!(self.page, Page::Builders | Page::Builder(..) | Page::Versions(_));
        if let Some(e) = status.store.error.as_ref().filter(|_| builders) {
            say(&painter, &mut y, &sentence(e), small, RED);
        }
        if let Some(m) = &status.message {
            say(&painter, &mut y, &sentence(m), small, RED);
        }
        // the rows: the chosen one on the sun's red
        let row_h = 40.0 * u;
        let top = y + 8.0 * u;
        let gap = 8.0 * u;
        let cols = [((wide / (195.0 * u).max(150.0)) as usize).max(1), if wide < 560.0 * u { 1 } else { 2 }];
        if std::mem::replace(&mut self.cols, cols) != cols {
            self.first_for = usize::MAX;
        }
        // (a finger needs its rows as high as they are)
        let close = if self.device == Device::Touch { 1.0 } else { 0.5 };
        let (cols, high, tight, least) = if table { (cols[0], 1.8, 0.68, 2) } else { (1, 1.0, close, 3) };
        // (rows that would run under the hints: closer together, and a long list scrolls over the rows after it)
        let room = screen.bottom() - 38.0 * u - top;
        // (what stands before a list, a game's PLAY over its copies, scrolls with it)
        let tiles = rows.iter().rposition(|r| listed(r.act)).map_or(0, |k| k + 1);
        let list = tiles.div_ceil(cols);
        let lines = lines(rows, self.cols);
        let after = lines.len() - list;
        let fit = room / (row_h * tight);
        let shown = if list as f32 * high + after as f32 > fit { (((fit - after as f32) / high).max(0.0) as usize).clamp(list.min(least), list) } else { list };
        let row_h = (room / (shown as f32 * high + after as f32).max(1.0)).clamp(row_h * 0.35, row_h);
        let line_h = row_h * high;
        let line = self.focus / cols;
        if std::mem::replace(&mut self.first_for, self.focus) != self.focus && self.focus < tiles {
            self.first = self.first.clamp((line + 1).saturating_sub(shown) as f32, line as f32);
        }
        self.first = self.first.clamp(0.0, (list - shown) as f32);
        self.row_h = line_h;
        let first = self.first as usize;
        if shown < list {
            let track = Rect::from_min_size(pos2(left + col + 4.0 * u, top), vec2(3.0 * u, shown as f32 * line_h));
            painter.rect_filled(track, 0.0, DIM);
            let part = |k: usize| track.top() + track.height() * k as f32 / list as f32;
            painter.rect_filled(Rect::from_min_max(pos2(track.left(), part(first)), pos2(track.right(), part(first + shown).max(part(first) + 6.0 * u))), 0.0, GOLD);
        }
        self.hits.clear();
        let label_size = (if table { 20.0 } else { 28.0 } * u).min(row_h * 0.86);
        let small = small.min(row_h * 0.86);
        for (at, k, of) in lines.iter().enumerate().flat_map(|(at, l)| l.iter().enumerate().map(move |(x, &k)| (at, k, (x, l.len())))) {
            let r = &rows[k];
            if at < list && !(first..first + shown).contains(&at) {
                self.hits.push(Rect::NOTHING);
                continue;
            }
            let chosen = k == self.focus && r.on;
            let colour = if !r.on { DIM } else { WHITE };
            let to = match r.act {
                Act::Game(g) => status.games.get(g).map(|g| status.next_input(g)),
                Act::Input(g, i) => slot(status, g, i),
                _ => None,
            };
            if table && at < list {
                let w = (wide + gap) / cols as f32;
                let rect = Rect::from_min_size(pos2(left + of.0 as f32 * w, top + (at - first) as f32 * line_h), vec2(w, line_h) - vec2(gap, gap));
                self.hits.push(rect);
                self.drop_targets.extend(to.map(|to| (rect, to)));
                tile(&painter, rect, r, colour, chosen, u);
                continue;
            }
            let y = top + if at < list { (at - first) as f32 * row_h } else { shown as f32 * line_h + (at - list) as f32 * row_h };
            // (the menu after a table: two rows to a line)
            let w = if table && of.1 == 1 && lines.iter().skip(list).any(|l| l.len() > 1) { wide / 2.0 } else { col / of.1 as f32 };
            let rect = Rect::from_min_size(pos2(left + of.0 as f32 * w, y), vec2(w, row_h));
            self.hits.push(rect);
            if chosen {
                painter.rect_filled(rect.shrink2(vec2(0.0, 1.0 * u)), 4.0 * u, CHOSEN);
            }
            // its name left, its state (or what it is set to) right
            let (name, set) = r.text.split_once("    ").map_or((&*r.text, None), |(name, set)| (name, Some((set.to_string(), GOLD))));
            let mut room = w - 24.0 * u;
            if let Some((note, c)) = r.right.as_ref().or(set.as_ref()) {
                let c = if !r.on {
                    DIM
                } else if chosen {
                    WHITE
                } else {
                    *c
                };
                room -= painter.text(pos2(rect.right() - 12.0 * u, rect.center().y), Align2::RIGHT_CENTER, note, text(small), c).width() + 12.0 * u;
                self.drop_targets.extend(to.map(|to| (rect, to)));
            }
            let g = fitted(&painter, name, label_size, colour, vec2(room, row_h));
            painter.galley(pos2(rect.left() + 12.0 * u, rect.center().y - g.size().y / 2.0), g, colour);
        }
        // files over the window: where they would go
        if self.hovering || status.hovering {
            let at = self.pointer.and_then(|p| self.drop_targets.iter().find(|(r, _)| r.contains(p)).map(|t| t.1));
            let label = match at {
                Some(to) => {
                    let input = status.games.iter().filter(|g| g.id == to.game).flat_map(|g| g.inputs).find(|i| i.id == to.input);
                    format!("DROP FOR {}", input.map(|i| i.name.to_uppercase()).unwrap_or_default())
                }
                None => "DROP ON A GAME".into(),
            };
            painter.rect_stroke(screen.shrink(8.0), 12.0, Stroke::new(3.0 * u, GOLD), egui::StrokeKind::Inside);
            painter.text(pos2(cx, screen.bottom() - 60.0 * u), Align2::CENTER_CENTER, label, display(30.0 * u), GOLD);
        }
        // the controls, as the player last used them
        let hint = match self.device {
            Device::Keys => "↑ ↓  CHOOSE     ENTER  SELECT     ESC  BACK",
            Device::Pad => "↑ ↓  CHOOSE     A / CROSS  SELECT     B / CIRCLE  BACK",
            Device::Pointer => "CLICK TO SELECT",
            Device::Touch => "",
        };
        let hint = if matches!(self.page, Page::Settings(_)) && matches!(self.device, Device::Keys | Device::Pad) { "↑ ↓  CHOOSE     LEFT RIGHT  CHANGE     ESC / B / CIRCLE  BACK" } else { hint };
        let hint = if table { hint.replace("↑ ↓", if self.device == Device::Pad { "D-PAD" } else { "ARROWS" }) } else { hint.into() };
        let hint = if self.log { "↑ ↓ / WHEEL / DRAG  SCROLL".into() } else { hint };
        painter.text(pos2(left, screen.bottom() - 14.0 * u), Align2::LEFT_BOTTOM, hint, text(small * 0.9), GREY);
        if let Some((s, at)) = &self.toast {
            if at.elapsed().as_secs_f32() < 1.6 {
                painter.text(pos2(left + wide, screen.bottom() - 14.0 * u), Align2::RIGHT_BOTTOM, s, display(22.0 * u), GREEN);
            } else {
                self.toast = None;
            }
        }
    }

    /// The log's lines in a box, the newest at the bottom unless scrolled up.
    fn log_box(&mut self, painter: &egui::Painter, rect: Rect, log: &[String], u: f32) {
        painter.rect_filled(rect, 6.0, Color32::from_rgb(14, 14, 16));
        painter.rect_stroke(rect, 6.0, Stroke::new(1.0, DIM), egui::StrokeKind::Inside);
        let font = FontId::monospace((12.0 * u).max(11.0));
        let line_h = font.size * 1.35;
        let inner = rect.shrink(10.0);
        let rows = ((inner.height() / line_h).floor() as usize).max(1);
        let max_scroll = log.len().saturating_sub(rows) as f32;
        self.scroll = self.scroll.min(max_scroll);
        let end = log.len().saturating_sub(self.scroll as usize);
        let start = end.saturating_sub(rows);
        let clip = painter.with_clip_rect(inner);
        for (k, l) in log[start..end].iter().enumerate() {
            clip.text(pos2(inner.left(), inner.top() + k as f32 * line_h), Align2::LEFT_TOP, l, font.clone(), GREY);
        }
        if log.is_empty() {
            clip.text(inner.center(), Align2::CENTER_CENTER, "(nothing yet)", font, DIM);
        }
    }
}

fn slot(status: &Status, g: usize, i: usize) -> Option<Slot> {
    let game = status.games.get(g)?;
    Some(Slot { game: game.id, input: game.inputs.get(i)?.id })
}

/// What an input is and how it is chosen.
fn about(input: &Input, status: &Status, painter: &egui::Painter, y: &mut f32, say: &dyn Fn(&egui::Painter, &mut f32, &str, f32, Color32), small: f32) {
    say(painter, y, input.about, small, GREY);
    if status.can.folders && input.kind == InputKind::Image {
        say(painter, y, "Choose the folder that holds it (a folder of its own, not Download itself), or a .zip of it.", small, WHITE);
    } else {
        say(painter, y, input.choose, small, WHITE);
    }
    if status.can.drop {
        say(painter, y, "Or drop it on this window.", small, DIM);
    }
    if !input.optional.is_empty() {
        say(painter, y, "To save space, skip what the game plays without. Adding a part back needs your copy again.", small, DIM);
    }
    if status.picking.is_some_and(|p| p.input == input.id) {
        say(painter, y, "Waiting for the files you choose…", small, GOLD);
    }
}

/// A file's name, short enough for a row.
fn short(name: &str) -> String {
    match name.char_indices().nth(28) {
        Some((at, _)) => format!("{}…", &name[..at]),
        None => name.into(),
    }
}

/// A message as a sentence: its first letter a capital (the converters' errors begin in lower case).
fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// A key's meaning here (arrows, WASD, Tab, Enter, Space, Esc, Backspace, the page keys; Android's d-pad, its
/// gamepad's A and B, its back).
fn key_nav(physical: &PhysicalKey) -> Option<Nav> {
    if let PhysicalKey::Unidentified(NativeKeyCode::Android(code)) = physical {
        return match code {
            19 => Some(Nav::Up),
            20 => Some(Nav::Down),
            21 => Some(Nav::Left),
            22 => Some(Nav::Right),
            23 | 66 | 96 | 108 => Some(Nav::Go),
            4 | 97 | 109 => Some(Nav::Back),
            _ => None,
        };
    }
    Some(match physical {
        PhysicalKey::Code(KeyCode::ArrowUp | KeyCode::KeyW) => Nav::Up,
        PhysicalKey::Code(KeyCode::ArrowDown | KeyCode::KeyS | KeyCode::Tab) => Nav::Down,
        PhysicalKey::Code(KeyCode::ArrowLeft | KeyCode::KeyA) => Nav::Left,
        PhysicalKey::Code(KeyCode::ArrowRight | KeyCode::KeyD) => Nav::Right,
        PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space) => Nav::Go,
        PhysicalKey::Code(KeyCode::Escape | KeyCode::Backspace | KeyCode::BrowserBack) => Nav::Back,
        PhysicalKey::Code(KeyCode::PageUp) => Nav::PageUp,
        PhysicalKey::Code(KeyCode::PageDown) => Nav::PageDown,
        PhysicalKey::Code(KeyCode::Home) => Nav::Top,
        PhysicalKey::Code(KeyCode::End) => Nav::End,
        _ => return None,
    })
}

/// The background: ink, and the logo's sun rising dimly from the corner.
fn backdrop(painter: &egui::Painter, screen: Rect, u: f32) {
    painter.rect_filled(screen, 0.0, INK);
    painter.circle_filled(screen.right_bottom() - vec2(70.0, 10.0) * u, 210.0 * u, Color32::from_rgb(44, 17, 19));
}

/// OpenKumite's logo without its tile: the shapes of packaging/openkumite.svg, in convex parts.
fn logo(painter: &egui::Painter, rect: Rect) {
    // (the picture's part of the icon's 512 x 512)
    let s = rect.width() / 352.0;
    let at = |x: f32, y: f32| rect.min + vec2(x - 96.0, y - 65.0) * s;
    let part = |points: &[(f32, f32)], c: Color32| painter.add(Shape::convex_polygon(points.iter().map(|p| at(p.0, p.1)).collect(), c, Stroke::NONE));
    painter.circle_filled(at(256.0, 256.0), 160.0 * s, SUN);
    part(&[(166.0, 112.0), (232.0, 112.0), (214.0, 400.0), (148.0, 400.0)], WHITE);
    part(&[(200.0, 236.0), (332.0, 120.0), (400.0, 120.0), (266.0, 258.0), (200.0, 292.0)], WHITE);
    part(&[(200.0, 236.0), (266.0, 258.0), (406.0, 400.0), (336.0, 400.0), (200.0, 292.0)], WHITE);
    part(&[(410.0, 66.0), (420.0, 94.0), (420.0, 114.0), (410.0, 142.0), (400.0, 114.0), (400.0, 94.0)], GOLD);
    part(&[(372.0, 104.0), (400.0, 94.0), (420.0, 94.0), (448.0, 104.0), (420.0, 114.0), (400.0, 114.0)], GOLD);
}

/// The picture until a game is ready, over whatever is behind it once it goes (`opacity`): the sun comes up behind the
/// game's name. How long it still takes nobody knows, so a light only runs along the horizon. `t`: seconds since then.
pub fn loading(ctx: &egui::Context, name: &str, doing: &str, t: f32, opacity: f32) {
    install_fonts(ctx);
    let screen = ctx.content_rect();
    let mut painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("loading")));
    painter.set_opacity(opacity);
    let u = (screen.width() / 640.0).min(screen.height() / 480.0).clamp(0.6, 3.0);
    let wide = (screen.width() - 32.0 * u.max(1.0)).min(860.0 * u);
    let left = screen.center().x - wide / 2.0;
    let horizon = screen.bottom() - 88.0 * u;
    painter.rect_filled(screen, 0.0, INK);

    let up = 1.0 - (-t / 1.1).exp();
    let (radius, x) = (165.0 * u, left + wide - 175.0 * u);
    let above = egui::lerp(radius * -0.9..=radius * 0.3, up);
    let sun = Color32::from_rgb(44, 17, 19).lerp_to_gamma(SUN, up);
    painter.with_clip_rect(Rect::from_min_max(screen.min, pos2(screen.right(), horizon))).circle_filled(pos2(x, horizon - above), radius, sun);
    painter.with_clip_rect(Rect::from_min_max(pos2(screen.left(), horizon), screen.max)).circle_filled(pos2(x, horizon + above), radius, INK.lerp_to_gamma(SUN, 0.16 * up));

    painter.hline(screen.x_range(), horizon, Stroke::new(1.5 * u, DIM));
    let half = 110.0 * u;
    let at = screen.left() - half + (t * 0.55).fract() * (screen.width() + 2.0 * half);
    let mut light = egui::Mesh::default();
    for (x, c) in [(at - half, Color32::TRANSPARENT), (at, GOLD), (at + half, Color32::TRANSPARENT)] {
        light.colored_vertex(pos2(x, horizon - 1.5 * u), c);
        light.colored_vertex(pos2(x, horizon + 1.5 * u), c);
    }
    for i in [0, 2] {
        light.add_triangle(i, i + 1, i + 2);
        light.add_triangle(i + 1, i + 2, i + 3);
    }
    painter.add(Shape::mesh(light));

    let top = screen.top() + 18.0 * u;
    let mark = 44.0 * u;
    logo(&painter, Rect::from_min_size(pos2(left, top), vec2(mark, mark)));
    painter.text(pos2(left + mark + 8.0 * u, top + mark / 2.0), Align2::LEFT_CENTER, "OPENKUMITE", display(30.0 * u), WHITE);
    let room = vec2(wide * if screen.width() > screen.height() { 0.66 } else { 1.0 }, horizon - top - mark - 40.0 * u);
    let title = fitted(&painter, &name.to_uppercase(), 88.0 * u, WHITE, room);
    painter.galley(pos2(left, horizon - 12.0 * u - title.size().y), title, WHITE);

    let small = (17.0 * u).max(13.0);
    let y = horizon + 14.0 * u;
    let line = painter.text(pos2(left, y), Align2::LEFT_TOP, doing, text(small), WHITE);
    if t > 1.5 {
        painter.text(pos2(left, line.bottom() + 4.0 * u), Align2::LEFT_TOP, "The first start of a game takes longer.", text(small), GREY);
    }
    if cfg!(not(any(target_arch = "wasm32", target_os = "android"))) {
        painter.text(pos2(left + wide, y), Align2::RIGHT_TOP, "Esc: back", text(small), GREY);
    }
}

/// Text no larger than its room, over as many lines as that takes.
fn fitted(painter: &egui::Painter, s: &str, mut size: f32, colour: Color32, room: egui::Vec2) -> std::sync::Arc<egui::Galley> {
    loop {
        let g = painter.layout(s.to_string(), display(size), colour, room.x);
        if size < 8.0 || (g.size().y <= room.y && g.size().x <= room.x) {
            return g;
        }
        size *= 0.92;
    }
}

/// A game in the table: its name, its state under it; the chosen one on the sun's red.
fn tile(painter: &egui::Painter, rect: Rect, r: &Row, colour: Color32, chosen: bool, u: f32) {
    painter.rect_filled(rect, 6.0 * u, if chosen { CHOSEN } else { TILE });
    let inner = rect.shrink2(vec2(12.0, 5.0) * u);
    let mut room = inner.size();
    if let Some((note, c)) = &r.right {
        let c = if !r.on {
            DIM
        } else if chosen {
            WHITE
        } else {
            *c
        };
        room.y -= painter.text(inner.left_bottom(), Align2::LEFT_BOTTOM, note, text((13.0 * u).max(11.0)), c).height();
    }
    painter.galley(inner.min, fitted(painter, &r.text, (22.0 * u).max(15.0), colour, room), colour);
}

/// A progress bar, a light running along it while the job does.
fn bar(painter: &egui::Painter, rect: Rect, frac: f32, t: f32, u: f32) {
    let round = rect.height() / 2.0;
    painter.rect_filled(rect, round, TILE);
    let fill = Rect::from_min_size(rect.min, vec2(rect.width() * frac.clamp(0.0, 1.0), rect.height()));
    if fill.width() > 0.5 {
        painter.rect_filled(fill, round, SUN);
        let x = fill.left() + (t * 0.5).fract() * (fill.width() + 60.0 * u) - 30.0 * u;
        let light = Rect::from_min_max(pos2(x.max(fill.left() + round), fill.top()), pos2((x + 30.0 * u).min(fill.right() - round), fill.bottom()));
        if light.width() > 0.0 {
            painter.rect_filled(light, 0.0, Color32::from_white_alpha(46));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kumite_builders::Part;

    const DISC: Input = Input {
        id: "disc",
        name: "Old Fighter",
        about: "Console, USA.",
        choose: "Choose its disc image.",
        required: true,
        kind: InputKind::Image,
        types: &[],
        bytes: 1_000_000_000,
        optional: &[Part { id: "endings", name: "Ending movies", bytes: 250_000_000 }, Part { id: "music", name: "Music", bytes: 500_000_000 }],
    };
    const MAPS: Input = Input { id: "maps", name: "Maps", about: "Its levels become arenas.", choose: "Choose its folder.", required: false, kind: InputKind::Folder, optional: &[], ..DISC };
    /// One made of one disc, one of a disc and what can join it.
    static ONE: Game = Game { id: "one", name: "Old Fighter", version: "1.0", data: 1, stage: None, inputs: &[DISC] };
    static TWO: Game = Game { id: "two", name: "Old Fighter 2", version: "1.1", data: 2, stage: Some("ALPHA"), inputs: &[Input { id: "disc2", name: "Old Fighter 2", ..DISC }, MAPS] };

    fn status() -> Status {
        Status { games: vec![&ONE, &TWO], can: Abilities { quit: true, copy: true, drop: true, ..Default::default() }, ..Default::default() }
    }

    fn pak(id: &str, version: &str) -> PakView {
        PakView { data: 0, id: id.into(), name: format!("Name of {id}"), version: version.into(), size: 1_400_000_000 }
    }

    fn run(s: &mut Screen, st: &Status) -> Vec<Command> {
        let ctx = egui::Context::default();
        let mut out = Vec::new();
        let mut o = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))), ..Default::default() }, |ui| {
            out = s.frame(ui.ctx(), st);
        });
        // (no renderer takes the fonts' textures: dropped on purpose, which egui checks in debug builds)
        o.textures_delta.clear();
        out
    }

    fn go(s: &mut Screen, st: &Status, navs: &[Nav]) -> Vec<Command> {
        navs.iter()
            .flat_map(|n| {
                s.nav.push(*n);
                run(s, st)
            })
            .collect()
    }

    fn row(rows: &[Row], act: Act) -> &Row {
        rows.iter().find(|r| r.act == act).unwrap()
    }

    fn slot_of(game: &'static str, input: &'static str) -> Slot {
        Slot { game, input }
    }

    #[test]
    fn a_pak_is_chosen_played_and_removed_after_a_question() {
        let mut st = status();
        st.paks = vec![pak("aaa", "1"), pak("bbb", "1")];
        let mut s = Screen::new();
        s.act(Act::Paks, &st);
        assert_eq!(s.rows(&st).len(), 4);
        assert!(go(&mut s, &st, &[Nav::Right, Nav::Go]).is_empty());
        assert_eq!(s.page, Page::Pak(1, false));
        assert_eq!(go(&mut s, &st, &[Nav::Go]), [Command::PlayPak("bbb".into())]);
        // (the question starts on KEEP IT)
        assert!(go(&mut s, &st, &[Nav::Down, Nav::Go, Nav::Go]).is_empty());
        assert_eq!(s.page, Page::Pak(1, false));
        assert_eq!(go(&mut s, &st, &[Nav::Go, Nav::Up, Nav::Go]), [Command::RemovePak("bbb".into())]);
        assert_eq!(go(&mut s, &st, &[Nav::Down, Nav::Go]), [Command::PickPak]);
        go(&mut s, &st, &[Nav::Back]);
        assert_eq!(s.page, Page::Home);
        // a builder is removed after a question too
        st.builders = vec![PakView { name: "DEMO BUILDER".into(), ..pak("demo", "2") }];
        s.act(Act::Paks, &st);
        assert_eq!(s.rows(&st).len(), 4);
        // (added on the paks' page: shown among the builders)
        run(&mut s, &st);
        assert_eq!(s.page, Page::Builders);
        s.act(Act::Builders, &st);
        assert_eq!(run(&mut s, &st), [Command::CheckBuilders]);
        assert_eq!(row(&s.rows(&st), Act::Builder(0)).right.as_ref().unwrap().0, "VERSION 2");
        assert!(go(&mut s, &st, &[Nav::Go, Nav::Go]).is_empty());
        assert_eq!(s.page, Page::Builder(0, true));
        assert_eq!(go(&mut s, &st, &[Nav::Up, Nav::Go]), [Command::RemoveBuilder("demo".into())]);
        s.act(Act::Builder(0), &st);
        go(&mut s, &st, &[Nav::Back, Nav::Back]);
        // one dropped on any page shows the paks, once
        s.drops.push("/x/new.PAK".into());
        assert!(matches!(&run(&mut s, &st)[..], [Command::Drop(..)]));
        assert_eq!(s.page, Page::Paks);
        s.act(Act::Back, &st);
        run(&mut s, &st);
        // a pak gone meanwhile plays nothing
        s.act(Act::PlayPak(9), &st);
        assert!(run(&mut s, &st).is_empty());
    }

    #[test]
    fn a_builder_is_downloaded_updated_pinned_and_got_by_version_or_hash() {
        let release = |v: &str, api: u32| Release {
            version: v.into(),
            api,
            sha256: format!("{:0>64}", v.replace('.', "")),
            size: 3_200_000,
            games: vec!["Old Fighter".into()],
            url: String::new(),
            web: String::new(),
        };
        let package = |id: &str, releases| Package { id: id.into(), releases };
        let mut st = status();
        st.builders = vec![pak("own", "7"), pak("two", "0.1.0")];
        st.store.packages = vec![package("new", vec![release("9.0.0", 99)]), package("one", vec![release("0.1.0", 1)]), package("two", vec![release("0.2.0", 1), release("0.1.0", 1)])];
        let mut s = Screen::new();
        assert_eq!(row(&s.rows(&st), Act::Builders).right.as_ref().unwrap().0, "UPDATE READY");
        s.act(Act::Builders, &st);
        run(&mut s, &st);
        let notes: Vec<_> = s.rows(&st).into_iter().filter_map(|r| Some(r.right?.0)).collect();
        assert_eq!(notes, ["NEEDS A NEWER OPENKUMITE", "GET · 3.2 MB", "VERSION 7", "UPDATE 0.2.0"]);
        // one that is not here is downloaded, one that needs another OpenKumite is not
        s.act(Act::Builder(0), &st);
        assert!(!row(&s.rows(&st), Act::GetBuilder(0)).on);
        s.act(Act::Builder(1), &st);
        assert_eq!(go(&mut s, &st, &[Nav::Go]), [Command::GetBuilder("one".into(), None)]);
        // its page stays its own when the list changes under it
        st.store.packages.remove(0);
        run(&mut s, &st);
        assert_eq!(s.page, Page::Builder(0, false));
        s.act(Act::Builder(2), &st);
        assert_eq!(row(&s.rows(&st), Act::GetBuilder(2)).text, "UPDATE TO 0.2.0");
        s.act(Act::PinBuilder(2), &st);
        s.act(Act::Versions(2), &st);
        assert!(row(&s.rows(&st), Act::Version(2, 0)).on && !row(&s.rows(&st), Act::Version(2, 1)).on);
        s.act(Act::Version(2, 0), &st);
        assert_eq!(run(&mut s, &st), [Command::PinBuilder("two".into(), true), Command::GetBuilder("two".into(), Some("0.2.0".into()))]);
        st.store.settings.pinned.insert("two".into());
        s.act(Act::Builders, &st);
        assert_eq!(row(&s.rows(&st), Act::Builder(2)).right.as_ref().unwrap().0, "KEPT AT 0.1.0");
        // by its hash: typed (a and d move elsewhere), or pasted
        s.act(Act::Hash, &st);
        run(&mut s, &st);
        assert!(!row(&s.rows(&st), Act::GetHash).on);
        for (key, text) in [(KeyCode::KeyA, "a"), (KeyCode::KeyD, "D"), (KeyCode::Digit1, "1")] {
            assert!(s.typed(&PhysicalKey::Code(key), text));
        }
        assert!(!s.typed(&PhysicalKey::Code(KeyCode::KeyW), "w") && s.typed(&PhysicalKey::Code(KeyCode::Backspace), ""));
        assert_eq!(s.hash, "ad");
        st.pasted = Some(format!(" sha256:{}\n", "AB".repeat(32)));
        run(&mut s, &st);
        st.pasted = None;
        s.act(Act::GetHash, &st);
        assert_eq!((run(&mut s, &st), s.page), (vec![Command::GetHash("ab".repeat(32))], Page::Builders));
        // another index: only an address is taken, and the official one comes back
        s.act(Act::Index, &st);
        run(&mut s, &st);
        assert!(s.address.starts_with("https://") && !row(&s.rows(&st), Act::SetIndex).on && !row(&s.rows(&st), Act::OwnIndex).on);
        assert!(s.typed(&PhysicalKey::Code(KeyCode::KeyW), "w") && row(&s.rows(&st), Act::SetIndex).on);
        st.pasted = Some("no address".into());
        run(&mut s, &st);
        assert!(s.address.ends_with("jsonw"));
        st.pasted = Some(" https://a.b/index.json\n".into());
        run(&mut s, &st);
        st.pasted = None;
        s.act(Act::SetIndex, &st);
        assert_eq!((run(&mut s, &st), s.page), (vec![Command::SetIndex("https://a.b/index.json".into())], Page::Builders));
        st.store.settings.index = "https://a.b/index.json".into();
        s.act(Act::Index, &st);
        assert_eq!(s.address, "https://a.b/index.json");
        s.act(Act::OwnIndex, &st);
        assert_eq!(run(&mut s, &st), [Command::SetIndex(String::new())]);
        // while something is downloaded no other is asked for
        st.store.busy = true;
        st.store.getting = Some(("one".into(), 0.45));
        assert_eq!(row(&s.rows(&st), Act::Builder(0)).right.as_ref().unwrap().0, "DOWNLOADING 45%");
        assert!(!row(&s.rows(&st), Act::CheckBuilders).on);
    }

    /// The first start: the games there are, then the chosen one's own page once its builder is here.
    #[test]
    fn a_game_chosen_before_its_builder_is_here_opens_when_it_is() {
        let release = Release {
            version: "1.0.0".into(),
            api: kumite_builders::API,
            sha256: "a".repeat(64),
            size: 3_200_000,
            games: vec!["Old Fighter".into(), "Old Fighter 2".into()],
            url: String::new(),
            web: String::new(),
        };
        let mut st = Status { games: vec![], ..status() };
        st.store.packages = vec![Package { id: "old".into(), releases: vec![release] }];
        let mut s = Screen::new();
        assert_eq!(s.rows(&st).iter().filter(|r| listed(r.act)).count(), 2);
        // (the first game is the one chosen, also when the list came while the page was open)
        let packages = std::mem::take(&mut st.store.packages);
        run(&mut s, &st);
        (st.store.packages, st.store.busy) = (packages, true);
        run(&mut s, &st);
        st.store.busy = false;
        run(&mut s, &st);
        assert_eq!(s.focus, 0);
        assert_eq!(go(&mut s, &st, &[Nav::Right, Nav::Go]), [Command::GetBuilder("old".into(), None)]);
        run(&mut s, &st);
        assert_eq!(s.page, Page::Builder(0, false));
        (st.games, st.builders) = (vec![&ONE, &TWO], vec![pak("old", "1.0.0")]);
        run(&mut s, &st);
        assert_eq!(s.page, Page::Game(1));
        // (the player went elsewhere meanwhile: they stay there)
        (s.page, s.wanted) = (Page::Paks, Some("Old Fighter".into()));
        run(&mut s, &st);
        assert!(s.page == Page::Paks && s.wanted.is_none());
    }

    #[test]
    fn a_long_list_scrolls_and_the_rows_after_it_stay() {
        let mut st = status();
        st.builders = (0..500).map(|k| pak(&format!("b{k:03}"), "1")).collect();
        let mut s = Screen::new();
        s.go(Page::Builders, None, &st);
        run(&mut s, &st);
        let seen = |s: &Screen| (0..500).filter(|&k| s.hits[k] != Rect::NOTHING).collect::<Vec<_>>();
        let top = seen(&s);
        assert!(top[0] == 0 && top.len() > 5 && s.hits[500..].iter().all(|r| r.is_positive() && r.bottom() < 720.0));
        go(&mut s, &st, &[Nav::PageDown, Nav::PageDown, Nav::Down]);
        assert!(s.focus == 17 && seen(&s).contains(&17) && !seen(&s).contains(&0));
        // the wheel moves the list alone, to its end and no further
        s.first += 9999.0;
        run(&mut s, &st);
        assert!(s.focus == 17 && *seen(&s).last().unwrap() == 499);
        go(&mut s, &st, &[Nav::Up]);
        assert!(seen(&s).contains(&16));
    }

    #[test]
    fn a_game_of_many_copies_scrolls_by_finger_to_the_last_one() {
        let inputs: Vec<Input> = (0..40).map(|_| MAPS).collect();
        let many: &'static Game = Box::leak(Box::new(Game { id: "many", inputs: inputs.leak(), ..ONE }));
        // (added already: PLAY stands before its copies)
        let st = Status { games: vec![many], paks: vec![pak("many", "1.0")], ..status() };
        let mut s = Screen::new();
        s.go(Page::Game(0), None, &st);
        run(&mut s, &st);
        let last = s.acts.iter().position(|a| *a == Act::Input(0, 39)).unwrap();
        assert!(!s.hits[last].is_positive() && s.hits[last + 1..].iter().all(|r| r.is_positive() && r.bottom() < 720.0));
        for (phase, y) in [(TouchPhase::Started, 600.0), (TouchPhase::Moved, -5000.0), (TouchPhase::Ended, -5000.0)] {
            let location = winit::dpi::PhysicalPosition::new(300.0, y);
            s.event(&WindowEvent::Touch(winit::event::Touch { device_id: winit::event::DeviceId::dummy(), phase, location, force: None, id: 1 }));
        }
        run(&mut s, &st);
        assert!(s.page == Page::Game(0) && s.hits[last].is_positive() && !s.hits[0].is_positive());
    }

    #[test]
    fn the_games_are_a_table_the_arrows_cross_and_it_scrolls() {
        let mut st = status();
        st.games.clear();
        st.paks = (0..42).map(|k| pak(&format!("p{k:02}"), "1")).collect();
        let mut s = Screen::new();
        s.go(Page::MainGame, None, &st);
        run(&mut s, &st);
        // (1280 x 720: four to a line, the 42nd on one that is not full, BACK after them)
        assert_eq!(s.cols[0], 4);
        assert!(s.hits[0].top() == s.hits[3].top() && s.hits[3].right() < 1280.0 && s.hits[4].top() >= s.hits[0].bottom());
        let mut to = |navs: &[Nav]| {
            go(&mut s, &st, navs);
            assert!(s.hits[s.focus].is_positive() && s.hits[42].bottom() < 720.0, "{} is seen", s.focus);
            s.focus
        };
        assert_eq!(to(&[Nav::Right, Nav::Right, Nav::Down]), 6);
        assert_eq!(to(&[Nav::Left, Nav::Up]), 1);
        assert_eq!(to(&[Nav::Up]), 42);
        assert_eq!(to(&[Nav::Up]), 40);
        assert_eq!(to(&[Nav::Up, Nav::Right, Nav::Right, Nav::Right, Nav::Down]), 41);
        assert_eq!(to(&[Nav::PageUp]), 33);
        assert_eq!(to(&[Nav::Down, Nav::Down, Nav::Down, Nav::Down]), 0);
    }

    /// The keys reach a game of one disc and pick it: choosing it is all there is to do (the host converts).
    #[test]
    fn a_game_of_one_copy_asks_for_it_at_once() {
        let (mut s, mut st) = (Screen::new(), status());
        run(&mut s, &st);
        assert_eq!(row(&s.rows(&st), Act::Game(0)).right.as_ref().unwrap().0, "NOT ADDED");
        s.key(&PhysicalKey::Code(KeyCode::Enter));
        run(&mut s, &st);
        assert_eq!(s.page, Page::Game(0));
        s.key(&PhysicalKey::Code(KeyCode::Enter));
        assert_eq!(run(&mut s, &st), [Command::Pick { slot: slot_of("one", "disc"), zip: false }]);
        // a part is skipped, and kept again
        assert_eq!(go(&mut s, &st, &[Nav::Down, Nav::Go]), [Command::Skip("disc", vec!["endings".into()])]);
        st.skip.insert("disc".into(), vec!["endings".into(), "music".into()]);
        assert_eq!(go(&mut s, &st, &[Nav::Go]), [Command::Skip("disc", vec!["music".into()])]);
        // (a phone: by its folder, or a .zip)
        st.can.folders = true;
        assert_eq!(s.rows(&st)[..2].iter().map(|r| &*r.text).collect::<Vec<_>>(), ["CHOOSE FOLDER", "CHOOSE A .ZIP"]);
        // here already: it plays, is made again or goes
        st.paks = vec![pak("one", "0.9")];
        let rows = s.rows(&st);
        assert_eq!((&*rows[0].text, &*rows[1].text), ("PLAY", "CONVERT AGAIN"));
        assert!(row(&rows, Act::AskRemovePak(0)).on);
        s.key(&PhysicalKey::Code(KeyCode::Escape));
        run(&mut s, &st);
        assert!(row(&s.rows(&st), Act::Game(0)).right.as_ref().unwrap().0.ends_with("OUT OF DATE"));
        // one whose resources are the builder's is given its logic
        st.paks[0].data = 1;
        assert_eq!(row(&s.rows(&st), Act::Game(0)).right.as_ref().unwrap().0, "UPDATE READY");
        s.key(&PhysicalKey::Code(KeyCode::Enter));
        run(&mut s, &st);
        assert_eq!((s.page, &*s.rows(&st)[1].text), (Page::Game(0), "UPDATE"));
        assert_eq!(go(&mut s, &st, &[Nav::Down, Nav::Go]), [Command::Update("one")]);
    }

    /// A game of several copies converts when those it needs are chosen; each choice leads back to what comes next.
    #[test]
    fn a_game_of_several_copies_converts_once_it_has_what_it_needs() {
        let (mut s, mut st) = (Screen::new(), status());
        go(&mut s, &st, &[Nav::Down, Nav::Go]);
        assert_eq!(s.page, Page::Game(1));
        assert!(!row(&s.rows(&st), Act::Convert(1)).on);
        assert_eq!(row(&s.rows(&st), Act::Input(1, 0)).right.as_ref().unwrap().0, "NEEDED");
        assert_eq!(row(&s.rows(&st), Act::Input(1, 1)).right.as_ref().unwrap().0, "OPTIONAL");
        // the optional one alone is not enough
        st.chosen.insert("maps".into(), "half-life".into());
        assert!(!row(&s.rows(&st), Act::Convert(1)).on);
        st.chosen.clear();
        assert_eq!(go(&mut s, &st, &[Nav::Go, Nav::Go]), [Command::Pick { slot: slot_of("two", "disc2"), zip: false }]);
        assert_eq!(s.page, Page::Input(1, 0));
        st.chosen.insert("disc2".into(), "fighter2.chd".into());
        run(&mut s, &st);
        assert_eq!((s.page, s.rows(&st)[s.focus].act), (Page::Game(1), Act::Convert(1)));
        assert_eq!(go(&mut s, &st, &[Nav::Go]), [Command::Convert("two")]);
        // and one is taken back
        s.go(Page::Input(1, 0), Some(Act::Forget(1, 0)), &st);
        assert_eq!(go(&mut s, &st, &[Nav::Go]), [Command::Forget("disc2")]);
        assert_eq!(s.page, Page::Game(1));
    }

    #[test]
    fn the_main_game_is_chosen_before_or_after_it_is_added() {
        let (mut s, mut st) = (Screen::new(), status());
        st.paks = vec![pak("two", "1.1"), pak("other", "1")];
        s.act(Act::MainGame, &st);
        let rows = s.rows(&st);
        assert_eq!(rows.iter().map(|r| &*r.text).collect::<Vec<_>>(), ["OLD FIGHTER", "OLD FIGHTER 2 (ALPHA)", "NAME OF OTHER", "BACK"]);
        assert_eq!(rows[..3].iter().map(|r| &*r.right.as_ref().unwrap().0).collect::<Vec<_>>(), ["NOT ADDED", "READY", "READY"]);
        // one that is here: PLAY next; one that is not: its page
        s.act(Act::ChooseMain(2), &st);
        st.main = Some("other".into());
        assert_eq!(run(&mut s, &st), [Command::MainGame("other".into())]);
        assert_eq!(go(&mut s, &st, &[Nav::Up, Nav::Down, Nav::Go]), [Command::Play]);
        s.act(Act::ChooseMain(0), &st);
        st.main = Some("one".into());
        assert_eq!(run(&mut s, &st), [Command::MainGame("one".into())]);
        assert_eq!(s.page, Page::Game(0));
        s.go(Page::Home, None, &st);
        let rows = s.rows(&st);
        assert!(!row(&rows, Act::Play).on && rows.iter().any(|r| r.text == "MAIN GAME: OLD FIGHTER"));
        assert_eq!(st.launch_hint(), Some("Choose the MAIN GAME to play."));
    }

    #[test]
    fn play_is_offered_only_when_the_game_can_start_and_quit_ends() {
        let (mut s, mut st) = (Screen::new(), status());
        run(&mut s, &st);
        // (PLAY not choosable: up from the first game wraps to QUIT)
        s.key(&PhysicalKey::Code(KeyCode::ArrowUp));
        s.key(&PhysicalKey::Code(KeyCode::Enter));
        assert_eq!(run(&mut s, &st), [Command::Quit]);
        st.main = Some("one".into());
        st.paks = vec![pak("one", "1.0")];
        // (beside SETTINGS, over QUIT)
        s.key(&PhysicalKey::Code(KeyCode::ArrowLeft));
        s.key(&PhysicalKey::Code(KeyCode::Enter));
        assert_eq!(run(&mut s, &st), [Command::Play]);
    }

    #[test]
    fn a_job_shows_its_page_cancels_and_ends_on_its_game() {
        let (mut s, mut st) = (Screen::new(), status());
        st.job = Some(JobView { game: &TWO, seconds: 10.0, log: vec!["[characters] one".into()], fraction: 0.2, cancelling: false });
        run(&mut s, &st);
        // DETAILS, CANCEL
        s.key(&PhysicalKey::Code(KeyCode::ArrowDown));
        s.key(&PhysicalKey::Code(KeyCode::Enter));
        assert_eq!(run(&mut s, &st), [Command::Cancel]);
        // the outcome, then OK: back on the game's page
        st.job = None;
        st.outcome = Some(outcome(&TWO, Err((true, "cancelled".into())), vec![]));
        run(&mut s, &st);
        s.key(&PhysicalKey::Code(KeyCode::Enter));
        assert_eq!(run(&mut s, &st), [Command::Seen]);
        assert_eq!(s.page, Page::Game(1));
        // done: it plays at once, whichever is the main game
        st.main = Some("one".into());
        st.paks = vec![pak("one", "1.0"), pak("two", "1.1")];
        st.outcome = Some(outcome(&TWO, Ok(()), vec!["[a] b".into(), format!("{NOTE}Without music.")]));
        assert_eq!(st.outcome.as_ref().unwrap().message, "Old Fighter 2 is ready to play. Without music.");
        run(&mut s, &st);
        assert_eq!(go(&mut s, &st, &[Nav::Go]), [Command::PlayPak("two".into())]);
    }

    #[test]
    fn a_click_and_a_tap_choose_the_row_under_them() {
        let (mut s, st) = (Screen::new(), status());
        run(&mut s, &st);
        let r = s.hits[1];
        s.event(&WindowEvent::CursorMoved { device_id: winit::event::DeviceId::dummy(), position: winit::dpi::PhysicalPosition::new(r.center().x as f64, r.center().y as f64) });
        s.event(&WindowEvent::MouseInput { device_id: winit::event::DeviceId::dummy(), state: ElementState::Pressed, button: MouseButton::Left });
        s.event(&WindowEvent::MouseInput { device_id: winit::event::DeviceId::dummy(), state: ElementState::Released, button: MouseButton::Left });
        run(&mut s, &st);
        assert_eq!(s.page, Page::Game(1));
        // a tap on CONVERT, with no copy chosen yet, then on BACK (the last row)
        let tap = |back: usize, s: &mut Screen| {
            let r = s.hits[s.hits.len() - back];
            for phase in [TouchPhase::Started, TouchPhase::Ended] {
                s.event(&WindowEvent::Touch(winit::event::Touch {
                    device_id: winit::event::DeviceId::dummy(),
                    phase,
                    location: winit::dpi::PhysicalPosition::new(r.center().x as f64, r.center().y as f64),
                    force: None,
                    id: 1,
                }));
            }
            run(s, &st);
            s.page
        };
        assert_eq!(tap(2, &mut s), Page::Game(1));
        assert_eq!(tap(1, &mut s), Page::Home);
    }

    /// A file goes to the game under the pointer, for what it needs first; on an input's page to that input.
    #[test]
    fn a_drop_goes_to_the_row_under_the_pointer() {
        let (mut s, mut st) = (Screen::new(), status());
        run(&mut s, &st);
        let file = || WindowEvent::DroppedFile(PathBuf::from("/x/fighter2.chd"));
        let dropped = |to| vec![Command::Drop(to, vec![PathBuf::from("/x/fighter2.chd")])];
        let r = s.hits[1];
        s.event(&WindowEvent::CursorMoved { device_id: winit::event::DeviceId::dummy(), position: winit::dpi::PhysicalPosition::new(r.center().x as f64, r.center().y as f64) });
        s.event(&file());
        assert_eq!(run(&mut s, &st), dropped(Some(slot_of("two", "disc2"))));
        assert_eq!(s.page, Page::Game(1));
        // the next one is for what is still open
        s.pointer = None;
        st.chosen.insert("disc2".into(), "fighter2.chd".into());
        s.event(&file());
        assert_eq!(run(&mut s, &st), dropped(Some(slot_of("two", "maps"))));
        s.go(Page::Input(1, 0), None, &st);
        s.event(&file());
        assert_eq!(run(&mut s, &st), dropped(Some(slot_of("two", "disc2"))));
        s.go(Page::MainGame, None, &st);
        s.event(&file());
        assert_eq!(run(&mut s, &st), dropped(None));
    }

    /// Every page drawn as the platforms will show it, into PNGs (`OK_SHOTS=<folder> cargo test --release -p
    /// openkumite -- --ignored game_data_screenshots`), at 1280 x 720, a phone's 800 x 360 and that upright.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "OK_SHOTS and a GPU"]
    fn game_data_screenshots() {
        let dir = std::path::PathBuf::from(std::env::var("OK_SHOTS").unwrap());
        std::fs::create_dir_all(&dir).unwrap();
        // (the builders' own games: how the real list fits; `OK_BUILDERS`: their folder)
        let games = crate::paks::Paks::new(&PathBuf::from(std::env::var("OK_BUILDERS").unwrap())).games();
        let most = games.iter().position(|g| g.inputs.len() == games.iter().map(|g| g.inputs.len()).max().unwrap()).unwrap();
        let first = games[0];
        let empty = Status { games: games.clone(), ..status() };
        let mut full = empty.clone();
        full.paks = games.iter().step_by(2).map(|g| PakView { id: g.id.into(), name: g.name.into(), version: g.version.into(), data: g.data, size: 1_400_000_000 }).collect();
        full.main = Some(first.id.into());
        full.chosen = [(first.inputs[0].id.to_string(), "Some Fighter (USA) (v1.1) (Disc 1).cue".to_string())].into();
        full.skip = [(first.inputs[0].id.to_string(), vec!["endings".to_string()])].into();
        let log: Vec<String> = ["track 1 data, 268934 sectors", "[characters] export", "[stages] export", "video 02 frames 300 fps 15 20.0s"].map(String::from).into();
        let job = Status { job: Some(JobView { game: first, seconds: 41.0, log: log.clone(), fraction: 0.37, cancelling: false }), ..full.clone() };
        let shots = [
            ("1-home-empty", empty.clone(), Page::Home),
            ("2-game-empty", empty.clone(), Page::Game(0)),
            ("3-home", full.clone(), Page::Home),
            ("4-game", full.clone(), Page::Game(0)),
            ("5-input", full.clone(), Page::Input(0, 0)),
            ("6-most-inputs", full.clone(), Page::Game(most)),
            ("7-one-input", empty, Page::Game(games.iter().position(|g| g.inputs.len() == 1).unwrap())),
            ("8-main-game", full.clone(), Page::MainGame),
            ("21-paks", full.clone(), Page::Paks),
            ("9-converting", job, Page::Home),
            ("10-space", Status { pending: Some(Pending { game: first, needed: 2_700_000_000, free: 1_100_000_000 }), ..full.clone() }, Page::Home),
            ("11-done", Status { outcome: Some(outcome(first, Ok(()), log.clone())), ..full.clone() }, Page::Home),
            ("12-failed", Status { outcome: Some(outcome(first, Err((false, "this is another game's disc".into())), log)), ..full.clone() }, Page::Home),
        ];
        // the package manager: what it says of each, from a list of its own
        let release = |v: &str, sum: &str| Release {
            version: v.into(),
            api: kumite_builders::API,
            sha256: sum.repeat(8),
            size: 3_200_000,
            games: vec!["Some Fighter".into(), "Some Fighter 2".into()],
            url: String::new(),
            web: String::new(),
        };
        let package = |id: &str, releases| Package { id: id.into(), releases };
        let mut store = full.clone();
        store.builders = ["alpha", "beta", "delta"].map(|id| PakView { name: builder_name(id), size: 3_200_000, ..pak(id, "0.1.0") }).into();
        store.store.packages = ["alpha", "beta", "delta", "gamma", "omega"].map(|id| package(id, vec![release("0.2.0", "5e1f00d9"), release("0.1.0", "a3b1c2d4")])).into();
        store.store.packages[0].releases.remove(0);
        store.store.settings.pinned.insert("delta".into());
        store.store.getting = Some(("omega".into(), 0.45));
        let mut first_start = status();
        first_start.games.clear();
        first_start.store.packages = store.store.packages.clone();
        let mut many = store.clone();
        many.store.packages.extend((0..500).map(|k| package(&format!("fighter_{k:03}"), vec![release("1.0.0", "5e1f00d9")])));
        let shots = shots
            .into_iter()
            .chain([
                ("18-first-start", first_start, Page::Home),
                ("19-many-builders", many, Page::Builders),
                ("13-builders", store.clone(), Page::Builders),
                ("14-builder", store.clone(), Page::Builder(1, false)),
                ("14-builder-downloading", store.clone(), Page::Builder(4, false)),
                ("15-versions", store.clone(), Page::Versions(1)),
                ("16-hash", store.clone(), Page::Hash),
                ("20-index", store.clone(), Page::Index),
                (
                    "17-builders-offline",
                    Status { store: crate::packages::View { error: Some("the list of pak builders could not be read: no connection".into()), ..Default::default() }, ..status() },
                    Page::Builders,
                ),
            ])
            .collect::<Vec<_>>();
        for (w, h, tag) in [(1280u32, 720u32, ""), (800, 360, "-phone"), (360, 800, "-upright")] {
            let mut r = kumite_render::Renderer::headless(w, h).unwrap();
            for (name, st, page) in &shots {
                let mut st = st.clone();
                st.can.folders = !tag.is_empty();
                let mut s = Screen::new();
                s.page = *page;
                if !tag.is_empty() {
                    s.device = Device::Touch;
                }
                s.hash = "a3b1c2d4a3b1".into();
                s.address = kumite_builders::packages::INDEX.into();
                let mut egui = crate::debug::EguiLayer::new(r.device(), r.overlay_format(), None);
                for _ in 0..2 {
                    let mut frame = egui.run(None, [w, h], |ctx| {
                        s.frame(ctx, &st);
                    });
                    r.render_with(&camera(), &[], &[], &[], None, &[], Some(&mut frame)).unwrap();
                }
                crate::write_png(&dir.join(format!("{name}{tag}.png")), &r.capture().unwrap()).unwrap();
            }
            for (k, (name, t, opacity)) in [("Old Fighter", 0.3, 1.), ("Old Fighter 2: The Tournament", 3., 1.), ("Old Fighter", 2., 0.5)].into_iter().enumerate() {
                let mut egui = crate::debug::EguiLayer::new(r.device(), r.overlay_format(), None);
                let mut frame = egui.run(None, [w, h], |ctx| loading(ctx, name, "Preparing the game", t, opacity));
                r.render_flat(&mut frame).unwrap();
                crate::write_png(&dir.join(format!("21-loading-{k}{tag}.png")), &r.capture().unwrap()).unwrap();
            }
        }
    }
}
