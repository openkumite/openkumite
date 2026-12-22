//! The game as a pak: started, told what the players do, stepped and drawn by the engine.
use super::*;
use crate::picker::{Menu, Next};
use kumite_sdk::{Event, Touch};
use kumite_settings::KeyCode;
use tekken_pak::gamepad::Gamepads;

/// Tekken 3's EMBU performed by Virtua Fighter 4's cast.
struct Cast(vf4_pak::front::embu::Show);
impl tekken_pak::Guests for Cast {
    fn upload(&mut self, r: &Renderer) {
        self.0.upload(r);
    }
    fn step(&mut self, scene: &kumite_game::tekken::embu::EmbuScene) {
        self.0.step(scene);
    }
    fn draw(&self, r: &Renderer) -> Vec<&SkinnedModel> {
        self.0.draw(r)
    }
}

struct Crossfight {
    /// `--vf4-embu`: the show alone.
    show: Option<Box<tekken_pak::shell::Tekken>>,
    root: PathBuf,
    args: Vec<String>,
    /// The choice of a match. None: the command line made it.
    menu: Option<Menu>,
    run: Option<Runtime>,
    /// Why the last match did not go on.
    message: Option<String>,
    screen: kumite_sdk::egui::Screen,
    pads: Gamepads,
    keys: HashSet<KeyCode>,
    /// Whether the choice of a match, all of it buttons, has the fingers.
    touch_menu: bool,
    /// The ticks so far.
    ticks: u32,
    /// `--report [TICK]`: when to tell how the match stands (0: at the first picture, a run without a window's last).
    report: Option<u32>,
}

/// A path as the pak names it: a pak has no `..`.
fn plain(path: &Path) -> Option<String> {
    let mut at: Vec<&str> = Vec::new();
    for part in path.components() {
        match part {
            std::path::Component::Normal(p) => at.push(p.to_str()?),
            std::path::Component::ParentDir => drop(at.pop()?),
            _ => {}
        }
    }
    Some(at.join("/"))
}

#[test]
fn a_path_up_and_down_is_the_paks_name() {
    assert_eq!(plain(Path::new("assets/packs/doa2/assets/../manifest.json")).as_deref(), Some("assets/packs/doa2/manifest.json"));
    assert_eq!(plain(Path::new("../assets")), None);
}

/// The game's log lines, in the engine's log.
struct Log;
impl log::Log for Log {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            kumite_sdk::log(&if r.level() == log::Level::Info { r.args().to_string() } else { format!("{}: {}", r.level(), r.args()) });
        }
    }
    fn flush(&self) {}
}

impl kumite_sdk::Game for Crossfight {
    fn new() -> Self {
        if log::set_logger(&Log).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
        }
        kumite_sdk::log_panics();
        kumite_fs::set_source(|path| kumite_sdk::file(&plain(path)?), |path| kumite_sdk::file_size(&plain(path)?));
        let (root, args) = (PathBuf::from("assets"), kumite_sdk::args());
        let show = args.iter().any(|a| a == "--vf4-embu").then(|| {
            let cast = |scene: &_| -> Result<Box<dyn tekken_pak::Guests>> { Ok(Box::new(Cast(vf4_pak::front::embu::Show::load(scene, &root.join("packs/vf4/assets"))?))) };
            Box::new(tekken_pak::shell::Tekken::show(&args, cast))
        });
        let report = args.iter().any(|a| a == "--report").then(|| number(&args, "--report", 0).unwrap_or(0));
        let direct = ["--player", "--opponent"].iter().any(|a| args.iter().any(|b| a == b));
        let menu = (!direct && show.is_none()).then(|| selector::menu(&root));
        let mut game = Self { show, root, args, menu, run: None, message: None, screen: Default::default(), pads: Gamepads::new(), keys: HashSet::new(), touch_menu: false, ticks: 0, report };
        if direct {
            let args = game.args.clone();
            game.start(&args);
        }
        game
    }

    fn tick(&mut self, input: &kumite_sdk::Input) {
        if let Some(show) = &mut self.show {
            return show.tick(input);
        }
        let choosing = self.run.is_none() && self.menu.is_some();
        if self.touch_menu != choosing {
            self.touch_menu = choosing;
            kumite_sdk::touch_menu(choosing);
        }
        let devices = kumite_sdk::devices();
        let mut pressed = Vec::new();
        let mut events = devices.events.into_iter().peekable();
        while let Some(e) = events.next() {
            match e {
                Event::Button { player, button } => pressed.push((player, button)),
                Event::Key { key, down, repeat } => {
                    let text = match events.peek() {
                        Some(Event::Text(t)) => Some(t.clone()),
                        _ => None,
                    };
                    if let Some(code) = kumite_settings::key_numbered(key) {
                        self.key(code, down, repeat, text.as_deref());
                    }
                }
                Event::Finger { id, at, touch } => self.point(Some(id), Some(at), touch),
                Event::Pointer(at) => self.point(None, Some(at), Touch::Move),
                Event::PointerButton { at, right: false, down } => self.point(None, Some(at), if down { Touch::Down } else { Touch::Up }),
                Event::PointerGone => self.point(None, None, Touch::Gone),
                Event::Blurred => {
                    self.keys.clear();
                    if let Some(r) = &mut self.run {
                        r.pause(true);
                    }
                }
                _ => {}
            }
        }
        self.pads.take(devices.pads, pressed);
        if self.run.is_some() {
            if let Err(e) = self.play() {
                self.leave(Some(e));
            }
        } else if let Some(m) = &mut self.menu {
            m.tick(&mut self.pads);
        }
        self.ticks += 1;
    }

    fn draw(&mut self, size: [f32; 2]) {
        if let Some(show) = &mut self.show {
            return show.draw(size);
        }
        if let Some(r) = &mut self.run {
            let drawn = r.draw(&mut self.screen, size);
            if self.report.is_some_and(|n| n <= self.ticks) {
                self.report = None;
                log::info!("crossover result: {}", r.report());
            }
            if let Err(e) = drawn {
                self.leave(Some(e));
            }
            return;
        }
        let Some(menu) = &mut self.menu else { return };
        let mut next = None;
        self.screen.run(size, |ctx| {
            // (egui may ask twice: the first answer is the player's)
            let now = menu.frame(ctx, self.message.as_deref());
            next = next.take().or(now);
        });
        match next {
            Some(Next::Leave) => kumite_sdk::exit(""),
            Some(Next::Fight(mut args)) => {
                menu.close();
                // what holds for every match: `--rounds`, `--round-time`, `--mute`...
                args.extend(self.args.iter().cloned());
                self.start(&args);
            }
            None => {
                if let Err(e) = menu.backdrop(&mut Renderer { size }) {
                    log::warn!("{e:#}");
                }
            }
        }
    }
}

