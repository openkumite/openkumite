//! Plays a game pak: the pak's logic runs in `kumite_vm`, this does what it asks ([`Call`]) and shows its picture.
//! Nothing here knows which game it is.
use super::{
    native::{Host, Runtime},
    pak_gpu, pak_scene, versus,
};
use crate::{debug::EguiLayer, menu::Key};
#[cfg(not(target_arch = "wasm32"))]
use anyhow::Context;
use anyhow::Result;
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, TextureHandle, TextureOptions};
use kumite_assets::sound::{Sound, Track};
use kumite_net::{group, NetInput};
use kumite_render::Renderer;
use kumite_sdk::{Align, Call, Draw, Input, Mix, Room, Row, Wrap};
use kumite_vm::Vm;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use winit::{event::KeyEvent, keyboard::KeyCode};

/// Where a pak's bytes come from.
pub(crate) trait Source: std::io::Read + std::io::Seek {}
impl<T: std::io::Read + std::io::Seek> Source for T {}

fn fnv(seed: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(seed, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3))
}

/// A whole game: in its pak, or a converted pack in the game data's folder with the logic its converter would put in
/// the pak.
/// shortcut: the packs stay while Cross-fight reads them; when it has a pak too, the launcher converts to paks alone.
pub(crate) enum File {
    Pak(kumite_pak::Pak<Box<dyn Source>>),
    Pack {
        manifest: kumite_pak::Manifest,
        logic: &'static [u8],
        root: std::path::PathBuf,
        /// The last file read: a game asks for its size first.
        last: Option<(String, Vec<u8>)>,
    },
}

impl File {
    pub fn installed(game: kumite_catalog::Game, root: std::path::PathBuf) -> Result<Self> {
        let (manifest, logic) = match game {
            kumite_catalog::Game::Tobal2 => (ok_tobal2_converter::pak::MANIFEST, ok_tobal2_converter::pak::LOGIC),
            kumite_catalog::Game::Doa2 => (ok_doa2_converter::pak::MANIFEST, ok_doa2_converter::pak::LOGIC),
            kumite_catalog::Game::Sc2 => (ok_soulcalibur2_converter::pak::MANIFEST, ok_soulcalibur2_converter::pak::LOGIC),
            kumite_catalog::Game::Vf4 => (ok_vf4_converter::pak::MANIFEST, ok_vf4_converter::pak::LOGIC),
            _ => anyhow::bail!("{game:?} has no pak"),
        };
        Ok(Self::Pack { manifest: serde_json::from_str(manifest)?, logic, root, last: None })
    }

    pub fn manifest(&self) -> &kumite_pak::Manifest {
        match self {
            Self::Pak(p) => p.manifest(),
            Self::Pack { manifest, .. } => manifest,
        }
    }

    fn logic(&mut self) -> Result<Vec<u8>> {
        match self {
            Self::Pak(p) => p.logic(),
            Self::Pack { logic, .. } => Ok(logic.to_vec()),
        }
    }

    /// The same for two players whose games are the same.
    fn fingerprint(&mut self) -> Result<u64> {
        match self {
            Self::Pak(p) => p.fingerprint(),
            Self::Pack { logic, root, .. } => {
                // (a folder straight from the converter has none)
                let pack = kumite_fs::read(&root.join("manifest.json")).unwrap_or_default();
                Ok(fnv(fnv(0xcbf29ce484222325, logic), &pack))
            }
        }
    }

