//! What a game pak asks of the computer beside pictures and sound: the raw devices, the player's settings, files to
//! give away or take in, videos, and the network for its own messages.
use crate::{files::Kind, save::Records};
use kumite_net::wire::Wire;
use kumite_sdk::{Call, Devices, Event, PadState, Touch};
use kumite_settings::{
    controls::{Controls, PadButton},
    graphics::{Display, Graphics},
};

/// Events kept for a game that does not take them.
const MAX_EVENTS: usize = 1024;

#[derive(Default)]
pub(super) struct Services {
    /// The game reads the devices itself.
    pub raw: bool,
    events: Vec<Event>,
    pub pads: [Option<PadState>; 4],
    /// The player's graphics, if the game has shown them.
    pub graphics: Option<Graphics>,
    pub display: Display,
    /// Changed in the game, for the window and the pads.
    pub changed: Option<(Controls, Graphics)>,
    /// Each pad's motors, heavy and light.
    pub rumble: [(f32, f32); 4],
    /// The on-screen pad's buttons, newly named by the game.
    pub touch: Option<Vec<kumite_sdk::TouchButton>>,
    /// The game's own menu takes the fingers.
    #[cfg_attr(not(any(target_arch = "wasm32", target_os = "android")), allow(dead_code))]
    pub touch_menu: bool,
    pub muted: bool,
    /// Nobody is at the window: a tool's run.
    pub unattended: bool,
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    pub film: Option<crate::video_export::Export>,
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    /// This game's own command line.
    pub again: Vec<std::ffi::OsString>,
    wire: Option<Wire>,
}

fn reply(value: &impl serde::Serialize) -> Option<Vec<u8>> {
    super::pak::reply(value)
}

impl Services {
    pub fn hear(&mut self, e: Event) {
        if self.raw && self.events.len() < MAX_EVENTS {
            self.events.push(e);
        }
    }

    /// Between this game and another computer's.
    pub fn online(&self) -> bool {
        self.wire.is_some()
    }

    /// Videos are made by the program run once more.
    pub fn films(&self) -> bool {
        cfg!(not(any(target_arch = "wasm32", target_os = "android"))) && !self.unattended
    }

    fn settings(&mut self) -> Option<Vec<u8>> {
        let mut r = Records::load();
        if self.display.phone {
            r.graphics = self.display.fit(r.graphics);
        }
        if self.graphics.is_none() {
            self.graphics = Some(r.graphics.clone());
            self.changed = Some((r.controls.clone(), r.graphics.clone()));
        }
        #[cfg(not(target_arch = "wasm32"))]
        let address = kumite_net::direct::sockets::local_ip().map(|ip| format!("{ip}:{}", kumite_net::direct::DEFAULT_PORT));
        #[cfg(target_arch = "wasm32")]
        let address = None;
        serde_json::to_vec(&kumite_settings::Settings { controls: r.controls, graphics: r.graphics, display: self.display.clone(), address }).ok()
    }

