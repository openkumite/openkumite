//! Xbox pads on a cable, which macOS 15 and later drive without a HID device for gilrs: read from the GameController
//! framework.
#![allow(unsafe_code)] // the GameController FFI

use crate::controls::PadButton;
use objc2::rc::Retained;
use objc2_game_controller::{GCController, GCDevice, GCExtendedGamepad};

/// Microsoft's USB vendor number.
pub(super) const MICROSOFT: u16 = 0x045E;

/// What a pad does now: the buttons held, the left stick (y up positive).
pub(super) type State = (Vec<PadButton>, (f32, f32));

/// The Xbox pads by their controllers' addresses, once there are more of them than `hid` (gilrs's): then all of them
/// are read here, as nothing tells which one gilrs has too.
pub(super) fn xbox(hid: usize) -> Vec<(usize, State)> {
    let all = unsafe { GCController::controllers() };
    let pads: Vec<_> =
        all.iter().filter(|c| unsafe { c.productCategory() }.to_string().contains("Xbox")).filter_map(|c| Some((Retained::as_ptr(&c) as usize, unsafe { c.extendedGamepad() }?))).collect();
    if pads.len() <= hid {
        return Vec::new();
    }
    pads.into_iter().map(|(id, pad)| (id, state(&pad))).collect()
}

fn state(pad: &GCExtendedGamepad) -> State {
    use PadButton as B;
    unsafe {
        let (cross, stick) = (pad.dpad(), pad.leftThumbstick());
        let buttons = [
            (Some(pad.buttonA()), B::South),
            (Some(pad.buttonB()), B::East),
            (Some(pad.buttonX()), B::West),
            (Some(pad.buttonY()), B::North),
            (Some(pad.leftShoulder()), B::L1),
            (Some(pad.rightShoulder()), B::R1),
            (Some(pad.leftTrigger()), B::L2),
            (Some(pad.rightTrigger()), B::R2),
            (pad.buttonOptions(), B::Select),
            (Some(pad.buttonMenu()), B::Start),
            (pad.leftThumbstickButton(), B::L3),
            (pad.rightThumbstickButton(), B::R3),
            (Some(cross.up()), B::Up),
            (Some(cross.down()), B::Down),
            (Some(cross.left()), B::Left),
            (Some(cross.right()), B::Right),
            (pad.buttonHome(), B::Home),
        ];
        let held = buttons.into_iter().filter_map(|(b, to)| b.is_some_and(|b| b.isPressed()).then_some(to)).collect();
        (held, (stick.xAxis().value(), stick.yAxis().value()))
    }
}
