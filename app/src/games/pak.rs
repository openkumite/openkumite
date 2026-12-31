//! Plays a game pak: the pak's logic runs in `kumite_vm`, this does what it asks ([`Call`]) and shows its picture.
//! Nothing here knows which game it is.
use super::{
    native::{Host, Runtime},
    pak_console, pak_gpu, pak_scene, pak_services, versus,
};
use crate::{
    debug::EguiLayer,
    gamedata::{Command, Screen, Status},
    graphics::{Display, DisplayMode, Graphics},
};
#[cfg(not(target_arch = "wasm32"))]
use anyhow::Context;
use anyhow::Result;
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, TextureHandle, TextureOptions};
use kumite_assets::sound::{Sound, Track};
use kumite_net::{group, NetInput};
use kumite_render::Renderer;
use kumite_sdk::{Align, Call, Draw, Input, Mix, Room, Row, Wrap};
use kumite_settings::Key;
use kumite_vm::Vm;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use winit::{
    event::{KeyEvent, WindowEvent},
    keyboard::KeyCode,
};

/// Where a pak's bytes come from.
pub(crate) trait Source: std::io::Read + std::io::Seek {}
impl<T: std::io::Read + std::io::Seek> Source for T {}

fn fnv(seed: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(seed, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3))
}

/// A whole game, and where its pak is (nowhere in a browser): the program starts again on it for a video.
pub(crate) struct File {
    pak: kumite_pak::Pak<Box<dyn Source>>,
    #[cfg_attr(any(target_arch = "wasm32", target_os = "android"), allow(dead_code))]
    path: PathBuf,
}

impl File {
    pub fn manifest(&self) -> &kumite_pak::Manifest {
        self.pak.manifest()
    }

    fn read_part(&mut self, path: &str, from: u64, len: u32) -> Result<Vec<u8>> {
        // (a whole file is checked too)
        if from == 0 && self.pak.size(path) == Some(u64::from(len)) {
            self.pak.read(path)
        } else {
            self.pak.read_part(path, from, len)
        }
    }

