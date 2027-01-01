//! Gamepads without a mapping: raw button codes in the HID order, the browser's pads; the user's SDL mapping file.
//!
//! Engine addition.
//!
//! The pure half of the gamepads: a pad that the SDL database knows comes through gilrs's named buttons; one that it
//! does not know gets the default layout here from its raw button numbers (`hid_button`, the order of a DualShock 4 /
//! DualSense and most generic HID pads); a browser's pad without the "standard" layout the same raw order
//! (`raw_layout`); and the check of the user's `gamecontrollerdb.txt` (`UserMappings`).

#[cfg(any(test, not(any(target_arch = "wasm32", target_os = "android"))))]
use crate::controls::PadButton;
#[cfg(any(test, target_arch = "wasm32"))]
use ok_pak_common::input::console::*;

/// A gamepad's raw button number (1-based, HID order) in the default layout.
#[cfg(any(test, not(any(target_arch = "wasm32", target_os = "android"))))]
fn hid_button(n: u32) -> Option<PadButton> {
    use PadButton::*;
    [West, South, East, North, L1, R1, L2, R2, Select, Start, L3, R3, Home].get(n.checked_sub(1)? as usize).copied()
}

/// macOS (IOKit): a raw code (gilrs `Code::into_u32`, usage page << 16 | usage); the button page (9) holds the buttons
/// by number.
#[cfg(any(test, not(any(target_arch = "wasm32", target_os = "android"))))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn mac_button(code: u32) -> Option<PadButton> {
    (code >> 16 == 9).then(|| hid_button(code & 0xFFFF)).flatten()
}

/// Linux (evdev): a raw code (type << 16 | code). A joystick's buttons (BTN_TRIGGER 0x120…) are numbered as HID's; a
/// gamepad's (BTN_SOUTH 0x130…) are named by the kernel's driver and taken as named, as SDL does.
#[cfg(any(test, not(any(target_arch = "wasm32", target_os = "android"))))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_button(code: u32) -> Option<PadButton> {
    use PadButton::*;
    if code >> 16 != 1 {
        return None;
    }
    Some(match code & 0xFFFF {
        c @ 0x120..=0x12F => return hid_button(c - 0x11F),
        0x130 => South,
        0x131 => East,
        0x133 => North,
        0x134 => West,
        0x136 => L1,
        0x137 => R1,
        0x138 => L2,
        0x139 => R2,
        0x13A => Select,
        0x13B => Start,
        0x13C => Home,
        0x13D => L3,
        0x13E => R3,
        _ => return None,
    })
}

/// Windows (Windows.Gaming.Input `RawGameController`): a raw code (kind << 16 | index, buttons kind 0), the buttons by
/// index from 0.
#[cfg(any(test, not(any(target_arch = "wasm32", target_os = "android"))))]
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_button(code: u32) -> Option<PadButton> {
    hid_button(code.checked_add(1)?)
}

/// macOS: the Xbox pads over Bluetooth whatever their firmware. SDL's database names each version, and a new one would
/// get the layout of an unknown pad.
#[cfg(any(test, not(any(target_arch = "wasm32", target_os = "android"))))]
pub(super) fn xbox_mappings() -> String {
    const LAYOUT: &str = "a:b0,b:b1,x:b3,y:b4,leftshoulder:b6,rightshoulder:b7,back:b10,start:b11,guide:b12,leftstick:b13,rightstick:b14,dpup:h0.1,dpright:h0.2,dpdown:h0.4,dpleft:h0.8,leftx:a0,lefty:a1,rightx:a2,righty:a3,righttrigger:a4,lefttrigger:a5";
    let versions = |model: &'static str| (0..=255).map(move |v| format!("030000005e040000{model}0000{v:02x}050000,Xbox Wireless Controller,{LAYOUT},platform:Mac OS X,\n"));
    // (Series X|S; One S)
    versions("130b").chain(versions("200b")).collect()
}

/// The current system's raw code.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub(super) fn raw_button(code: u32) -> Option<PadButton> {
    if cfg!(target_os = "macos") {
        mac_button(code)
    } else if cfg!(target_os = "windows") {
        windows_button(code)
    } else {
        linux_button(code)
    }
}

