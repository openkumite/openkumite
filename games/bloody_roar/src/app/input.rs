//! What the players hold, as the consoles' pad bits: the keyboard's fixed keys, the gamepads and the touch controls.
use kumite_sdk::{button, Devices, Event, PadState};
use kumite_settings::{controls::PadButton, key_numbered, KeyCode};
use kumite_sim::input::console::*;

pub const START: u16 = 0x800;
pub const SELECT: u16 = 0x100;

/// Player 1's keys.
pub fn key_bit(k: KeyCode) -> u16 {
    match k {
        KeyCode::KeyW => UP,
        KeyCode::KeyS => DOWN,
        KeyCode::KeyA => LEFT,
        KeyCode::KeyD => RIGHT,
        KeyCode::KeyJ => SQUARE,
        KeyCode::KeyK => CROSS,
        KeyCode::KeyL => CIRCLE,
        KeyCode::KeyI => TRIANGLE,
        KeyCode::KeyU => R1,
        KeyCode::KeyO => L1,
        KeyCode::Enter => START,
        KeyCode::Backspace => SELECT,
        _ => 0,
    }
}

/// Player 2's: the arrows and the numpad.
pub fn key_bit2(k: KeyCode) -> u16 {
    match k {
        KeyCode::ArrowUp => UP,
        KeyCode::ArrowDown => DOWN,
        KeyCode::ArrowLeft => LEFT,
        KeyCode::ArrowRight => RIGHT,
        KeyCode::Numpad1 => SQUARE,
        KeyCode::Numpad2 => CROSS,
        KeyCode::Numpad3 => CIRCLE,
        KeyCode::Numpad4 => TRIANGLE,
        KeyCode::Numpad5 => R1,
        KeyCode::Numpad6 => L1,
        KeyCode::NumpadEnter => START,
        KeyCode::NumpadDecimal => SELECT,
        _ => 0,
    }
}

const BUTTONS: [(PadButton, u16); 14] = [
    (PadButton::South, CROSS),
    (PadButton::East, CIRCLE),
    (PadButton::West, SQUARE),
    (PadButton::North, TRIANGLE),
    (PadButton::L1, L1),
    (PadButton::R1, R1),
    (PadButton::L2, L2),
    (PadButton::R2, R2),
    (PadButton::Select, SELECT),
    (PadButton::Start, START),
    (PadButton::Up, UP),
    (PadButton::Down, DOWN),
    (PadButton::Left, LEFT),
    (PadButton::Right, RIGHT),
];

/// A gamepad: its buttons as they are, its directions with the stick's.
pub fn pad_bits(p: PadState) -> u16 {
    let held = BUTTONS.iter().filter(|(b, _)| p.held & 1 << (*b as u8) != 0).fold(0, |v, (_, bit)| v | bit);
    [(button::UP, UP), (button::DOWN, DOWN), (button::LEFT, LEFT), (button::RIGHT, RIGHT)].iter().filter(|(b, _)| p.pad & b != 0).fold(held, |v, (_, bit)| v | bit)
}

/// All four players' gamepads.
pub fn pads(d: &Devices) -> [u16; 4] {
    d.pads.map(|p| p.map_or(0, pad_bits))
}

/// The buttons pressed since the last tick, let go again or not.
pub fn pressed(d: &Devices) -> [u16; 4] {
    let mut v = [0; 4];
    for e in &d.events {
        if let Event::Button { player, button } = e
            && let (Some(v), Some((_, bit))) = (v.get_mut(usize::from(*player)), BUTTONS.iter().find(|(b, _)| *b as u8 == *button))
        {
            *v |= bit;
        }
    }
    v
}

/// The key of a key event: it, whether it went down, whether it repeats.
pub fn key(e: &Event) -> Option<(KeyCode, bool, bool)> {
    match *e {
        Event::Key { key, down, repeat } => Some((key_numbered(key)?, down, repeat)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pad_is_its_buttons_and_the_stick() {
        let p = PadState { held: 1 << (PadButton::West as u8) | 1 << (PadButton::Start as u8), pad: button::LEFT | button::ATTACKS[2] };
        assert_eq!(pad_bits(p), SQUARE | START | LEFT);
        let d = Devices { events: vec![Event::Button { player: 1, button: PadButton::R2 as u8 }, Event::Button { player: 9, button: 0 }], ..Default::default() };
        assert_eq!(pressed(&d), [0, R2, 0, 0]);
    }
}