    /// The command line that plays it.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    fn command(&self) -> Vec<std::ffi::OsString> {
        vec![self.path.clone().into()]
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn verify(&mut self) -> Result<()> {
        self.pak.verify()
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn open(path: &std::path::Path) -> Result<File> {
    let file = std::fs::File::open(path).with_context(|| path.display().to_string())?;
    kumite_pak::Pak::open(Box::new(std::io::BufReader::new(file)) as Box<dyn Source>).map(|pak| File { pak, path: path.into() }).with_context(|| path.display().to_string())
}

/// A pak the page keeps, by its blob: URL. It is read in parts: a large one never loads whole.
#[cfg(target_arch = "wasm32")]
pub(crate) fn open_blob(url: &str, size: u64) -> Result<File> {
    kumite_pak::Pak::open(Box::new(blob(url, size)) as Box<dyn Source>).map(|pak| File { pak, path: PathBuf::new() })
}

/// A file the page keeps.
#[cfg(target_arch = "wasm32")]
pub(crate) fn blob(url: &str, size: u64) -> std::io::BufReader<impl Source + use<>> {
    std::io::BufReader::with_capacity(1 << 18, Blob { url: url.to_owned(), size, at: 0 })
}

#[cfg(target_arch = "wasm32")]
struct Blob {
    url: String,
    size: u64,
    at: u64,
}

#[cfg(target_arch = "wasm32")]
impl std::io::Read for Blob {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let n = (out.len() as u64).min(self.size.saturating_sub(self.at)) as usize;
        if n == 0 {
            return Ok(0);
        }
        let data = kumite_fs::blob_part(&self.url, self.at, n)?;
        out[..n].copy_from_slice(&data);
        self.at += n as u64;
        Ok(n)
    }
}

#[cfg(target_arch = "wasm32")]
impl std::io::Seek for Blob {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        use std::io::SeekFrom::*;
        let to = match to {
            Start(n) => Some(n),
            End(d) => self.size.checked_add_signed(d),
            Current(d) => self.at.checked_add_signed(d),
        };
        self.at = to.ok_or(std::io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

const PREPARING: &str = "Preparing the game";
const STARTING: &str = "Starting";

const TICK: Duration = Duration::from_nanos(1_000_000_000 / 60);
/// A game may ask for this much: textures of a frame, shapes of a picture, players of a room.
const MAX_SIDE: u32 = 4096;
const MAX_TEXTURES: usize = 4096;
const MAX_SHAPES: usize = 100_000;
const SECONDS: std::ops::RangeInclusive<f64> = 0. ..=86_400.;

/// A sheet or its part from a place on; none: it goes.
struct SheetChange {
    id: u64,
    new: Option<(Option<[usize; 2]>, egui::ColorImage, TextureOptions)>,
}

struct Texture {
    size: [u32; 2],
    smooth: bool,
    rgba: Vec<u8>,
}

/// Music and voices, in the order the game asked for them.
enum Heard {
    Sound(Vec<f32>),
    Voice(u8, Vec<f32>),
    Music {
        rate: u32,
        loop_at: Option<u32>,
        gain: f32,
        samples: Vec<f32>,
    },
    File(Sound),
    MusicFile(Track),
    /// The game's own mix goes on, at this rate.
    Mixed(u32, Vec<f32>),
}
impl Heard {
    fn is_music(&self) -> bool {
        matches!(self, Self::Music { .. } | Self::MusicFile(_))
    }
}

/// What the game made, as it is on the graphics card.
#[derive(Default)]
struct Shown {
    images: HashMap<u32, TextureHandle>,
    sheets: HashMap<u64, TextureHandle>,
    space: pak_scene::Space,
    gpu: pak_gpu::Space,
    console: pak_console::Console,
    /// The graphics are set for a 3D picture.
    deep: bool,
    /// How much of the next tick is gone, for a game that moves smoothly between two.
    ahead: f32,
    /// The statistics in the corner, when the player's graphics have them.
    debug: Option<Box<crate::debug::Stats>>,
    info: Option<crate::debug::VideoInfo>,
}

/// The engine as the game sees it. What it asks for waits here for the session.
struct Engine {
    pak: File,
    id: String,
    fingerprint: u64,
    input: Input,
    typing: bool,
    refused: Vec<String>,
    share: bool,
    release: bool,
    textures: HashMap<u32, Option<Texture>>,
    /// The size of each sheet, and what is new in them since the last picture.
    sheets: HashMap<u64, [u32; 2]>,
    sheet_changes: Vec<SheetChange>,
    picture: Vec<Draw>,
    sounds: Vec<Heard>,
    /// What the game's own mix gives next.
    stream: kumite_sdk::Stream,
    duck: bool,
    /// The music's and the effects' loudness, one channel, and the pause's.
    levels: Option<Levels>,
    /// The 2D goes with the world's copy ([`Call::OnePass`]).
    one_pass: bool,
    loads: pak_scene::Loads,
    gpu: pak_gpu::Loads,
    console: pak_console::Loads,
    /// The sound files the player has already.
    files: HashSet<String>,
    /// The music file that plays.
    track: Option<String>,
    mixed: HashMap<u32, Arc<crate::subtract::Kept>>,
    args: Vec<String>,
    /// The picture being drawn: it knows how wide a text is.
    ctx: Option<egui::Context>,
    versus: Option<versus::PakMatch>,
    room: Option<Result<group::Session, String>>,
    services: pak_services::Services,
    /// The game ended, with what it says.
    exit: Option<String>,
}

pub(super) fn reply(value: &impl serde::Serialize) -> Option<Vec<u8>> {
    postcard::to_allocvec(value).ok()
}

impl Engine {
    fn new(pak: File, args: Vec<String>) -> Result<Self> {
        #[allow(unused_mut)] // (only a computer makes videos)
        let mut services = pak_services::Services::default();
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        {
            services.again = pak.command();
        }
        Ok(Self {
            id: pak.manifest().id.clone(),
            fingerprint: pak.pak.fingerprint()?,
            pak,
            input: Input::default(),
            typing: false,
            refused: Vec::new(),
            share: false,
            release: false,
            textures: HashMap::new(),
            sheets: HashMap::new(),
            sheet_changes: Vec::new(),
            picture: Vec::new(),
            sounds: Vec::new(),
            stream: STREAM,
            levels: None,
            one_pass: false,
            duck: false,
            loads: Default::default(),
            gpu: Default::default(),
            console: Default::default(),
            files: HashSet::new(),
            track: None,
            mixed: HashMap::new(),
            args,
            ctx: None,
            versus: None,
            room: None,
            services,
            exit: None,
        })
    }

    /// Give the player this sound file of the pak.
    fn hear(&mut self, path: &str) -> Option<PathBuf> {
        let name = PathBuf::from(path);
        if !self.files.contains(path) {
            let len = u32::try_from(self.pak.pak.size(path)?).ok()?;
            let bytes = self.pak.read_part(path, 0, len).map_err(|e| log::warn!("{path}: {e:#}")).ok()?;
            kumite_audio::keep(&name, bytes);
            self.files.insert(path.to_owned());
        }
        Some(name)
    }

    /// The music that played is not needed any more.
    fn end_track(&mut self) {
        // (a video's sound is mixed at its end)
        let video = self.args.iter().any(|a| a == "--video");
        if let Some(old) = self.track.take().filter(|_| !video) {
            self.files.remove(&old);
            kumite_audio::forget(Path::new(&old));
        }
    }

    /// Said once of each kind.
    fn refuse<T>(&mut self, what: String) -> Option<T> {
        if !self.refused.contains(&what) {
            log::warn!("{}: a renderer call with bad data was refused: {what}", self.id);
            self.refused.push(what);
        }
        None
    }

    fn open_room(&self, host: bool, code: &str, server: Option<&str>, players: u8, setup: &str) -> Result<group::Session> {
        let room = kumite_net::lockstep::webrtc::Room::new(server.unwrap_or(kumite_net::online::DEFAULT_SIGNAL), code).map_err(anyhow::Error::msg)?;
        let mut link = kumite_net::online::room_link(&room.signal, &format!("pak-{}-{}", self.id, room.code), "PLAYER", 1, host);
        // (players with another version of the game are refused, not desynchronized)
        link.assets = format!("pak-{}-{players}-{:016x}", self.id, self.fingerprint);
        group::Session::new(link, usize::from(players), setup.to_owned())
    }

    fn room_state(&mut self) -> Room {
        let Some(room) = &mut self.room else { return Room::Failed("No room".into()) };
        let state = match room {
            Err(e) => return Room::Failed(e.clone()),
            Ok(s) => match s.poll() {
                Err(e) => Err(format!("{e:#}")),
                Ok(None) => Ok(None),
                Ok(Some(setup)) => Ok(Some(setup.to_owned())),
            },
        };
        match (state, room) {
            (Ok(None), Ok(s)) => Room::Waiting { connected: s.connected() as u8 },
            (Ok(Some(setup)), Ok(s)) => Room::Playing { seat: s.seat().unwrap_or(0) as u8, setup },
            (Err(e), room) => {
                *room = Err(e.clone());
                Room::Failed(e)
            }
            (_, Err(e)) => Room::Failed(e.clone()),
        }
    }

    fn leave_room(&mut self) {
        if let Some(Ok(mut s)) = self.room.take() {
            s.leave();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.files.iter().for_each(|f| kumite_audio::forget(Path::new(f)));
    }
}

impl kumite_vm::Host for Engine {
    fn call(&mut self, call: Call) -> Option<Vec<u8>> {
        let refused = |e: anyhow::Error| log::warn!("The game's call failed: {e:#}");
        match call {
            Call::Log(s) => log::info!("{}: {}", self.id, s.chars().take(2000).collect::<String>()),
            Call::Id => return reply(&self.id),
            Call::Input => return reply(&std::mem::take(&mut self.input)),
            Call::Typing(on) => self.typing = on,
            Call::ShareKeyboard(on) => self.share = on,
            Call::ReleaseKeys => self.release = true,
            Call::FileSize(path) => return reply(&self.pak.pak.size(path)?),
            Call::FileRead { path, from, len } => return self.pak.read_part(path, from, len).map_err(refused).ok(),
            Call::SaveRead(name) => return crate::save::pak_saved(&self.id, name),
            Call::SaveWrite { name, data } => return crate::save::pak_save(&self.id, name, data).then(Vec::new),
            Call::Texture { id, size: [0, _] | [_, 0], .. } => drop(self.textures.insert(id, None)),
            Call::Texture { id, size, smooth, rgba } => {
                let fits = size.iter().all(|s| *s <= MAX_SIDE) && rgba.len() == size[0] as usize * size[1] as usize * 4;
                if !fits || self.textures.len() >= MAX_TEXTURES {
                    return None;
                }
                self.textures.insert(id, Some(Texture { size, smooth, rgba: rgba.to_vec() }));
            }
            Call::Sheet { id, size: [0, _] | [_, 0], .. } => {
                self.sheets.remove(&id);
                self.sheet_changes.push(SheetChange { id, new: None });
            }
            Call::Sheet { id, at, size: [w, h], look, rgba } => {
                let [x, y] = at.unwrap_or_default();
                let [fw, fh] = if at.is_some() { *self.sheets.get(&id)? } else { [MAX_SIDE; 2] };
                let fits = x.checked_add(w)? <= fw && y.checked_add(h)? <= fh && rgba.len() == w as usize * h as usize * 4;
                if !fits || self.sheet_changes.len() >= MAX_TEXTURES || (self.sheets.len() >= MAX_TEXTURES && !self.sheets.contains_key(&id)) {
                    return None;
                }
                if at.is_none() {
                    self.sheets.insert(id, [w, h]);
                }
                let image = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], rgba);
                self.sheet_changes.push(SheetChange { id, new: Some((at.map(|p| p.map(|n| n as usize)), image, sheet_options(look))) });
            }
            Call::Scale => return reply(&self.ctx.as_ref().map_or(1., egui::Context::pixels_per_point)),
            Call::Draw(picture) if picture.len() <= MAX_SHAPES => self.picture = picture,
            Call::Draw(_) => return None,
            Call::Sound(bytes) => {
                self.sounds.push(Heard::Sound(stereo(bytes, 32767.)));
            }
            Call::RoomOpen { host, code, server, players, setup } => {
                self.leave_room();
                self.room = Some(self.open_room(host, code, server, players, setup).map_err(|e| format!("{e:#}")));
            }
            Call::RoomState => return reply(&self.room_state()),
            Call::RoomAdvance { pad, hash } => {
                let Some(Ok(s)) = &mut self.room else { return None };
                match s.advance(NetInput(pad).pad(), hash) {
                    Ok(pads) => return reply(&pads.map(|p| p.map(|p| NetInput::of(p).0))),
                    Err(e) => {
                        self.room = Some(Err(format!("{e:#}")));
                        return None;
                    }
                }
            }
            Call::RoomLeave => self.leave_room(),
            Call::Exit(message) => self.exit = Some(message.chars().take(300).collect()),
            Call::Preferences => {
                return reply(&kumite_sdk::Preferences {
                    unlock_all: crate::save::unlock_all_characters(),
                    server: kumite_net::online::DEFAULT_SIGNAL.into(),
                    touch: crate::input::touch(),
                    films: self.services.films(),
                });
            }
            Call::Args => return reply(&self.args),
            Call::TextWidth { text, size } => {
                let font = FontId::proportional(if (1. ..=1000.).contains(&size) { size } else { return None });
                return reply(&self.ctx.as_ref()?.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x));
            }
            Call::Material { id, size, filter, rgba } => self.loads.material(id, size, filter, rgba)?,
            Call::Mesh { id, material, surface, moves, vertices, indices } => self.loads.mesh(id, material, surface, moves, vertices, indices)?,
            Call::MeshMove { id, vertices } => self.loads.mesh_move(id, vertices)?,
            Call::Scene(scene) => self.loads.scene(scene)?,
            Call::Music { rate, loop_at, gain, samples } => {
                if !(1000..=192_000).contains(&rate) || !(0. ..=4.).contains(&gain) {
                    return None;
                }
                self.end_track();
                self.sounds.push(Heard::Music { rate, loop_at, gain, samples: stereo(samples, 32768.) });
            }
            Call::Duck(on) => self.duck = on,
            Call::Levels { music, effects, mono, pause: (level, ticks) } => {
                let share = |v: f32| if v.is_finite() { v.clamp(0., 1.) } else { 0. };
                self.levels = Some((share(music), share(effects), mono, (share(level), ticks)));
            }
            Call::Voice { voice, samples } => self.sounds.push(Heard::Voice(voice, stereo(samples, 32767.))),
            Call::VersusOpen { key } => {
                let seed = fnv(self.fingerprint, key.as_bytes());
                let opened = versus::PakMatch::open(&self.args, &self.id, seed);
                return reply(&match opened {
                    Ok(m) => {
                        self.versus = m;
                        Ok(self.versus.as_ref().map_or(kumite_sdk::versus::Kind::None, versus::PakMatch::kind))
                    }
                    Err(e) => Err(format!("{e:#}")),
                });
            }
            Call::VersusNext { pads, hash } => return reply(&self.versus.as_mut()?.next(pads.map(|p| p.map(|b| NetInput(b).pad())), hash).map_err(|e| format!("{e:#}"))),
            Call::VersusStatus => return reply(&self.versus.as_ref()?.status()),
            Call::VersusClose => self.versus = None,
            Call::Gpu(op) => {
                let what = kind(&op);
                return self.gpu.take(op).or_else(|| self.refuse(what)).map(|()| Vec::new());
            }
            Call::Console(op) => {
                let what = pak_console::named(op);
                return self.console.take(op).or_else(|| self.refuse(what)).map(|()| Vec::new());
            }
            Call::Stream(samples) => {
                if !samples.is_empty() {
                    self.sounds.push(Heard::Mixed(self.stream.rate, stereo(samples, 32768.)));
                }
                return reply(&self.stream);
            }
            Call::SoundFile(s) => {
                if !(0. ..=4.).contains(&s.volume) || !(0.01..=100.).contains(&s.speed) || s.loop_at.is_some_and(|t| !SECONDS.contains(&t)) {
                    return None;
                }
                let file = if s.path.is_empty() { PathBuf::new() } else { self.hear(s.path)? };
                self.sounds.push(Heard::File(Sound { file, volume: s.volume, speed: s.speed, voice: s.voice, loop_at: s.loop_at }));
            }
            Call::OnePass => self.one_pass = true,
            Call::Devices
            | Call::Settings
            | Call::SettingsWrite(_)
            | Call::Now
            | Call::Random
            | Call::Saves
            | Call::SaveRemove(_)
            | Call::Rumble { .. }
            | Call::TouchPad(_)
            | Call::TouchMenu(_)
            | Call::Mute
            | Call::ShareFile { .. }
            | Call::ChooseFiles { .. }
            | Call::Film { .. }
            | Call::NetOpen(_)
            | Call::NetSend { .. }
            | Call::NetTake
            | Call::NetClose => return self.services.call(&self.id, call),
            Call::MusicFile(m) => {
                if !(0. ..=4.).contains(&m.gain) || !SECONDS.contains(&m.start) || !SECONDS.contains(&m.loop_at) {
                    return None;
                }
                if self.track.as_deref() != Some(m.path) {
                    self.end_track();
                }
                let file = self.hear(m.path)?;
                self.track = Some(m.path.to_owned());
                self.sounds.push(Heard::MusicFile(Track { file, looped: m.looped, start: m.start, loop_at: m.loop_at, gain: m.gain }));
            }
            Call::Mixed { id, size: [0, _] | [_, 0], .. } => drop(self.mixed.remove(&id)),
            Call::Mixed { id, size: [w, h], rgba } => {
                let fits = w <= MAX_SIDE && h <= MAX_SIDE && rgba.len() == w as usize * h as usize * 4;
                if !fits || self.mixed.len() >= MAX_TEXTURES {
                    return None;
                }
                self.mixed.insert(id, Arc::new(crate::subtract::Kept::new(egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba))));
            }
        }
        Some(Vec::new())
    }
}

