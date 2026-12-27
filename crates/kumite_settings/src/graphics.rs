//! The graphics settings (OpenKumite's own): window or full screen, the resolution, the 3D render scale, vsync and
//! the texture filter. Kept in the save, changed in OPTION > GRAPHICS or on the command line:
//!
//! `--fullscreen` (the display's own mode at `--resolution`), `--borderless` (a window covering the screen),
//! `--windowed`, `--graphics recommended|default` (as the menu's rows: chosen for the screen and the GPU, or the
//! defaults; the other options apply over it), `--resolution WxH` (the window's size, or the full-screen video mode), `--render-scale S`
//! (0.25 .. 2: the 3D scene's resolution over the window's), `--vsync on|off`, `--textures sharp|smooth`,
//! `--stats` (the video statistics: FPS, frame times, resolutions, the GPU; F10 in the game).
//!
//! The LOOK: ORIGINAL (the default: drawn as the original hardware does), ENHANCED (OpenKumite's improvements, all
//! of them: [`Enhance::ENHANCED`]) or CUSTOM (some of them, chosen on its rows): `--look original|enhanced`,
//! `--aa off|2x|4x` (anti-aliasing), `--textures filtered` (mipmaps, trilinear and anisotropic), `--hud wide|4:3` (the screen),
//! `--shadows original|soft`, `--glow on|off`, `--motion original|smooth`.
//!
//! Only what the display and the GPU can show is offered ([`Display`]): the monitor's video modes for full screen,
//! window sizes that fit the screen, frames and 3D scenes within the GPU's largest texture. In a browser: a canvas
//! in the page (sizes that fit the page) or the browser's full screen; vsync is the browser's.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
#[cfg(feature = "engine")]
use winit::{
    dpi::PhysicalSize,
    window::{Fullscreen, Window, WindowAttributes},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisplayMode {
    #[default]
    Window,
    /// A borderless window covering the display (at its own resolution).
    Borderless,
    /// The display switched to the chosen resolution (exclusive).
    Fullscreen,
}

impl DisplayMode {
    pub const ALL: [DisplayMode; 3] = [DisplayMode::Window, DisplayMode::Borderless, DisplayMode::Fullscreen];

    pub fn label(self, browser: bool) -> &'static str {
        match self {
            DisplayMode::Window => "WINDOW",
            // (in a browser the only full screen: the browser's)
            DisplayMode::Borderless if browser => "FULLSCREEN",
            DisplayMode::Borderless => "BORDERLESS",
            DisplayMode::Fullscreen => "FULLSCREEN",
        }
    }
}

/// The render scales offered (the 3D scene's resolution over the window's).
pub const SCALES: [f32; 6] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0];
/// Common window sizes (logical pixels), offered where they fit the screen and the GPU.
const WINDOW_SIZES: [[u32; 2]; 19] = [
    [640, 480],
    [800, 600],
    [960, 720],
    [1024, 768],
    [1280, 720],
    [1280, 800],
    [1280, 960],
    [1366, 768],
    [1440, 900],
    [1440, 1080],
    [1600, 900],
    [1600, 1200],
    [1680, 1050],
    [1920, 1080],
    [1920, 1200],
    [1920, 1440],
    [2560, 1440],
    [2560, 1600],
    [3840, 2160],
];
/// Room kept for the window's frame and the desktop's bars (logical pixels).
#[cfg(all(feature = "engine", not(target_arch = "wasm32")))]
const FRAME_MARGIN: [u32; 2] = [0, 96];

const BROWSER: bool = cfg!(all(feature = "engine", target_arch = "wasm32"));

/// What the display and the GPU allow: the screen, the room for a window, the video modes, the largest texture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Display {
    /// The screen's size (physical pixels), when known.
    pub screen: Option<[u32; 2]>,
    /// The largest window (logical pixels): the screen less the frame; in a browser the page's view.
    pub room: Option<[u32; 2]>,
    /// Physical pixels per logical one.
    pub scale_factor: f64,
    /// The screen's video modes (physical pixels; exclusive full screen).
    pub modes: Vec<[u32; 2]>,
    /// The GPU's largest texture side: the frame and the 3D scene's target are at most this.
    pub max_texture: u32,
    /// The GPU's kind (for the recommended settings).
    pub gpu: Gpu,
    /// The engine runs in a browser.
    pub browser: bool,
    /// A phone: the game always fills its screen, and the resolution is the 3D scene's ([`Display::on_phone`]).
    #[serde(default)]
    pub phone: bool,
}

/// A set of settings to start from: chosen for the screen and the GPU, or the defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Recommended,
    Default,
}

impl Preset {
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "recommended" | "auto" => Ok(Preset::Recommended),
            "default" | "defaults" | "reset" => Ok(Preset::Default),
            _ => anyhow::bail!("--graphics recommended|default"),
        }
    }
}

