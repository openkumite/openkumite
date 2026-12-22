//! OpenKumite's engine: the launcher, the game data's conversion, and the window, picture, sound, controls and network
//! that a game pak plays with. A game's own rules, menus and pictures are in its pak (games/).

/// Tests: the converted assets, from OPENKUMITE_ASSETS (default: the repository's assets/).
#[cfg(test)]
fn test_assets() -> std::path::PathBuf {
    std::env::var_os("OPENKUMITE_ASSETS").map_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets"), Into::into)
}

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
#[cfg(not(target_arch = "wasm32"))]
mod packs;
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
        if args.iter().any(|s| matches!(s.as_str(), "--frames" | "--shot")) {
            return games::pak::headless(pak, &args);
        }
        let data = env("OPENKUMITE_ASSETS").map(std::path::PathBuf::from).or_else(|| assetdir::user_place(&env, std::env::consts::OS)).unwrap_or_default();
        let session = games::open(pak, &args, None)?;
        return datascreen::Root::game(data, args, session).run();
    }
    #[cfg(not(target_os = "android"))]
    if let Some([_, id, dir]) = args.windows(3).find(|a| a[0] == "--installed") {
        return games::pak::headless(games::pak::File::installed_id(id, Path::new(dir))?, &args);
    }
    if let Some(dir) = args.windows(2).find(|pair| pair[0] == "--sc2").map(|pair| std::path::PathBuf::from(&pair[1])) {
        if args.iter().any(|s| matches!(s.as_str(), "--frames" | "--shot")) {
            return games::pak::headless(games::pak::File::installed(kumite_catalog::Game::Sc2, dir)?, &args);
        }
        let data = env("OPENKUMITE_ASSETS").map(std::path::PathBuf::from).or_else(|| assetdir::user_place(&env, std::env::consts::OS)).unwrap_or_else(|| dir.clone());
        return run(kumite_catalog::Game::Sc2, data, dir, args);
    }
    if let Some(dir) = args.windows(2).find(|pair| pair[0] == "--tobal2").map(|pair| std::path::PathBuf::from(&pair[1])) {
        if args.iter().any(|s| matches!(s.as_str(), "--frames" | "--shot")) {
            return games::pak::headless(games::pak::File::installed(kumite_catalog::Game::Tobal2, dir)?, &args);
        }
        let data = env("OPENKUMITE_ASSETS").map(std::path::PathBuf::from).or_else(|| assetdir::user_place(&env, std::env::consts::OS)).unwrap_or_else(|| dir.clone());
        return run(kumite_catalog::Game::Tobal2, data, dir, args);
    }
    let found = assetdir::find(&args, &env, std::env::current_exe().ok().as_deref(), std::env::consts::OS);
    // a command line that does its work and ends (a screenshot, a video, a scripted run) takes the game data as it is;
    // otherwise the Game data screen converts it when there is none (in the per-user place, unless a folder was given),
    // or the packs need installing (Tekken Tag Tournament's extras too, when it is the main game)
    let batch = ["--shot", "--export-video", "--quit-after", "--record-reads", "--hash-log"].iter().any(|f| args.iter().any(|a| a == f));
    let given = args.iter().any(|a| a == "--assets") || env("OPENKUMITE_ASSETS").is_some_and(|v| !v.is_empty());
    let root = match found {
        Ok(root) => root,
        Err(e) if batch || given => return Err(e),
        Err(e) => assetdir::user_place(&env, std::env::consts::OS).ok_or(e)?,
    };
    #[cfg(not(target_os = "android"))]
    if args.windows(2).any(|a| a == ["--mode", "crossover"]) || args.iter().any(|a| a == "--cross-fight-menu" || a == "--vf4-embu") {
        let cross = games::pak::File::cross_fight(root.clone())?;
        if args.iter().any(|s| matches!(s.as_str(), "--frames" | "--shot" | "--export-video")) {
            return games::pak::headless(cross, &args);
        }
        let session = games::open(cross, &args, None)?;
        return datascreen::Root::game(root, args, session).run();
    }
    let state = packs::activate(&root);
    if state.game == packs::Game::T3 && !state.inventory.installed {
        log::warn!("the packs in {} are not installed: Tekken 3 alone", root.display());
    }
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    if !batch && (!state.ready() || args.iter().any(|a| a == "--game-data")) {
        return datascreen::Root::data(root, args).run();
    }
    let game_root = packs::game_root(&root, state.game);
    if args.iter().any(|s| matches!(s.as_str(), "--frames" | "--shot" | "--export-video")) {
        return games::pak::headless(games::pak::File::installed(state.game, game_root)?, &args);
    }
    anyhow::ensure!(game_root.is_dir(), "{} data is incomplete. Missing directory {}", state.game.part().name(), game_root.display());
    run(state.game, root, game_root, args)
}