/// Swap rather than duplicate a binding. A short controller may have no
/// tenth button, so give it a virtual Start slot.
#[cfg(any(test, target_arch = "wasm32"))]
pub(super) fn map_raw_start(buttons: &mut Vec<bool>, start: i32) {
    if start < 0 {
        buttons.fill(false);
    } else if (start as usize) < buttons.len() {
        buttons.resize(buttons.len().max(10), false);
        buttons.swap(start as usize, 9);
    }
}

/// Convert the raw HID layout to the same slots used by the menu and
/// gameplay readers. Keep analog directions analog. Hat axes never move the stick.
#[cfg(any(test, target_arch = "wasm32"))]
pub(super) fn raw_layout(buttons: &[bool], axes: &[f64], hats: &mut u32) -> ([bool; 17], (f32, f32)) {
    for (i, &v) in axes.iter().take(32).enumerate() {
        if is_hat_value(v) {
            *hats |= 1 << i;
        }
    }
    let axis = |i: usize| if *hats & (1 << i) == 0 { axes.get(i).copied().unwrap_or_default() as f32 } else { 0. };
    let mut mapped = [false; 17];
    for (i, &b) in buttons.iter().take(17).enumerate() {
        mapped[match i {
            0 => 2,
            1 => 0,
            2 => 1,
            _ => i,
        }] = b;
    }
    for (i, &v) in axes.iter().take(32).enumerate() {
        if *hats & (1 << i) != 0 {
            let dirs = hat_bits(v);
            for (k, d) in [UP, DOWN, LEFT, RIGHT].into_iter().enumerate() {
                mapped[12 + k] |= dirs & d != 0;
            }
        }
    }
    (mapped, (axis(0), -axis(1)))
}

/// A browser's hat switch axis (a value -1 + 2·k/7 per direction k from up clockwise; centred outside -1..1) → d-pad
/// bits.
#[cfg(any(test, target_arch = "wasm32"))]
fn hat_bits(v: f64) -> u16 {
    if !(-1.05..=1.05).contains(&v) {
        return 0;
    }
    const DIRS: [u16; 8] = [UP, UP | RIGHT, RIGHT, DOWN | RIGHT, DOWN, DOWN | LEFT, LEFT, UP | LEFT];
    DIRS[(((v + 1.0) * 3.5).round() as usize).min(7)]
}

/// A browser's axis with a value outside -1..1 is a hat switch at rest.
#[cfg(any(test, target_arch = "wasm32"))]
fn is_hat_value(v: f64) -> bool {
    !(-1.05..=1.05).contains(&v)
}

/// 64-bit FNV-1a: a pad's model (its GUID and name) as `PadSlots` compares them.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn model_hash(parts: &[&[u8]]) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    for p in parts {
        for &b in *p {
            h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01B3);
        }
        h = (h ^ 0xFF).wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

/// SDL's names for a gamepad's buttons and axes (a mapping line's keys; gilrs rejects a line with another).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
const SDL_KEYS: [&str; 35] = [
    "a",
    "b",
    "back",
    "c",
    "dpdown",
    "dpleft",
    "dpright",
    "dpup",
    "guide",
    "leftshoulder",
    "leftstick",
    "lefttrigger",
    "leftx",
    "lefty",
    "leftz",
    "misc1",
    "misc2",
    "misc3",
    "misc4",
    "misc5",
    "paddle1",
    "paddle2",
    "paddle3",
    "paddle4",
    "rightshoulder",
    "rightstick",
    "righttrigger",
    "rightx",
    "righty",
    "rightz",
    "start",
    "touchpad",
    "x",
    "y",
    "z",
];

/// The platform name of SDL mapping lines (`platform:` field) on this build, as gilrs compares it.
#[cfg_attr(any(target_arch = "wasm32", target_os = "android"), allow(dead_code))]
pub(super) const SDL_PLATFORM: &str = if cfg!(target_os = "macos") {
    "Mac OS X"
} else if cfg!(target_os = "linux") {
    "Linux"
} else if cfg!(target_os = "windows") {
    "Windows"
} else {
    "Unknown"
};

/// One SDL mapping line checked: its GUID (32 lowercase hex digits; `xinput` as gilrs reads it, all zeros), name,
/// platform, and the line as gilrs gets it (SDL's `crc:` field, which gilrs does not know, left out).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[derive(Debug, PartialEq)]
pub(super) struct MappingLine {
    pub guid: String,
    pub name: String,
    pub platform: Option<String>,
    pub line: String,
}

