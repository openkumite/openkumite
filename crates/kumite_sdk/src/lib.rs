//! What a game pak's logic is written with. A game implements [`Game`] and names it in [`game!`]; it is built for
//! `wasm32-wasip1` as a `cdylib` and put in its pak as `logic.wasm`.
//!
//! The engine runs [`Game::tick`] 60 times a second and [`Game::draw`] once a picture. Everything a game can do
//! outside its own memory is a [`Call`]: there is no other way to files, the network, the clock or random numbers.
//! The same input must give the same game on every computer, so a game keeps its own random seed.

use serde::{Deserialize, Serialize};

#[cfg(feature = "console")]
pub mod console;
#[cfg(feature = "egui")]
pub mod egui;
pub mod gpu;
pub mod net;
pub mod scene;
#[cfg(feature = "ui")]
pub mod ui;
pub mod versus;

/// The version of the calls. New calls may be added to a version; a changed one needs a new version.
pub const API: u32 = 1;

pub mod button {
    //! A pad's held buttons ([`super::Input::pads`]).
    pub const ATTACKS: [u16; 4] = [1, 2, 4, 8];
    pub const UP: u16 = 1 << 4;
    pub const DOWN: u16 = 1 << 5;
    pub const LEFT: u16 = 1 << 6;
    pub const RIGHT: u16 = 1 << 7;
    pub const START: u16 = 1 << 8;
    pub const TAG: u16 = 1 << 9;
    pub const TARGET: u16 = 1 << 10;
    /// L1, L2, R1, R2, those the player gave nothing else to do.
    pub const SHOULDERS: [u16; 4] = [1 << 11, 1 << 12, 1 << 13, 1 << 14];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Button(u8),
    Start,
    Back,
}

/// What the players did since the last tick.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Input {
    /// Each player's held buttons ([`button`]), a press shorter than a tick included.
    pub pads: [u16; 4],
    /// Menu presses in order: the player and the key.
    pub keys: Vec<(u8, Key)>,
    /// Typed characters (`\u{8}`: backspace), only while the game asked for them ([`typing`]).
    pub text: String,
    /// The window lost the players' attention: a game should pause.
    pub blurred: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Which height of a line its place names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Row {
    Middle,
    Top,
    Bottom,
}

/// A part of the picture, drawn in order. Positions are in points, colors are RGBA.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Draw {
    Rect {
        at: [f32; 4],
        round: f32,
        color: [u8; 4],
    },
    /// `from`: the part of the texture, 0 to 1.
    Image {
        texture: u32,
        at: [f32; 4],
        from: [f32; 4],
        tint: [u8; 4],
    },
    /// `at` is the line's left, center or right, at the height `row` names.
    Text {
        text: String,
        at: [f32; 2],
        size: f32,
        align: Align,
        row: Row,
        mono: bool,
        color: [u8; 4],
    },
    /// Lines no wider than `width`, their block's middle at `at`.
    Paragraph {
        text: String,
        at: [f32; 2],
        size: f32,
        width: f32,
        color: [u8; 4],
    },
    /// A rectangle's outline, inside its edges.
    Frame {
        at: [f32; 4],
        round: f32,
        width: f32,
        color: [u8; 4],
    },
    /// A whole picture of [`Call::Mixed`].
    Mixed {
        picture: u32,
        at: [f32; 4],
        mix: Mix,
    },
    /// The same as `Image`, its light added to what is below.
    Light {
        texture: u32,
        at: [f32; 4],
        from: [f32; 4],
        tint: [u8; 3],
    },
    /// A texture between four corners: `from`'s left top, right top, right bottom, left bottom. `tint` is
    /// premultiplied: with no alpha the picture's light is added.
    Quad {
        texture: u32,
        corners: [[f32; 2]; 4],
        from: [f32; 4],
        tint: [u8; 4],
    },
    /// Its corners in order, bulging everywhere.
    Polygon {
        corners: Vec<[f32; 2]>,
        color: [u8; 4],
    },
    Line {
        ends: [[f32; 2]; 2],
        width: f32,
        color: [u8; 4],
    },
    /// What follows shows only here; None: everywhere again.
    Clip(Option<[f32; 4]>),
    /// Triangles over a texture of [`Call::Sheet`]. A vertex is its place and its place in the texture (0 to 1), four
    /// f32, and its premultiplied color, four bytes; an index is a u32.
    Mesh {
        sheet: u64,
        #[serde(with = "whole")]
        vertices: Vec<u8>,
        #[serde(with = "whole")]
        indices: Vec<u8>,
    },
    /// What came before is behind the 3D models, the rest over them.
    Behind,
}