/// The GPU's kind, for the recommended 3D scale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gpu {
    Discrete,
    Integrated,
    /// Software rendering (a CPU).
    Software,
    /// Not told (a browser, a virtual machine).
    #[default]
    Unknown,
}

impl Gpu {
    #[cfg(feature = "engine")]
    pub fn of(t: kumite_render::wgpu::DeviceType) -> Self {
        use kumite_render::wgpu::DeviceType;
        match t {
            DeviceType::DiscreteGpu => Gpu::Discrete,
            DeviceType::IntegratedGpu => Gpu::Integrated,
            DeviceType::Cpu => Gpu::Software,
            DeviceType::VirtualGpu | DeviceType::Other => Gpu::Unknown,
        }
    }

    /// The ENHANCED look this kind of GPU draws comfortably: 4x anti-aliasing and the glow on a discrete one; 2x and
    /// no glow where fill rate is short (integrated and mobile GPUs, a browser); in software neither.
    pub fn enhanced(self) -> Enhance {
        match self {
            Gpu::Discrete => Enhance::ENHANCED,
            Gpu::Integrated | Gpu::Unknown => Enhance { msaa: 2, glow: false, ..Enhance::ENHANCED },
            Gpu::Software => Enhance { msaa: 0, glow: false, ..Enhance::ENHANCED },
        }
    }

    /// The 3D scene's pixels this kind of GPU draws comfortably at 60 frames a second (the game's scenes are
    /// light: the budget is in fill rate).
    fn pixel_budget(self) -> u64 {
        match self {
            Gpu::Discrete => 3840 * 2160 * 2,
            Gpu::Integrated => 3840 * 2160,
            Gpu::Unknown => 2560 * 1600,
            Gpu::Software => 640 * 480,
        }
    }
}

impl Default for Display {
    fn default() -> Self {
        Self::unknown()
    }
}

/// The lines of the 3D scene a phone offers under its screen's own.
const PHONE_LINES: [u32; 5] = [360, 540, 720, 900, 1080];

impl Display {
    /// On a phone, whose picture fills `size` whatever the settings say: its modes are the 3D scene's resolutions, as
    /// wide as the screen. The menus, a fight's bars and the text stay as sharp as the screen.
    pub fn on_phone(self, size: [u32; 2]) -> Self {
        let screen = [size[0].max(size[1]).max(1), size[0].min(size[1]).max(1)];
        let wide = |lines: u32| [((screen[0] as f64 * lines as f64 / screen[1] as f64) / 2.0).round() as u32 * 2, lines];
        let modes = PHONE_LINES.into_iter().filter(|l| *l < screen[1]).map(wide).chain([screen]).collect();
        Self { screen: Some(screen), room: Some(screen), scale_factor: 1.0, modes, phone: true, ..self }
    }

    /// The 3D scene's size over the frame's for these settings.
    fn scene_scale(&self, g: &Graphics) -> f32 {
        match self.screen {
            Some([_, h]) if self.phone && g.display == DisplayMode::Fullscreen => g.scale * g.resolution[1] as f32 / h as f32,
            _ => g.scale,
        }
    }

    /// What the renderer is to do for these settings on this display.
    #[cfg(feature = "engine")]
    pub fn render(&self, g: &Graphics) -> kumite_render::RenderSettings {
        kumite_render::RenderSettings { scale: self.scene_scale(g), ..g.render() }
    }

    /// Before the display is known: everything allowed.
    pub fn unknown() -> Self {
        Self { screen: None, room: None, scale_factor: 1.0, modes: Vec::new(), max_texture: u32::MAX, gpu: Gpu::Unknown, browser: BROWSER, phone: false }
    }

    /// The display a window is on (or would open on) and the GPU's texture limit (u32::MAX before the GPU is known).
    #[cfg(all(feature = "engine", not(target_arch = "wasm32")))]
    pub fn query(monitor: Option<winit::monitor::MonitorHandle>, max_texture: u32) -> Self {
        let Some(m) = monitor else {
            return Self { screen: None, room: None, scale_factor: 1.0, modes: Vec::new(), max_texture, gpu: Gpu::Unknown, browser: BROWSER, phone: false };
        };
        let sf = m.scale_factor().max(0.1);
        let size = m.size();
        let logical = [(size.width as f64 / sf) as u32, (size.height as f64 / sf) as u32];
        let mut modes: Vec<[u32; 2]> = m.video_modes().map(|v| [v.size().width, v.size().height]).collect();
        modes.sort();
        modes.dedup();
        Self {
            screen: Some([size.width, size.height]),
            room: Some([logical[0].saturating_sub(FRAME_MARGIN[0]), logical[1].saturating_sub(FRAME_MARGIN[1])]),
            scale_factor: sf,
            modes,
            max_texture,
            gpu: Gpu::Unknown,
            browser: false,
            phone: false,
        }
    }

