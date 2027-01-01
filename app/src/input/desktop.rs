//! Gamepads (gilrs). The first pad seen plays P1, the second P2 (the tag brawl: up to P4). The buttons do what
//! the player's KEY CONFIGURATION says ([`crate::controls::PadLayout`]; by default the original's: square LP,
//! triangle RP, cross LK, circle RK, START, SELECT back); the d-pad or the left stick moves.

use super::{pad_layout::raw_button, Controllers, Id, LOCAL_PORTS as PORTS};
use crate::controls::{merge, raw_menu_key, Controls, PadButton, Step};
use gilrs::{Axis, Button, EventType};
use kumite_settings::Key;
use ok_pak_common::input::Pad;

pub struct Gamepads {
    hub: super::Hub,
    /// Buttons/directions pressed since the last step (a tap shorter than a frame is not lost).
    tapped: [Pad; PORTS],
    /// The sidestep buttons, per player.
    steps: [Step; PORTS],
    /// Rumble: each player's motors as last set, and when they were last sent.
    rumble: [Rumble; PORTS],
    #[cfg(target_os = "macos")]
    haptics: crate::rumble_mac::Haptics,
    /// What the pads only the system reads held at the last poll.
    #[cfg(target_os = "macos")]
    system: Vec<(usize, Vec<PadButton>)>,
}

/// A pad's motors as the DualShock's: the large one 0..255, the small one's strength 0..1.
#[derive(Default)]
struct Rumble {
    large: u8,
    small: f32,
    #[cfg(not(target_os = "macos"))]
    sent: Option<web_time::Instant>,
    #[cfg(not(target_os = "macos"))]
    effect: Option<gilrs::ff::Effect>,
}

/// While a level lasts it is sent again this often (an effect plays a little longer, so it never gaps, and it
/// stops by itself if the game does).
#[cfg(not(target_os = "macos"))]
const RENEW_MS: u64 = 300;

/// A gilrs button's place.
pub fn pad_button(b: Button) -> Option<PadButton> {
    Some(match b {
        Button::South => PadButton::South,
        Button::East => PadButton::East,
        Button::West => PadButton::West,
        Button::North => PadButton::North,
        Button::LeftTrigger => PadButton::L1,
        Button::RightTrigger => PadButton::R1,
        Button::LeftTrigger2 => PadButton::L2,
        Button::RightTrigger2 => PadButton::R2,
        Button::Select => PadButton::Select,
        Button::Start => PadButton::Start,
        Button::LeftThumb => PadButton::L3,
        Button::RightThumb => PadButton::R3,
        Button::DPadUp => PadButton::Up,
        Button::DPadDown => PadButton::Down,
        Button::DPadLeft => PadButton::Left,
        Button::DPadRight => PadButton::Right,
        Button::Mode => PadButton::Home,
        _ => return None,
    })
}

const BUTTONS: [Button; 17] = [
    Button::South,
    Button::East,
    Button::West,
    Button::North,
    Button::LeftTrigger,
    Button::RightTrigger,
    Button::LeftTrigger2,
    Button::RightTrigger2,
    Button::Select,
    Button::Start,
    Button::LeftThumb,
    Button::RightThumb,
    Button::DPadUp,
    Button::DPadDown,
    Button::DPadLeft,
    Button::DPadRight,
    Button::Mode,
];

/// A pad neither the SDL database, the player's own mappings nor the system know: its buttons count by number.
fn unknown(pad: &gilrs::Gamepad) -> bool {
    pad.mapping_source() != gilrs::MappingSource::SdlMappings && !(cfg!(target_os = "windows") && pad.uuid() == [0; 16])
}