/// The game, which a browser compiles in its own time.
#[cfg(target_arch = "wasm32")]
type Started = std::rc::Rc<std::cell::RefCell<Option<Result<Vm<Engine>>>>>;

pub(crate) struct Game {
    name: String,
    file: Option<File>,
    args: Vec<String>,
    /// The music that waits to be played.
    music: Option<Heard>,
    #[cfg(target_arch = "wasm32")]
    starting: Started,
    /// Its code, until it is ready.
    #[cfg(not(target_arch = "wasm32"))]
    compiling: Option<Compiling>,
    #[cfg(not(target_arch = "wasm32"))]
    code: Option<Result<kumite_vm::Code>>,
    loading: Loading,
    vm: Option<Vm<Engine>>,
    shown: Shown,
    muted: bool,
    /// Where the pointer is, in points.
    pointer: [f32; 2],
    /// The Game data button is shown until then.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    button_until: web_time::Instant,
    /// The engine's settings, open over the game.
    settings: Option<Box<(Screen, EguiLayer)>>,
    /// Whether the on-screen pad rests. None: not told yet.
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    rests: Option<bool>,
    /// The screen, looked at when the picture had this size.
    display: Display,
    seen: [u32; 2],
    /// As the window is, once the game showed the player's graphics.
    graphics: Option<Graphics>,
    /// A browser enters full screen at a press only.
    full_screen_waits: bool,
    /// What the player is told for a while: the save cannot be kept.
    notice: Option<(String, web_time::Instant)>,
}

pub(crate) type Play = Host<Game>;

/// The picture until the game is ready.
struct Loading {
    since: web_time::Instant,
    /// How much of it is on the screen: it fades over the game's first pictures. (0: it was not needed)
    left: f32,
}
impl Loading {
    /// A game that is ready before then starts without it.
    const AFTER: Duration = Duration::from_millis(120);
    const FADE: f32 = 0.4;

    fn seconds(&self) -> f32 {
        self.since.elapsed().as_secs_f32()
    }
    /// The game is there. (a game's first pictures may take long: the fade is still seen)
    fn fade(&mut self, passed: Duration) {
        self.left = (self.left - passed.as_secs_f32().min(1. / 30.) / Self::FADE).max(0.);
    }
}

/// A match or a room with other computers: leaving it is not for a press beside it.
fn with_others(e: &Engine) -> bool {
    e.versus.is_some() || e.room.is_some() || e.services.online()
}

/// How long the Game data button is shown once a game starts, and once the pointer moved. (a browser's is the page's;
/// Android's way is the settings)
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
const BUTTON_FIRST: Duration = Duration::from_secs(10);
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
const BUTTON_MOVED: Duration = Duration::from_secs(3);

/// Where the Game data button is on a picture so wide, in points.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn data_button(width: f32) -> Rect {
    Rect::from_min_size(pos2(width - 122., 10.), vec2(112., 28.))
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn draw_data_button(ctx: &egui::Context, pointer: [f32; 2]) {
    let at = data_button(ctx.content_rect().width());
    let ink = if at.contains(pointer.into()) { Color32::WHITE } else { Color32::from_gray(190) };
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("game data")));
    painter.rect(at, 14., Color32::from_black_alpha(200), egui::Stroke::new(1., ink.gamma_multiply(0.5)), egui::StrokeKind::Inside);
    painter.text(at.center(), Align2::CENTER_CENTER, "Game data", FontId::proportional(14.), ink);
}

/// Where the games' compiled code is kept. (None: nowhere, as for the tests.)
#[cfg(not(target_arch = "wasm32"))]
fn code_folder() -> Option<PathBuf> {
    std::path::absolute(crate::save::save_dir()).ok().filter(|_| !cfg!(test)).map(|d| d.join("code"))
}

/// A game's code compiling on a thread of its own, the picture going on meanwhile.
#[cfg(not(target_arch = "wasm32"))]
type Compiling = std::sync::mpsc::Receiver<Result<kumite_vm::Code>>;

#[cfg(not(target_arch = "wasm32"))]
fn compile(file: &mut File) -> Compiling {
    let (tell, told) = std::sync::mpsc::channel();
    let logic = file.pak.logic();
    std::thread::spawn(move || {
        let code = logic.and_then(|l| kumite_vm::Code::new(&l, code_folder().as_deref()));
        // (the game was left meanwhile)
        let _ = tell.send(code);
    });
    told
}

#[cfg(any(target_arch = "wasm32", test, not(target_os = "android")))]
async fn start(mut file: File, args: Vec<String>) -> Result<Vm<Engine>> {
    let logic = file.pak.logic()?;
    let mut vm = Vm::new(&logic, Engine::new(file, args)?).await?;
    vm.start()?;
    Ok(vm)
}

/// Whole frames of two channels.
fn stereo(bytes: &[u8], one: f32) -> Vec<f32> {
    let (samples, _) = bytes.as_chunks::<2>();
    samples[..samples.len() & !1].iter().map(|s| f32::from(i16::from_le_bytes(*s)) / one).collect()
}