/// `--help`: the command line.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
const HELP: &str = "\
OpenKumite, a 3D fighting game engine that plays the data converted from your own game discs. Usage: openkumite [OPTIONS]
       openkumite GAME.pak    play a game pak
The game data (converted in the game from your own copies: its Game data screen) comes from the first of: --assets DIR;
OPENKUMITE_ASSETS; assets/ next to
the executable; macOS: the .app's Contents/Resources/assets, ~/Library/Application Support/OpenKumite/assets;
Windows: %APPDATA%\\OpenKumite\\assets; Linux: $XDG_DATA_HOME/openkumite/assets (~/.local/share), then
$XDG_DATA_DIRS' (/usr/local/share, /usr/share); the repository's assets/. Settings and records are kept in
openkumite_save.json in the system's folder for application data (macOS: ~/Library/Application Support/OpenKumite;
Windows: %APPDATA%\\OpenKumite; Linux: ~/.local/share/openkumite; OPENKUMITE_SAVE_DIR overrides it);
graphics options given here apply over the saved ones for this run.

  --assets DIR                 the converted assets' folder

Graphics (also OPTION > GRAPHICS):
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
  --hud wide|4:3               widescreen (the default: the 3D and the HUD across the window), or the original's
                               4:3 picture's HUD (Tekken 4: its picture too, the sides barred)
  --shadows original|soft      Tekken Tag's shadows as the PS2's, or finer with soft edges
  --glow on|off                the added lights (sparks, flames, lamps) glow
  --motion original|smooth     the fighters and the camera drawn between the 60 Hz steps (a faster display)
  --stages arcade|ps           the arcade game's stages (where the Game data has them), or the PlayStation game's
  --graphics recommended|default
                               start from the settings chosen for the screen and the GPU, or the defaults
  --stats                      video statistics (FPS, frame times, resolutions, GPU); F10 in the game

Game:
  --arcade N                   arcade from stage N (1..)
  --player NAME|ID             ... with this character
  --costume C                  ... in this costume
  --difficulty 0..2            ... at this difficulty
  --ttt-unlocks all|original   Tekken Tag: every character, mode and extra open (default: Tekken Bowl, Theater's
                               endings and EMBU2, the JUKEBOX...), or unlocked over play as on the PS2 (the save
                               keeps only what was earned, either way)
  --mute                       no sound (M toggles it in the game)

