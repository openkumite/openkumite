//! The pak's entry: which of the three games it is, 60 ticks a second, the sound and the picture.
use super::br3::{self, Br3App, Br3Config};
use super::App;
use crate::assets::{br3::check_dir, manifest::br1_install_id, Assets};
use kumite_sdk::{TouchButton, TouchPlace};
use kumite_settings::controls::PadButton;
use std::path::Path;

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

enum Runtime {
    /// The two PS1 games.
    Ps1(Box<App>),
    Ps2(Box<Br3App>),
}

pub struct BloodyRoar {
    game: Option<Runtime>,
    /// The sound of the last tick, for the engine at the next one.
    samples: Vec<f32>,
}

/// `OKB_X=Y` among the arguments: the debug hooks, which the game reads as its environment (`base::env`).
#[allow(unsafe_code)]
fn switches(args: &[String]) {
    for (name, value) in args.iter().filter(|a| a.starts_with(crate::base::env::PREFIX)).filter_map(|a| a.split_once('=')) {
        // SAFETY: the game's start; a pak has one thread
        unsafe { std::env::set_var(name, value) };
    }
}

fn start(id: &str, args: &[String], rate: f64) -> Result<Runtime, String> {
    let root = Path::new("assets");
    let locked = !kumite_sdk::preferences().unlock_all || args.iter().any(|a| a == "--locked");
    if id == "br3" {
        let (verdict, data) = check_dir(root);
        let data = data.ok_or_else(|| verdict.note())?;
        if ![data.program, "game/image00/ISSHIKI/TITLE/TITLE.SEQ"].iter().all(|f| kumite_fs::exists(&root.join(f))) {
            return Err("Convert the original Bloody Roar 3 disc again to play.".into());
        }
        return Ok(Runtime::Ps2(Box::new(br3::create(Br3Config { data_dir: root.into(), data, locked }, rate))));
    }
    let assets = Assets::new(root);
    let br1 = id == "br1";
    if br1 && br1_install_id(&assets).is_none() {
        return Err("This pak has no Bloody Roar data: write it again".into());
    }
    let at = args.iter().position(|a| a == "--fight");
    let fight = at.and_then(|i| args.get(i + 1..i + 4)).map(|f| (f[0].to_uppercase(), f[1].to_uppercase(), f[2].to_uppercase()));
    let mut app = Box::new(App::new(assets, br1, locked && !br1, args.iter().any(|a| a == "--debug"), rate, fight));
    app.start_up();
    app.replay_asked = args.iter().position(|a| a == "--replay").and_then(|i| args.get(i + 1)).cloned();
    Ok(Runtime::Ps1(app))
}

impl kumite_sdk::Game for BloodyRoar {
    fn new() -> Self {
        if log::set_logger(&Log).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
        }
        kumite_sdk::log_panics();
        kumite_fs::set_source(|path| kumite_sdk::file(path.to_str()?), |path| kumite_sdk::file_size(path.to_str()?));
        crate::platform::clock::set_source(|| kumite_sdk::now() as f64, kumite_sdk::random);
        let args = kumite_sdk::args();
        switches(&args);
        // (the guards are on the shoulder buttons)
        kumite_sdk::touch_pad(
            [(TouchPlace::TopLeft, "L1", PadButton::L1), (TouchPlace::BottomRight, "R1", PadButton::R1)]
                .map(|(place, label, b)| TouchButton { place, label: label.into(), buttons: 1 << b as u16 })
                .into(),
        );
        let rate = f64::from(kumite_sdk::stream(&[]).rate);
        let game = start(&kumite_sdk::id(), &args, rate).map_err(|e| kumite_sdk::exit(&e)).ok();
        Self { game, samples: Vec::new() }
    }

    fn tick(&mut self, _: &kumite_sdk::Input) {
        let Some(game) = &mut self.game else { return };
        let devices = kumite_sdk::devices();
        let audio = match game {
            Runtime::Ps1(app) => {
                app.tick(&devices);
                if app.exit_req {
                    app.net_close();
                    kumite_sdk::exit("");
                }
                &app.audio
            }
            Runtime::Ps2(app) => {
                app.tick(&devices);
                &app.audio
            }
        };
        let wanted = kumite_sdk::stream(&self.samples).wanted;
        self.samples = audio.render_offline(wanted as usize);
    }

    fn draw(&mut self, size: [f32; 2]) {
        let scale = kumite_sdk::scale();
        let [w, h] = size.map(|v| ((v * scale).round() as u32).max(1));
        match &mut self.game {
            Some(Runtime::Ps1(app)) => {
                app.renderer.resize(w, h);
                app.draw();
            }
            Some(Runtime::Ps2(app)) => app.draw([w, h]),
            None => {}
        }
    }
}

// (the engine also links this crate, for Cross-fight: only a pak exports the game)
#[cfg(target_os = "wasi")]
kumite_sdk::game!(BloodyRoar);