/// An SDL mapping line (`GUID,name,key:value,…`) checked as gilrs parses it; Err: why gilrs would not use it.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(super) fn check_mapping_line(line: &str) -> Result<MappingLine, String> {
    let mut fields = line.split(',');
    let guid = fields.next().unwrap_or("").trim();
    let guid = if guid == "xinput" {
        "0".repeat(32)
    } else {
        let g = guid.replace('-', "").to_ascii_lowercase();
        if g.len() != 32 || !g.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("\"{guid}\" is not a GUID (32 hex digits)"));
        }
        g
    };
    let Some(name) = fields.next() else { return Err("no name after the GUID".into()) };
    let mut platform = None;
    let mut keep = vec![line.split(',').next().unwrap_or("").to_string(), name.to_string()];
    let mut mapped = 0;
    for f in fields {
        if f.is_empty() {
            continue;
        }
        let Some((key, value)) = f.split_once(':') else { return Err(format!("\"{f}\" is not key:value")) };
        if value.contains(':') {
            return Err(format!("\"{f}\" is not key:value"));
        }
        if key == "crc" {
            continue;
        }
        keep.push(f.to_string());
        if value.is_empty() {
            continue;
        }
        if key == "platform" {
            platform = Some(value.to_string());
            continue;
        }
        let k = key.strip_prefix(['+', '-']).unwrap_or(key);
        if SDL_KEYS.binary_search(&k).is_err() {
            return Err(format!("\"{key}\" is not one of SDL's button / axis names"));
        }
        if !sdl_value_ok(value) {
            return Err(format!("\"{f}\": the value is not bN, aN, +aN, -aN (~) or hN.M"));
        }
        mapped += 1;
    }
    if mapped == 0 {
        return Err("no buttons or axes mapped".into());
    }
    Ok(MappingLine { guid, name: name.to_string(), platform, line: keep.join(",") + "," })
}

/// A mapping's value: `bN` a button, `aN` / `+aN` / `-aN` an axis (`~` inverted), `hN.M` a hat's direction.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn sdl_value_ok(v: &str) -> bool {
    let num = |s: &str| !s.is_empty() && s.len() <= 5 && s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u16>().is_ok();
    if let Some(n) = v.strip_prefix('b') {
        return num(n);
    }
    if let Some(h) = v.strip_prefix('h') {
        return h.split_once('.').is_some_and(|(a, b)| num(a) && num(b));
    }
    let a = v.strip_prefix(['+', '-']).unwrap_or(v);
    a.strip_prefix('a').is_some_and(|n| num(n.strip_suffix('~').unwrap_or(n)))
}