    /// In a browser: the screen (full screen) and the page's view (the canvas's room); no video modes.
    #[cfg(all(feature = "engine", target_arch = "wasm32"))]
    pub fn query(_monitor: Option<winit::monitor::MonitorHandle>, max_texture: u32) -> Self {
        let w = web_sys::window();
        let sf = w.as_ref().map_or(1.0, |w| w.device_pixel_ratio()).max(0.1);
        let num = |v: Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue>| v.ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
        let room = w.as_ref().map(|w| [num(w.inner_width()) as u32, num(w.inner_height()) as u32]).filter(|r| r[0] > 0 && r[1] > 0);
        let screen = w.as_ref().and_then(|w| w.screen().ok()).and_then(|s| Some([(s.width().ok()? as f64 * sf) as u32, (s.height().ok()? as f64 * sf) as u32]));
        Self { screen, room, scale_factor: sf, modes: Vec::new(), max_texture, gpu: Gpu::Unknown, browser: BROWSER, phone: false }
    }

    /// The settings recommended for this screen and GPU: full screen at the screen's own resolution (its video
    /// mode, else borderless; in a browser the largest canvas the page holds), the largest 3D scale the GPU draws
    /// comfortably (supersampling up to 2X), vsync on, the original's sharp textures, the ENHANCED look fitted to the
    /// GPU ([`Gpu::enhanced`]).
    pub fn recommended(&self) -> Graphics {
        let mut g = Graphics::default();
        if self.phone {
            // (its GPU has little fill rate: 720 lines, without the look's extras)
            let lines = self.modes.iter().rev().copied().find(|m| m[1] <= 720).or_else(|| self.modes.first().copied());
            return self.fit(Graphics { display: DisplayMode::Fullscreen, resolution: lines.unwrap_or(g.resolution), ..g });
        }
        if self.browser {
            g.display = DisplayMode::Window;
            if let Some(&largest) = self.resolutions(DisplayMode::Window).iter().max_by_key(|r| r[0] as u64 * r[1] as u64) {
                g.resolution = largest;
            }
        } else if let Some(screen) = self.screen {
            if self.modes.contains(&screen) && self.fits_gpu(screen) {
                g.display = DisplayMode::Fullscreen;
                g.resolution = screen;
            } else {
                g.display = DisplayMode::Borderless;
            }
        }
        let g = self.fit(g);
        let f = self.frame(&g);
        let pixels = f[0] as u64 * f[1] as u64;
        let budget = self.gpu.pixel_budget();
        let scale = SCALES.iter().rev().copied().find(|&s| (pixels as f64 * (s * s) as f64) <= budget as f64 && self.scale_fits(&g, s)).unwrap_or(SCALES[0]);
        Graphics { scale, enhance: self.gpu.enhanced(), ..g }
    }

    pub fn preset(&self, p: Preset) -> Graphics {
        match p {
            Preset::Recommended => self.recommended(),
            Preset::Default => self.defaults(),
        }
    }

    /// A preset keeping `g`'s statistics overlay (a tool, not a picture setting) and its stages (which game's, not
    /// how they are drawn).
    pub fn preset_over(&self, p: Preset, g: &Graphics) -> Graphics {
        Graphics { stats: g.stats, arcade_stages: g.arcade_stages, ..self.preset(p) }
    }

    /// The defaults (a 1280x720 window at 1X), as this display can show them.
    pub fn defaults(&self) -> Graphics {
        self.fit(Graphics::default())
    }