Straight into a mode (debugging; past the menus):
  --mode crossover             mixed matches between games, see docs/crossover.md
  --mode NAME                  arcade, vs, practice, time-attack, survival, ball, force, tag-free, tag-teams,
                               tag-arcade, levels; ttt-vs: Tekken Tag's VS (--fighters A,B,C,D: A & C vs B & D);
                               ttt-arcade: Tekken Tag's ARCADE (--player & --opponent the pair)
  --player NAME|ID[:C]         P1 (a name as the roster has it, any case; PREFIX:NAME for one of the same name
  --opponent NAME|ID[:C]       with the roster's prefix; :C the costume 1..); P2: the opponent, Practice's dummy,
                               Force's 2P
  --costume C, --costume2 C    P1's, P2's costume (1..)
  --fighters A,B,C,D           the fighters in order (the tag brawl's four slots; --mode ball: 2 ON 2, C and D
                               beside A and B)
  --stage ID                   the stage (stages.json id; default: the mode's own)
  --difficulty easy|medium|hard
  --level N                    arcade / Time Attack stage, Tag Arcade pair (1..10); Survival: the wins so far
  --p2-cpu, --p2-human         VS and Tag Arcade: P2 the CPU (default human); Ball, the tag brawl: P2 human
  --force                      with --screen t4, start TEKKEN FORCE
  --force-players N            Tekken 4 local co-op with 1..4 players (--ai 2,3,4 for CPU partners)
  --force-stage N|final        Force stage (Tekken 4 uses 1..4, other games also accept final)
  --boss                       ... straight to the boss
  --boss-health N              Tekken 4's TEKKEN FORCE: the boss's health set to N at the start
  --force-time N               Tekken 4's TEKKEN FORCE: the timer held at N frames
  --coop                       ... with 2P (--opponent, or the player's next costume); --fighters' 3rd, 4th: 3P, 4P
  --force-keys N               ... the keys held (all of them at the last stage earn the final stage)
  --ai SEATS                   the AI plays these seats (1,2; 1..4 in the tag brawl and Ball 2 ON 2; Force: 1,
                               1..4 with --coop); offline only; the save is not written
  --ai-style S | 1:S,2:S       classic, rushdown, defensive, counter, thrower, evasive, juggler, mixed, or random
  --ai-difficulty D            easy|medium|hard (default hard)
  --ai-level N                 0..9 (default 9)

Sandbox (straight into a free fight):
  --fight                      a free fight
  --models A,B                 the two fighters' model records
  --buttons A,B                with --screen t4: the costume buttons (1-4) each side picked with
  --practice                   with --screen t4: as PRACTICE (P2 the dummy)
  --stage N                    the stage
  --cpu D,S                    Tekken 4's fight: the CPU on both sides, difficulty D (0..4), stage S (0..7)
  --p1 SCRIPT, --p2 SCRIPT     scripted pads (e.g. \"f*30,n*5,1,n*40\"; @file reads one); --p3, --p4: the tag
                               brawl's 3P and 4P
  --play STEP:PLAYER:ANIM,...  start moves at fight steps
  --intro V | --no-intro       the camera fly-in variant, or skip local entrances

Debug and testing:
  --debug                      the debug tools (F1 panel, F2 pause, F3 step, F4 hit volumes, F5 reset round,
                               F6/F7 recording and P2 modes, F8 free camera, F9 god mode)
  --paused                     start paused
  --speed X                    game speed 0.05..4
  --free-cam YAW,PITCH,DIST[,X,Y,Z]
                               start with the free camera
  --draw hurt,push,attack,skeleton,samples|all
                               debug overlays
  --replay ID|latest           watch a replay (REPLAYS lists them; ID: its file's name)
  --keys \"FRAME:KEY,...\"       scripted menu keys (up down left right start back b1..b5, select)
  --quit-after N               quit after N drawn frames
  --seed N                     the game's random seed
  --round-time SECONDS, --rounds N
                               every fight's round clock and the rounds to win (testing)
  --hash-log N                 log the fight's (or tag brawl's) state hash every N steps (determinism, replays)
  --net-synctest N             rollback check: every frame goes back N frames and runs them again (--mode vs)
  --net-local PORT --net-peer HOST:PORT --net-player 0|1
                               online VS over UDP (two windows: ports 7000/7001, players 0/1; same --mode args)
  --online ROOM                online: into the room of that code (WebRTC; --signal ws://HOST:PORT, default a
                               local matchbox_server; --host-room: this one creates it), then the room's screen
                               (Tekken Tag's data: its VS BATTLE, TAG BRAWL, Ball and Force there)
  --host [PORT]                online by IP, no server: host a room on a UDP port (default 7000; over the internet
                               it must be forwarded to this computer)
  --join HOST[:PORT]           ... join a host's room
  --name NICK, --locals 1|2    online: the nickname, and the players at this computer (one or two)
  --net-delay MS, --net-jitter MS, --net-loss PCT
                               ... over a bad connection (simulated on the packets received)
  --ko-boss                    the boss falls at once (testing)

Headless (no window; the save is not written):
  --sc2 DIR                    open a Soulcalibur II (USA) pack. Choose --p1, --p2 and --arena
  --weapon-master --map        open the Soulcalibur II campaign. --mission N selects an unlocked mission
  --practice --commands        show the paused Practice move list in a Soulcalibur II capture
  --vs --online CODE           play Soulcalibur II Versus. One peer also supplies --host-room
  --vs --save-replay FILE      record Versus pads. Replay with --play-replay FILE and the same lineup
  --vs --spectator-bind IP:PORT  share with trusted spectators. Watch with --spectate IP:PORT
  --tobal2 DIR                 play Tobal 2 from a match pack or full export
  --shot FILE.png              render to a PNG and quit
  --shots K                    with --shot: K more frames, each to FILE.k.png
  --frames N                   ... after N frames
  --sound-log                  ... and log the music and sounds asked for, by step
  --screen NAME                ... of a screen: title, main-menu, options, keyconfig, keyboard, select, vs,
                               practice, versus, hud, tag, grid, force (--tally), force-results, presents, ending,
                               staff-roll, movie, embu, ttt-ending, ttt-theater, force-select, t4, ...
  --ui                         ... with the debug panel
  --size WxH                   ... of this size (default 960x720)
  --no-shadows                 ... without the fighters' shadows (the shadow test's reference)
  --variant N, --coop, --chicken, --boss
                               ... the screen's variant (some screens)

  --cross-fight-menu           open the Cross-fight fighter picker
  --vf4-embu                   Tekken 3's EMBU with the VF4 Evolution cast, play once and exit
  --embu-stage t3|ttt|ttt2     arena for --vf4-embu (the Tag Theater sets are at their best with --look enhanced)
  --loop                       repeat the VF4 EMBU until Start or Escape
  --game-data                  open the Game data screen (convert, add or remove games) first
  -h, --help                   this help

In a browser the options go in the page's query: http://127.0.0.1:8770/?--stats&--arcade&10
";

/// In a browser: the assets are served next to the page (`assets/`); the page's query string gives the options
/// (`?--debug&--arcade&10`).
#[cfg(target_arch = "wasm32")]
pub fn main() {
    console_error_panic_hook::set_once();
    let _ = console_log::init_with_level(log::Level::Info);
    let query = web_sys::window().and_then(|w| w.location().search().ok()).unwrap_or_default();
    let mut args = vec!["openkumite".to_string()];
    args.extend(query.trim_start_matches('?').split('&').filter(|a| !a.is_empty()).map(|a| a.replace("%20", " ")));
    // (no game data in this browser yet: the Game data screen first)
    if gamedata::web::no_data() {
        use winit::platform::web::EventLoopExtWebSys;
        match EventLoop::new() {
            Ok(l) => l.spawn_app(datascreen::Root::data("assets".into(), args)),
            Err(e) => page_error(&format!("The game did not start: {e}")),
        }
        return;
    }
    let game = kumite_catalog::Game::saved(save::main_game().as_deref());
    if let Err(e) = run(game, "assets".into(), "assets".into(), args) {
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

#[cfg(not(target_os = "android"))]
fn run(game: kumite_catalog::Game, data: std::path::PathBuf, root: std::path::PathBuf, args: Vec<String>) -> Result<()> {
    let app = games::start(game, root, &args, None)?;
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    datascreen::Root::game(data, args, app).run()?;
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        EventLoop::new()?.spawn_app(datascreen::Root::game(data, args, app));
    }
    Ok(())
}