/// How a [`Call::Sheet`] is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SheetLook {
    /// Smooth where it is drawn larger, and where smaller.
    pub smooth: [bool; 2],
    pub wrap: Wrap,
}

/// What is outside a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wrap {
    Clamp,
    Repeat,
    Mirror,
}

/// What the player chose in the launcher for every game.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preferences {
    /// Offer everything a game would have the player earn.
    pub unlock_all: bool,
    /// The server that online rooms meet at.
    pub server: String,
    /// The controls are drawn on the screen: leave them room.
    pub touch: bool,
    /// [`Call::Film`] makes videos here.
    pub films: bool,
}

/// How an online room stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Room {
    Waiting {
        connected: u8,
    },
    /// Everybody is in. `setup` is the host's.
    Playing {
        seat: u8,
        setup: String,
    },
    Failed(String),
}

/// Bytes as one block, not one by one: the same encoding, much sooner.
fn block<S: serde::Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_bytes(bytes)
}

/// [`block`] for bytes of its own.
mod whole {
    use serde::{de, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(bytes)
    }
    pub fn deserialize<'d, D: Deserializer<'d>>(d: D) -> Result<Vec<u8>, D::Error> {
        struct Bytes;
        impl de::Visitor<'_> for Bytes {
            type Value = Vec<u8>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("bytes")
            }
            fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Vec<u8>, E> {
                Ok(v.to_vec())
            }
        }
        d.deserialize_bytes(Bytes)
    }
}