    /// The display modes offered: in a browser a window in the page or full screen (the browser's: borderless).
    pub fn display_modes(&self) -> &'static [DisplayMode] {
        if self.phone {
            &[DisplayMode::Fullscreen]
        } else if self.browser || self.modes.is_empty() {
            &[DisplayMode::Window, DisplayMode::Borderless]
        } else {
            &DisplayMode::ALL
        }
    }

    fn fits_gpu(&self, physical: [u32; 2]) -> bool {
        physical[0] <= self.max_texture && physical[1] <= self.max_texture
    }

    /// The resolutions to choose from for a display mode (smallest first; none: the screen's own, borderless).
    pub fn resolutions(&self, mode: DisplayMode) -> Vec<[u32; 2]> {
        match mode {
            DisplayMode::Borderless => Vec::new(),
            DisplayMode::Fullscreen => self.modes.iter().copied().filter(|&m| self.fits_gpu(m)).collect(),
            DisplayMode::Window => {
                let sf = self.scale_factor;
                let physical = |r: [u32; 2]| [(r[0] as f64 * sf).round() as u32, (r[1] as f64 * sf).round() as u32];
                // the common sizes and the screen's own modes (in logical pixels)
                let mut out: Vec<[u32; 2]> = WINDOW_SIZES
                    .iter()
                    .copied()
                    .chain(self.modes.iter().map(|m| [(m[0] as f64 / sf) as u32, (m[1] as f64 / sf) as u32]))
                    .filter(|&r| r[0] >= 640 && r[1] >= 480 && self.fits_gpu(physical(r)))
                    .filter(|&r| self.room.is_none_or(|room| r[0] <= room[0] && r[1] <= room[1]))
                    .collect();
                out.sort();
                out.dedup();
                if out.is_empty() {
                    // a small screen or page: the largest 4:3 window in it
                    if let Some([w, h]) = self.room {
                        let h = h.min(w * 3 / 4).max(1);
                        out.push([h * 4 / 3, h]);
                    }
                }
                out
            }
        }
    }

    /// Settings this display can show: a display mode it offers, a resolution from its list (the nearest at most
    /// as large, else the smallest), the render scale within the GPU's texture limit.
    pub fn fit(&self, mut g: Graphics) -> Graphics {
        // (a window's size says nothing on a phone: its screen's own)
        if let Some(screen) = self.screen.filter(|_| self.phone && g.display != DisplayMode::Fullscreen) {
            (g.display, g.resolution) = (DisplayMode::Fullscreen, screen);
        }
        let modes = self.display_modes();
        if !modes.contains(&g.display) {
            g.display = if g.display == DisplayMode::Fullscreen { DisplayMode::Borderless } else { DisplayMode::Window };
        }
        let list = self.resolutions(g.display);
        if !list.is_empty() && !list.contains(&g.resolution) {
            let area = |r: &[u32; 2]| r[0] as u64 * r[1] as u64;
            g.resolution = list.iter().filter(|r| r[0] <= g.resolution[0] && r[1] <= g.resolution[1]).max_by_key(|r| area(r)).or_else(|| list.first()).copied().unwrap_or(g.resolution);
        }
        while g.scale > SCALES[0] && !self.scale_fits(&g, g.scale) {
            g.scale = SCALES.iter().rev().copied().find(|&s| s < g.scale).unwrap_or(SCALES[0]);
        }
        g
    }

    /// The frame's size in physical pixels for these settings.
    fn frame(&self, g: &Graphics) -> [u32; 2] {
        match g.display {
            DisplayMode::Borderless => self.screen.unwrap_or(g.resolution),
            DisplayMode::Fullscreen => g.resolution,
            DisplayMode::Window => [(g.resolution[0] as f64 * self.scale_factor) as u32, (g.resolution[1] as f64 * self.scale_factor) as u32],
        }
    }

    /// Whether the 3D scene at this render scale fits the GPU's textures.
    pub fn scale_fits(&self, g: &Graphics, scale: f32) -> bool {
        let f = self.frame(g);
        self.fits_gpu([(f[0] as f32 * scale).round() as u32, (f[1] as f32 * scale).round() as u32])
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Graphics {
    pub display: DisplayMode,
    /// The window's size (logical pixels), or the full-screen video mode.
    pub resolution: [u32; 2],
    pub scale: f32,
    pub vsync: bool,
    pub smooth_textures: bool,
    /// The arcade game's stages in place of the PlayStation game's, where the arcade pack has them.
    pub arcade_stages: bool,
    /// The video statistics in the corner (FPS, frame times, resolutions, the GPU).
    pub stats: bool,
    /// What is drawn better than the original (none: the original's picture).
    pub enhance: Enhance,
}

impl Default for Graphics {
    fn default() -> Self {
        Self { display: DisplayMode::Window, resolution: [1280, 720], scale: 1.0, vsync: true, smooth_textures: false, arcade_stages: true, stats: false, enhance: Enhance::default() }
    }
}

/// OpenKumite's improvements over the original's picture (the LOOK rows); render-only, the game the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Enhance {
    /// Anti-aliasing: the 3D scene's samples a pixel (0 or 1: none; 2, 4).
    pub msaa: u32,
    /// TEXTURES FILTERED: mipmaps, trilinear and anisotropic (over SHARP or SMOOTH).
    pub mipmaps: bool,
    /// SCREEN WIDE (the default, in ORIGINAL too): the 3D across the whole window and the fight's HUD out to its
    /// edges; 4:3: the HUD in the original's 4:3 picture (a layered arena: the picture too, its sides barred). Saved under
    /// a new name: a save from before, whose ORIGINAL had it off, starts wide.
    #[serde(rename = "widescreen")]
    pub wide_hud: bool,
    /// SHADOWS SOFT: a PS2 game's shadows finer, their edges soft.
    pub soft_shadows: bool,
    /// GLOW ON: the added lights (sparks, flames, lamps) glow.
    pub glow: bool,
    /// MOTION SMOOTH: the fighters and the camera drawn between the game's 60 Hz steps (on a faster display;
    /// not in ENHANCED: the picture shows the step before's way to this one, a step late).
    pub smooth_motion: bool,
}

/// The LOOK row's values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Original,
    Enhanced,
    Custom,
}

impl Default for Enhance {
    fn default() -> Self {
        Enhance { msaa: 0, mipmaps: false, wide_hud: true, soft_shadows: false, glow: false, smooth_motion: false }
    }
}