fn color([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn area([x, y, w, h]: [f32; 4]) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// A 3D picture as the command line wants it, else as the game was made for, else as this graphics card can draw it.
fn settings(r: &mut Renderer, args: &[String], (smooth, samples): (bool, u32), player: Option<&Graphics>, display: &Display) -> Result<()> {
    let opt = |key: &str| args.windows(2).find(|p| p[0] == key).map(|p| p[1].clone());
    let mut graphics = player.cloned().unwrap_or_else(|| crate::save::Records::load().graphics).with_args(opt, |k| args.iter().any(|a| a == k))?;
    if display.phone {
        graphics = display.fit(graphics);
    }
    let mut graphics = display.render(&graphics);
    if player.is_none() && opt("--aa").is_none() && opt("--look").is_none() {
        let [w, h] = r.size();
        let gpu = crate::graphics::Gpu::of(r.device_type());
        let fast = !cfg!(any(target_os = "android", target_arch = "wasm32")) && w.saturating_mul(h) <= 1920 * 1080 && gpu != crate::graphics::Gpu::Software;
        graphics.msaa = match samples {
            _ if graphics.msaa > 1 => graphics.msaa,
            0 if fast => 4,
            0 => gpu.enhanced().msaa.max(1),
            n => n.min(4),
        };
        graphics.smooth_textures |= smooth;
    }
    r.set_settings(graphics);
    Ok(())
}

/// Without a device: a tick's worth.
const STREAM: kumite_sdk::Stream = kumite_sdk::Stream { rate: 48_000, wanted: 800 };

type Levels = (f32, f32, bool, (f32, u32));

/// The game's loudness, once a tick.
fn hush(audio: &mut kumite_audio::Audio, (levels, duck): (Option<Levels>, bool)) {
    if let Some(l) = levels {
        (audio.music_volume, audio.sfx_volume, audio.mono, audio.pause_level) = l;
    }
    audio.duck(duck);
}

fn sheet_options(look: kumite_sdk::SheetLook) -> TextureOptions {
    let [magnification, minification] = look.smooth.map(|on| if on { egui::TextureFilter::Linear } else { egui::TextureFilter::Nearest });
    let wrap_mode = match look.wrap {
        Wrap::Clamp => egui::TextureWrapMode::ClampToEdge,
        Wrap::Repeat => egui::TextureWrapMode::Repeat,
        Wrap::Mirror => egui::TextureWrapMode::MirroredRepeat,
    };
    TextureOptions { magnification, minification, wrap_mode, mipmap_mode: None }
}

/// None: these are no triangles.
fn mesh(texture_id: egui::TextureId, vertices: &[u8], indices: &[u8]) -> Option<egui::Mesh> {
    const VERTEX: usize = 20;
    let (vertices, []) = vertices.as_chunks::<VERTEX>() else { return None };
    let (indices, []) = indices.as_chunks::<4>() else { return None };
    let vertices: Vec<_> = vertices
        .iter()
        .map(|v| {
            let [x, y, u, w] = std::array::from_fn(|i| f32::from_le_bytes(std::array::from_fn(|b| v[i * 4 + b])));
            egui::epaint::Vertex { pos: pos2(x, y), uv: pos2(u, w), color: Color32::from_rgba_premultiplied(v[16], v[17], v[18], v[19]) }
        })
        .collect();
    let indices: Vec<u32> = indices.iter().map(|i| u32::from_le_bytes(*i)).collect();
    let good = indices.len().is_multiple_of(3) && indices.iter().all(|i| (*i as usize) < vertices.len()) && vertices.iter().all(|v| v.pos.is_finite() && v.uv.is_finite());
    good.then_some(egui::Mesh { indices, vertices, texture_id })
}

/// Take the game's new textures and draw its picture.
fn show(ctx: &egui::Context, engine: &mut Engine, shown: &mut Shown) {
    let Shown { images: shown, sheets, .. } = shown;
    for SheetChange { id, new } in engine.sheet_changes.drain(..) {
        match (new, sheets.get_mut(&id)) {
            (None, _) => drop(sheets.remove(&id)),
            (Some((Some(at), image, options)), Some(sheet)) => sheet.set_partial(at, image, options),
            (Some((Some(_), ..)), None) => {}
            (Some((None, image, options)), Some(sheet)) => sheet.set(image, options),
            (Some((None, image, options)), None) => drop(sheets.insert(id, ctx.load_texture(format!("pak sheet {id}"), image, options))),
        }
    }
    for (id, new) in engine.textures.drain() {
        let Some(t) = new else {
            shown.remove(&id);
            continue;
        };
        let image = egui::ColorImage::from_rgba_unmultiplied(t.size.map(|s| s as usize), &t.rgba);
        let options = if t.smooth { TextureOptions::LINEAR } else { TextureOptions::NEAREST };
        match shown.get_mut(&id) {
            Some(handle) => handle.set(image, options),
            None => drop(shown.insert(id, ctx.load_texture(format!("pak {id}"), image, options))),
        }
    }
    let whole = ctx.layer_painter(egui::LayerId::background());
    let mut painter = whole.clone();
    if engine.loads.scene.is_none() && !engine.gpu.shows() && !engine.console.shows() {
        painter.rect_filled(ctx.content_rect(), 0., Color32::BLACK);
    }
    for d in &engine.picture {
        match d {
            // (a number that is none draws nothing: egui must not see it)
            Draw::Rect { at, .. } | Draw::Image { at, .. } | Draw::Light { at, .. } | Draw::Clip(Some(at)) | Draw::Frame { at, .. } | Draw::Mixed { at, .. } if !at.iter().all(|v| v.is_finite()) => {}
            Draw::Text { at, size, .. } if !(at.iter().all(|v| v.is_finite()) && (1. ..=1000.).contains(size)) => {}
            Draw::Paragraph { at, size, width, .. } if !(at.iter().all(|v| v.is_finite()) && (1. ..=1000.).contains(size) && *width > 0.) => {}
            Draw::Quad { corners, .. } if !corners.as_flattened().iter().all(|v| v.is_finite()) => {}
            Draw::Polygon { corners, .. } if !corners.as_flattened().iter().all(|v| v.is_finite()) => {}
            Draw::Line { ends, width, .. } if !(ends.as_flattened().iter().all(|v| v.is_finite()) && width.is_finite()) => {}
            Draw::Paragraph { text, at, size, width, color: c } => {
                let lines = painter.layout(text.clone(), FontId::proportional(*size), color(*c), *width);
                painter.galley(pos2(at[0], at[1]) - lines.size() * 0.5, lines, color(*c));
            }
            Draw::Frame { at, round, width, color: c } => {
                let round = if round.is_finite() { *round } else { 0. };
                painter.rect_stroke(area(*at), round, egui::Stroke::new(if width.is_finite() { *width } else { 0. }, color(*c)), egui::StrokeKind::Inside);
            }
            Draw::Rect { at, round, color: c } => drop(painter.rect_filled(area(*at), if round.is_finite() { *round } else { 0. }, color(*c))),
            Draw::Image { texture, at, from: [u, v, w, h], tint } => {
                if let Some(t) = shown.get(texture) {
                    painter.image(t.id(), area(*at), Rect::from_min_size(pos2(*u, *v), vec2(*w, *h)), color(*tint));
                }
            }
            Draw::Light { texture, at, from: [u, v, w, h], tint: [r, g, b] } => {
                if let Some(t) = shown.get(texture) {
                    painter.image(t.id(), area(*at), Rect::from_min_size(pos2(*u, *v), vec2(*w, *h)), Color32::from_rgba_premultiplied(*r, *g, *b, 0));
                }
            }
            Draw::Quad { texture, corners, from: [u, v, w, h], tint: [r, g, b, a] } => {
                if let Some(t) = shown.get(texture) {
                    let color = Color32::from_rgba_premultiplied(*r, *g, *b, *a);
                    let mut mesh = egui::Mesh::with_texture(t.id());
                    for ([x, y], uv) in corners.iter().zip([pos2(*u, *v), pos2(u + w, *v), pos2(u + w, v + h), pos2(*u, v + h)]) {
                        mesh.vertices.push(egui::epaint::Vertex { pos: pos2(*x, *y), uv, color });
                    }
                    mesh.add_triangle(0, 1, 2);
                    mesh.add_triangle(0, 2, 3);
                    painter.add(mesh);
                }
            }
            Draw::Polygon { corners, color: c } => drop(painter.add(egui::Shape::convex_polygon(corners.iter().map(|&[x, y]| pos2(x, y)).collect(), color(*c), egui::Stroke::NONE))),
            Draw::Line { ends, width, color: c } => drop(painter.line_segment(ends.map(|[x, y]| pos2(x, y)), egui::Stroke::new(*width, color(*c)))),
            Draw::Clip(Some(at)) => painter = whole.with_clip_rect(area(*at)),
            Draw::Clip(None) => painter = whole.clone(),
            Draw::Mesh { sheet, vertices, indices } => {
                if let Some(mesh) = sheets.get(sheet).and_then(|t| mesh(t.id(), vertices, indices)) {
                    painter.add(mesh);
                }
            }
            Draw::Behind => kumite_sdk::egui::behind(&whole),
            Draw::Mixed { picture, at, mix } => {
                if let Some(p) = engine.mixed.get(picture) {
                    let k = match mix {
                        Mix::Subtract(k) => Some(*k),
                        Mix::Double => None,
                    };
                    crate::subtract::kept(&painter, area(*at), p.clone(), k);
                }
            }
            Draw::Text { text, at, size, align, row, mono, color: c } => {
                let x = match align {
                    Align::Left => egui::Align::Min,
                    Align::Center => egui::Align::Center,
                    Align::Right => egui::Align::Max,
                };
                let y = match row {
                    Row::Middle => egui::Align::Center,
                    Row::Top => egui::Align::Min,
                    Row::Bottom => egui::Align::Max,
                };
                let align = Align2([x, y]);
                painter.text(pos2(at[0], at[1]), align, text, if *mono { FontId::monospace(*size) } else { FontId::proportional(*size) }, color(*c));
            }
        }
    }
}

fn picture(r: &mut Renderer, layer: &mut EguiLayer, window: Option<&winit::window::Window>, vm: &mut Vm<Engine>, shown: &mut Shown, over: impl Fn(&egui::Context)) -> Result<()> {
    let size = r.size();
    let began = web_time::Instant::now();
    let mut drawn = Ok(());
    let mut overlay = layer.run(window, size, |ctx| {
        let view = ctx.content_rect();
        vm.host(|e| e.ctx = Some(ctx.clone()));
        drawn = vm.draw([view.width(), view.height()]);
        vm.host(|e| {
            show(ctx, e, shown);
            e.services.show_film(ctx);
        });
        if let (Some(d), Some(info)) = (&shown.debug, &shown.info) {
            d.ui(ctx, info);
        }
        over(ctx);
    });
    drawn?;
    let ui = began.elapsed();
    vm.host(|e| {
        // (before its textures are made)
        if (e.loads.used || e.gpu.used()) && !std::mem::replace(&mut shown.deep, true) {
            settings(r, &e.args, e.gpu.look, e.services.graphics.as_ref(), &e.services.display)?;
        }
        if let Some(step) = e.gpu.motion {
            r.set_motion(step.0, if step.1 { 1. } else { shown.ahead });
        }
        r.set_one_pass(e.one_pass);
        shown.gpu.load(r, &mut e.gpu);
        if let Some(stats) = shown.gpu.draw(r, &e.gpu, &mut overlay)? {
            if let Some(d) = &mut shown.debug {
                (d.drawn, d.ui_ms, d.render_ms) = (stats, ui.as_secs_f32() * 1000., (began.elapsed() - ui).as_secs_f32() * 1000.);
            }
            return Ok(());
        }
        shown.space.load(r, &mut e.loads);
        shown.console.draw(r, &mut e.console);
        match shown.console.shot().filter(|_| e.console.shows()) {
            Some(shot) => shown.space.draw(r, e.loads.scene.as_ref(), &mut kumite_render::console::Under { shot, over: &mut overlay }),
            None => shown.space.draw(r, e.loads.scene.as_ref(), &mut overlay),
        }
    })
}

fn play(audio: &mut kumite_audio::Audio, heard: Heard) {
    match heard {
        Heard::Sound(s) => audio.pcm(&Arc::from(s)),
        Heard::Voice(v, s) => audio.pcm_voice(&Arc::from(s), Some(v)),
        Heard::File(s) => audio.sound(&s),
        Heard::MusicFile(track) => audio.music(Some(&track)),
        Heard::Mixed(rate, s) => audio.mixed(rate, s),
        Heard::Music { samples, .. } if samples.is_empty() => audio.music(None),
        Heard::Music { rate, loop_at, gain, samples } => {
            let mut track = Track::plain(Path::new("pak"), loop_at.is_some());
            track.loop_at = f64::from(loop_at.unwrap_or(0)) / f64::from(rate);
            track.gain = gain;
            audio.music_pcm(&track, rate, samples);
        }
    }
}

/// An enum's value without what it holds: `Mesh`.
pub(super) fn kind(value: &impl std::fmt::Debug) -> String {
    struct Name(String);
    impl std::fmt::Write for Name {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            let word = s.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
            self.0.push_str(word);
            // (an error: the rest, which can be megabytes, is not written)
            if word.len() == s.len() && self.0.len() < 32 {
                Ok(())
            } else {
                Err(std::fmt::Error)
            }
        }
    }
    let mut name = Name(String::new());
    let _ = std::fmt::Write::write_fmt(&mut name, format_args!("{value:?}"));
    name.0
}

fn sdk_key(key: Key) -> kumite_sdk::Key {
    use kumite_sdk::Key as K;
    match key {
        Key::Up => K::Up,
        Key::Down => K::Down,
        Key::Left => K::Left,
        Key::Right => K::Right,
        Key::Button(n) => K::Button(n as u8),
        Key::Start => K::Start,
        Key::Back => K::Back,
    }
}

impl Play {
    pub fn new(#[cfg_attr(target_arch = "wasm32", allow(unused_mut))] mut file: File, args: &[String]) -> Result<Self> {
        let controls = crate::save::Records::load().controls;
        let game = Game {
            name: file.manifest().name.clone(),
            // (before there is a window: a phone takes a while over both)
            #[cfg(not(target_arch = "wasm32"))]
            compiling: Some(compile(&mut file)),
            file: Some(file),
            args: args.to_vec(),
            music: None,
            #[cfg(target_arch = "wasm32")]
            starting: Started::default(),
            #[cfg(not(target_arch = "wasm32"))]
            code: None,
            loading: Loading { since: web_time::Instant::now(), left: 0. },
            vm: None,
            shown: Shown::default(),
            muted: false,
            pointer: [0.; 2],
            #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
            button_until: web_time::Instant::now() + BUTTON_FIRST,
            settings: None,
            #[cfg(any(target_arch = "wasm32", target_os = "android"))]
            rests: None,
            display: Display::default(),
            seen: [0; 2],
            graphics: None,
            full_screen_waits: false,
            #[cfg(not(target_arch = "wasm32"))]
            notice: crate::save::lock().map(|m| (m.to_owned(), web_time::Instant::now())),
            #[cfg(target_arch = "wasm32")]
            notice: None,
        };
        Ok(Host::create(game, controls))
    }

    /// The game, once it is ready.
    #[cfg(target_arch = "wasm32")]
    fn started(&mut self) -> Option<Result<Vm<Engine>>> {
        self.game.starting.borrow_mut().take()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn started(&mut self) -> Option<Result<Vm<Engine>>> {
        use std::sync::mpsc::TryRecvError;
        if let Some(compiling) = &self.game.compiling {
            self.game.code = Some(match compiling.try_recv() {
                Ok(code) => code,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("its code could not be compiled")),
            });
            self.game.compiling = None;
            // (its start holds the window's thread up: the picture says so first)
            if self.game.loading.left > 0. {
                return None;
            }
        }
        let code = self.game.code.take()?;
        let (file, args) = (self.game.file.take()?, self.game.args.clone());
        // (a game asks for it once, as it starts)
        if let (Some(w), Some(r)) = (&self.window, &self.renderer) {
            self.game.display = crate::gamedata::settings::display(w, r);
        }
        let display = self.game.display.clone();
        Some(code.and_then(|code| {
            let mut vm = Vm::of(&code, Engine::new(file, args)?)?;
            vm.host(|e| e.services.display = display);
            vm.start()?;
            Ok(vm)
        }))
    }

    /// The picture until the game is ready.
    fn wait(&mut self) -> Result<()> {
        let (Some(r), Some(layer)) = (&mut self.renderer, &mut self.layer) else { return Ok(()) };
        if self.game.loading.since.elapsed() < Loading::AFTER {
            return Ok(());
        }
        self.game.loading.left = 1.;
        let (name, t) = (&self.game.name, self.game.loading.seconds());
        #[cfg(target_arch = "wasm32")]
        let doing = PREPARING;
        #[cfg(not(target_arch = "wasm32"))]
        let doing = if self.game.code.is_some() { STARTING } else { PREPARING };
        let mut overlay = layer.run(self.window.as_deref(), r.size(), |ctx| crate::gamedata::loading(ctx, name, doing, t, 1.));
        r.render_flat(&mut overlay).map(drop)
    }

    fn stop(&mut self, e: &anyhow::Error) {
        log::error!("{}: {e:#}", self.game.name);
        self.message = Some(format!("{} stopped. {e:#}", self.game.name));
        self.game.vm = None;
        self.game_data = true;
    }

    fn tick(&mut self) -> Result<()> {
        let Some(vm) = &mut self.game.vm else { return Ok(()) };
        let (share, typing) = vm.host(|e| (e.share, e.typing));
        let down = |c| !typing && (self.held.contains(&c) || self.tapped.contains(&c));
        let keys = self.controls.seat_keyboard_pads(share, down);
        self.tapped.clear();
        let pads = self.pads.frame_pads(&self.controls);
        let mut input: [u16; 4] = std::array::from_fn(|i| NetInput::of(crate::controls::merge(pads[i].unwrap_or_default(), keys.get(i).copied().unwrap_or_default())).0);
        let (held, taps) = (self.pads.held(), std::mem::take(&mut self.shoulders));
        for (i, pad) in input.iter_mut().enumerate() {
            *pad |= held[i].iter().flatten().fold(taps[i], |bits, b| bits | super::native::shoulder(self.controls.pad(i), *b));
        }
        let mut states = pak_services::pad_states(&input, &held);
        if self.game.settings.is_some() {
            (input, states) = Default::default();
        }
        let picked = crate::files::take_opened();
        let stream = self.audio.as_ref().and_then(kumite_audio::Audio::mixed_wanted).map_or(STREAM, |(rate, wanted)| kumite_sdk::Stream { rate, wanted });
        vm.host(|e| {
            e.stream = stream;
            e.input.pads = input;
            e.services.pads = states;
            e.services.files(picked);
        });
        let began = web_time::Instant::now();
        vm.tick()?;
        if let Some(d) = &mut self.game.shown.debug {
            d.stepped(began.elapsed().as_secs_f32() * 1000.);
        }
        let (mut sounds, duck, exit) = vm.host(|e| (std::mem::take(&mut e.sounds), (e.levels, e.duck), e.exit.take()));
        if let Some(i) = sounds.iter().rposition(|s| s.is_music()) {
            self.game.music = Some(sounds.remove(i));
        }
        if vm.host(|e| std::mem::take(&mut e.release)) {
            self.held.clear();
        }
        let (rumble, muted, changed) = vm.host(|e| (e.services.rumble, e.services.muted, e.services.changed.take()));
        for (p, (heavy, light)) in rumble.into_iter().enumerate() {
            self.pads.rumble(p, (heavy * 255.) as u8, light);
        }
        #[cfg(any(target_arch = "wasm32", target_os = "android"))]
        if let Some(buttons) = vm.host(|e| e.services.touch.take()) {
            self.pads.touch_buttons(buttons);
        }
        if let Some((controls, graphics)) = changed {
            self.controls = controls;
            self.show_as(graphics);
        }
        if let Some(audio) = &mut self.audio {
            // (a browser has no sound before the first press: the music waits for it)
            if audio.ready_for_music() {
                sounds.extend(self.game.music.take());
            }
            hush(audio, duck);
            for s in sounds {
                play(audio, s);
            }
            if muted != std::mem::replace(&mut self.game.muted, muted) {
                audio.toggle_mute();
            }
        }
        if let Some(message) = exit {
            self.message = (!message.is_empty()).then_some(message);
            self.game_data = true;
        }
        Ok(())
    }
}

/// The window as the player set it in a game.
impl Play {
    /// The screen and the graphics card as they are now (the window may have moved, the page resized).
    fn look_around(&mut self) {
        let (Some(w), Some(r)) = (&self.window, &self.renderer) else { return };
        let size = r.size();
        if std::mem::replace(&mut self.game.seen, size) != size {
            self.game.display = crate::gamedata::settings::display(w, r);
        }
        if let Some(vm) = &mut self.game.vm {
            vm.host(|e| {
                if e.services.display != self.game.display {
                    e.services.display = self.game.display.clone();
                }
            });
        }
    }

    fn show_as(&mut self, g: Graphics) {
        let args = &self.game.args;
        let opt = |key: &str| args.windows(2).find(|p| p[0] == key).map(|p| p[1].clone());
        let g = match &self.game.graphics {
            Some(_) => g,
            None => g.clone().with_args(opt, |k| args.iter().any(|a| a == k)).unwrap_or(g),
        };
        let g = self.game.display.fit(g);
        let frame = |g: &Graphics| (g.display, g.resolution);
        if let Some(w) = self.window.as_ref().filter(|_| self.game.graphics.as_ref().map(frame) != Some(frame(&g))) {
            // (a page's canvas fills it; its full screen waits for the player's next press)
            if cfg!(target_arch = "wasm32") {
                self.game.full_screen_waits = g.display != DisplayMode::Window;
                if !self.game.full_screen_waits && w.fullscreen().is_some() {
                    w.set_fullscreen(None);
                }
            } else if !self.game.display.phone {
                g.apply(w);
            }
        }
        if let Some(r) = self.renderer.as_mut().filter(|_| self.game.graphics.is_some()) {
            r.set_settings(self.game.display.render(&g));
        }
        self.game.graphics = Some(g);
    }
}

/// The engine's settings over the game.
impl Play {
    fn open_settings(&mut self) {
        let (Some(r), Some(_)) = (&self.renderer, &self.game.vm) else { return };
        let layer = EguiLayer::new(r.device(), r.overlay_format(), self.window.as_deref());
        let mut screen = Screen::new();
        screen.open_settings(self.game.display.clone(), true);
        self.game.settings = Some(Box::new((screen, layer)));
        self.held.clear();
        self.tapped.clear();
        self.blur();
        if let Some(vm) = &mut self.game.vm {
            vm.host(|e| e.services.hear(kumite_sdk::Event::Blurred));
        }
    }

    fn close_settings(&mut self) {
        self.game.settings = None;
        self.shoulders = [0; 4];
    }

    /// The on-screen pad rests while the settings or a menu of the game's own take the fingers.
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    fn rest(&mut self) {
        let rests = self.game.settings.is_some() || self.game.vm.as_mut().is_some_and(|vm| vm.host(|e| e.services.touch_menu));
        if self.game.rests.replace(rests) != Some(rests) {
            #[cfg(target_arch = "wasm32")]
            crate::gamedata::web::pad_rests(rests);
            #[cfg(target_os = "android")]
            self.pads.touch.get_mut().lift();
        }
    }

    /// The settings drawn, and what the player did there.
    fn settings(&mut self) {
        let (Some(open), Some(r)) = (&mut self.game.settings, &mut self.renderer) else { return };
        let (screen, layer) = &mut **open;
        let mut commands = Vec::new();
        let mut frame = layer.run(None, r.size(), |ctx| commands = screen.frame(ctx, &Status::default()));
        if let Err(e) = r.render_with(&crate::gamedata::camera(), &[], &[], &[], None, &[], Some(&mut frame)) {
            log::error!("render: {e:#}");
        }
        drop(frame);
        for c in commands {
            match c {
                Command::Close => self.close_settings(),
                Command::Leave => self.game_data = true,
                Command::Changed { picture } => self.changed(picture),
                #[cfg(target_os = "android")]
                Command::Touch => {
                    self.close_settings();
                    self.pads.touch.get_mut().edit = Some(Default::default());
                }
                _ => {}
            }
        }
    }

    fn changed(&mut self, picture: bool) {
        let was = self.controls.clone();
        let saved = crate::save::Records::load();
        self.controls = saved.controls;
        if let Some(a) = &mut self.audio {
            a.set_volume(saved.volume.0);
        }
        if picture {
            self.show_as(saved.graphics.clone());
            // (the game's own look over it, at its next picture)
            self.game.shown.deep = false;
        }
        if let Some(vm) = &mut self.game.vm.as_mut().filter(|_| picture || was != self.controls) {
            vm.host(|e| {
                if let Some(g) = &mut e.services.graphics {
                    *g = saved.graphics;
                }
                e.services.hear(kumite_sdk::Event::Settings);
            });
        }
    }
}

impl Runtime for Play {
    const TITLE: &'static str = "OpenKumite";

    #[cfg(target_arch = "wasm32")]
    fn prepare(&mut self) {
        let Some(file) = self.game.file.take() else { return };
        let (slot, args) = (self.game.starting.clone(), self.game.args.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let vm = start(file, args).await;
            *slot.borrow_mut() = Some(vm);
        });
    }
    /// (its code compiles since [`Play::new`])
    #[cfg(not(target_arch = "wasm32"))]
    fn prepare(&mut self) {}

    fn blur(&mut self) {
        if let Some(vm) = &mut self.game.vm {
            vm.host(|e| e.input.blurred = true);
        }
    }

    #[cfg(target_os = "android")]
    fn covered(&self) -> bool {
        self.game.rests == Some(true)
    }

    fn hear(&mut self, event: &WindowEvent) -> bool {
        if let WindowEvent::KeyboardInput { event, .. } = event
            && event.state.is_pressed()
            && !event.repeat
            && event.physical_key == winit::keyboard::PhysicalKey::Code(KeyCode::F7)
        {
            match self.game.settings {
                Some(_) => self.close_settings(),
                None => self.open_settings(),
            }
            return true;
        }
        if let Some(open) = &mut self.game.settings {
            open.0.event(event);
            return true;
        }
        let press = matches!(event, WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed()) || matches!(event, WindowEvent::MouseInput { state, .. } if state.is_pressed());
        let full = self.window.as_ref().is_some_and(|w| w.fullscreen().is_some());
        if let (WindowEvent::KeyboardInput { event, .. }, Some(r)) = (event, &mut self.renderer)
            && press
            && event.physical_key == winit::keyboard::PhysicalKey::Code(KeyCode::F12)
        {
            r.request_capture();
        }
        if let Some(w) = self.window.as_ref().filter(|_| press && self.game.full_screen_waits) {
            w.set_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
            self.game.full_screen_waits = false;
        } else if cfg!(target_arch = "wasm32")
            && matches!(event, WindowEvent::Resized(_))
            && !full
            && !self.game.full_screen_waits
            && let Some(g) = self.game.graphics.as_mut().filter(|g| g.display != DisplayMode::Window)
        {
            // (the browser left it, with Esc: the player's choice from now on)
            g.display = DisplayMode::Window;
            let mut r = crate::save::Records::load();
            r.graphics.display = DisplayMode::Window;
            r.save();
        }
        let Some(vm) = &mut self.game.vm else { return false };
        let scale = self.layer.as_ref().map_or(1., |l| l.ctx.pixels_per_point());
        let events = pak_services::event(event, scale, &mut self.game.pointer);
        // (a press on it is not the game's)
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        if let (Some(r), Some(layer)) = (&self.renderer, &self.layer) {
            use winit::event::{ElementState, MouseButton};
            let now = web_time::Instant::now();
            let width = r.size()[0] as f32 / layer.ctx.pixels_per_point();
            match event {
                WindowEvent::CursorMoved { .. } => self.game.button_until = self.game.button_until.max(now + BUTTON_MOVED),
                WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. }
                    if now < self.game.button_until && data_button(width).contains(self.game.pointer.into()) && !vm.host(|e| with_others(e)) =>
                {
                    self.game_data = true;
                    return true;
                }
                _ => {}
            }
        }
        vm.host(|e| {
            events.into_iter().for_each(|x| e.services.hear(x));
            e.services.raw
        })
    }

    fn pressed(&mut self, code: KeyCode, event: KeyEvent) {
        let Some(vm) = &mut self.game.vm else {
            if code == KeyCode::Escape {
                self.command(0, Key::Back);
            }
            return;
        };
        if vm.host(|e| e.typing) {
            let text = if code == KeyCode::Backspace { Some("\u{8}".into()) } else { event.text };
            let end = matches!(code, KeyCode::Enter | KeyCode::Escape);
            vm.host(|e| match text {
                Some(t) if !end => e.input.text.push_str(&t),
                _ if end => e.input.keys.push((0, if code == KeyCode::Enter { kumite_sdk::Key::Start } else { kumite_sdk::Key::Back })),
                _ => {}
            });
            return;
        }
        if code == KeyCode::KeyM {
            if let Some(audio) = &mut self.audio {
                audio.toggle_mute();
            }
            return;
        }
        self.held.insert(code);
        self.tapped.insert(code);
        if let Some((side, key)) = self.controls.menu_key(code) {
            self.command(side, key);
        }
    }

    fn button(&mut self, side: usize, button: crate::controls::PadButton) -> bool {
        if let Some(open) = &mut self.game.settings {
            open.0.button(button);
            return true;
        }
        let Some(vm) = &mut self.game.vm else { return false };
        vm.host(|e| {
            e.services.hear(kumite_sdk::Event::Button { player: side as u8, button: button as u8 });
            e.services.raw
        })
    }

    fn command(&mut self, side: usize, key: Key) {
        match &mut self.game.vm {
            Some(vm) => vm.host(|e| e.input.keys.push((side as u8, sdk_key(key)))),
            None => self.game_data |= key == Key::Back,
        }
    }

    fn redraw(&mut self) -> Result<()> {
        let started = self.started();
        match started {
            Some(Ok(vm)) => {
                self.game.vm = Some(vm);
                self.clock = web_time::Instant::now();
                let saved = crate::save::Records::load();
                if let Some(a) = &mut self.audio {
                    a.set_volume(saved.volume.0);
                }
                if saved.graphics != Graphics::default() {
                    self.show_as(saved.graphics);
                }
                if let Some(w) = &self.window {
                    w.set_title(&format!("OpenKumite · {}", self.game.name));
                }
            }
            Some(Err(e)) => self.stop(&e),
            None => {}
        }
        self.look_around();
        let now = web_time::Instant::now();
        self.elapsed += (now - self.clock).min(TICK * 6);
        if self.game.vm.is_some() {
            self.game.loading.fade(now - self.clock);
        }
        self.clock = now;
        #[cfg(target_arch = "wasm32")]
        let asked = crate::gamedata::web::settings_asked();
        #[cfg(target_os = "android")]
        let asked = std::mem::take(&mut self.pads.touch.get_mut().asked);
        #[cfg(any(target_arch = "wasm32", target_os = "android"))]
        {
            if asked {
                self.open_settings();
            }
            self.rest();
        }
        // (a match with another computer goes on without this player)
        if self.game.settings.is_some() && !self.game.vm.as_mut().is_some_and(|vm| vm.host(|e| with_others(e))) {
            self.elapsed = Duration::ZERO;
        }
        while self.elapsed >= TICK {
            self.elapsed -= TICK;
            if let Err(e) = self.tick() {
                self.stop(&e);
            }
        }
        if self.game.settings.is_some() {
            self.settings();
            return Ok(());
        }
        self.game.shown.ahead = self.elapsed.as_secs_f32() / TICK.as_secs_f32();
        let shown = &mut self.game.shown;
        shown.info = self
            .game
            .graphics
            .as_ref()
            .filter(|g| g.stats)
            .zip(self.renderer.as_ref())
            .map(|(g, r)| crate::debug::VideoInfo::of(r, g, self.game.display.render(g).scale, self.window.as_deref(), false));
        match &shown.info {
            Some(_) => shown.debug.get_or_insert_default().frame_tick(),
            None => shown.debug = None,
        }
        if let Some(why) = crate::save::take_failure() {
            self.game.notice = Some((why, now));
        }
        self.game.notice.take_if(|(_, since)| now.duration_since(*since).as_secs() >= 8);
        let notice = self.game.notice.as_ref().map(|(text, _)| text.as_str());
        if self.game.vm.is_none() && !self.game_data {
            return self.wait();
        }
        let (loading, name) = (&self.game.loading, &self.game.name);
        let (Some(r), Some(layer), Some(vm)) = (&mut self.renderer, &mut self.layer, &mut self.game.vm) else { return Ok(()) };
        #[cfg(target_os = "android")]
        let (pads, size, rests) = (&self.pads, r.size(), self.game.rests == Some(true));
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        let button = (now < self.game.button_until && !vm.host(|e| with_others(e))).then_some(self.game.pointer);
        let over = |ctx: &egui::Context| {
            #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
            if let Some(pointer) = button {
                draw_data_button(ctx, pointer);
            }
            #[cfg(target_os = "android")]
            if !rests {
                crate::games::mobile::draw(pads, ctx, size);
            }
            if let Some(text) = notice {
                egui::Area::new(egui::Id::unique("notice")).anchor(Align2::CENTER_TOP, [0., 12.]).order(egui::Order::Foreground).interactable(false).show(ctx, |ui| {
                    egui::Frame::new().fill(Color32::from_black_alpha(215)).corner_radius(6).inner_margin(10).show(ui, |ui| ui.colored_label(Color32::WHITE, text));
                });
            }
            if loading.left > 0. {
                crate::gamedata::loading(ctx, name, STARTING, loading.seconds(), loading.left);
            }
        };
        let drawn = picture(r, layer, self.window.as_deref(), vm, &mut self.game.shown, over);
        match r.take_capture().map(|image| image.and_then(|i| crate::save_screenshot(&i))) {
            Some(Ok(path)) => log::info!("screenshot: {}", path.display()),
            Some(Err(e)) => log::warn!("screenshot: {e:#}"),
            None => {}
        }
        if let Err(e) = drawn {
            self.stop(&e);
        }
        Ok(())
    }
}

