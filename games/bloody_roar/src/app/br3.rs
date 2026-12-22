//! The PS2 game's own loop.
//!
//! The game runs on `fight::br3::Machine` at 50 Hz (PAL) or 60 Hz (US), from boot through the menus and fights. F1 opens the stage
//! and fighter viewer or restarts the game. Older installs without the game scripts open the viewer directly.
//!
//! Viewer keys: Tab the side (P1 / P2), Left / Right its fighter, Up / Down its clip, B human / beast form, C costume,
//! Q / E the stage, Space pause, M music on / off, H the help, mouse drag / wheel the camera (R resets it).

use super::{input, saves};
use crate::assets::br3::{Br3Data, Fighter};
use crate::audio::Audio;
use crate::fight::br3::memcard::CardStore;
use crate::fight::br3::{GameFiles, GameImage, Machine};
use crate::present::br3_front::FrontView;
use crate::present::br3_scene::{self, Br3Scene, Camera, FighterPose, Shown};
use crate::render::ConsolePass;
use kumite_settings::KeyCode;
use std::path::PathBuf;
use std::sync::Arc;

pub struct Br3Config {
    /// the BR3 pack directory
    pub data_dir: PathBuf,
    pub data: Br3Data,
    /// `--locked`: the original's progression (the secrets only as the save has them; `fight::br3::secrets`)
    pub locked: bool,
}

/// One side's choice.
#[derive(Clone, Copy, Debug, Default)]
struct Side {
    fighter: usize,
    costume: u8,
    beast: bool,
    /// index into the model's `body_clips`
    clip: usize,
    /// the clip's time (seconds)
    t: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    View,
    /// the game's own front end, its program ported (`fight::br3`)
    Front,
}

/// The install's copy of the game's files (`game/image00/`, by the game's lower-case names).
struct Install(PathBuf);

impl GameFiles for Install {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        GameImage::read_at(&self.0, name)
    }
    fn movie(&self, name: &str) -> Option<Vec<u8>> {
        if !crate::assets::br3::safe_path(name) {
            return None;
        }
        kumite_fs::read(&self.0.join("movies").join(format!("{}.PSS", name.to_ascii_uppercase()))).ok()
    }

    fn card(&self) -> Option<Box<dyn CardStore>> {
        Some(Box::new(saves::Card::load()))
    }
}

pub(super) struct Br3App {
    cfg: Br3Config,
    renderer: ConsolePass,
    pub(super) audio: Audio,
    /// the game's sound driver as the engine plays it (the front end's sound commands)
    snd: crate::audio::br3::Br3Sound,
    scene: Br3Scene,
    mode: Mode,
    sides: [Side; 2],
    /// which side the keys change
    active: usize,
    stage: usize,
    stage_t: f32,
    paused: bool,
    music: bool,
    help: bool,
    cam: Camera,
    /// the mouse, while it turns the camera
    drag: Option<[f32; 2]>,
    /// what failed to load (shown)
    error: Option<String>,
    /// the ported front end and its picture (Mode::Front)
    front: Option<(Machine, FrontView)>,
    clock: FrontClock,
    keys: FrontKeys,
    /// gamepad buttons pressed since the front end's last frame
    taps: [u16; 4],
    /// OKB_BR3PAD (`fight::br3::menu::pad_script`) and the front end's frame count
    pad_script: Vec<(u64, u16)>,
    front_frame: u64,
}

/// OKB_BR3FIGHT is positional. A missing or invalid field keeps its
/// own default. Character zero names the common script, not a fighter.
fn fight_choice(input: &str) -> crate::fight::br3::title::FightChoice {
    let mut fields = input.split(',');
    let mut field = |min, max, default| fields.next().and_then(|s| s.trim().parse::<u32>().ok()).filter(|n| (min..=max).contains(n)).unwrap_or(default);
    let (p1, p2, stage) = (field(1, 14, 12), field(1, 14, 1), field(1, 9, 1));
    crate::fight::br3::title::FightChoice { fighters: [(p1, field(0, 2, 0) as u8), (p2, field(0, 2, 0) as u8)], stage }
}