impl Enhance {
    pub const ENHANCED: Enhance = Enhance { msaa: 4, mipmaps: true, wide_hud: true, soft_shadows: true, glow: true, smooth_motion: false };

    /// The LOOK row's value, `enhanced` the GPU's ENHANCED ([`Gpu::enhanced`]).
    pub fn look(&self, enhanced: Enhance) -> Look {
        match *self {
            e if e == Enhance::default() => Look::Original,
            e if e == Enhance::ENHANCED || e == enhanced => Look::Enhanced,
            _ => Look::Custom,
        }
    }
}

impl Look {
    pub fn label(self) -> &'static str {
        match self {
            Look::Original => "ORIGINAL",
            Look::Enhanced => "ENHANCED",
            Look::Custom => "CUSTOM",
        }
    }
}

/// One row of a graphics menu: what it says, and what a step on it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Display,
    Resolution,
    Scale,
    Vsync,
    /// A PS1 game's stages, the arcade game's or the PlayStation's.
    Stages,
    Stats,
    Look,
    Msaa,
    Textures,
    Shadows,
    Glow,
    Motion,
    Screen,
    /// The settings chosen for the screen and the GPU.
    Recommended,
    Default,
}

const TEXTURES: [(&str, bool, bool); 3] = [("SHARP", false, false), ("SMOOTH", true, false), ("FILTERED", false, true)];

fn textures(g: &Graphics) -> usize {
    if g.enhance.mipmaps {
        2
    } else {
        usize::from(g.smooth_textures)
    }
}

impl Setting {
    pub const ALL: [Setting; 15] = {
        use Setting::*;
        [Display, Resolution, Scale, Vsync, Stages, Stats, Look, Msaa, Textures, Shadows, Glow, Motion, Screen, Recommended, Default]
    };

    pub fn label(self) -> &'static str {
        match self {
            Self::Display => "DISPLAY",
            Self::Resolution => "RESOLUTION",
            Self::Scale => "3D SCALE",
            Self::Vsync => "VSYNC",
            Self::Stages => "STAGES",
            Self::Stats => "STATS",
            Self::Look => "LOOK",
            Self::Msaa => "ANTI-ALIASING",
            Self::Textures => "TEXTURES",
            Self::Shadows => "SHADOWS",
            Self::Glow => "GLOW",
            Self::Motion => "MOTION",
            Self::Screen => "SCREEN",
            Self::Recommended => "RECOMMENDED",
            Self::Default => "DEFAULT",
        }
    }

    /// None: the row is an action.
    pub fn value(self, g: &Graphics, display: &Display) -> Option<String> {
        let on = |b| if b { "ON" } else { "OFF" };
        let or = |b, yes, no| if b { yes } else { no };
        Some(
            match self {
                Self::Display => g.display.label(display.browser),
                Self::Resolution => match (g.display, display.screen) {
                    (DisplayMode::Borderless, Some([w, h])) => return Some(format!("{w}X{h}")),
                    (DisplayMode::Borderless, None) => "DESKTOP",
                    _ => return Some(format!("{}X{}", g.resolution[0], g.resolution[1])),
                },
                Self::Scale => return Some(format!("{}X", g.scale)),
                // (in a browser the browser's own)
                Self::Vsync if display.browser => "AUTO",
                Self::Vsync => on(g.vsync),
                Self::Stages => or(g.arcade_stages, "ARCADE", "PLAYSTATION"),
                Self::Stats => on(g.stats),
                Self::Look => g.enhance.look(display.gpu.enhanced()).label(),
                Self::Msaa if g.enhance.msaa > 1 => return Some(format!("{}X", g.enhance.msaa)),
                Self::Msaa => "OFF",
                Self::Textures => TEXTURES[textures(g)].0,
                Self::Shadows => or(g.enhance.soft_shadows, "SOFT", "ORIGINAL"),
                Self::Glow => on(g.enhance.glow),
                Self::Motion => or(g.enhance.smooth_motion, "SMOOTH", "ORIGINAL"),
                Self::Screen => or(g.enhance.wide_hud, "WIDE", "4:3"),
                Self::Recommended | Self::Default => return None,
            }
            .into(),
        )
    }

    /// To the next value, or (`right` false) the one before. False: there is no other here.
    pub fn change(self, g: &mut Graphics, display: &Display, right: bool) -> bool {
        let step = |i: usize, n: usize| if right { (i + 1) % n } else { (i + n - 1) % n };
        let e = &mut g.enhance;
        match self {
            Self::Display => {
                let modes = display.display_modes();
                if modes.len() < 2 {
                    return false;
                }
                let i = modes.iter().position(|d| *d == g.display).unwrap_or(0);
                g.display = modes[step(i, modes.len())];
                // a resolution and a render scale the new mode can show
                *g = display.fit(g.clone());
            }
            Self::Resolution => {
                let list = display.resolutions(g.display);
                if list.len() < 2 {
                    return false;
                }
                let i = list.iter().position(|r| *r == g.resolution).unwrap_or(0);
                g.resolution = list[step(i, list.len())];
                *g = display.fit(g.clone());
            }
            Self::Scale => {
                let scales: Vec<f32> = SCALES.iter().copied().filter(|&s| display.scale_fits(g, s)).collect();
                if scales.len() < 2 {
                    return false;
                }
                let i = scales.iter().position(|s| (s - g.scale).abs() < 1e-3).unwrap_or(0);
                g.scale = scales[step(i, scales.len())];
            }
            Self::Vsync if display.browser => return false,
            Self::Vsync => g.vsync = !g.vsync,
            Self::Stages => g.arcade_stages = !g.arcade_stages,
            Self::Stats => g.stats = !g.stats,
            // (CUSTOM: from its rows)
            Self::Look => *e = if *e == Enhance::default() { display.gpu.enhanced() } else { Enhance::default() },
            Self::Msaa => {
                let counts = [0, 2, 4];
                e.msaa = counts[step(counts.iter().position(|&n| n == e.msaa).unwrap_or(0), counts.len())];
            }
            Self::Textures => (_, g.smooth_textures, g.enhance.mipmaps) = TEXTURES[step(textures(g), TEXTURES.len())],
            Self::Shadows => e.soft_shadows = !e.soft_shadows,
            Self::Glow => e.glow = !e.glow,
            Self::Motion => e.smooth_motion = !e.smooth_motion,
            Self::Screen => e.wide_hud = !e.wide_hud,
            Self::Recommended => *g = display.preset_over(Preset::Recommended, g),
            Self::Default => *g = display.preset_over(Preset::Default, g),
        }
        true
    }
}