    /// The pack's file of a pak's path, kept in `last`.
    fn load<'a>(root: &std::path::Path, last: &'a mut Option<(String, Vec<u8>)>, path: &str) -> Option<&'a [u8]> {
        let name = path.strip_prefix("assets/")?;
        let inside = std::path::Path::new(name).components().all(|c| matches!(c, std::path::Component::Normal(_)));
        if !inside {
            return None;
        }
        if last.as_ref().is_none_or(|l| l.0 != path) {
            // (a pack keeps its own list of files beside its assets, a pak among them)
            let read = kumite_fs::read(&root.join(name)).or_else(|e| if name == "manifest.json" { kumite_fs::read(&root.join("../manifest.json")) } else { Err(e) });
            *last = Some((path.to_owned(), read.ok()?));
        }
        last.as_ref().map(|l| &*l.1)
    }

    fn size(&mut self, path: &str) -> Option<u64> {
        match self {
            Self::Pak(p) => p.size(path),
            Self::Pack { root, last, .. } => Self::load(root, last, path).map(|b| b.len() as u64),
        }
    }

    fn read_part(&mut self, path: &str, from: u64, len: u32) -> Result<Vec<u8>> {
        match self {
            Self::Pak(p) => {
                // (a whole file is checked too)
                let whole = from == 0 && p.size(path) == Some(u64::from(len));
                if whole {
                    p.read(path)
                } else {
                    p.read_part(path, from, len)
                }
            }
            Self::Pack { root, last, .. } => {
                let end = from.checked_add(u64::from(len)).map(|e| from as usize..e as usize);
                let part = Self::load(root, last, path).zip(end).and_then(|(b, r)| b.get(r));
                part.map(<[u8]>::to_vec).ok_or_else(|| anyhow::anyhow!("{path}: no such part"))
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn verify(&mut self) -> Result<()> {
        match self {
            Self::Pak(p) => p.verify(),
            Self::Pack { .. } => Ok(()),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn open(path: &std::path::Path) -> Result<File> {
    let file = std::fs::File::open(path).with_context(|| path.display().to_string())?;
    kumite_pak::Pak::open(Box::new(std::io::BufReader::new(file)) as Box<dyn Source>).map(File::Pak).with_context(|| path.display().to_string())
}

/// A pak the page keeps, by its blob: URL. It is read in parts: a large one never loads whole.
#[cfg(target_arch = "wasm32")]
pub(crate) fn open_blob(url: &str, size: u64) -> Result<File> {
    let blob = Blob { url: url.to_owned(), size, at: 0 };
    kumite_pak::Pak::open(Box::new(std::io::BufReader::with_capacity(1 << 18, blob)) as Box<dyn Source>).map(File::Pak)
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
    Music { rate: u32, loop_at: Option<u32>, gain: f32, samples: Vec<f32> },
    File(Sound),
    MusicFile(Track),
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
    /// The graphics are set for a 3D picture.
    deep: bool,
}

/// The engine as the game sees it. What it asks for waits here for the session.
struct Engine {
    pak: File,
    id: String,
    fingerprint: u64,
    input: Input,
    typing: bool,
    share: bool,
    release: bool,
    textures: HashMap<u32, Option<Texture>>,
    /// The size of each sheet, and what is new in them since the last picture.
    sheets: HashMap<u64, [u32; 2]>,
    sheet_changes: Vec<SheetChange>,
    picture: Vec<Draw>,
    sounds: Vec<Heard>,
    duck: bool,
    loads: pak_scene::Loads,
    gpu: pak_gpu::Loads,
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
    /// The game ended, with what it says.
    exit: Option<String>,
}

fn reply(value: &impl serde::Serialize) -> Option<Vec<u8>> {
    postcard::to_allocvec(value).ok()
}

impl Engine {
    fn new(mut pak: File, args: Vec<String>) -> Result<Self> {
        Ok(Self {
            id: pak.manifest().id.clone(),
            fingerprint: pak.fingerprint()?,
            pak,
            input: Input::default(),
            typing: false,
            share: false,
            release: false,
            textures: HashMap::new(),
            sheets: HashMap::new(),
            sheet_changes: Vec::new(),
            picture: Vec::new(),
            sounds: Vec::new(),
            duck: false,
            loads: Default::default(),
            gpu: Default::default(),
            files: HashSet::new(),
            track: None,
            mixed: HashMap::new(),
            args,
            ctx: None,
            versus: None,
            room: None,
            exit: None,
        })
    }

    /// Give the player this sound file of the pak.
    fn hear(&mut self, path: &str) -> Option<PathBuf> {
        let name = PathBuf::from(path);
        if !self.files.contains(path) {
            let len = u32::try_from(self.pak.size(path)?).ok()?;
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
            Call::Input => return reply(&std::mem::take(&mut self.input)),
            Call::Typing(on) => self.typing = on,
            Call::ShareKeyboard(on) => self.share = on,
            Call::ReleaseKeys => self.release = true,
            Call::FileSize(path) => return reply(&self.pak.size(path)?),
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
                return reply(&kumite_sdk::Preferences { unlock_all: crate::save::unlock_all_characters(), server: kumite_net::online::DEFAULT_SIGNAL.into(), touch: crate::hud::touch_controls() });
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
            Call::Gpu(op) => self.gpu.take(op)?,
            Call::SoundFile(s) => {
                if !(0. ..=4.).contains(&s.volume) || !(0.01..=100.).contains(&s.speed) || s.loop_at.is_some_and(|t| !SECONDS.contains(&t)) {
                    return None;
                }
                let file = if s.path.is_empty() { PathBuf::new() } else { self.hear(s.path)? };
                self.sounds.push(Heard::File(Sound { file, volume: s.volume, speed: s.speed, voice: s.voice, loop_at: s.loop_at }));
            }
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
type Started = std::rc::Rc<std::cell::RefCell<Option<Result<Vm<Engine>>>>>;

pub(crate) struct Game {
    name: String,
    file: Option<File>,
    args: Vec<String>,
    /// The music that waits to be played.
    music: Option<Heard>,
    starting: Started,
    vm: Option<Vm<Engine>>,
    shown: Shown,
}

pub(crate) type Play = Host<Game>;

async fn start(mut file: File, args: Vec<String>) -> Result<Vm<Engine>> {
    let logic = file.logic()?;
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
fn settings(r: &mut Renderer, args: &[String], (smooth, samples): (bool, u32)) -> Result<()> {
    let opt = |key: &str| args.windows(2).find(|p| p[0] == key).map(|p| p[1].clone());
    let mut graphics = crate::graphics::Graphics::default().with_args(opt, |k| args.iter().any(|a| a == k))?.render();
    if opt("--aa").is_none() && opt("--look").is_none() {
        let [w, h] = r.size();
        let gpu = crate::graphics::Gpu::of(r.device_type());
        let fast = !cfg!(any(target_os = "android", target_arch = "wasm32")) && w.saturating_mul(h) <= 1920 * 1080 && gpu != crate::graphics::Gpu::Software;
        graphics.msaa = match samples {
            0 if fast => 4,
            0 => gpu.enhanced().msaa.max(1),
            n => n.min(4),
        };
        graphics.smooth_textures |= smooth;
    }
    r.set_settings(graphics);
    Ok(())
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
    if engine.loads.scene.is_none() && !engine.gpu.shows() {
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
            Draw::Behind => crate::debug::mark_under(&whole),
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
    let mut drawn = Ok(());
    let mut overlay = layer.run(window, size, |ctx| {
        let view = ctx.content_rect();
        vm.host(|e| e.ctx = Some(ctx.clone()));
        drawn = vm.draw([view.width(), view.height()]);
        vm.host(|e| show(ctx, e, shown));
        over(ctx);
    });
    drawn?;
    vm.host(|e| {
        // (before its textures are made)
        if (e.loads.used || e.gpu.used()) && !std::mem::replace(&mut shown.deep, true) {
            settings(r, &e.args, e.gpu.look)?;
        }
        shown.gpu.load(r, &mut e.gpu);
        if shown.gpu.draw(r, &e.gpu, &mut overlay)? {
            return Ok(());
        }
        shown.space.load(r, &mut e.loads);
        shown.space.draw(r, e.loads.scene.as_ref(), &mut overlay)
    })
}

fn play(audio: &mut kumite_audio::Audio, heard: Heard) {
    match heard {
        Heard::Sound(s) => audio.pcm(&Arc::from(s)),
        Heard::Voice(v, s) => audio.pcm_voice(&Arc::from(s), Some(v)),
        Heard::File(s) => audio.sound(&s),
        Heard::MusicFile(track) => audio.music(Some(&track)),
        Heard::Music { samples, .. } if samples.is_empty() => audio.music(None),
        Heard::Music { rate, loop_at, gain, samples } => {
            let mut track = Track::plain(Path::new("pak"), loop_at.is_some());
            track.loop_at = f64::from(loop_at.unwrap_or(0)) / f64::from(rate);
            track.gain = gain;
            audio.music_pcm(&track, rate, samples);
        }
    }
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
    pub fn new(file: File, args: &[String]) -> Result<Self> {
        let controls = crate::save::Records::load(&[], &[]).controls;
        let game = Game { name: file.manifest().name.clone(), file: Some(file), args: args.to_vec(), music: None, starting: Started::default(), vm: None, shown: Shown::default() };
        Ok(Host::create(game, controls))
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
        let keys = self.controls.t4_keyboard_pads(share, down);
        self.tapped.clear();
        let pads = self.pads.frame_pads(&self.controls);
        let mut input: [u16; 4] = std::array::from_fn(|i| NetInput::of(crate::controls::merge(pads[i].unwrap_or_default(), keys.get(i).copied().unwrap_or_default())).0);
        let (held, taps) = (self.pads.held(), std::mem::take(&mut self.shoulders));
        for (i, pad) in input.iter_mut().enumerate() {
            *pad |= held[i].iter().flatten().fold(taps[i], |bits, b| bits | super::native::shoulder(self.controls.pad(i), *b));
        }
        vm.host(|e| e.input.pads = input);
        vm.tick()?;
        let (mut sounds, duck, exit) = vm.host(|e| (std::mem::take(&mut e.sounds), e.duck, e.exit.take()));
        if let Some(i) = sounds.iter().rposition(|s| s.is_music()) {
            self.game.music = Some(sounds.remove(i));
        }
        if vm.host(|e| std::mem::take(&mut e.release)) {
            self.held.clear();
        }
        if let Some(audio) = &mut self.audio {
            // (a browser has no sound before the first press: the music waits for it)
            if audio.ready_for_music() {
                sounds.extend(self.game.music.take());
            }
            for s in sounds {
                play(audio, s);
            }
            audio.duck(duck);
        }
        if let Some(message) = exit {
            self.message = (!message.is_empty()).then_some(message);
            self.game_data = true;
        }
        Ok(())
    }
}

impl Runtime for Play {
    const TITLE: &'static str = "OpenKumite";

    fn prepare(&mut self) {
        let Some(file) = self.game.file.take() else { return };
        let (slot, args) = (self.game.starting.clone(), self.game.args.clone());
        let run = async move {
            let vm = start(file, args).await;
            *slot.borrow_mut() = Some(vm);
        };
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(run);
        #[cfg(not(target_arch = "wasm32"))]
        pollster::block_on(run);
    }

    fn blur(&mut self) {
        if let Some(vm) = &mut self.game.vm {
            vm.host(|e| e.input.blurred = true);
        }
    }

    fn pressed(&mut self, code: KeyCode, event: KeyEvent) {
        let Some(vm) = &mut self.game.vm else { return };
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

    fn command(&mut self, side: usize, key: Key) {
        match &mut self.game.vm {
            Some(vm) => vm.host(|e| e.input.keys.push((side as u8, sdk_key(key)))),
            None => self.game_data |= key == Key::Back,
        }
    }

    fn redraw(&mut self) -> Result<()> {
        let started = self.game.starting.borrow_mut().take();
        match started {
            Some(Ok(vm)) => {
                self.game.vm = Some(vm);
                self.clock = web_time::Instant::now();
                if let Some(w) = &self.window {
                    w.set_title(&format!("OpenKumite · {}", self.game.name));
                }
            }
            Some(Err(e)) => self.stop(&e),
            None => {}
        }
        let now = web_time::Instant::now();
        self.elapsed += (now - self.clock).min(TICK * 6);
        self.clock = now;
        while self.elapsed >= TICK {
            self.elapsed -= TICK;
            if let Err(e) = self.tick() {
                self.stop(&e);
            }
        }
        let (Some(r), Some(layer), Some(vm)) = (&mut self.renderer, &mut self.layer, &mut self.game.vm) else { return Ok(()) };
        #[cfg(target_os = "android")]
        let (pads, size) = (&self.pads, r.size());
        let over = |_ctx: &egui::Context| {
            #[cfg(target_os = "android")]
            crate::games::mobile::draw(pads, _ctx, size);
        };
        if let Err(e) = picture(r, layer, self.window.as_deref(), vm, &mut self.game.shown, over) {
            self.stop(&e);
        }
        Ok(())
    }
}

/// `openkumite GAME.pak --shot OUT.png [--video OUT.mp4] [--frames N] [--size WxH] [--pads BUTTONS,...]`: the picture after N ticks, a
/// second of each of the buttons (`kumite_sdk::button`'s bits) for player 1.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn headless(file: File, args: &[String]) -> Result<()> {
    crate::save::set_read_only();
    let arg = |key: &str| args.windows(2).find(|a| a[0] == key).map(|a| a[1].as_str());
    let frames: usize = arg("--frames").unwrap_or("0").parse()?;
    let pads: Vec<u16> = arg("--pads").unwrap_or("0").split(',').map(str::parse).collect::<Result<_, _>>()?;
    let (w, h) = arg("--size").unwrap_or("640x480").split_once('x').context("--size WxH")?;
    let mut vm = pollster::block_on(start(file, args.to_vec()))?;
    let mut r = Renderer::headless(w.parse()?, h.parse()?)?;
    let mut layer = EguiLayer::new(r.device(), r.overlay_format(), None);
    let mut shown = Shown::default();
    let size = r.size();
    let mut video = arg("--video").map(|v| crate::video::Writer::new(Path::new(v), size[0], size[1])).transpose()?;
    // (a video's sound: what plays noted by step and mixed at the end)
    let mut audio = video.is_some().then(kumite_audio::Audio::capture);
    let mut last = 0;
    for i in 0..frames {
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
        let (sounds, waits, exit) = vm.host(|e| {
            let sounds = std::mem::take(&mut e.sounds);
            (sounds, e.room.is_some() || e.versus.as_ref().is_some_and(versus::PakMatch::apart), e.exit.take())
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
            for s in sounds {
                play(a, s);
            }
            picture(&mut r, &mut layer, None, &mut vm, &mut shown, |_| {})?;
            v.frame(r.capture()?.rgba)?;
        }
    }
    if let Some(v) = video {
        let sound = audio.as_ref().and_then(|a| a.capture.as_ref().map(|c| crate::video::mix(&c.events, frames as u64, a.music_volume))).unwrap_or_default();
        v.finish(&sound)?;
    }
    if let Some(path) = arg("--shot") {
        picture(&mut r, &mut layer, None, &mut vm, &mut shown, |_| {})?;
        crate::write_png(std::path::Path::new(path), &r.capture()?)?;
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

    fn engine() -> std::rc::Rc<std::cell::RefCell<Engine>> {
        let manifest = kumite_pak::Manifest { format: kumite_pak::FORMAT, id: "test".into(), name: "Test".into(), version: "1".into(), api: kumite_sdk::API };
        let pak = kumite_pak::Writer::new(std::io::Cursor::new(vec![]), &manifest, b"\0asm").unwrap().finish().unwrap();
        let pak = File::Pak(kumite_pak::Pak::open(Box::new(pak) as Box<dyn Source>).unwrap());
        std::rc::Rc::new(std::cell::RefCell::new(Engine::new(pak, vec![]).unwrap()))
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

    /// The pack the launcher converted and the pak its converter wrote are the same game.
    #[test]
    #[ignore = "OK_TOBAL2_PAK, OK_TOBAL2_EXPORT and a GPU"]
    fn an_installed_pack_plays_as_its_pak() {
        let path = |k: &str| std::path::PathBuf::from(std::env::var_os(k).expect(k));
        let mut pack = File::installed(kumite_catalog::Game::Tobal2, path("OK_TOBAL2_EXPORT")).unwrap();
        assert!(pack.size("assets/raw/0632.bin").is_some() && pack.size("assets/../manifest.json").is_none() && pack.size("manifest.json").is_none());
        assert!(pack.read_part("assets/raw/0632.bin", u64::MAX, 2).is_err());
        let mut r = Renderer::headless(320, 240).unwrap();
        let mut layers = [(); 2].map(|_| EguiLayer::new(r.device(), r.overlay_format(), None));
        let mut games = [pack, open(&path("OK_TOBAL2_PAK")).unwrap()].map(Probe::new);
        // the title left alone shows the recorded fights
        for t in 0..3000 {
            let shots: Vec<_> = games
                .iter_mut()
                .zip(&mut layers)
                .map(|(g, layer)| {
                    g.tick([0; 4], vec![]);
                    (t % 100 == 99).then(|| g.shot(&mut r, layer).rgba)
                })
                .collect();
            assert!(shots[0] == shots[1], "tick {t}");
        }
    }

    /// `OK_GAME=sc2 OK_PACK=DIR OK_ARGS="--watch --fight"`: how long a game's frames take.
    #[test]
    #[ignore = "OK_GAME, OK_PACK and a GPU"]
    fn a_game_keeps_60_frames_a_second() {
        let var = |k: &str| std::env::var(k).expect(k);
        let game = kumite_catalog::Game::ALL.into_iter().find(|g| g.part().kind() == var("OK_GAME")).unwrap();
        let args = std::env::var("OK_ARGS").unwrap_or_default().split_whitespace().map(str::to_owned).collect();
        let mut g = Probe::with(File::installed(game, var("OK_PACK").into()).unwrap(), args);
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

    /// `matchbox_server 127.0.0.1:3536`, then two copies of Tobal 2's pak fight in a room. A game whose state differs
    /// from the other's is thrown out of the room, so both must show the same pictures at the end.
    #[test]
    #[ignore = "OK_TOBAL2_PAK, a local matchbox_server and a GPU"]
    fn two_players_fight_online_in_the_same_match() {
        let pak = std::path::PathBuf::from(std::env::var_os("OK_TOBAL2_PAK").expect("OK_TOBAL2_PAK"));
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