/// The front end's ticks (50 or 60 Hz) in the engine's 60: the part of one owed.
#[derive(Default)]
struct FrontClock(u32);

impl FrontClock {
    /// Whether one of `hz` a second is due in this 1/60 s.
    fn tick(&mut self, hz: u32) -> bool {
        self.0 += hz;
        let due = self.0 >= 60;
        self.0 -= if due { 60 } else { 0 };
        due
    }
}

/// Save taps between two display fields. Arrows belong to player 2 in
/// versus and also drive player 1 when playing alone.
#[derive(Default)]
struct FrontKeys {
    held: [u16; 3],
    pressed: [u16; 3],
}

impl FrontKeys {
    fn update(&mut self, key: KeyCode, down: bool) {
        let (a, b, arrows) = pad_buttons(key);
        for (i, mask) in [a, b, arrows].into_iter().enumerate() {
            if down {
                self.pressed[i] |= mask & !self.held[i];
                self.held[i] |= mask;
            } else {
                self.held[i] &= !mask;
            }
        }
    }

    fn sample(&mut self, versus: bool) -> [u16; 2] {
        let [a, b, arrows] = std::array::from_fn(|i| self.held[i] | self.pressed[i]);
        self.pressed = [0; 3];
        [a | if versus { 0 } else { arrows }, b | arrows]
    }
}

/// A key's buttons on the game's pads 1 and 2 (the main game's keyboard layout, `input`: player 1 W A S D, J K L I,
/// U O, Enter, Backspace, and 1 / 3 for L2 / R2; player 2 the arrows and the numpad); the arrows apart, as they
/// also move player 1 outside a versus game.
fn pad_buttons(k: KeyCode) -> (u16, u16, u16) {
    use crate::fight::br3::menu::button as b;
    let extra = match k {
        KeyCode::Digit1 => b::L2,
        KeyCode::Digit3 => b::R2,
        _ => 0,
    };
    let arrows = matches!(k, KeyCode::ArrowUp | KeyCode::ArrowDown | KeyCode::ArrowLeft | KeyCode::ArrowRight);
    let p2 = input::key_bit2(k);
    (input::key_bit(k) | extra, if arrows { 0 } else { p2 }, if arrows { p2 } else { 0 })
}

pub(super) fn create(cfg: Br3Config, rate: f64) -> Br3App {
    let last = cfg.data.fighters.len().saturating_sub(1);
    let music_dir = cfg.data_dir.join("audio/music");
    let mut app = Br3App {
        cfg,
        renderer: ConsolePass::new([1280, 720]),
        audio: Audio::offline(rate),
        snd: crate::audio::br3::Br3Sound::new(music_dir),
        scene: Br3Scene::default(),
        mode: Mode::View,
        sides: [Side::default(), Side { fighter: last, ..Side::default() }],
        active: 0,
        stage: 0,
        stage_t: 0.0,
        paused: false,
        music: crate::base::env::var("MUTE").is_err(),
        help: true,
        cam: Camera::default(),
        drag: None,
        error: None,
        front: None,
        clock: FrontClock::default(),
        keys: FrontKeys::default(),
        taps: [0; 4],
        pad_script: crate::base::env::var("BR3PAD").map(|t| crate::fight::br3::menu::pad_script(&t)).unwrap_or_default(),
        front_frame: 0,
    };
    app.start_game();
    app
}

impl Br3App {
    fn read(&self, rel: &str) -> Result<Vec<u8>, String> {
        if !crate::assets::br3::safe_path(rel) {
            return Err("Invalid BR3 pack path".into());
        }
        kumite_fs::read(&self.cfg.data_dir.join(rel)).map_err(|e| format!("{rel}: {e}"))
    }

    fn fighter(&self, side: usize) -> &Fighter {
        &self.cfg.data.fighters[self.sides[side].fighter]
    }

