//! What a player sets for every game: the controls and the graphics.

pub mod controls;
pub mod graphics;
#[cfg(any(test, not(feature = "engine")))]
mod keys;
#[cfg(not(feature = "engine"))]
pub use keys::KeyCode;
#[cfg(feature = "engine")]
pub use winit::keyboard::KeyCode;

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
            let ours: super::keys::KeyCode = postcard::from_bytes(&postcard::to_allocvec(&k).unwrap()).unwrap_or_else(|e| panic!("key {k}: {e}"));
            let theirs: super::KeyCode = postcard::from_bytes(&postcard::to_allocvec(&k).unwrap()).unwrap();
            assert_eq!(serde_json::to_string(&ours).unwrap(), serde_json::to_string(&theirs).unwrap());
        }
        assert_eq!(last, super::KeyCode::F35 as u32);
    }
}