/// (a call is known by its place here: once paks are out, new ones go at the end)
#[allow(clippy::large_enum_variant)] // (each lives only while it is encoded)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Call<'a> {
    Log(&'a str),
    /// Reply: [`Input`].
    Input,
    /// Characters go to [`Input::text`] and not to the pads.
    Typing(bool),
    /// Whether two people share the keyboard. Else both its halves move player 1, as at the start.
    ShareKeyboard(bool),
    /// The keys held now do nothing until they are pressed again: a menu took them, and what follows must not.
    ReleaseKeys,
    /// Reply: the size, u64.
    FileSize(&'a str),
    FileRead {
        path: &'a str,
        from: u64,
        len: u32,
    },
    /// The game's own saved file of this name. Reply: what was saved.
    SaveRead(&'a str),
    SaveWrite {
        name: &'a str,
        #[serde(serialize_with = "block")]
        data: &'a [u8],
    },
    /// Make or replace a texture. An empty size removes it.
    Texture {
        id: u32,
        size: [u32; 2],
        smooth: bool,
        #[serde(serialize_with = "block")]
        rgba: &'a [u8],
    },
    /// The whole picture.
    Draw(Vec<Draw>),
    /// Interleaved stereo at 48 kHz, 16 bits, little-endian.
    Sound(#[serde(serialize_with = "block")] &'a [u8]),
    RoomOpen {
        host: bool,
        code: &'a str,
        server: Option<&'a str>,
        players: u8,
        setup: &'a str,
    },
    /// Reply: [`Room`].
    RoomState,
    /// Send this player's pad and the hash of the state, take the next frame. Reply: `Option<[u16; 4]>`, none while
    /// a player's input is still on its way.
    RoomAdvance {
        pad: u16,
        hash: u32,
    },
    RoomLeave,
    /// Back to the launcher, which shows the text (empty: none).
    Exit(&'a str),
    /// Reply: [`Preferences`].
    Preferences,
    /// What followed the pak on the command line. Reply: `Vec<String>`.
    Args,
    /// Reply: the line's width in points.
    TextWidth {
        text: &'a str,
        size: f32,
    },
    /// Make or replace a mesh's texture. An empty size removes it.
    Material {
        id: u32,
        size: [u32; 2],
        filter: scene::Filter,
        #[serde(serialize_with = "block")]
        rgba: &'a [u8],
    },
    /// Make or replace a mesh of [`scene::Vertex`] and u32 indices, their bytes. No indices: remove it.
    Mesh {
        id: u32,
        material: u32,
        surface: scene::Surface,
        /// It will be moved often ([`Call::MeshMove`]).
        moves: bool,
        #[serde(serialize_with = "block")]
        vertices: &'a [u8],
        #[serde(serialize_with = "block")]
        indices: &'a [u8],
    },
    /// All of a mesh's vertices anew.
    MeshMove {
        id: u32,
        #[serde(serialize_with = "block")]
        vertices: &'a [u8],
    },
    /// What the camera sees, under the picture ([`Call::Draw`]). It stays until the next one.
    Scene(Option<scene::Scene>),
    /// Interleaved stereo, 16 bits, little-endian, in place of the music that plays. Empty: silence. `loop_at`: the
    /// frame it goes back to at its end, none: it plays once.
    Music {
        rate: u32,
        loop_at: Option<u32>,
        gain: f32,
        #[serde(serialize_with = "block")]
        samples: &'a [u8],
    },
    /// The music is quieter from now on, or not.
    Duck(bool),
    /// As [`Call::Sound`], in place of what this voice still says. Empty: only stop it.
    Voice {
        voice: u8,
        #[serde(serialize_with = "block")]
        samples: &'a [u8],
    },
    /// Two players' match as the command line asks for it: online, recorded, played back. `key`: what both must have
    /// chosen the same. Reply: [`versus::Kind`], or that it cannot be, and why.
    VersusOpen {
        key: &'a str,
    },
    /// The next thing to do in this tick ([`versus::Step`]). `pads`: the players' own, with the first question of a
    /// tick; `hash`: the state's, after a [`versus::Step::Save`].
    VersusNext {
        pads: Option<[u16; 2]>,
        hash: Option<u64>,
    },
    /// Reply: [`versus::Status`].
    VersusStatus,
    VersusClose,
    /// Play a sound file of the pak.
    SoundFile(SoundFile<'a>),
    /// Play a file of the pak in place of the music that plays; the one that plays goes on. [`Call::Music`] with no
    /// samples stops it.
    MusicFile(MusicFile<'a>),
    /// Make or replace a picture for [`Draw::Mixed`]. An empty size removes it.
    Mixed {
        id: u32,
        size: [u32; 2],
        #[serde(serialize_with = "block")]
        rgba: &'a [u8],
    },
    /// The renderer itself ([`gpu`]).
    Gpu(gpu::Op<'a>),
    /// Make or replace a texture of [`Draw::Mesh`], or its part from `at` on. An empty size removes it. `rgba` is
    /// premultiplied.
    Sheet {
        id: u64,
        at: Option<[u32; 2]>,
        size: [u32; 2],
        look: SheetLook,
        #[serde(serialize_with = "block")]
        rgba: &'a [u8],
    },
    /// Reply: how many pixels a point has, f32.
    Scale,
    /// Reply: [`Devices`], what they did since the last time. A game that asks reads the keyboard itself: from then on
    /// the engine makes neither menu presses nor pads of its keys.
    Devices,
    /// Every game's controls and graphics, and what the display can show. Reply: JSON (`kumite_settings::Settings`).
    Settings,
    /// The player changed them in the game: the same JSON, `display` aside.
    SettingsWrite(&'a str),
    /// Reply: seconds since 1970, u64. Nothing that players must compute alike may depend on it.
    Now,
    /// How loud the music and the effects are, both speakers alike, and what [`Call::Duck`] brings the music down to
    /// over how many ticks.
    Levels {
        music: f32,
        effects: f32,
        mono: bool,
        pause: (f32, u32),
    },
    /// Reply: the pak's id: one logic can be several games'.
    Id,
    /// Reply: a u64 nobody can guess, for what [`Call::Now`] may be used for.
    Random,
    /// Reply: the names of the game's saved files, `Vec<String>`.
    Saves,
    SaveRemove(&'a str),
    /// A pad's two motors, 0 to 1, until the next one.
    Rumble {
        player: u8,
        heavy: f32,
        light: f32,
    },
    /// The sound off or on again. Reply: whether it is off.
    Mute,
    /// The player chooses where a copy of this file goes. Reply: `Result<Option<String>, String>`, where (none: they
    /// changed their mind).
    ShareFile {
        name: &'a str,
        kind: &'a str,
        ext: &'a str,
        #[serde(serialize_with = "block")]
        data: &'a [u8],
    },
    /// The player picks files, which come as [`Event::File`].
    ChooseFiles {
        kind: &'a str,
        ext: &'a str,
    },
    /// Make a video: the game runs once more beside this one with `args`, `frames` ticks long or until it exits. The
    /// engine asks where it goes and shows how far it is.
    Film {
        name: &'a str,
        size: [u32; 2],
        frames: u64,
        args: Vec<&'a str>,
    },
    /// Players' computers joined for the game's own messages. Reply: `Result<u64, String>`, a
    /// number no other computer drew.
    NetOpen(net::Meet<'a>),
    /// To one of them ([`net::Event::Joined`]). `sure`: it arrives, and in order; else it may be lost.
    NetSend {
        peer: u32,
        sure: bool,
        #[serde(serialize_with = "block")]
        data: &'a [u8],
    },
    /// Reply: `Vec<net::Event>`, in order.
    NetTake,
    NetClose,
    /// The console renderer (`console`): one of its calls, encoded by itself.
    Console(#[serde(serialize_with = "block")] &'a [u8]),
    /// What the on-screen pad has in this game, instead of what it had: the places not named are as on a plain pad, whose
    /// two spare corners are empty.
    TouchPad(Vec<TouchButton>),
    /// The game's own mix goes on: interleaved stereo, 16 bits, little-endian, at the rate of the reply. Reply:
    /// [`Stream`]. The first one is empty.
    Stream(#[serde(serialize_with = "block")] &'a [u8]),
    /// The game's own menu takes the fingers ([`Event::Finger`]): the on-screen pad rests, or is back.
    TouchMenu(bool),
    /// From now on the 2D is drawn together with the world's copy to the window, which a phone does faster. The edges of
    /// what is seen through may be rounded otherwise, by one of 255. (an engine from before it does nothing)
    OnePass,
}

/// A button of the on-screen pad ([`Call::TouchPad`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TouchButton {
    pub place: TouchPlace,
    /// Empty: the pad's own sign.
    pub label: String,
    /// What it holds, a bit each: `kumite_settings::controls::PadButton` in order.
    pub buttons: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TouchPlace {
    /// Triangle.
    Top,
    /// Square.
    Left,
    /// Circle.
    Right,
    /// Cross.
    Bottom,
    /// Square and triangle.
    TopLeft,
    /// Cross and circle.
    BottomRight,
    /// Empty on a plain pad.
    TopRight,
    /// Empty on a plain pad.
    BottomLeft,
}

/// The game's own mix ([`Call::Stream`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stream {
    /// Frames a second.
    pub rate: u32,
    /// How many frames to send next, once a tick.
    pub wanted: u32,
}

/// What the keyboard, the mouse and the pads did ([`Call::Devices`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Devices {
    /// In order.
    pub events: Vec<Event>,
    /// Each player's pad. None: they have none.
    pub pads: [Option<PadState>; 4],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadState {
    /// [`button`]'s bits, as the player set the pad up; a press shorter than a tick included.
    pub pad: u16,
    /// The buttons down now, a bit each: `kumite_settings::controls::PadButton` in order.
    pub held: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    /// `key`: its number in `kumite_settings::KeyCode`.
    Key {
        key: u32,
        down: bool,
        repeat: bool,
    },
    /// What the key pressed just before types.
    Text(String),
    /// A pad's button pressed: its number in `kumite_settings::controls::PadButton`.
    Button {
        player: u8,
        button: u8,
    },
    /// The mouse or a finger, in points.
    Pointer([f32; 2]),
    PointerButton {
        at: [f32; 2],
        right: bool,
        down: bool,
    },
    /// The mouse left the window, the finger the screen.
    PointerGone,
    /// In points: right, down.
    Wheel([f32; 2]),
    /// A file the player picked or dropped on the window.
    File {
        name: String,
        #[serde(with = "whole")]
        data: Vec<u8>,
    },
    /// The window lost the players' attention: nothing is held any more.
    Blurred,
    /// One of several fingers, by its number. What it does as the pointer follows.
    Finger {
        id: u64,
        at: [f32; 2],
        touch: Touch,
    },
    /// The player changed the engine's settings while the game waited: [`Call::Settings`] has them.
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Touch {
    Down,
    Move,
    Up,
    /// Taken away by the system: it chose nothing.
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SoundFile<'a> {
    pub path: &'a str,
    pub volume: f32,
    /// 1: its own rate; its pitch goes with it.
    pub speed: f32,
    /// In place of what this voice still plays. With an empty path: only stop it.
    pub voice: Option<u8>,
    /// It goes on from here (seconds) until its voice stops.
    pub loop_at: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MusicFile<'a> {
    pub path: &'a str,
    pub gain: f32,
    pub looped: bool,
    /// Where it starts and where it goes back to (seconds).
    pub start: f64,
    pub loop_at: f64,
}

/// How a picture is mixed with what is behind it, where covering it is not enough.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Mix {
    /// Taken off it, this much of it.
    Subtract(f32),
    /// At twice its alpha: past the whole, what is behind it shows inverted.
    Double,
}

pub trait Game: Sized {
    fn new() -> Self;
    fn tick(&mut self, input: &Input);
    /// Draw with [`draw`]. `size`: the window, in points.
    fn draw(&mut self, size: [f32; 2]);
}

/// Export a [`Game`] to the engine.
#[macro_export]
macro_rules! game {
    ($game:ty) => {
        thread_local! {
            static GAME: ::core::cell::RefCell<Option<$game>> = const { ::core::cell::RefCell::new(None) };
        }
        #[no_mangle]
        pub extern "C" fn kumite_api() -> u32 {
            $crate::API
        }
        #[no_mangle]
        pub extern "C" fn kumite_start() {
            $crate::log_panics();
            let game = <$game as $crate::Game>::new();
            GAME.with(|g| *g.borrow_mut() = Some(game));
        }
        #[no_mangle]
        pub extern "C" fn kumite_tick() {
            let input = $crate::input();
            GAME.with(|g| {
                if let Some(g) = &mut *g.borrow_mut() {
                    $crate::Game::tick(g, &input)
                }
            });
        }
        #[no_mangle]
        pub extern "C" fn kumite_draw(width: f32, height: f32) {
            GAME.with(|g| {
                if let Some(g) = &mut *g.borrow_mut() {
                    $crate::Game::draw(g, [width, height])
                }
            });
        }
    };
}

#[cfg(target_os = "wasi")]
mod host {
    #[link(wasm_import_module = "kumite")]
    extern "C" {
        /// Run the encoded [`super::Call`]. The reply's length, below 0: it failed.
        fn call(ptr: *const u8, len: usize) -> i32;
        /// Copy the last call's reply.
        fn reply(ptr: *mut u8);
    }
    pub fn run(bytes: &[u8]) -> Option<Vec<u8>> {
        // SAFETY: the engine reads `bytes` only during the call
        let n = usize::try_from(unsafe { call(bytes.as_ptr(), bytes.len()) }).ok()?;
        let mut out = vec![0; n];
        if n > 0 {
            // SAFETY: the engine writes exactly the length it just returned
            unsafe { reply(out.as_mut_ptr()) };
        }
        Some(out)
    }
}

#[cfg(not(target_os = "wasi"))]
mod host {
    //! The game's code running natively (its tests): the calls go to a function of the thread's.
    pub type Handler = Box<dyn FnMut(super::Call) -> Option<Vec<u8>>>;
    thread_local! {
        pub static HANDLER: std::cell::RefCell<Option<Handler>> = const { std::cell::RefCell::new(None) };
    }
    pub fn run(bytes: &[u8]) -> Option<Vec<u8>> {
        let call = postcard::from_bytes(bytes).ok()?;
        HANDLER.with(|h| h.borrow_mut().as_mut().and_then(|h| h(call)))
    }
}

/// Take this thread's calls when the game's code runs outside the engine.
#[cfg(not(target_os = "wasi"))]
pub fn set_handler(handler: impl FnMut(Call) -> Option<Vec<u8>> + 'static) {
    host::HANDLER.with(|h| *h.borrow_mut() = Some(Box::new(handler)));
}

/// None: the engine refused it.
pub fn call(call: &Call) -> Option<Vec<u8>> {
    host::run(&postcard::to_allocvec(call).ok()?)
}

fn ask<T: for<'a> Deserialize<'a>>(what: &Call) -> Option<T> {
    postcard::from_bytes(&call(what)?).ok()
}

pub fn log(text: &str) {
    call(&Call::Log(text));
}

#[doc(hidden)]
pub fn log_panics() {
    #[cfg(target_os = "wasi")]
    std::panic::set_hook(Box::new(|info| log(&info.to_string())));
}

#[doc(hidden)]
pub fn input() -> Input {
    ask(&Call::Input).unwrap_or_default()
}

pub fn typing(on: bool) {
    call(&Call::Typing(on));
}

pub fn share_keyboard(on: bool) {
    call(&Call::ShareKeyboard(on));
}

pub fn release_keys() {
    call(&Call::ReleaseKeys);
}

pub fn file_size(path: &str) -> Option<u64> {
    ask(&Call::FileSize(path))
}

/// A whole file of the pak.
pub fn file(path: &str) -> Option<Vec<u8>> {
    call(&Call::FileRead { path, from: 0, len: u32::try_from(file_size(path)?).ok()? })
}

pub fn file_part(path: &str, from: u64, len: u32) -> Option<Vec<u8>> {
    call(&Call::FileRead { path, from, len })
}

pub fn saved(name: &str) -> Option<Vec<u8>> {
    call(&Call::SaveRead(name))
}

pub fn save(name: &str, data: &[u8]) -> bool {
    call(&Call::SaveWrite { name, data }).is_some()
}

pub fn texture(id: u32, size: [u32; 2], smooth: bool, rgba: &[u8]) -> bool {
    call(&Call::Texture { id, size, smooth, rgba }).is_some()
}

pub fn draw(picture: Vec<Draw>) {
    call(&Call::Draw(picture));
}

fn pcm(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|s| ((s.clamp(-1., 1.) * 32767.) as i16).to_le_bytes()).collect()
}

/// Play interleaved stereo, 48 kHz.
pub fn sound(samples: &[f32]) {
    call(&Call::Sound(&pcm(samples)));
}

/// As [`sound`], in place of what this voice still says. Empty: only stop it.
pub fn voice(voice: u8, samples: &[f32]) {
    call(&Call::Voice { voice, samples: &pcm(samples) });
}

/// Interleaved stereo in place of the music that plays; `loop_at`: the frame it goes back to at its end.
pub fn music(rate: u32, loop_at: Option<u32>, gain: f32, samples: &[i16]) {
    let samples: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    call(&Call::Music { rate, loop_at, gain, samples: &samples });
}

/// The game's own mix goes on by these, as many as the last reply wanted (none before the first).
pub fn stream(samples: &[f32]) -> Stream {
    let samples: Vec<u8> = samples.iter().flat_map(|s| ((s * 32768.) as i16).to_le_bytes()).collect();
    ask(&Call::Stream(&samples)).unwrap_or(Stream { rate: 48_000, wanted: 800 })
}

pub fn sound_file(sound: SoundFile) {
    call(&Call::SoundFile(sound));
}

/// None: silence.
pub fn music_file(music: Option<MusicFile>) {
    match music {
        Some(m) => call(&Call::MusicFile(m)),
        None => call(&Call::Music { rate: 48_000, loop_at: None, gain: 1., samples: &[] }),
    };
}

pub fn mixed(id: u32, size: [u32; 2], rgba: &[u8]) -> bool {
    call(&Call::Mixed { id, size, rgba }).is_some()
}

pub fn duck(on: bool) {
    call(&Call::Duck(on));
}

/// How many pixels a point has.
pub fn scale() -> f32 {
    ask(&Call::Scale).unwrap_or(1.)
}

/// [`Call::Devices`]
pub fn devices() -> Devices {
    ask(&Call::Devices).unwrap_or_default()
}

/// [`Call::Settings`]
pub fn settings() -> String {
    call(&Call::Settings).and_then(|b| String::from_utf8(b).ok()).unwrap_or_default()
}
/// [`Call::SettingsWrite`]
pub fn set_settings(json: &str) {
    call(&Call::SettingsWrite(json));
}

/// [`Call::Now`]
pub fn now() -> u64 {
    ask(&Call::Now).unwrap_or(0)
}

/// [`Call::Levels`]
pub fn levels(music: f32, effects: f32, mono: bool, pause: (f32, u32)) {
    call(&Call::Levels { music, effects, mono, pause });
}

/// [`Call::Id`]
pub fn id() -> String {
    ask(&Call::Id).unwrap_or_default()
}

/// [`Call::OnePass`]
pub fn one_pass() {
    call(&Call::OnePass);
}

/// [`Call::Random`]
pub fn random() -> u64 {
    ask(&Call::Random).unwrap_or(1)
}

/// The names of what was saved with [`save`].
pub fn saves() -> Vec<String> {
    ask(&Call::Saves).unwrap_or_default()
}
pub fn remove_save(name: &str) {
    call(&Call::SaveRemove(name));
}

/// [`Call::Rumble`]
pub fn rumble(player: u8, heavy: f32, light: f32) {
    call(&Call::Rumble { player, heavy, light });
}

/// [`Call::TouchMenu`]
pub fn touch_menu(on: bool) {
    call(&Call::TouchMenu(on));
}

/// [`Call::TouchPad`]
pub fn touch_pad(buttons: Vec<TouchButton>) {
    call(&Call::TouchPad(buttons));
}

/// [`Call::Mute`]
pub fn mute() -> bool {
    ask(&Call::Mute).unwrap_or(false)
}

/// [`Call::ShareFile`]
pub fn share_file(name: &str, kind: &str, ext: &str, data: &[u8]) -> Result<Option<String>, String> {
    ask(&Call::ShareFile { name, kind, ext, data }).unwrap_or_else(|| Err("not possible here".into()))
}
/// [`Call::ChooseFiles`]
pub fn choose_files(kind: &str, ext: &str) {
    call(&Call::ChooseFiles { kind, ext });
}

/// [`Call::Film`]. False: this computer makes none.
pub fn film(name: &str, size: [u32; 2], frames: u64, args: Vec<&str>) -> bool {
    call(&Call::Film { name, size, frames, args }).is_some()
}

pub fn args() -> Vec<String> {
    ask(&Call::Args).unwrap_or_default()
}

pub fn text_width(text: &str, size: f32) -> f32 {
    ask(&Call::TextWidth { text, size }).unwrap_or_default()
}

pub fn room_open(host: bool, code: &str, server: Option<&str>, players: u8, setup: &str) -> bool {
    call(&Call::RoomOpen { host, code, server, players, setup }).is_some()
}

pub fn room() -> Room {
    ask(&Call::RoomState).unwrap_or_else(|| Room::Failed("No room".into()))
}

pub fn room_advance(pad: u16, hash: u32) -> Option<[u16; 4]> {
    ask::<Option<[u16; 4]>>(&Call::RoomAdvance { pad, hash }).flatten()
}

pub fn room_leave() {
    call(&Call::RoomLeave);
}

/// `message`: why, for the player. Empty: they asked for it.
pub fn exit(message: &str) {
    call(&Call::Exit(message));
}

pub fn preferences() -> Preferences {
    ask(&Call::Preferences).unwrap_or_default()
}