/// The buttons a pad holds now.
fn held_buttons(pad: &gilrs::Gamepad) -> Vec<PadButton> {
    let mut held: Vec<PadButton> = if unknown(pad) {
        let raw = pad.state().buttons().filter(|(_, b)| b.is_pressed()).filter_map(|(code, _)| raw_button(code.into_u32()));
        raw.chain(BUTTONS[12..16].iter().filter(|&&b| pad.is_pressed(b)).filter_map(|&b| pad_button(b))).collect()
    } else {
        BUTTONS.into_iter().filter(|&b| pad.is_pressed(b)).filter_map(pad_button).collect()
    };
    // (a hat switch gilrs left as two axes)
    let (x, y) = (pad.value(Axis::DPadX), pad.value(Axis::DPadY));
    let hat = [(x < -0.5, PadButton::Left), (x > 0.5, PadButton::Right), (y > 0.5, PadButton::Up), (y < -0.5, PadButton::Down)];
    held.extend(hat.into_iter().filter_map(|(on, b)| on.then_some(b)));
    held
}

/// The Xbox pads the system reads in gilrs's place.
#[cfg(target_os = "macos")]
fn system(g: &gilrs::Gilrs) -> Vec<(usize, super::system_mac::State)> {
    super::system_mac::xbox(g.gamepads().filter(|(_, p)| p.vendor_id() == Some(super::system_mac::MICROSOFT)).count())
}

/// The buttons pad `id` holds now, and its left stick. None: it is gone.
fn state(g: &gilrs::Gilrs, id: Id) -> Option<(Vec<PadButton>, (f32, f32))> {
    match id {
        Id::Hid(id) => {
            let pad = g.connected_gamepad(id)?;
            Some((held_buttons(&pad), (pad.value(Axis::LeftStickX), pad.value(Axis::LeftStickY))))
        }
        #[cfg(target_os = "macos")]
        Id::System(id) => system(g).into_iter().find(|p| p.0 == id).map(|p| p.1),
    }
}

impl Gamepads {
    pub fn new() -> Self {
        Self {
            hub: super::controllers(),
            tapped: [Pad::default(); PORTS],
            steps: [Step::default(); PORTS],
            rumble: Default::default(),
            #[cfg(target_os = "macos")]
            haptics: Default::default(),
            #[cfg(target_os = "macos")]
            system: Default::default(),
        }
    }

    /// Handle pending events: the buttons pressed (player, button, its menu key), and latch taps for the next
    /// step.
    pub fn poll(&mut self, controls: &Controls) -> Vec<(usize, PadButton, Option<Key>)> {
        let mut out = Vec::new();
        let mut hub = self.hub.borrow_mut();
        let Controllers { gilrs, slots } = &mut *hub;
        let Some(g) = gilrs.as_mut() else {
            return out;
        };
        let mut press = |player: usize, b: PadButton| {
            out.push((player, b, raw_menu_key(b)));
            self.tapped[player] = merge(self.tapped[player], controls.pad(player).pad(std::iter::once(b), (0.0, 0.0)).0);
        };
        #[cfg(target_os = "macos")]
        let by_system = {
            let now = system(g);
            for (id, _) in self.system.iter().filter(|(id, _)| now.iter().all(|p| p.0 != *id)) {
                slots.removed(Id::System(*id));
            }
            for (id, (held, _)) in &now {
                let was = self.system.iter().find(|p| p.0 == *id).map_or(&[][..], |p| &p.1);
                for &b in held.iter().filter(|b| !was.contains(b)) {
                    if let Some(player) = slots.player(Id::System(*id), super::pad_layout::model_hash(&[b"Xbox"])) {
                        press(player, b);
                    }
                }
            }
            self.system = now.into_iter().map(|(id, (held, _))| (id, held)).collect();
            !self.system.is_empty()
        };
        while let Some(e) = g.next_event() {
            if matches!(e.event, EventType::Disconnected) {
                slots.removed(Id::Hid(e.id));
                continue;
            }
            let Some(pad) = g.connected_gamepad(e.id) else {
                continue;
            };
            #[cfg(target_os = "macos")]
            if by_system && pad.vendor_id() == Some(super::system_mac::MICROSOFT) {
                slots.removed(Id::Hid(e.id));
                continue;
            }
            let Some(player) = slots.player(Id::Hid(e.id), super::pad_layout::model_hash(&[&pad.uuid(), pad.name().as_bytes()])) else {
                continue;
            };
            if let EventType::ButtonPressed(b, code) = e.event {
                let Some(b) = (if unknown(&pad) { raw_button(code.into_u32()) } else { pad_button(b) }) else { continue };
                press(player, b);
            }
        }
        out
    }

