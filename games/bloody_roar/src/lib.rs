//! Bloody Roar, Bloody Roar II and Bloody Roar 3 as game paks: menus, modes, replays, network play and the picture. The
//! rules are `kumite_game::bloody_roar`'s; one logic runs all three, by the pak's id.
#![allow(clippy::needless_range_loop, clippy::too_many_arguments, clippy::type_complexity, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// (linked into the engine for Cross-fight, which uses a part; only a pak plays the game)
#![cfg_attr(not(all(target_os = "wasi", feature = "game")), allow(dead_code))]

#[cfg(not(feature = "native"))]
mod app;
// (only the menus use it)
#[cfg(feature = "native")]
use kumite_settings as _;
// (a game in a web page meets others through its pak's engine)
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub mod net;
pub mod present;
pub use kumite_audio::console as audio;
pub use kumite_game::bloody_roar::*;
/// The renderer: the engine's own for Cross-fight, else the pak's calls to it.
#[cfg(feature = "native")]
pub use kumite_render::console as render;
#[cfg(not(feature = "native"))]
pub mod render {
    pub use kumite_assets::console::output::psx_quad::PsxQuad;
    pub use kumite_sdk::console as lightmapped;
    pub use kumite_sdk::console as ps2;
    pub use kumite_sdk::console::*;
}