impl Crossfight {
    fn start(&mut self, args: &[String]) {
        self.message = None;
        self.keys.clear();
        match Runtime::load(&self.root, args, Renderer { size: [1.; 2] }, &self.screen.ctx) {
            Ok(r) => self.run = Some(r),
            Err(e) => self.leave(Some(e)),
        }
    }

    /// Back to the choice, or out of a game the command line started.
    fn leave(&mut self, why: Option<anyhow::Error>) {
        self.run = None;
        kumite_sdk::duck(false);
        kumite_sdk::music_file(None);
        self.message = why.map(|e| format!("{e:#}"));
        if let Some(m) = &self.message {
            log::error!("crossover: {m}");
        }
        if self.menu.is_none() {
            kumite_sdk::exit(self.message.as_deref().unwrap_or_default());
        }
    }

    fn point(&mut self, finger: Option<u64>, at: Option<[f32; 2]>, touch: Touch) {
        if self.run.is_none()
            && let Some(m) = &mut self.menu
        {
            m.pointer(finger, at.map(Into::into), touch);
        }
    }

    fn key(&mut self, code: KeyCode, down: bool, repeat: bool, text: Option<&str>) {
        let Some(r) = &mut self.run else {
            if let Some(m) = self.menu.as_mut().filter(|_| down) {
                m.key(code, repeat, text);
            }
            return;
        };
        if !down {
            self.keys.remove(&code);
            return;
        }
        self.keys.insert(code);
        if repeat {
            return;
        }
        match code {
            KeyCode::Escape | KeyCode::BrowserBack => self.leave(None),
            KeyCode::Space => r.pause(!r.paused),
            KeyCode::Enter | KeyCode::NumpadEnter => {
                r.request_skip();
            }
            _ => {}
        }
    }

    /// A tick of the match.
    fn play(&mut self) -> Result<()> {
        use kumite_settings::Key;
        for (_, _, key) in self.pads.poll() {
            let Some(r) = &mut self.run else { return Ok(()) };
            match key {
                Some(Key::Back) => {
                    self.leave(None);
                    return Ok(());
                }
                Some(Key::Start) if !r.request_skip() && r.net.is_none() => {
                    if r.game.phase == CrossPhase::Over {
                        r.restart();
                        if let Some(stage) = &mut r.doa_stage {
                            stage.restart();
                        }
                        r.input_frame = 0;
                        r.pause(false);
                    } else {
                        r.pause(!r.paused);
                    }
                }
                _ => {}
            }
        }
        let Some(run) = &mut self.run else { return Ok(()) };
        let on = |k| self.keys.contains(&k);
        let keys: [Pad; MAX] = std::array::from_fn(|i| {
            if i >= 2 {
                return Pad::default();
            }
            use KeyCode::*;
            let [up, down, left, right, b1, b2, b3, b4] = if i == 0 { [KeyW, KeyS, KeyA, KeyD, KeyU, KeyI, KeyO, KeyP] } else { [ArrowUp, ArrowDown, ArrowLeft, ArrowRight, KeyJ, KeyK, KeyL, KeyH] };
            let fourth = if run.game.fighters[i].title() == Title::Br3 { 6 } else { 8 };
            Pad {
                up: on(up),
                down: on(down),
                left: on(left),
                right: on(right),
                buttons: u8::from(on(b1)) | u8::from(on(b2)) << 1 | u8::from(on(b3)) << 2 | if on(b4) { fourth } else { 0 },
                ..Default::default()
            }
        });
        let controllers = self.pads.frame_pads();
        let first = if run.party.is_some() { 0 } else { run.net.as_ref().filter(|net| net.peer).map_or(usize::from(run.ai[0] && !run.ai[1] && controllers[1].is_none()), network::Network::local) };
        let pads = std::array::from_fn(|i| {
            if i >= 2 + run.guests.len() {
                return Pad::default();
            }
            let mut pad = controllers[i ^ first].unwrap_or_default();
            if run.party.as_ref().map_or_else(|| run.game.fighters[i].title(), |p| p.fighter(&run.game, i).title()) == Title::Br3 && pad.buttons & 8 != 0 {
                pad.buttons = pad.buttons & !8 | 6;
            }
            kumite_settings::controls::merge(keys[i], pad)
        });
        run.step_all(pads)?;
        // the final KO, its replay and result are over: the choice comes back (a match of the command line waits for START)
        if self.menu.is_some() && run.game.phase == CrossPhase::Over {
            self.leave(None);
        }
        Ok(())
    }
}

#[cfg(target_os = "wasi")]
kumite_sdk::game!(Crossfight);