    /// `game`: its id.
    pub fn call(&mut self, game: &str, call: Call) -> Option<Vec<u8>> {
        match call {
            Call::Devices => {
                self.raw = true;
                return reply(&Devices { events: std::mem::take(&mut self.events), pads: self.pads });
            }
            Call::Settings => return self.settings(),
            Call::SettingsWrite(json) => {
                let new: kumite_settings::Settings = serde_json::from_str(json).map_err(|e| log::warn!("{game}: settings: {e}")).ok()?;
                let mut r = Records::load();
                (r.controls, r.graphics) = (new.controls.complete(), new.graphics.sane());
                r.save();
                self.changed = Some((r.controls, r.graphics));
            }
            Call::Now => return reply(&(web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_secs()))),
            Call::Random => return reply(&kumite_net::link::new_token().wrapping_mul(0x9e37_79b9_7f4a_7c15)),
            Call::Saves => return reply(&crate::save::pak_saves(game)),
            Call::SaveRemove(name) => return crate::save::pak_save_remove(game, name).then(Vec::new),
            Call::Rumble { player, heavy, light } => {
                let share = |v: f32| if v.is_finite() { v.clamp(0., 1.) } else { 0. };
                *self.rumble.get_mut(usize::from(player))? = (share(heavy), share(light));
            }
            Call::TouchPad(buttons) => self.touch = (buttons.len() <= 8).then_some(buttons),
            Call::TouchMenu(on) => self.touch_menu = on,
            Call::Mute => {
                self.muted = !self.muted;
                return reply(&self.muted);
            }
            Call::ShareFile { name, kind, ext, data } => return reply(&self.share(name, kind, ext, data)),
            Call::ChooseFiles { kind, ext } => {
                if self.unattended || !plain(ext) {
                    return None;
                }
                let files = crate::files::open(&Kind { name: kind, ext });
                self.files(files);
            }
            Call::Film { name, size, frames, args } => return self.make_film(name, size, frames, &args),
            Call::NetOpen(meet) => {
                self.wire = None;
                let opened = Wire::open(game, meet).map_err(|e| format!("{e:#}")).map(|w| {
                    self.wire = Some(w);
                    kumite_net::link::new_token()
                });
                return reply(&opened);
            }
            Call::NetSend { peer, sure, data } => self.wire.as_mut()?.send(peer, sure, data).map_err(|e| log::debug!("{game}: {e:#}")).ok()?,
            Call::NetTake => return reply(&self.wire.as_mut()?.take()),
            Call::NetClose => self.wire = None,
            _ => return None,
        }
        Some(Vec::new())
    }

    fn share(&self, name: &str, kind: &str, ext: &str, data: &[u8]) -> Result<Option<String>, String> {
        if self.unattended {
            return Err("nobody is here to say where".into());
        }
        if !plain(ext) {
            return Err(format!("no file ends in .{ext}"));
        }
        crate::files::save(&file_name(name, ext), &Kind { name: kind, ext }, data).map_err(|e| format!("{e:#}"))
    }

    /// Files picked or dropped on the window.
    pub fn files(&mut self, files: Vec<(String, Vec<u8>)>) {
        for (name, data) in files {
            self.hear(Event::File { name, data });
        }
    }

    /// How far the video is, over the game.
    pub fn show_film(&mut self, _ctx: &egui::Context) {
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        if let Some(film) = &mut self.film {
            use crate::video_export::StatusAction;
            match film.ui(_ctx) {
                Some(StatusAction::Cancel) => {
                    film.cancel();
                    self.film = None;
                }
                Some(StatusAction::Show) => film.show(),
                Some(StatusAction::Close) => self.film = None,
                None => {}
            }
        }
    }

    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    fn make_film(&mut self, _: &str, _: [u32; 2], _: u64, _: &[&str]) -> Option<Vec<u8>> {
        None
    }
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    fn make_film(&mut self, name: &str, [w, h]: [u32; 2], frames: u64, args: &[&str]) -> Option<Vec<u8>> {
        use crate::video_export::Export;
        let fits = [w, h].iter().all(|v| (64..=4096).contains(v) && v % 2 == 0) && (1..=60 * 60 * 60).contains(&frames);
        if !self.films() || !fits || self.film.as_ref().is_some_and(Export::running) {
            return None;
        }
        let Some(out) = crate::files::save_path(&file_name(name, "mp4"), &crate::files::VIDEO) else { return Some(Vec::new()) };
        let mut line = self.again.clone();
        // (the game's own words come after the engine's: the first of two is the one that counts)
        line.extend(["--progress".into(), "--size".into(), format!("{w}x{h}").into(), "--frames".into(), frames.to_string().into(), "--video".into(), out.clone().into()]);
        line.extend(args.iter().map(Into::into));
        match Export::run(name.to_owned(), &line, out) {
            Ok(x) => self.film = Some(x),
            Err(e) => log::error!("the video could not start: {e:#}"),
        }
        Some(Vec::new())
    }
}

fn plain(ext: &str) -> bool {
    (1..=12).contains(&ext.len())
        && ext.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && !matches!(ext, "app" | "bat" | "cmd" | "com" | "exe" | "msi" | "ps1" | "scr" | "sh" | "vbs" | "js" | "jar" | "command" | "lnk")
}

/// A name to offer: a game's text, with nothing in it that means a folder.
fn file_name(name: &str, ext: &str) -> String {
    let stem = name.strip_suffix(ext).and_then(|n| n.strip_suffix('.')).unwrap_or(name);
    let stem: String = stem.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).take(120).collect();
    format!("{}.{ext}", stem.trim_matches(['.', ' ']))
}