/// `openkumite GAME.pak --shot OUT.png [--video OUT.mp4] [--frames N] [--size WxH] [--pads BUTTONS,...]
/// [--keep-saves] [--shots K]`: the picture after N ticks (and after each of K more, `OUT.0.png` on), a
/// second of each of the buttons (`kumite_sdk::button`'s bits) for player 1.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub(crate) fn headless(file: File, args: &[String]) -> Result<()> {
    use crate::video::PART;
    if !args.iter().any(|a| a == "--keep-saves") {
        crate::save::set_read_only();
    }
    let arg = |key: &str| args.windows(2).find(|a| a[0] == key).map(|a| a[1].as_str());
    // (a replay's video ends with the replay)
    let film = arg("--export-video");
    let frames: usize = arg("--frames").unwrap_or(if film.is_some() { "216000" } else { "0" }).parse()?;
    let more: usize = arg("--shots").unwrap_or("0").parse()?;
    let nth = |path: &str, k: usize| if k == 0 { PathBuf::from(path) } else { Path::new(path).with_extension(format!("{}.png", k - 1)) };
    let pads: Vec<u16> = arg("--pads").unwrap_or("0").split(',').map(str::parse).collect::<Result<_, _>>()?;
    let (w, h) = arg("--size").unwrap_or(if film.is_some() { "1920x1080" } else { "640x480" }).split_once('x').context("--size WxH")?;
    let mut vm = pollster::block_on(start(file, args.to_vec()))?;
    let mut r = Renderer::headless(w.parse()?, h.parse()?)?;
    let mut layer = EguiLayer::new(r.device(), r.overlay_format(), None);
    let mut shown = Shown::default();
    let size = r.size();
    // (a long video in parts, `NAME_partK.mp4`: an MP4 file stays under 4 GB)
    let out = Path::new(arg("--video").or(film.and(arg("--out"))).unwrap_or_default());
    let part = |n: u64| out.with_file_name(format!("{}_part{n}.mp4", out.file_stem().unwrap_or_default().to_string_lossy()));
    anyhow::ensure!(film.is_none() || out.file_name().is_some(), "--export-video needs --out FILE.mp4");
    let mut video = out.file_name().map(|_| crate::video::Writer::new(out, size[0], size[1])).transpose()?;
    // (a part's sound is cut from the whole mix so far: what rings over the cut goes on in the next)
    let sound = |audio: &Option<kumite_audio::Audio>, frames: u64| {
        let mix = audio.as_ref().and_then(|a| a.capture.as_ref().map(|c| crate::video::mix(&c.events, frames, a.music_volume))).unwrap_or_default();
        let from = crate::video::sample_of(frames.saturating_sub(1) / PART * PART).min(mix.len());
        mix[from..].to_vec()
    };
    // (a video's sound: what plays noted by step and mixed at the end)
    let mut audio = video.is_some().then(kumite_audio::Audio::capture);
    vm.host(|e| e.services.unattended = true);
    let progress = film.is_some() || args.iter().any(|a| a == "--progress");
    let (mut last, mut made) = (0, 0);
    for i in 0..frames + more {
        if let (Some(k), Some(path)) = (i.checked_sub(frames), arg("--shot")) {
            // (what the tick before left)
            picture(&mut r, &mut layer, None, &mut vm, &mut shown, |_| {})?;
            crate::write_png(&nth(path, k), &r.capture()?)?;
        }
        if progress && i % 10 == 0 {
            println!("PROGRESS {i} {frames}");
        }
        let pad = pads[i / 60 % pads.len()];
        vm.host(|e| {
            e.input.pads[0] = pad;
            let new = pad & !std::mem::replace(&mut last, pad);
            use kumite_sdk::{button, Key as K};
            let keys = [
                (1, K::Button(0)),
                (2, K::Button(1)),
                (4, K::Button(2)),
                (8, K::Button(3)),
                (button::UP, K::Up),
                (button::DOWN, K::Down),
                (button::LEFT, K::Left),
                (button::RIGHT, K::Right),
                (button::START, K::Start),
            ];
            e.input.keys.extend(keys.into_iter().filter(|(bit, _)| new & bit != 0).map(|(_, k)| (0, k)));
        });
        vm.tick()?;
        let (sounds, duck, waits, exit) = vm.host(|e| {
            let sounds = std::mem::take(&mut e.sounds);
            (sounds, (e.levels, e.duck), e.room.is_some() || e.versus.as_ref().is_some_and(versus::PakMatch::apart), e.exit.take())
        });
        if let Some(message) = exit {
            anyhow::ensure!(message.is_empty(), message);
            break;
        }
        if waits {
            std::thread::sleep(TICK);
        }
        if let (Some(v), Some(a)) = (&mut video, &mut audio) {
            if let Some(c) = &mut a.capture {
                c.step = i as u64;
            }
            hush(a, duck);
            for s in sounds {
                play(a, s);
            }
            picture(&mut r, &mut layer, None, &mut vm, &mut shown, |_| {})?;
            let step = i as u64;
            if step > 0 && step.is_multiple_of(PART) {
                let next = crate::video::Writer::new(&part(step / PART + 1), size[0], size[1])?;
                std::mem::replace(v, next).finish(&sound(&audio, step))?;
                if step == PART {
                    std::fs::rename(out, part(1))?;
                }
            }
            v.frame(r.capture()?.rgba)?;
            made = step + 1;
        }
    }
    if let Some(v) = video {
        v.finish(&sound(&audio, made))?;
    }
    if progress {
        println!("DONE");
    }
    if let Some(path) = arg("--shot") {
        picture(&mut r, &mut layer, None, &mut vm, &mut shown, |_| {})?;
        crate::write_png(&nth(path, more), &r.capture()?)?;
    }
    Ok(())
}