    /// Player `p`'s pad's motors this frame (the DualShock's: the large one 0..255; the small one's strength 0..1).
    pub fn rumble(&mut self, p: usize, large: u8, small: f32) {
        let mut hub = self.hub.borrow_mut();
        let Some(id) = hub.slots.dev(p) else {
            return;
        };
        let Some(g) = hub.gilrs.as_mut() else { return };
        #[cfg(target_os = "macos")]
        let name = match id {
            Id::Hid(id) => g.gamepad(id).name().to_string(),
            Id::System(_) => "Xbox".into(),
        };
        #[cfg(not(target_os = "macos"))]
        let Id::Hid(id) = id;
        #[cfg(not(target_os = "macos"))]
        if !g.gamepad(id).is_connected() {
            return;
        }
        let r = &mut self.rumble[p];
        let changed = (large, small) != (r.large, r.small);
        (r.large, r.small) = (large, small);
        #[cfg(target_os = "macos")]
        {
            let _ = changed;
            self.haptics.set(&name, p, large as f32 / 255.0, small);
        }
        #[cfg(not(target_os = "macos"))]
        {
            use gilrs::ff::{BaseEffect, BaseEffectType, EffectBuilder, Replay, Ticks};
            let on = large > 0 || small > 0.0;
            let renew = on && r.sent.is_none_or(|t| t.elapsed().as_millis() as u64 >= RENEW_MS);
            if !changed && !renew {
                return;
            }
            // (dropping the effect stops it)
            r.effect = None;
            r.sent = None;
            if !on || !g.gamepad(id).is_ff_supported() {
                return;
            }
            let play = Replay { play_for: Ticks::from_ms(RENEW_MS as u32 + 200), ..Default::default() };
            let effect = EffectBuilder::new()
                .add_effect(BaseEffect { kind: BaseEffectType::Strong { magnitude: large as u16 * 257 }, scheduling: play, ..Default::default() })
                .add_effect(BaseEffect { kind: BaseEffectType::Weak { magnitude: (small.clamp(0.0, 1.0) * 65535.0) as u16 }, scheduling: play, ..Default::default() })
                .gamepads(&[id])
                .finish(g);
            if let Ok(e) = effect
                && e.play().is_ok()
            {
                r.effect = Some(e);
                r.sent = Some(web_time::Instant::now());
            }
        }
    }

    /// Each player's gamepad: the buttons held now (None: no pad).
    pub fn held(&self) -> [Option<Vec<PadButton>>; PORTS] {
        let mut out: [Option<Vec<PadButton>>; PORTS] = Default::default();
        let hub = self.hub.borrow();
        let Some(g) = hub.gilrs.as_ref() else { return out };
        for (player, output) in out.iter_mut().enumerate() {
            let Some(id) = hub.slots.dev(player) else {
                continue;
            };
            *output = state(g, id).map(|(held, _)| held);
        }
        out
    }

    /// Current pad of each player who has a gamepad, up to four (taps since the last call included).
    pub fn frame_pads(&mut self, controls: &Controls) -> [Option<Pad>; PORTS] {
        let mut out = [None; PORTS];
        let hub = self.hub.borrow();
        let Some(g) = hub.gilrs.as_ref() else { return out };
        for (player, output) in out.iter_mut().enumerate() {
            let Some(id) = hub.slots.dev(player) else {
                continue;
            };
            let Some((held, stick)) = state(g, id) else { continue };
            let (state, steps) = controls.pad(player).pad(held.into_iter(), stick);
            *output = Some(self.steps[player].apply(merge(state, self.tapped[player]), steps));
        }
        self.tapped = [Pad::default(); PORTS];
        out
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn new_pad_takes_a_gone_pads_seat() {
        let mut order = vec![1, 2];
        assert_eq!(crate::controls::seat(&mut order, 2, |_| true), 1);
        assert_eq!(crate::controls::seat(&mut order, 3, |g| g != 1), 0);
        assert_eq!(crate::controls::seat(&mut order, 4, |_| true), 2);
        assert_eq!(order, [3, 2, 4]);
    }
}