/// The user's SDL mapping file (`gamecontrollerdb.txt` beside the save) checked: the lines for this platform as
/// gilrs gets them, their GUIDs and names (to tell which mapping a pad got), the lines for other platforms (left out,
/// counted) and the lines gilrs would not use (line number, why).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[derive(Debug, Default)]
pub(super) struct UserMappings {
    pub text: String,
    pub pads: Vec<(String, String)>,
    pub other_platforms: usize,
    pub errors: Vec<(usize, String)>,
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
impl UserMappings {
    /// `text` (the file; a byte order mark, blank lines and `#` comments skipped) for platform `platform`.
    pub fn parse(text: &str, platform: &str) -> Self {
        let mut m = Self::default();
        for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            match check_mapping_line(line) {
                Ok(l) if l.platform.as_deref().is_some_and(|p| p != platform) => m.other_platforms += 1,
                Ok(l) => {
                    m.text.push_str(&l.line);
                    m.text.push('\n');
                    m.pads.push((l.guid, l.name));
                }
                Err(e) => m.errors.push((i + 1, e)),
            }
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_buttons_in_hid_order() {
        use PadButton::*;
        // macOS: button page usages 1.. ; other pages (the hat, the triggers' axes) nothing
        assert_eq!([1, 2, 3, 4, 8, 10, 13].map(|n| mac_button(9 << 16 | n)), [West, South, East, North, R2, Start, Home].map(Some));
        assert_eq!([0, 9 << 16, 9 << 16 | 14, 1 << 16 | 0x39, 2 << 16 | 0xC4].map(mac_button), [None; 5]);
        // Linux: a joystick's BTN_TRIGGER.. by number, a gamepad's BTN_SOUTH.. by the kernel's names
        assert_eq!([0x120, 0x123, 0x129, 0x130, 0x134, 0x13B].map(|c| linux_button(1 << 16 | c)), [West, North, Start, South, West, Start].map(Some));
        assert_eq!([1 << 16 | 0x220, 3 << 16 | 0x120].map(linux_button), [None; 2]);
        // Windows: raw buttons by index from 0; gilrs's d-pad codes (u32::MAX - 3..) nothing
        assert_eq!([0, 5, 9].map(windows_button), [West, R1, Start].map(Some));
        assert_eq!([u32::MAX, u32::MAX - 3, 1 << 16].map(windows_button), [None; 3]);
    }

    #[test]
    fn raw_browser_layout_separates_start_hat_and_stick() {
        let mut b = vec![false; 12];
        b[11] = true;
        b[0] = true;
        map_raw_start(&mut b, 11);
        let mut hats = 0;
        let (m, stick) = raw_layout(&b, &[0.25, -0.7, 3.29], &mut hats);
        assert!(m[9] && m[2] && !m[11] && !m[0]);
        assert_eq!(stick, (0.25, 0.7));
        assert!(raw_layout(&b, &[0., 0., -1.], &mut hats).0[12]);
        map_raw_start(&mut b, -1);
        assert!(!b.contains(&true));
        let mut short = vec![true, false];
        map_raw_start(&mut short, 0);
        assert!(short[9] && !short[0]);
    }

    #[test]
    fn mapping_lines() {
        let ps = "030000004c050000e60c000000010000,PS5 Controller,a:b1,b:b2,x:b0,y:b3,leftx:a0,lefty:a1,-leftx:-a0,dpup:h0.1,lefttrigger:+a3~,platform:Mac OS X,";
        let l = check_mapping_line(ps).unwrap();
        assert_eq!(l.guid, "030000004c050000e60c000000010000");
        assert_eq!(l.name, "PS5 Controller");
        assert_eq!(l.platform.as_deref(), Some("Mac OS X"));
        assert_eq!(l.line, ps);
        // `xinput`, SDL's crc left out
        let l = check_mapping_line("xinput,XInput Controller,a:b0,crc:1234,").unwrap();
        assert_eq!(l.guid, "0".repeat(32));
        assert_eq!(l.line, "xinput,XInput Controller,a:b0,");
        let err = |s: &str| check_mapping_line(s).unwrap_err();
        assert!(err("0300004c05,Pad,a:b0").contains("GUID"));
        assert!(err("030000004c050000e60c000000010000").contains("name"));
        assert!(err("030000004c050000e60c000000010000,Pad,a=b0").contains("key:value"));
        assert!(err("030000004c050000e60c000000010000,Pad,jump:b0").contains("SDL"));
        assert!(err("030000004c050000e60c000000010000,Pad,a:x0").contains("value"));
        assert!(err("030000004c050000e60c000000010000,Pad,dpup:h0").contains("value"));
        assert!(err("030000004c050000e60c000000010000,Pad,platform:Linux").contains("no buttons"));
    }

    #[test]
    fn every_firmware_of_an_xbox_pad_has_its_buttons() {
        let m = UserMappings::parse(&xbox_mappings(), "Mac OS X");
        assert!(m.errors.is_empty());
        // (5.23, which SDL's database does not have)
        assert!(m.pads.iter().any(|(guid, _)| guid == "030000005e040000130b000023050000"));
        assert_eq!(m.pads.len(), 512);
    }

    #[test]
    fn mapping_file() {
        let text = "\u{feff}# my pads\n\n\
            03000000aaaa0000bbbb000000000000,Pad A,a:b0,b:b1,platform:Mac OS X,\n\
            03000000aaaa0000bbbb000000000000,Pad A,a:b0,b:b1,platform:Linux,\n\
            03000000cccc0000dddd000000000000,Pad B,a:b2,\n\
            nonsense\n";
        let m = UserMappings::parse(text, "Mac OS X");
        assert_eq!(m.other_platforms, 1);
        assert_eq!(m.errors.len(), 1);
        assert_eq!(m.errors[0].0, 6);
        assert_eq!(m.pads.len(), 2);
        assert_eq!(m.text.lines().count(), 2);
    }

    #[test]
    fn models() {
        assert_eq!(model_hash(&[b"ab", b"c"]), model_hash(&[b"ab", b"c"]));
        assert_ne!(model_hash(&[b"ab", b"c"]), model_hash(&[b"a", b"bc"]));
    }
}
