//! What a game pak's logic is written with. A game implements [`Game`] and names it in [`game!`]; it is built for
//! `wasm32-wasip1` as a `cdylib` and put in its pak as `logic.wasm`.
//!
//! The engine runs [`Game::tick`] 60 times a second and [`Game::draw`] once a picture. Everything a game can do
//! outside its own memory is a [`Call`]: there is no other way to files, the network, the clock or random numbers.
//! The same input must give the same game on every computer, so a game keeps its own random seed.

use serde::{Deserialize, Serialize};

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
    /// `at` is the line's left, center or right, at its middle height, or at its top.
    Text {
        text: String,
        at: [f32; 2],
        size: f32,
        align: Align,
        top: bool,
        mono: bool,
        color: [u8; 4],
    },
}

/// What the player chose in the launcher for every game.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preferences {
    /// Offer everything a game would have the player earn.
    pub unlock_all: bool,
    /// The server that online rooms meet at.
    pub server: String,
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

/// (a call is known by its place here: once paks are out, new ones go at the end)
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
        data: &'a [u8],
    },
    /// Make or replace a texture. An empty size removes it.
    Texture {
        id: u32,
        size: [u32; 2],
        smooth: bool,
        rgba: &'a [u8],
    },
    /// The whole picture.
    Draw(Vec<Draw>),
    /// Interleaved stereo at 48 kHz, 16 bits, little-endian.
    Sound(&'a [u8]),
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

#[cfg(target_arch = "wasm32")]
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

#[cfg(not(target_arch = "wasm32"))]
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
#[cfg(not(target_arch = "wasm32"))]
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
    #[cfg(target_arch = "wasm32")]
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

/// Play interleaved stereo, 48 kHz.
pub fn sound(samples: &[f32]) {
    let bytes: Vec<u8> = samples.iter().flat_map(|s| ((s.clamp(-1., 1.) * 32767.) as i16).to_le_bytes()).collect();
    call(&Call::Sound(&bytes));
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
