//! The engine's environment switches by name: `var("SAVE_DIR")` reads `OKB_SAVE_DIR`.
//!
//! State: none

use std::ffi::OsString;

/// The prefix of the engine's switches.
pub const PREFIX: &str = "OKB_";

/// Switch `name` (without its prefix): `OKB_<name>`.
pub fn var(switch: &str) -> Result<String, std::env::VarError> {
    std::env::var(name(switch))
}

/// Switch `name` as an `OsString`: `OKB_<name>`.
pub fn var_os(switch: &str) -> Option<OsString> {
    std::env::var_os(name(switch))
}

/// The full name of switch `name`, for readers that derive more names from it (`<name>_LOG`, `<name>_DUMP`).
pub fn name(name: &str) -> String {
    format!("{PREFIX}{name}")
}
