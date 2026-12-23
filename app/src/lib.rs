//! OpenKumite's engine: the launcher, the game data's conversion, and the window, picture, sound, controls and network
//! that a game pak plays with. A game's own rules, menus and pictures are in its pak (games/).

#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(target_os = "android", allow(dead_code))]
mod assetdir;
#[cfg(not(target_os = "android"))]
mod datascreen;
#[cfg(not(target_arch = "wasm32"))]
mod dataui;
mod debug;
mod files;
mod gamedata;
pub mod games;
mod input;
mod packages;
#[cfg(not(target_arch = "wasm32"))]
mod paks;
#[cfg(target_os = "macos")]
mod rumble_mac;
mod save;
mod subtract;
// (its layout's tests run everywhere)
#[cfg(any(target_os = "android", test))]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod touchpad;
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
mod video;
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
mod video_export;
#[cfg(target_os = "macos")]
mod video_mac;

use anyhow::Result;
use input::gamepad;
use kumite_settings::{controls, graphics};
use std::path::Path;
#[cfg(target_arch = "wasm32")]
use winit::event_loop::EventLoop;

fn unix_time() -> u64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Save a captured frame as `openkumite_screenshots/shot_<time>_<n>.png`.
fn save_screenshot(img: &kumite_render::Image) -> Result<std::path::PathBuf> {
    let dir = Path::new("openkumite_screenshots");
    std::fs::create_dir_all(dir)?;
    let mut n = 0;
    let path = loop {
        let p = dir.join(format!("shot_{}_{n}.png", unix_time()));
        if !p.exists() {
            break p;
        }
        n += 1;
    };
    write_png(&path, img)?;
    Ok(path)
}

fn write_png(path: &Path, img: &kumite_render::Image) -> Result<()> {
    let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path)?), img.width, img.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&img.rgba)?;
    Ok(())
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn main() -> Result<()> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,wgpu=warn,naga=warn,webrtc=error,webrtc_ice=error,webrtc_mdns=error,webrtc_sctp=error,webrtc_dtls=error,matchbox_socket=warn"),
    )
    .init();
    let args: Vec<String> = std::env::args().collect();
    // (--help needs no assets)
    let help = args.iter().skip(1).any(|a| a == "--help" || a == "-h");
    if help {
        print!("{HELP}");
        return Ok(());
    }
    let env = |k: &str| std::env::var_os(k);
    #[cfg(not(target_os = "android"))]
    if let Some(path) = args.get(1).map(Path::new).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pak"))) {
        let pak = games::pak::open(path)?;
        if args.iter().any(|s| matches!(s.as_str(), "--frames" | "--shot" | "--export-video")) {
            return games::pak::headless(pak, &args);
        }
        let data = assetdir::find(&args, &env, std::env::current_exe().ok().as_deref(), std::env::consts::OS)?;
        let session = games::open(pak, &args, None)?;
        return datascreen::Root::game(data, args, session).run();
    }
    let root = assetdir::find(&args, &env, std::env::current_exe().ok().as_deref(), std::env::consts::OS)?;
    let headless = args.iter().any(|a| matches!(a.as_str(), "--frames" | "--shot" | "--export-video"));
    let main = save::main_game().map(|id| paks::path(&root, &id)).filter(|p| p.is_file());
    match main {
        Some(pak) if headless => games::pak::headless(games::pak::open(&pak)?, &args),
        Some(pak) if !args.iter().any(|a| a == "--game-data") => {
            let session = games::open(games::pak::open(&pak)?, &args, None)?;
            datascreen::Root::game(root, args, session).run()
        }
        None if headless => anyhow::bail!("no main game in {}: start OpenKumite to add one, or give a game pak first", root.display()),
        _ => datascreen::Root::data(root, args).run(),
    }
}

/// `--help`: the command line.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
const HELP: &str = "\
OpenKumite, a 3D fighting game engine that plays game paks. Usage: openkumite [OPTIONS]
       openkumite GAME.pak [OPTIONS]    play this pak