/// A window's (or video mode's) smallest and largest side, in pixels.
pub const MIN_SIDE: u32 = 240;
pub const MAX_SIDE: u32 = 16384;

impl Graphics {
    /// In range whatever the save or the command line said: the render scale one of 0.25..2 (not a number: 1),
    /// the resolution's sides [`MIN_SIDE`]..[`MAX_SIDE`].
    pub fn sane(mut self) -> Self {
        self.scale = if self.scale.is_finite() { self.scale.clamp(SCALES[0], SCALES[SCALES.len() - 1]) } else { 1.0 };
        self.resolution = self.resolution.map(|d| d.clamp(MIN_SIDE, MAX_SIDE));
        self
    }

    #[cfg(feature = "engine")]
    pub fn render(&self) -> kumite_render::RenderSettings {
        kumite_render::RenderSettings {
            scale: self.scale,
            vsync: self.vsync,
            smooth_textures: self.smooth_textures,
            msaa: self.enhance.msaa.max(1),
            mipmaps: self.enhance.mipmaps,
            soft_shadows: self.enhance.soft_shadows,
            glow: self.enhance.glow,
            smooth_motion: self.enhance.smooth_motion,
        }
    }

    /// The command line's settings over these (`arg`: an option's value, `flag`: whether it is given).
    pub fn with_args(mut self, arg: impl Fn(&str) -> Option<String>, flag: impl Fn(&str) -> bool) -> Result<Self> {
        if flag("--fullscreen") {
            self.display = DisplayMode::Fullscreen;
        }
        if flag("--borderless") {
            self.display = DisplayMode::Borderless;
        }
        if flag("--windowed") {
            self.display = DisplayMode::Window;
        }
        if let Some(r) = arg("--resolution") {
            let (w, h) = r.split_once(['x', 'X']).context("--resolution WxH")?;
            self.resolution = [w.trim().parse().context("--resolution WxH")?, h.trim().parse().context("--resolution WxH")?];
        }
        if let Some(s) = arg("--render-scale") {
            self.scale = s.trim_end_matches('%').parse::<f32>().context("--render-scale 0.25..2")?;
            if s.ends_with('%') {
                self.scale /= 100.0;
            }
            self.scale = self.scale.clamp(0.25, 2.0);
        }
        if let Some(v) = arg("--vsync") {
            self.vsync = matches!(v.as_str(), "on" | "1" | "true" | "yes");
        }
        if flag("--stats") {
            self.stats = true;
        }
        if let Some(s) = arg("--stages") {
            self.arcade_stages = s == "arcade";
        }
        // (the LOOK first: its rows' options apply over it)
        if let Some(l) = arg("--look") {
            self.enhance = match l.as_str() {
                "original" => Enhance::default(),
                "enhanced" => Enhance::ENHANCED,
                _ => anyhow::bail!("--look original|enhanced"),
            };
        }
        if let Some(t) = arg("--textures") {
            self.smooth_textures = matches!(t.as_str(), "smooth" | "linear");
            self.enhance.mipmaps = t == "filtered";
        }
        if let Some(s) = arg("--shadows") {
            self.enhance.soft_shadows = match s.as_str() {
                "original" => false,
                "soft" => true,
                _ => anyhow::bail!("--shadows original|soft"),
            };
        }
        if let Some(m) = arg("--motion") {
            self.enhance.smooth_motion = match m.as_str() {
                "original" => false,
                "smooth" => true,
                _ => anyhow::bail!("--motion original|smooth"),
            };
        }
        if let Some(v) = arg("--glow") {
            self.enhance.glow = matches!(v.as_str(), "on" | "1" | "true" | "yes");
        }
        if let Some(h) = arg("--hud") {
            self.enhance.wide_hud = match h.as_str() {
                "4:3" | "original" => false,
                "wide" => true,
                _ => anyhow::bail!("--hud 4:3|wide"),
            };
        }
        if let Some(a) = arg("--aa") {
            self.enhance.msaa = match a.to_lowercase().as_str() {
                "off" | "1" | "0" => 0,
                "2x" | "2" => 2,
                "4x" | "4" => 4,
                _ => anyhow::bail!("--aa off|2x|4x"),
            };
        }
        Ok(self.sane())
    }

