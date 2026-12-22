//! What a player sets for every game: the controls and the graphics.

pub mod controls;
pub mod graphics;
#[cfg(any(test, not(feature = "engine")))]
mod keys;
#[cfg(not(feature = "engine"))]
pub use keys::KeyCode;
#[cfg(feature = "engine")]
pub use winit::keyboard::KeyCode;

use serde::{de::value, Deserialize, Serialize};

/// Both sets of settings, and what there is to choose from.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub controls: controls::Controls,
    pub graphics: graphics::Graphics,
    pub display: graphics::Display,
    /// The players reach this computer here (HOST:PORT), when that is known.
    pub address: Option<String>,
}

/// The one of `T`'s plain values with this number.
fn numbered<'a, T: Deserialize<'a>>(n: u32) -> Option<T> {
    T::deserialize(value::U32Deserializer::<value::Error>::new(n)).ok()
}
/// The key with this number (`key as u32`).
pub fn key_numbered(n: u32) -> Option<KeyCode> {
    numbered(n)
}

/// A menu key, from either player's controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    /// Buttons 1..4 (0..3): confirm, and the costume when picking a character.
    Button(usize),
    Start,
    Back,
}

#[cfg(all(test, feature = "engine"))]
mod tests {
    /// A pak's settings and the engine's are the same file: each key has one name and one place in both.
    #[test]
    fn a_paks_keys_are_the_engines() {
        let last = super::keys::KeyCode::F35 as u32;
        for k in 0..=last {
            let ours: super::keys::KeyCode = super::numbered(k).unwrap();
            let theirs = super::key_numbered(k).unwrap();
            assert_eq!((ours as u32, theirs as u32), (k, k));
            assert_eq!(serde_json::to_string(&ours).unwrap(), serde_json::to_string(&theirs).unwrap());
        }
        assert_eq!(last, super::KeyCode::F35 as u32);
    }
}