    /// Loads side `side`'s model (its fighter, costume and form), starting it on its idle clip when `idle`.
    fn load_fighter(&mut self, side: usize, idle: bool) {
        let s = self.sides[side];
        let f = self.fighter(side).clone();
        let costumes = f.costumes();
        let costume = if costumes.contains(&s.costume) { s.costume } else { costumes.first().copied().unwrap_or(0) };
        self.sides[side].costume = costume;
        let Some(path) = f.model(costume, s.beast) else {
            self.error = Some(format!("{}: no model for costume {} ({})", f.code, costume + 1, if s.beast { "beast" } else { "human" }));
            return;
        };
        let r = self.read(&path).and_then(|b| Shown::load(&mut self.renderer, &b));
        match r {
            Ok(shown) => {
                log::info!("br3: {path} loaded ({} clips)", shown.model.clips.len());
                let clips = shown.body_clips().len();
                if idle || s.clip >= clips {
                    self.sides[side].clip = shown.clip_with("stand").unwrap_or(0);
                    self.sides[side].t = 0.0;
                }
                self.scene.fighters[side] = Some(shown);
            }
            Err(e) => {
                log::error!("br3: {e}");
                self.error = Some(e);
                self.scene.fighters[side] = None;
            }
        }
    }

    fn load_stage(&mut self) {
        let st = self.cfg.data.stages[self.stage].clone();
        let r = self.read(&st.file()).and_then(|b| Shown::load(&mut self.renderer, &b));
        match r {
            Ok(s) => {
                log::info!("br3: stage {} loaded", st.id);
                self.scene.stage = Some(s);
            }
            Err(e) => {
                log::error!("br3: {e}");
                self.error = Some(e);
                self.scene.stage = None;
            }
        }
        self.stage_t = 0.0;
        self.play_music();
    }

    fn play_music(&mut self) {
        self.audio.stop_music();
        if !self.music {
            return;
        }
        let st = &self.cfg.data.stages[self.stage];
        let Some(path) = st.music(&self.cfg.data.music) else { return };
        match self.read(&path).and_then(|b| crate::formats::adp::decode(&b)) {
            Ok(m) => self.audio.play_music(Arc::new(m), true),
            Err(e) => log::warn!("br3: music {path}: {e}"),
        }
    }

    fn start_game(&mut self) {
        let dir = self.cfg.data_dir.clone();
        let program = kumite_fs::read(&dir.join(self.cfg.data.program));
        match program.map_err(|e| e.to_string()).and_then(|p| Machine::new(&p, Box::new(Install(dir)))) {
            Ok(mut m) if kumite_fs::exists(&self.cfg.data_dir.join("game/image00/ISSHIKI/TITLE/TITLE.SEQ")) => {
                // the CPU players unpredictable as against a person at a PS2 (`fight::br3::cpu`): a new seed every
                // session; OKB_BR3CPUVARIETY=0..4 (0: the game's own choices; default 2)
                if self.cfg.locked {
                    m.secrets_lock();
                }
                m.cpu_entropy = crate::clock_seed() | 1;
                m.cpu_variety = std::env::var("OKB_BR3CPUVARIETY").ok().and_then(|v| v.parse().ok()).unwrap_or(2).min(4);
                // OKB_BR3START=select: the character select first (for comparing the screen)
                let first = match std::env::var("OKB_BR3START").as_deref() {
                    Ok("select") => m.select_start(),
                    // OKB_BR3START=fight (OKB_BR3FIGHT=p1,p2,stage as br3vm's): a fight straight away
                    Ok("fight") => {
                        let input = std::env::var("OKB_BR3FIGHT").unwrap_or_default();
                        m.fight_start(fight_choice(&input))
                    }
                    // OKB_BR3START=title: the title at once (no movies)
                    Ok("title") => m.title_start(),
                    // the game's start: the logos and the opening movie, then the title
                    _ => m.boot_start(),
                };
                if first == 0 {
                    log::warn!("br3: the title script did not start: the viewer instead");
                    return self.start_view();
                }
                self.audio.stop_music();
                self.snd = crate::audio::br3::Br3Sound::new(self.cfg.data_dir.join("audio/music"));
                self.front = Some((m, FrontView::default()));
                self.mode = Mode::Front;
                self.clock = FrontClock::default();
                self.front_frame = 0;
            }
            Ok(_) => {
                log::info!("br3: the install has no game files (convert the disc again): the viewer");
                self.start_view();
            }
            Err(e) => {
                log::warn!("br3: the program: {e}: the viewer instead");
                self.start_view();
            }
        }
    }

