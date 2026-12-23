//! The clocks: wall time, a monotonic timer, the clock seed.
//!
//! Engine addition.
//!
//! The clocks (engine addition): wall time, a monotonic high-resolution timer, the clock seed. Re-exported at the
//! crate root (`crate::console::now`, `crate::console::perf_now`, `crate::console::clock_seed`).

/// The time and a seed as a game pak's engine gives them: the pak's own clock only counts its ticks.
static SOURCE: std::sync::OnceLock<(fn() -> f64, fn() -> u64)> = std::sync::OnceLock::new();

/// From now on `now` and `clock_seed` are these (a game pak; set once, at its start).
pub fn set_source(now: fn() -> f64, seed: fn() -> u64) {
    let _ = SOURCE.set((now, seed));
}

/// A seed from the clock (the front end's ladder shuffle; `SessionStart::seed`, built by the app).
pub fn clock_seed() -> u64 {
    if let Some((_, seed)) = SOURCE.get() {
        return seed();
    }
    (now() * 1000.0) as u64
}

/// A monotonic high-resolution clock in seconds for the performance overlay (engine addition): `Instant` on the
/// desktop, `performance.now()` in the browser.
pub fn perf_now() -> f64 {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        web_sys::window().and_then(|w| w.performance()).map_or(0.0, |p| p.now() / 1000.0)
    }
}

pub fn now() -> f64 {
    if let Some((now, _)) = SOURCE.get() {
        return now();
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64()
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        js_sys::Date::now() / 1000.0
    }
}
