//! The players' gamepads as the engine reads them, their buttons set in KEY CONFIGURATION.
use crate::menu::Key;
use kumite_net::NetInput;
use kumite_sdk::PadState;
use kumite_settings::controls::{raw_menu_key, Controls, PadButton};
use kumite_sim::input::Pad;

/// Players at one computer.
pub const PORTS: usize = 4;

#[derive(Default)]
pub struct Gamepads {
    pads: [Option<PadState>; PORTS],
    pressed: Vec<(usize, PadButton, Option<Key>)>,
    shaking: [(u8, f32); PORTS],
}

impl Gamepads {
    pub fn new() -> Self {
        Self::default()
    }

    /// This tick's pads and presses.
    pub fn take(&mut self, pads: [Option<PadState>; PORTS], pressed: impl IntoIterator<Item = (u8, u8)>) {
        self.pads = pads;
        self.pressed.extend(pressed.into_iter().filter(|p| usize::from(p.0) < PORTS).filter_map(|(p, b)| {
            let b = PadButton::numbered(b)?;
            Some((usize::from(p), b, raw_menu_key(b)))
        }));
    }

    /// The buttons pressed since the last call (player, button, its menu key).
    pub fn poll(&mut self, _controls: &Controls) -> Vec<(usize, PadButton, Option<Key>)> {
        std::mem::take(&mut self.pressed)
    }

    /// Player `p`'s pad's motors this frame (the DualShock's: the large one 0..255; the small one's strength 0..1).
    pub fn rumble(&mut self, p: usize, large: u8, small: f32) {
        if let Some(now) = self.shaking.get_mut(p).filter(|s| **s != (large, small)) {
            *now = (large, small);
            kumite_sdk::rumble(p as u8, f32::from(large) / 255., small);
        }
    }

    /// Each player's gamepad: the buttons held now (None: no pad).
    pub fn held(&self) -> [Option<Vec<PadButton>>; PORTS] {
        self.pads.map(|p| p.map(|p| (0..16).filter(|b| p.held >> b & 1 != 0).filter_map(PadButton::numbered).collect()))
    }

    /// Each gamepad as its player set it.
    pub fn frame_pads(&mut self, _controls: &Controls) -> [Option<Pad>; PORTS] {
        self.pads.map(|p| p.map(|p| NetInput(p.pad).pad()))
    }
}