    fn start_view(&mut self) {
        self.mode = Mode::View;
        self.load_stage();
        self.load_fighter(0, true);
        self.load_fighter(1, true);
    }

    fn key(&mut self, key: KeyCode) {
        if key == KeyCode::F1 {
            match self.mode {
                Mode::Front => {
                    self.front = None;
                    self.keys = FrontKeys::default();
                    self.start_view();
                }
                _ => {
                    self.audio.stop_music();
                    self.scene = Br3Scene::default();
                    self.start_game();
                }
            }
            return;
        }
        if self.mode == Mode::Front {
            return;
        }
        let n = self.cfg.data.fighters.len();
        let a = self.active;
        let step = |i: usize, n: usize, fwd: bool| if fwd { (i + 1) % n.max(1) } else { (i + n.max(1) - 1) % n.max(1) };
        match key {
            KeyCode::Tab => self.active = 1 - a,
            KeyCode::ArrowLeft | KeyCode::ArrowRight => {
                self.sides[a].fighter = step(self.sides[a].fighter, n, key == KeyCode::ArrowRight);
                self.load_fighter(a, true);
            }
            KeyCode::ArrowUp | KeyCode::ArrowDown => {
                let clips = self.scene.fighters[a].as_ref().map_or(0, |f| f.body_clips().len());
                if clips > 0 {
                    self.sides[a].clip = step(self.sides[a].clip, clips, key == KeyCode::ArrowDown);
                    self.sides[a].t = 0.0;
                }
            }
            KeyCode::Space => self.paused = !self.paused,
            KeyCode::KeyB => {
                self.sides[a].beast = !self.sides[a].beast;
                // the same move in the other form: the beast clips are the human ones + 200
                let name = self.scene.fighters[a].as_ref().and_then(|f| f.body_clips().get(self.sides[a].clip).map(|s| s.to_string()));
                self.load_fighter(a, false);
                if let (Some(name), Some(f)) = (name, &self.scene.fighters[a]) {
                    let other = counterpart(&name, self.sides[a].beast);
                    if let Some(k) = other.and_then(|o| f.body_clips().iter().position(|c| c.starts_with(&o))) {
                        self.sides[a].clip = k;
                    }
                }
            }
            KeyCode::KeyC => {
                let cs = self.fighter(a).costumes();
                if !cs.is_empty() {
                    let k = cs.iter().position(|&c| c == self.sides[a].costume).unwrap_or(0);
                    self.sides[a].costume = cs[(k + 1) % cs.len()];
                    self.load_fighter(a, false);
                }
            }
            KeyCode::KeyQ | KeyCode::KeyE => {
                self.stage = step(self.stage, self.cfg.data.stages.len(), key == KeyCode::KeyE);
                self.load_stage();
            }
            KeyCode::KeyM => {
                self.music = !self.music;
                self.play_music();
            }
            KeyCode::KeyH => self.help = !self.help,
            KeyCode::KeyR => self.cam = Camera::default(),
            _ => {}
        }
    }