    /// The full-screen state: the exclusive video mode at the resolution (the best refresh rate), or a borderless one
    /// (in a browser: the canvas full screen).
    #[cfg(feature = "engine")]
    fn fullscreen(&self, monitor: Option<winit::monitor::MonitorHandle>) -> Option<Fullscreen> {
        match self.display {
            DisplayMode::Window => None,
            DisplayMode::Borderless => Some(Fullscreen::Borderless(None)),
            DisplayMode::Fullscreen => {
                let mode = monitor
                    .and_then(|m| m.video_modes().filter(|v| v.size() == PhysicalSize::new(self.resolution[0], self.resolution[1])).max_by_key(|v| (v.refresh_rate_millihertz(), v.bit_depth())));
                Some(mode.map_or(Fullscreen::Borderless(None), Fullscreen::Exclusive))
            }
        }
    }

    /// The new window's attributes (on `monitor`).
    #[cfg(feature = "engine")]
    pub fn window_attributes(&self, attrs: WindowAttributes, monitor: Option<winit::monitor::MonitorHandle>) -> WindowAttributes {
        let [w, h] = self.resolution;
        attrs.with_inner_size(winit::dpi::LogicalSize::new(w as f64, h as f64)).with_fullscreen(self.fullscreen(monitor))
    }

