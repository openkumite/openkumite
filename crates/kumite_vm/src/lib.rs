//! Runs a game pak's logic. The game is not trusted: it has its own memory and reaches the engine only through
//! [`Host::call`]. `kumite_sdk` is the other side of this.
//!
//! A game is built for WASI because Rust's library needs somewhere to go, but gets nothing from it: its clock is
//! the ticks it has played ([`clock`]), its random numbers are fixed (each computer online must play the same game) and
//! it has no files.

use anyhow::{ensure, Result};
use kumite_sdk::{Call, API};

#[cfg(not(target_arch = "wasm32"))]
#[path = "native.rs"]
mod imp;
#[cfg(target_arch = "wasm32")]
#[path = "web.rs"]
mod imp;
#[cfg(not(target_arch = "wasm32"))]
pub use imp::Code;

/// A game's clock after so many ticks, in nanoseconds: from an hour on, as code may ask what was a while ago.
fn clock(ticks: u64) -> u64 {
    3_600_000_000_000 + ticks * 1_000_000_000 / 60
}

/// What the engine does for a game.
pub trait Host: 'static {
    /// None: refused. The game goes on.
    fn call(&mut self, call: Call) -> Option<Vec<u8>>;
}

/// The most memory a game may take. A PS2 game's RAM is 32 MB, textures and sounds pass through.
const MAX_MEMORY: usize = 1 << 30;

/// WASI's error numbers.
const OK: i32 = 0;
const UNSUPPORTED: i32 = 52;
/// The game has no folders (another answer, and its library ends it at its first file).
const NO_FOLDER: i32 = 8;

/// The bytes at `ptr` of the game's memory.
fn range(ptr: i32, len: usize, memory: usize) -> Option<std::ops::Range<usize>> {
    let from = ptr as u32 as usize;
    let to = from.checked_add(len)?;
    (to <= memory).then_some(from..to)
}

/// Run an encoded call, keep its reply for `reply`.
fn dispatch<H: Host>(host: &mut H, bytes: &[u8], reply: &mut Vec<u8>) -> i32 {
    reply.clear();
    let Ok(call) = postcard::from_bytes(bytes) else {
        log::warn!("The game made an unknown call");
        return -1;
    };
    match host.call(call) {
        Some(r) => {
            *reply = r;
            i32::try_from(reply.len()).unwrap_or(-1)
        }
        None => -1,
    }
}

/// A running game.
pub struct Vm<H: Host>(imp::Vm<H>);

impl<H: Host> Vm<H> {
    /// Compile the game's `logic.wasm`. Its first code runs at [`Self::start`].
    pub async fn new(logic: &[u8], host: H) -> Result<Self> {
        Self::checked(imp::Vm::new(logic, host).await?)
    }
    /// The game of code compiled before.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn of(code: &Code, host: H) -> Result<Self> {
        Self::checked(imp::Vm::of(code, host)?)
    }
    #[allow(unused_mut)] // (the browser's needs none)
    fn checked(mut vm: imp::Vm<H>) -> Result<Self> {
        let api = vm.api()?;
        ensure!(api == API, "The game needs version {api} of the engine's calls, this OpenKumite has {API}");
        Ok(Self(vm))
    }
    pub fn start(&mut self) -> Result<()> {
        self.0.run("kumite_start", None)
    }
    /// One 60th of a second.
    pub fn tick(&mut self) -> Result<()> {
        self.0.ticked();
        self.0.run("kumite_tick", None)
    }
    pub fn draw(&mut self, size: [f32; 2]) -> Result<()> {
        self.0.run("kumite_draw", Some(size))
    }
    pub fn host<R>(&mut self, f: impl FnOnce(&mut H) -> R) -> R {
        self.0.host(f)
    }
}