    /// 1/60 s with what the players did.
    pub(super) fn tick(&mut self, d: &kumite_sdk::Devices) {
        for e in &d.events {
            self.event(e);
        }
        if self.mode == Mode::View {
            if !self.paused {
                self.stage_t += 1.0 / 60.0;
                for s in &mut self.sides {
                    s.t += 1.0 / 60.0;
                }
            }
            return;
        }
        let held = input::pads(d);
        for (tap, now) in self.taps.iter_mut().zip(input::pressed(d)) {
            *tap |= now;
        }
        let Some((m, _)) = self.front.as_mut() else { return };
        if !self.clock.tick(m.frame_rate()) {
            return;
        }
        m.front_frame();
        let taps = std::mem::take(&mut self.taps);
        let pads: [u16; 4] = std::array::from_fn(|k| held[k] | taps[k]);
        let scripted = crate::fight::br3::menu::pad_script_at(&self.pad_script, self.front_frame);
        let versus = m.ram.r16(crate::fight::br3::ram_map::GAME_MODE) == 3;
        let keys = self.keys.sample(versus);
        // pads 3 and 4: the third and fourth gamepads (the 4-fighter modes' players), there while a gamepad has that player
        let port = |k: usize| d.pads[k].map(|_| pads[k]);
        m.pads_update([Some(keys[0] | pads[0] | scripted), Some(keys[1] | pads[1]), port(2), port(3)]);
        self.front_frame += 1;
        // the frame's sound commands to the driver (the music too unless it is off: M, OKB_MUTE)
        let music = self.music;
        let cmds = m.sound_cmds.drain(..).filter(|c| music || !matches!(c, crate::fight::br3::sound::SoundCmd::Music { .. }));
        self.snd.apply(&mut self.audio, cmds);
    }

    fn event(&mut self, e: &kumite_sdk::Event) {
        use kumite_sdk::Event;
        if let Some((k, down, repeat)) = input::key(e) {
            if !repeat {
                if self.mode == Mode::Front {
                    self.keys.update(k, down);
                }
                if down {
                    self.key(k);
                }
            }
            return;
        }
        match *e {
            Event::Blurred => {
                self.keys = FrontKeys::default();
                self.drag = None;
            }
            Event::Pointer([x, y]) => {
                if let Some([x0, y0]) = self.drag {
                    self.cam.yaw -= (x - x0) * 0.008;
                    self.cam.pitch = (self.cam.pitch + (y - y0) * 0.006).clamp(-0.3, 1.4);
                    self.drag = Some([x, y]);
                }
            }
            Event::PointerButton { at, right: false, down } => self.drag = down.then_some(at),
            Event::PointerGone => self.drag = None,
            // (the engine turns wheel lines into points: 40 each)
            Event::Wheel([_, y]) => self.cam.dist = (self.cam.dist * (1.0 - y / 40.0 * 0.08)).clamp(1.2, 40.0),
            _ => {}
        }
    }