Without a pak it plays the main game, or opens its Game data screen, which makes paks of your own copies of games. They
are kept in the folder `paks` of the first of: --assets DIR; OPENKUMITE_ASSETS; assets/ next to the executable; macOS:
the .app's Contents/Resources/assets, ~/Library/Application Support/OpenKumite/assets; Windows:
%APPDATA%\\OpenKumite\\assets; Linux: $XDG_DATA_HOME/openkumite/assets (~/.local/share), then $XDG_DATA_DIRS'
(/usr/local/share, /usr/share). Settings and records are kept in the system's folder for application data (macOS:
~/Library/Application Support/OpenKumite; Windows: %APPDATA%\\OpenKumite; Linux: ~/.local/share/openkumite;
OPENKUMITE_SAVE_DIR overrides it). Graphics options given here apply over the saved ones for this run. Every other
option goes to the game: its pak builder says which it has.

  --assets DIR                 the folder the paks are kept in
  --game-data                  open the Game data screen (add or remove games) first
  -h, --help                   this help

Graphics (also F7 in any game):
  --fullscreen                 full screen at --resolution (the monitor's video mode)
  --borderless                 a window covering the screen
  --windowed                   a window
  --resolution WxH             the window's size or the full-screen mode (only what the screen can show)
  --render-scale S             the 3D scene's resolution over the window's: 0.25..2 (or 150%)
  --vsync on|off
  --textures sharp|smooth|filtered
                               the original's nearest texels, linear, or mipmapped (trilinear, anisotropic)
  --look original|enhanced     the original's picture, or OpenKumite's improvements (the rows below)
  --aa off|2x|4x               anti-aliasing
  --graphics recommended|default
                               start from the settings chosen for the screen and the GPU, or the defaults
  --stats                      video statistics (FPS, frame times, resolutions, GPU); F10 in the game

Headless (no window; the save is not written, but with --keep-saves):
  --shot FILE.png              render to a PNG and quit
  --frames N                   ... after N frames
  --pads BUTTONS,...           ... a second of each of the buttons (their bits) for player 1
  --size WxH                   ... of this size (default 640x480)
  --video FILE.mp4             ... and a video of it
  --export-video ID --out FILE.mp4
                               a replay's video

In a browser the options go in the page's query: http://127.0.0.1:8770/?--stats

";

/// In a browser: the page keeps the paks (gamedata/web.rs); its query string gives the options
/// (`?--debug&--arcade&10`).
#[cfg(target_arch = "wasm32")]
pub fn main() {
    console_error_panic_hook::set_once();
    let _ = console_log::init_with_level(log::Level::Info);
    let query = web_sys::window().and_then(|w| w.location().search().ok()).unwrap_or_default();
    let mut args = vec!["openkumite".to_string()];
    args.extend(query.trim_start_matches('?').split('&').filter(|a| !a.is_empty()).map(|a| a.replace("%20", " ")));
    use winit::platform::web::EventLoopExtWebSys;
    let started = (|| {
        let game = gamedata::web::main_pak().map(|pak| games::open(pak?, &args, None));
        let root = match game.transpose().map_err(|e| log::error!("the main game: {e:#}")) {
            Ok(Some(session)) => datascreen::Root::game("assets".into(), args.clone(), session),
            _ => datascreen::Root::data("assets".into(), args.clone()),
        };
        EventLoop::new()?.spawn_app(root);
        anyhow::Ok(())
    })();
    if let Err(e) = started {
        log::error!("{e:#}");
        page_error(&format!("The game did not start: {e:#}"));
    }
}

/// In a browser: a failure the game cannot go on from, shown on the page (`#error`, web/index.html), not only in the
/// console (else the page stays black).
#[cfg(target_arch = "wasm32")]
fn page_error(message: &str) {
    if let Some(e) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("error")) {
        e.set_text_content(Some(&format!("{}{message}\n", e.text_content().unwrap_or_default())));
    }
}