/// A pak played by a test.
#[cfg(test)]
pub(crate) struct Probe {
    vm: Vm<Engine>,
    shown: Shown,
}
#[cfg(test)]
impl Probe {
    pub fn new(file: File) -> Self {
        Self::with(file, vec![])
    }
    pub fn with(file: File, args: Vec<String>) -> Self {
        Self { vm: pollster::block_on(start(file, args)).unwrap(), shown: Shown::default() }
    }
    /// One tick. The number of sounds, and whether it ended.
    pub fn tick(&mut self, pads: [u16; 4], keys: Vec<(u8, Key)>) -> (usize, Option<String>) {
        self.vm.host(|e| {
            e.input.pads = pads;
            e.input.keys = keys.into_iter().map(|(s, k)| (s, sdk_key(k))).collect();
        });
        self.vm.tick().unwrap();
        self.vm.host(|e| (std::mem::take(&mut e.sounds).len(), e.exit.take()))
    }
    pub fn shot(&mut self, r: &mut Renderer, layer: &mut EguiLayer) -> kumite_render::Image {
        picture(r, layer, None, &mut self.vm, &mut self.shown, |_| {}).unwrap();
        r.capture().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kumite_sdk::button;

    fn pak() -> File {
        let manifest = kumite_pak::Manifest { format: kumite_pak::FORMAT, id: "test".into(), name: "Test".into(), version: "1".into(), api: kumite_sdk::API, data: 0 };
        let pak = kumite_pak::Writer::new(std::io::Cursor::new(vec![]), &manifest, b"\0asm").unwrap().finish().unwrap();
        File { pak: kumite_pak::Pak::open(Box::new(pak) as Box<dyn Source>).unwrap(), path: PathBuf::new() }
    }

    fn engine() -> std::rc::Rc<std::cell::RefCell<Engine>> {
        std::rc::Rc::new(std::cell::RefCell::new(Engine::new(pak(), vec![]).unwrap()))
    }

    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    #[test]
    fn the_game_data_button_is_in_the_corner_at_any_width() {
        for width in [320., 900., 3840.] {
            let at = data_button(width);
            assert!(at.min.x > width / 2. && at.max.x < width && at.contains(pos2(width - 60., 24.)) && !at.contains(pos2(width / 2., 24.)), "{width}");
        }
    }

    #[test]
    fn the_loading_picture_fades_through_slow_first_pictures() {
        let mut l = Loading { since: web_time::Instant::now(), left: 0. };
        l.fade(TICK);
        assert_eq!(l.left, 0., "a game that was ready at once shows none of it");
        l.left = 1.;
        l.fade(Duration::from_secs(2));
        assert!((0.9..1.).contains(&l.left), "a long wait is one step");
        (0..24).for_each(|_| l.fade(TICK));
        assert_eq!(l.left, 0.);
    }

    #[test]
    fn a_game_can_be_left_while_it_loads() {
        let mut play = Play::new(pak(), &[]).unwrap();
        play.command(0, Key::Back);
        assert!(play.game_data);
    }

    #[test]
    fn a_call_is_named_without_its_data() {
        use kumite_sdk::gpu::Op;
        assert_eq!(super::kind(&Op::TextureDrop(3)), "TextureDrop");
        assert_eq!(super::kind(&Op::Look { smooth: true, samples: 4 }), "Look");
    }

    #[test]
    fn a_games_wrong_triangles_are_refused() {
        use kumite_vm::Host;
        let engine = engine();
        let mut e = engine.borrow_mut();
        let look = kumite_sdk::SheetLook { smooth: [true; 2], wrap: Wrap::Clamp };
        let mut sheet = |at, size, texels: usize| e.call(Call::Sheet { id: 3, at, size, look, rgba: &vec![0u8; texels * 4] }).is_some();
        assert!(!sheet(Some([0, 0]), [1, 1], 1), "no such sheet");
        assert!(!sheet(None, [2, 2], 3) && !sheet(None, [5000, 1], 5000) && sheet(None, [2, 2], 4));
        assert!(!sheet(Some([1, 1]), [2, 1], 2) && !sheet(Some([u32::MAX, 1]), [1, 1], 1) && sheet(Some([1, 1]), [1, 1], 1));
        assert!(sheet(None, [0, 0], 0) && !sheet(Some([0, 0]), [1, 1], 1), "it is gone");
        let points = |x: f32| [[x, 0., 0., 0.].map(f32::to_le_bytes).concat(), vec![255; 4]].concat().repeat(3);
        let index = |i: [u32; 3]| i.map(u32::to_le_bytes).concat();
        let good = |v: &[u8], i: &[u8]| mesh(egui::TextureId::Managed(0), v, i).is_some();
        assert!(good(&points(1.), &index([0, 1, 2])) && !good(&points(f32::NAN), &index([0, 1, 2])));
        assert!(!good(&points(1.), &index([0, 1, 3])) && !good(&points(1.)[1..], &index([0, 1, 2])) && !good(&points(1.), &index([0, 1, 2])[..8]));
    }

    /// The same menu by egui in the engine and in a game is the same picture, its letters added one picture after another.
    #[test]
    #[ignore = "a GPU"]
    fn a_games_egui_draws_as_the_engines() {
        use kumite_vm::Host;
        let ui = |ctx: &egui::Context, n: usize| {
            let p = ctx.layer_painter(egui::LayerId::background());
            p.rect_filled(ctx.content_rect(), 0., Color32::BLACK);
            p.with_clip_rect(area([10.5, 10., 200., 60.])).text(
                pos2(20., 20.),
                Align2::LEFT_TOP,
                &"Quick jumps vex 0123456789"[..6 + n * 8],
                FontId::proportional(33.),
                Color32::from_rgba_unmultiplied(250, 90, 10, 130),
            );
            p.circle(pos2(150., 150.), 40., Color32::from_rgba_premultiplied(40, 80, 20, 0), egui::Stroke::new(3., Color32::WHITE));
        };
        let mut r = Renderer::headless(320, 240).unwrap();
        let mut layers = [(); 2].map(|_| EguiLayer::new(r.device(), r.overlay_format(), None));
        let (engine, mut screen, mut shown) = (engine(), kumite_sdk::egui::Screen::default(), Shown::default());
        let calls = engine.clone();
        kumite_sdk::set_handler(move |c| calls.borrow_mut().call(c));
        for n in 0..3 {
            let mut shot = |layer: &mut EguiLayer, game: bool| {
                let mut overlay = layer.run(None, [320, 240], |ctx| {
                    if game {
                        engine.borrow_mut().ctx = Some(ctx.clone());
                        screen.run([320., 240.], |ctx| ui(ctx, n));
                        show(ctx, &mut engine.borrow_mut(), &mut shown);
                    } else {
                        ui(ctx, n);
                    }
                });
                let camera = kumite_render::Camera::new(glam::Vec3::X, glam::Vec3::ZERO, 1.);
                r.render_with(&camera, &[], &[], &[], None, &[], Some(&mut overlay)).unwrap();
                r.capture().unwrap().rgba
            };
            let [ours, theirs] = &mut layers;
            assert!(shot(ours, false) == shot(theirs, true), "picture {n}");
        }
    }

    /// #592: a game's first load, a while of it and its picture fit in half of Windows' 1 MB main stack (the window, its
    /// event loop and the GPU driver take more there).
    #[test]
    #[cfg(not(debug_assertions))] // (unoptimised frames are many times larger)
    fn a_game_starts_on_a_small_stack() {
        let Some(pak) = std::env::var_os("OK_PAK").map(PathBuf::from) else {
            eprintln!("skipping: no OK_PAK");
            return;
        };
        let shot = std::env::temp_dir().join(format!("openkumite_stack_{}.png", std::process::id()));
        // (`--keep-saves`: the other tests of this process save)
        let args = ["openkumite", "--keep-saves", "--shot", &shot.to_string_lossy(), "--frames", "60"].map(String::from);
        let run = move || headless(open(&pak)?, &args);
        // (an overflow aborts the test run)
        let run = std::thread::Builder::new().stack_size(512 << 10).spawn(move || run().map_err(|e| format!("{e:#}"))).unwrap();
        assert_eq!(run.join().unwrap(), Ok(()));
        assert!(shot.is_file());
        let _ = std::fs::remove_file(shot);
    }

    /// `OK_PAK=FILE OK_ARGS="--watch --fight"`: how long a game's frames take.
    #[test]
    #[ignore = "OK_PAK and a GPU"]
    fn a_game_keeps_60_frames_a_second() {
        let args = std::env::var("OK_ARGS").unwrap_or_default().split_whitespace().map(str::to_owned).collect();
        let mut g = Probe::with(open(std::env::var_os("OK_PAK").expect("OK_PAK").as_ref()).unwrap(), args);
        let mut r = Renderer::headless(1280, 720).unwrap();
        let mut layer = EguiLayer::new(r.device(), r.overlay_format(), None);
        let mut times = [vec![], vec![]];
        for t in 0..900 {
            let since = std::time::Instant::now();
            assert_eq!(g.tick([0; 4], vec![]).1, None);
            let ticked = since.elapsed();
            picture(&mut r, &mut layer, None, &mut g.vm, &mut g.shown, |_| {}).unwrap();
            let ms = |d: Duration| d.as_secs_f64() * 1000.;
            if ms(since.elapsed()) > 16. {
                println!("frame {t}: tick {:.1} ms, picture {:.1} ms", ms(ticked), ms(since.elapsed() - ticked));
            }
            times[0].push(ms(ticked));
            times[1].push(ms(since.elapsed() - ticked));
        }
        let [tick, picture] = times.map(|mut t| {
            t.sort_by(f64::total_cmp);
            [t[450], t[890]]
        });
        println!("tick {tick:.2?} ms, picture {picture:.2?} ms (median, 99%)");
        assert!(tick[1] + picture[1] < 1000. / 60.);
    }

    /// `matchbox_server 127.0.0.1:3536`, then two copies of a pak fight in a room. The pak's title menu must
    /// have MULTIPLAYER sixth, its page PLAYERS, CONNECTION (off, host, join), three more rows and PLAY. A game whose state differs
    /// from the other's is thrown out of the room, so both must show the same pictures at the end.
    #[test]
    #[ignore = "OK_ONLINE_PAK, a local matchbox_server and a GPU"]
    fn two_players_fight_online_in_the_same_match() {
        let pak = std::path::PathBuf::from(std::env::var_os("OK_ONLINE_PAK").expect("OK_ONLINE_PAK"));
        let mut r = Renderer::headless(320, 240).unwrap();
        let mut layers = [(); 2].map(|_| EguiLayer::new(r.device(), r.overlay_format(), None));
        let mut games = [(); 2].map(|_| Probe::new(open(&pak).unwrap()));
        // the title: MULTIPLAYER
        let menu: Vec<Key> = std::iter::repeat_n(Key::Down, 5).chain([Key::Start]).collect();
        for (i, g) in games.iter_mut().enumerate() {
            for k in &menu {
                g.tick([0; 4], vec![(0, *k)]);
            }
            // PLAYERS 2, CONNECTION host or join, PLAY
            let mut pads = vec![button::DOWN, button::RIGHT, button::DOWN, button::DOWN, button::RIGHT];
            pads.extend(vec![button::RIGHT; i]);
            pads.extend([button::DOWN, button::DOWN, button::DOWN, button::START]);
            for p in pads {
                g.tick([p, 0, 0, 0], vec![]);
                g.tick([0; 4], vec![]);
            }
        }
        let mut seen = [(); 2].map(|_| std::collections::HashSet::new());
        let mut hits = [0; 2];
        for t in 0..2400u32 {
            for (i, g) in games.iter_mut().enumerate() {
                // each its own buttons: ready, then walk in and strike
                let pad = match t {
                    0..600 => 0,
                    600..610 => button::START,
                    2200.. => 0,
                    _ if (t / 30) % 3 == 0 => [button::RIGHT, button::LEFT][i],
                    _ => button::ATTACKS[(t as usize / 20 + i) % 3] * u16::from(t % 20 < 4),
                };
                hits[i] += g.tick([pad, 0, 0, 0], vec![]).0;
                if t >= 2360 {
                    seen[i].insert(g.shot(&mut r, &mut layers[i]).rgba);
                }
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        if let Some(out) = std::env::var_os("OK_SHOTS") {
            for (i, g) in games.iter_mut().enumerate() {
                crate::write_png(&std::path::Path::new(&out).join(format!("online{i}.png")), &g.shot(&mut r, &mut layers[i])).unwrap();
            }
        }
        assert!(hits[0] > 0 && hits[1] > 0, "{hits:?}");
        assert!(seen[0].intersection(&seen[1]).count() > 10, "different matches");
    }
}