    pub(super) fn draw(&mut self, size: [u32; 2]) {
        self.renderer.resize(size[0], size[1]);
        let r = &mut self.renderer;
        let (w, h) = (r.size()[0] as f32, r.size()[1] as f32);
        let px = (h / 360.0).round().clamp(1.0, 4.0);
        let mut rects = Vec::new();
        match self.mode {
            Mode::Front => {
                let Some((m, view)) = self.front.as_mut() else { return };
                view.draw(r, m, &rects);
            }
            Mode::View => {
                let clips: Vec<Option<String>> = (0..2).map(|k| self.scene.fighters[k].as_ref().and_then(|f| f.body_clips().get(self.sides[k].clip).map(|s| s.to_string()))).collect();
                for k in 0..2 {
                    let f = &self.cfg.data.fighters[self.sides[k].fighter];
                    let form = if self.sides[k].beast { "BEAST" } else { "HUMAN" };
                    let line1 = format!("{}{} {}", if self.active == k { "> " } else { "  " }, if k == 0 { "P1" } else { "P2" }, f.label().to_uppercase());
                    let line2 = format!("   {form}  COSTUME {}", self.sides[k].costume + 1);
                    let line3 = format!("   {}", clips[k].as_deref().unwrap_or("-"));
                    let x = if k == 0 { 8.0 * px } else { w - 8.0 * px - br3_scene::text_width(&line1, px).max(br3_scene::text_width(&line3, px)).max(br3_scene::text_width(&line2, px)) };
                    for (i, l) in [line1, line2, line3].iter().enumerate() {
                        let c = if self.active == k { [1.0, 1.0, 1.0, 1.0] } else { [0.75, 0.75, 0.75, 1.0] };
                        br3_scene::text(&mut rects, l, x, 8.0 * px + i as f32 * 12.0 * px, px, c);
                    }
                }
                let st = self.cfg.data.stages[self.stage].label().to_uppercase();
                br3_scene::text(&mut rects, &st, (w - br3_scene::text_width(&st, px)) / 2.0, 8.0 * px, px, [1.0, 0.85, 0.5, 1.0]);
                if self.paused {
                    br3_scene::text(&mut rects, "PAUSED", (w - br3_scene::text_width("PAUSED", px * 2.0)) / 2.0, h * 0.4, px * 2.0, [1.0; 4]);
                }
                if self.help {
                    let lines = ["TAB SIDE  LEFT/RIGHT FIGHTER  UP/DOWN MOVE  B BEAST  C COSTUME", "Q/E STAGE  SPACE PAUSE  M MUSIC  MOUSE CAMERA  R RESET  H HELP"];
                    for (i, l) in lines.iter().enumerate() {
                        br3_scene::text(&mut rects, l, 8.0 * px, h - (26.0 - i as f32 * 12.0) * px, px, [0.8, 0.8, 0.8, 0.9]);
                    }
                }
                if let Some(e) = &self.error {
                    br3_scene::text(&mut rects, e, 8.0 * px, h - 40.0 * px, px, [1.0, 0.5, 0.4, 1.0]);
                }
                let poses = [0, 1].map(|k| FighterPose { clip: clips[k].as_deref(), t: self.sides[k].t });
                self.scene.draw(r, &self.cam, self.stage_t, poses, &rects);
            }
        }
    }
}

/// The same move's clip in the other form: "motNNN" ↔ "mot(NNN ± 200)" (the converter's names; beast versions are
/// 200 above), as a name prefix.
fn counterpart(name: &str, beast: bool) -> Option<String> {
    let n: u32 = name.strip_prefix("mot")?.get(..3)?.parse().ok()?;
    let m = if beast { n + 200 } else { n.checked_sub(200)? };
    Some(format!("mot{m:03}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_fight_ids_are_bounded_and_never_shift_positions() {
        for args in ["", "0,0,0", "15,999,10,256,3"] {
            let c = super::fight_choice(args);
            assert_eq!((c.fighters, c.stage), ([(12, 0), (1, 0)], 1));
        }
        let c = super::fight_choice(",14, 9,2,1");
        assert_eq!((c.fighters, c.stage), ([(12, 2), (14, 1)], 9));
    }

    #[test]
    fn the_front_end_runs_at_the_discs_rate() {
        for hz in [50, 60] {
            let mut clock = FrontClock::default();
            assert_eq!((0..600).filter(|_| clock.tick(hz)).count(), hz as usize * 10);
        }
    }

    #[test]
    fn between_tick_taps_reach_each_pad_once() {
        use crate::fight::br3::menu::button::{CROSS, LEFT, START};
        let mut keys = FrontKeys::default();
        for key in [KeyCode::KeyK, KeyCode::NumpadEnter] {
            keys.update(key, true);
            keys.update(key, false);
        }
        keys.update(KeyCode::ArrowLeft, true);
        assert_eq!(keys.sample(true), [CROSS, START | LEFT]);
        assert_eq!(keys.sample(true), [0, LEFT]);
        assert_eq!(keys.sample(false), [LEFT, LEFT]);
        keys.update(KeyCode::ArrowLeft, false);
        assert_eq!(keys.sample(true), [0; 2]);
    }

    #[test]
    fn beast_counterparts() {
        assert_eq!(counterpart("mot000 stand", true).as_deref(), Some("mot200"));
        assert_eq!(counterpart("mot217 stand to crouch (beast)", false).as_deref(), Some("mot017"));
        assert_eq!(counterpart("mot017", false), None);
        assert_eq!(counterpart("ambient:0500:000", true), None);
    }
}