    /// Apply to a running window: full screen or not, and the window's size.
    #[cfg(feature = "engine")]
    pub fn apply(&self, window: &Window) {
        let fs = self.fullscreen(window.current_monitor());
        let windowed = fs.is_none();
        // (leaving full screen only when in it: a browser throws on leaving it otherwise)
        if !(windowed && window.fullscreen().is_none()) {
            window.set_fullscreen(fs);
        }
        if windowed {
            let [w, h] = self.resolution;
            let _ = window.request_inner_size(winit::dpi::LogicalSize::new(w as f64, h as f64));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2880x1800 Retina screen (1440x900 logical), its modes; a GPU's texture limit.
    fn retina(max_texture: u32) -> Display {
        Display {
            browser: false,
            screen: Some([2880, 1800]),
            room: Some([1440, 900 - FRAME_MARGIN[1]]),
            scale_factor: 2.0,
            modes: vec![[1024, 640], [1440, 900], [1680, 1050], [2880, 1800]],
            max_texture,
            gpu: Gpu::Integrated,
            phone: false,
        }
    }

    #[test]
    fn a_phones_resolution_is_its_scenes() {
        let d = Display::unknown().on_phone([1080, 2400]);
        assert_eq!(d.resolutions(DisplayMode::Fullscreen), vec![[800, 360], [1200, 540], [1600, 720], [2000, 900], [2400, 1080]]);
        // a save from before, a window of no meaning: the whole screen's, as it was drawn
        let mut g = d.fit(Graphics::default());
        assert_eq!((g.display, g.resolution, d.scene_scale(&g)), (DisplayMode::Fullscreen, [2400, 1080], 1.0));
        assert!(!Setting::Display.change(&mut g, &d, true));
        assert!(Setting::Resolution.change(&mut g, &d, false) && Setting::Resolution.change(&mut g, &d, false));
        assert_eq!(Setting::Resolution.value(&g, &d).as_deref(), Some("1600X720"));
        assert!((d.scene_scale(&g) - 720.0 / 1080.0).abs() < 1e-6);
        assert_eq!(d.recommended().resolution, [1600, 720]);
        // a screen smaller than all of them has its own
        assert_eq!(Display::unknown().on_phone([480, 320]).recommended().resolution, [480, 320]);
    }

    #[test]
    fn windows_fit_the_screen_and_the_gpu() {
        let d = retina(8192);
        let list = d.resolutions(DisplayMode::Window);
        assert!(list.iter().all(|r| r[0] <= 1440 && r[1] <= 900 - FRAME_MARGIN[1]), "{list:?}");
        assert!(list.contains(&[960, 720]) && !list.contains(&[1920, 1440]));
        // a saved size too large for this screen: the nearest that fits
        let g = d.fit(Graphics { resolution: [1920, 1440], ..Default::default() });
        assert_eq!(g.resolution, [1366, 768]);
        // a GPU with 2048 textures: windows at most 1024 logical on a 2x screen
        let small = retina(2048).resolutions(DisplayMode::Window);
        assert!(small.iter().all(|r| r[0] <= 1024 && r[1] <= 1024), "{small:?}");
    }

    #[test]
    fn full_screen_takes_the_monitors_modes() {
        let d = retina(2048);
        assert_eq!(d.resolutions(DisplayMode::Fullscreen), vec![[1024, 640], [1440, 900], [1680, 1050]]);
        let g = d.fit(Graphics { display: DisplayMode::Fullscreen, resolution: [1920, 1080], scale: 2.0, ..Default::default() });
        assert_eq!(g.resolution, [1680, 1050]);
        // the 3D scene within the GPU's textures: 1680 * 1 fits 2048, 1.5 does not
        assert_eq!(g.scale, 1.0);
        // no video modes known: no exclusive full screen (borderless instead)
        let none = Display { modes: Vec::new(), ..retina(8192) };
        assert_eq!(none.fit(Graphics { display: DisplayMode::Fullscreen, ..Default::default() }).display, DisplayMode::Borderless);
    }

    #[test]
    fn recommended_by_the_screen_and_the_gpu() {
        // the screen's own mode, full screen; 2880x1800 on an integrated GPU: 1X (1.5X would be 11.7M pixels)
        let d = retina(16384);
        let g = d.recommended();
        assert_eq!((g.display, g.resolution, g.scale), (DisplayMode::Fullscreen, [2880, 1800], 1.0));
        // a 1920x1200 screen: 1.5X on an integrated GPU, 2X on a discrete one, below 1X in software
        let hd = Display { screen: Some([1920, 1200]), modes: vec![[1920, 1200]], scale_factor: 1.0, ..retina(16384) };
        assert_eq!(hd.recommended().scale, 1.5);
        assert_eq!(Display { gpu: Gpu::Discrete, ..hd.clone() }.recommended().scale, 2.0);
        assert!(Display { gpu: Gpu::Software, ..hd.clone() }.recommended().scale < 1.0);
        // no such video mode: borderless
        assert_eq!(Display { modes: vec![[1280, 800]], ..hd.clone() }.recommended().display, DisplayMode::Borderless);
        assert_eq!(hd.defaults(), Graphics::default());
        // the ENHANCED look fitted to the GPU
        assert_eq!(hd.recommended().enhance.msaa, 2);
        assert_eq!(Display { gpu: Gpu::Discrete, ..hd.clone() }.recommended().enhance, Enhance::ENHANCED);
    }

    #[test]
    fn the_look_follows_its_rows() {
        let args = |list: &'static [&'static str]| {
            let arg = move |k: &str| list.iter().position(|a| *a == k).and_then(|i| list.get(i + 1)).map(|v| v.to_string());
            Graphics::default().with_args(arg, |_| false)
        };
        let enhanced = Gpu::Integrated.enhanced();
        assert_eq!(Graphics::default().enhance.look(enhanced), Look::Original);
        assert_eq!(args(&["--look", "enhanced"]).unwrap().enhance.look(enhanced), Look::Enhanced);
        assert_eq!(enhanced.look(enhanced), Look::Enhanced);
        // a row changed: CUSTOM; anti-aliasing off is the original's
        let g = args(&["--look", "enhanced", "--aa", "2x"]).unwrap();
        assert_eq!((g.enhance.look(Gpu::Discrete.enhanced()), g.render().msaa), (Look::Custom, 2));
        assert_eq!(args(&["--aa", "off"]).unwrap().render().msaa, 1);
        assert!(args(&["--aa", "3x"]).is_err());
        assert!(args(&["--motion", "smooth"]).unwrap().render().smooth_motion && !Enhance::ENHANCED.smooth_motion);
        let g = args(&["--textures", "filtered"]).unwrap();
        assert!(g.render().mipmaps && !g.render().smooth_textures);
        // (a row's option over the LOOK, whatever their order)
        assert!(!args(&["--textures", "sharp", "--look", "enhanced"]).unwrap().render().mipmaps);
        // widescreen in ORIGINAL too, 4:3 on request; a save from before (its HUD 4:3) starts wide
        assert!(args(&["--look", "original"]).unwrap().enhance.wide_hud && !args(&["--hud", "4:3"]).unwrap().enhance.wide_hud);
        let old: Enhance = serde_json::from_str(r#"{"msaa":0,"wide_hud":false}"#).unwrap();
        assert_eq!(old.look(enhanced), Look::Original);
    }
}