/// The pads as the game asks for them.
pub(super) fn pad_states(pads: &[u16; 4], held: &[Option<Vec<PadButton>>; 4]) -> [Option<PadState>; 4] {
    std::array::from_fn(|i| held[i].as_ref().map(|h| PadState { pad: pads[i], held: h.iter().filter(|b| (**b as u8) < 16).fold(0, |bits, b| bits | 1 << (*b as u8)) }))
}

/// A window's event as the game hears it; `scale`: a point's pixels.
pub(super) fn event(e: &winit::event::WindowEvent, scale: f32, pointer: &mut [f32; 2]) -> Vec<Event> {
    use winit::event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent as W};
    let down = |s: ElementState| s == ElementState::Pressed;
    match e {
        // (a phone's back is every game's Esc)
        #[cfg(target_os = "android")]
        W::KeyboardInput { event: k, .. } if k.physical_key == crate::android::BACK => {
            vec![Event::Key { key: winit::keyboard::KeyCode::Escape as u32, down: down(k.state), repeat: k.repeat }]
        }
        W::KeyboardInput { event: k, .. } => {
            let winit::keyboard::PhysicalKey::Code(code) = k.physical_key else { return Vec::new() };
            let text = k.text.as_ref().filter(|t| down(k.state) && !t.chars().any(char::is_control)).map(|t| Event::Text(t.chars().take(16).collect()));
            std::iter::once(Event::Key { key: code as u32, down: down(k.state), repeat: k.repeat }).chain(text).collect()
        }
        W::CursorMoved { position, .. } => {
            *pointer = [position.x as f32 / scale, position.y as f32 / scale];
            vec![Event::Pointer(*pointer)]
        }
        W::CursorLeft { .. } => vec![Event::PointerGone],
        W::MouseInput { state, button: button @ (MouseButton::Left | MouseButton::Right), .. } => {
            vec![Event::PointerButton { at: *pointer, right: *button == MouseButton::Right, down: down(*state) }]
        }
        // (each finger, then the last as the pointer, for a game that knows no others)
        W::Touch(t) => {
            *pointer = [t.location.x as f32 / scale, t.location.y as f32 / scale];
            let press = |down| Event::PointerButton { at: *pointer, right: false, down };
            let finger = |touch| Event::Finger { id: t.id, at: *pointer, touch };
            match t.phase {
                TouchPhase::Started => vec![finger(Touch::Down), Event::Pointer(*pointer), press(true)],
                TouchPhase::Moved => vec![finger(Touch::Move), Event::Pointer(*pointer)],
                TouchPhase::Ended => vec![finger(Touch::Up), press(false), Event::PointerGone],
                TouchPhase::Cancelled => vec![finger(Touch::Gone), press(false), Event::PointerGone],
            }
        }
        W::MouseWheel { delta, .. } => vec![Event::Wheel(match delta {
            MouseScrollDelta::LineDelta(x, y) => [x * 40., y * 40.],
            MouseScrollDelta::PixelDelta(p) => [p.x as f32 / scale, p.y as f32 / scale],
        })],
        W::Focused(false) => vec![Event::Blurred],
        #[cfg(not(target_arch = "wasm32"))]
        W::DroppedFile(path) => {
            let small = std::fs::metadata(path).is_ok_and(|m| m.len() <= 1 << 26);
            let data = small.then(|| std::fs::read(path).ok()).flatten();
            data.map(|data| Event::File { name: path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()), data }).into_iter().collect()
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_games_file_stays_a_plain_file() {
        assert_eq!(file_name("PAUL - LAW.okreplay", "okreplay"), "PAUL - LAW.okreplay");
        assert_eq!(file_name("../../.ssh/x", "mp4"), "_.._.ssh_x.mp4");
        assert!(plain("okreplay") && !plain("exe") && !plain("a/b") && !plain(""));
    }

    #[test]
    fn only_a_game_that_reads_devices_gets_their_events() {
        let mut s = Services::default();
        s.hear(Event::Blurred);
        let take = |s: &mut Services| postcard::from_bytes::<Devices>(&s.call("demo", Call::Devices).unwrap_or_default()).unwrap_or_default().events;
        assert_eq!(take(&mut s), []);
        s.hear(Event::Blurred);
        assert_eq!(take(&mut s), [Event::Blurred]);
        assert_eq!(take(&mut s), []);
        assert!(s.call("demo", Call::ShareFile { name: "a", kind: "b", ext: "sh", data: b"" }).is_some());
        assert!(s.call("demo", Call::NetTake).is_none());
    }
}
