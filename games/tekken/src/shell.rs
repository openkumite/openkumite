//! The game as a pak: started, told what the players do, stepped and drawn by the engine.
use super::*;
use crate::shot;
use kumite_sdk::Event;

pub struct Tekken {
    app: Option<Box<App>>,
    run: Run,
}

/// What the game was started for.
enum Run {
    Play,
    /// `--shot`: a picture of a screen. The step it is at, of how many.
    Shot {
        steps: shot::Steps,
        at: u64,
        of: u64,
        drawn: bool,
    },
    /// `--export-video`: a replay for a video; then its last picture stays for a second.
    Film {
        left: u64,
        held: u32,
    },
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

/// The game cannot go on: why, for the player.
fn told<T>(r: Result<T>) -> Option<T> {
    r.map_err(|e| kumite_sdk::exit(&format!("{e:#}"))).ok()
}

impl Tekken {
    /// The embu with another game's performers, once (or `--loop`), on its own arena or a Tag Theater set (`--embu-stage`).
    /// (the pak that asks has the files' source and the log ready)
    pub fn show(args: &[String], guests: impl FnOnce(&tekken::embu::EmbuScene) -> Result<Box<dyn Guests>>) -> Self {
        let show = || -> Result<Box<App>> {
            let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
            let mut app = new_app(false, args)?;
            save::set_read_only();
            let tag_stage = embu_stage::TagStage::load(&app.assets.root, arg("--embu-stage").map_or("t3", |s| s))?;
            let data = app.embu_data.clone().context("Tekken 3's EMBU is not here: convert Tekken 3 too")?;
            let variant = arg("--variant").map(|s| s.parse()).transpose().context("--variant 0, 1 or 2")?.unwrap_or(0);
            let scene = tekken::embu::EmbuScene::new(&app.assets, data, variant)?;
            let guests = Some(guests(&scene)?);
            app.embu = Some(EmbuRun { scene, models: Default::default(), guests, tag_stage, looping: args.iter().any(|a| a == "--loop") });
            app.renderer = Some(Renderer { size: [1.; 2] });
            app.egui = Some(Default::default());
            app.start_embu()?;
            app.start(false)?;
            Ok(app)
        };
        Self { app: told(show()), run: Run::Play }
    }
}

impl kumite_sdk::Game for Tekken {
    fn new() -> Self {
        if log::set_logger(&Log).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
        }
        kumite_sdk::log_panics();
        kumite_fs::set_source(|path| kumite_sdk::file(path.to_str()?), |path| kumite_sdk::file_size(path.to_str()?));
        let args = kumite_sdk::args();
        let t4 = kumite_sdk::id() == "t4";
        match told(start(t4, &args)) {
            Some((app, run)) => Self { app: Some(app), run },
            None => Self { app: None, run: Run::Play },
        }
    }

    fn tick(&mut self, _: &kumite_sdk::Input) {
        let Some(app) = &mut self.app else { return };
        // (a replay's match run through first, a part of it each tick)
        if app.replay_prepare() {
            return;
        }
        match &mut self.run {
            Run::Play => {
                if app.tick() {
                    kumite_sdk::exit("");
                }
            }
            Run::Shot { steps, at, of, .. } => {
                if at < of {
                    shot::step(app, steps, *at);
                    *at += 1;
                }
            }
            Run::Film { left, held } => {
                if *left > 0 {
                    *left -= 1;
                    app.step();
                } else {
                    *held += 1;
                    if *held > 60 {
                        kumite_sdk::exit("");
                    }
                }
                // (no message on the picture)
                app.debug.hush();
            }
        }
    }

    fn draw(&mut self, size: [f32; 2]) {
        let Some(app) = &mut self.app else { return };
        app.renderer = Some(Renderer { size });
        if let Run::Shot { steps, at, of, drawn } = &mut self.run
            && !std::mem::replace(drawn, true)
        {
            // (the ticks the run-through took)
            while at < of {
                while app.replay_prepare() {}
                shot::step(app, steps, *at);
                *at += 1;
            }
            shot::end(app, steps);
            // egui lays windows out on the first frame and fades them in over a few more
            for _ in 0..12 {
                app.draw();
            }
            shot::tell(app, steps, *of, Renderer { size }.size());
        }
        app.draw();
    }
}

#[cfg(all(target_os = "wasi", feature = "game"))]
kumite_sdk::game!(Tekken);

/// The game as its arguments ask.
fn start(t4: bool, args: &[String]) -> Result<(Box<App>, Run)> {
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    let flag = |name: &str| args.iter().any(|a| a == name);
    let mut app = new_app(t4, args)?;
    app.renderer = Some(Renderer { size: [1.; 2] });
    app.egui = Some(Default::default());
    if let Some(id) = arg("--export-video") {
        let steps = app.start_film(id, !flag("--no-hud"))?;
        return Ok((app, Run::Film { left: steps, held: 0 }));
    }
    if arg("--shot").is_some() {
        let of = arg("--frames").and_then(|f| f.parse().ok()).unwrap_or(0);
        // (the same picture each run: the seed 1, but --seed's)
        app.seed = arg("--seed").and_then(|n| n.parse().ok()).unwrap_or(1);
        let steps = shot::begin(&mut app, args)?;
        return Ok((app, Run::Shot { steps, at: 0, of, drawn: false }));
    }
    app.start(t4)?;
    Ok((app, Run::Play))
}

fn new_app(t4: bool, args: &[String]) -> Result<Box<App>> {
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let script = |name: &str| arg(name).map_or(Ok(Vec::new()), |s| tekken::parse_script(&s));
    let flag = |name: &str| args.iter().any(|a| a == name);
    let assets = Assets::new(std::path::PathBuf::from("assets"))?;
    let gd = assets.root.join("gamedata");
    let _ = SHADOWS.set(assets.gamedata("shadows.json").unwrap_or_default());
    let sandbox = !flag("--mode") && !flag("--online") && !flag("--host") && !flag("--join") && ["--fight", "--models", "--stage", "--p1", "--p2", "--intro", "--no-intro"].iter().any(|f| flag(f));
    let mut roster = Roster::load(&gd);
    if let Some(d) = roster.ttt.as_mut().and_then(Arc::get_mut) {
        d.original_unlocks = arg("--ttt-unlocks").as_deref().map_or_else(|| !crate::save::unlock_all_characters(), |mode| mode == "original");
    }
    // (by default the roster's first two characters' first costumes)
    let first = |k: usize| roster.characters.get(k).and_then(|c| c.costumes.first().copied()).unwrap_or(0);
    let models = match arg("--models") {
        Some(m) => {
            let v: Vec<usize> = m.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            [v.first().copied().unwrap_or_else(|| first(0)), v.get(1).copied().unwrap_or_else(|| first(1))]
        }
        None => [first(0), first(1)],
    };
    // four models: a tag battle, P1 and P2 with the third and the fourth as partners
    let tag_models = arg("--models").and_then(|m| {
        let v: Vec<usize> = m.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        Some([*v.get(2)?, *v.get(3)?])
    });
    let stage = arg("--stage").and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut debug = Debug::new(flag("--debug"), models, stage);
    debug.paused = flag("--paused");
    // `--free-cam yaw,pitch,distance[,pan x,y,z]`: start with the debug orbit camera (radians, metres; the pan moves
    // its centre from the fighters' midpoint 1 m up)
    if let Some(v) = arg("--free-cam") {
        let n: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        anyhow::ensure!(n.len() == 3 || n.len() == 6, "--free-cam yaw,pitch,distance[,x,y,z]");
        let pan = if n.len() == 6 { glam::Vec3::new(n[3], n[4], n[5]) } else { glam::Vec3::ZERO };
        debug.free_cam = Some(debug::FreeCam { yaw: n[0], pitch: n[1], distance: n[2], pan });
    }
    debug.speed = arg("--speed").and_then(|s| s.parse().ok()).unwrap_or(1.0f32).clamp(0.05, 4.0);
    if let Some(d) = arg("--draw") {
        for part in d.split(',') {
            let all = part == "all";
            debug.draw_hurt |= all || part == "hurt";
            debug.draw_push |= all || part == "push";
            debug.draw_attack |= all || part == "attack";
            debug.draw_skeleton |= all || part == "skeleton";
            debug.draw_samples |= all || part == "samples";
        }
    }
    let attract: serde_json::Value = kumite_sim::data::load(&gd.join("attract.json")).unwrap_or_default();
    let mut hud_data = hud::HudData::load(&roster.screens, &roster.ball_hud);
    // the extra fighters (roster.json selections with a "source"): their HUD names
    if let Ok(b) = kumite_fs::read(&gd.join("roster.json")) {
        let r: serde_json::Value = serde_json::from_slice(&b).unwrap_or_default();
        for e in r["selections"]["entries"].as_array().into_iter().flatten().filter(|e| e["source"].is_string()) {
            if let (Some(m), Some(n)) = (e["model_record"].as_u64(), e["name"].as_str()) {
                hud_data.extra_names.insert(m as usize, n.to_string());
            }
        }
    }
    let mut hud = Hud::new(hud_data);
    // Tekken Tag with Tekken 3's HUD in its extras (Tekken Force, Tekken Ball): its layout, every fighter's name on its
    // plates in its font (Tekken 3 has no name pictures of Tekken Tag's fighters)
    let t3_screens: Option<serde_json::Value> = roster.ttt.as_ref().and_then(|_| serde_json::from_slice(&kumite_fs::read(&assets.root.join("t3/gamedata/screens.json")).ok()?).ok());
    // (and its TEKKEN BALL over the human's bar: Tekken Tag's screens have none)
    if let Some(m) = t3_screens.as_ref().map(modes::ModeData::load) {
        (roster.modes.ball_label, roster.modes.label_colour) = (m.ball_label, m.label_colour);
    }
    hud.t3 = t3_screens.map(|s| {
        let mut d = hud::HudData::load(&s, &roster.ball_hud);
        let r: serde_json::Value = assets.gamedata("roster.json").unwrap_or_default();
        for e in r["selections"]["entries"].as_array().into_iter().flatten() {
            if let (Some(m), Some(n)) = (e["model_record"].as_u64(), e["name"].as_str()) {
                // (the costume's own name, the PS2's: PANDA, not "KUMA / PANDA")
                let n = roster.ttt.as_ref().and_then(|t| t.name(m as usize)).unwrap_or_else(|| n.to_uppercase());
                d.extra_names.insert(m as usize, n);
            }
        }
        d
    });
    // (and the AI's matches: what it wins is not the player's)
    if arg("--shot").is_some() || flag("--ai") || arg("--export-video").is_some() {
        save::set_read_only();
    }
    let records = save::Records::load(&roster.modes.ta_defaults, &roster.modes.survival_defaults);
    menu::set_difficulty(records.difficulty);
    menu::set_rules(records.rules.unwrap_or(menu::RULES));
    ttt::set_progress(records.ttt.clone());
    let graphics = records.graphics.clone().with_args(|n| arg(n), |n| flag(n))?;
    let graphics_preset = arg("--graphics").map(|p| graphics::Preset::parse(&p)).transpose()?;
    let mut app = Box::new(App {
        catalog: Catalog::load(&gd),
        roster,
        ai: tekken::ai_data(&assets)?,
        sound: tekken::sound::SoundData::load(&assets).map_err(|e| log::warn!("no sound data: {e:#}")).ok().map(Arc::new),
        boss_change: tekken::scene::BossChangeData::load(&assets).map_err(|e| log::warn!("no scenes.json: {e:#}")).ok(),
        attract: Attract::default(),
        open_records: None,
        records_music: None,
        quit_in: None,
        continue_player: None,
        ending_hold: 0,
        theater_music: None,
        roll_music: None,
        embu_data: tekken::embu::EmbuData::load(&assets).map(Arc::new).map_err(|e| log::warn!("no attract.json embu: {e:#}")).ok(),
        embu: None,
        filming: false,
        t4: None,
        t4front: None,
        t4_online: None,
        t4_flyby: None,
        t4_last_stage: ttt::T4_ARENA,
        ttt_ending: None,
        bowl: None,
        posers: Default::default(),
        poser_models: HashMap::new(),
        attract_demo_list: attract["demo_fight"]["p1_list"].as_array().map(|a| a.iter().filter_map(|x| x.as_u64()).map(|x| x as usize).collect()).unwrap_or_default(),
        attract_demo_level: attract["demo_fight"]["ai_level"].as_u64().unwrap_or(0) as usize,
        attract_steps: attract["cycle"]["steps"].as_array().cloned().unwrap_or_default(),
        vfx: None,
        effect_sheets: HashMap::new(),
        rumble: tekken::rumble::Rumble::new(None),
        rumble_fight: false,
        tag_stage: None,
        pending_launch: None,
        pending_replay: None,
        waiting: None,
        net: None,
        room: None,
        online_mode: None,
        setup_clock: None,
        actor_cache: Default::default(),
        signal: online::DEFAULT_SIGNAL.to_string(),
        online_back: None,
        hash_every: None,
        round_time: None,
        ai_seats: [None; 4],
        stage_lights: stage_lights(&gd),
        ko_turn: std::cell::Cell::new(0),
        scene_lights: scene_lights(&gd),
        rounds: None,
        hash_steps: 0,
        hash_detail: false,
        net_bad: netplay::NetPlay::bad_from_args(args),
        gamepads: None,
        audio: None,
        assets,
        models,
        tag_models,
        t4_models: arg("--models").map(|_| models),
        t4_dummy: arg("--dummy").and_then(|v| v.parse().ok()).unwrap_or(0),
        t4_break: (arg("--break").unwrap_or_default().split(','))
            .filter_map(|b| {
                let v: Vec<u32> = b.split(':').filter_map(|v| v.parse().ok()).collect();
                Some([*v.first()?, *v.get(1)?, *v.get(2)?])
            })
            .collect(),
        t4_buttons: arg("--buttons").map(|b| {
            let v: Vec<u8> = b.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            [v.first().copied().unwrap_or(1), v.get(1).copied().unwrap_or(1)]
        }),
        t4_practice: flag("--practice"),
        t4_start: arg("--start").and_then(|v| match v.split(',').map(|x| x.trim().parse::<f32>()).collect::<Result<Vec<_>, _>>().ok()?[..] {
            [x, z, f, frame, x2, z2, ref cam @ ..] => Some(tekken::t4::Start {
                root: [x, z],
                facing: f as u16,
                frame: frame as u32,
                hips: [x2, z2],
                camera: match *cam {
                    [cx, cy, cz, ax, ay, az, yaw, pitch, ..] => Some(([cx, cy, cz], [ax, ay, az], yaw as u16, pitch as i32)),
                    _ => None,
                },
                frame2: cam.get(8).map_or(0, |&f| f as u32),
                rise: cam.get(9).copied().unwrap_or(0.0),
            }),
            _ => None,
        }),
        t4_trace: arg("--trace").and_then(|p| {
            let t: Option<serde_json::Value> = serde_json::from_str(&p).ok();
            let spots = t.as_ref().map(|t| [0, 1, 2, 3].map(|k| t["spots"][k].as_f64().unwrap_or(f64::NAN) as f32)).filter(|s| s.iter().all(|v| v.is_finite()));
            if spots.is_none() {
                log::warn!("--trace @FILE: no trace with spots");
            }
            Some((spots?, [0, 1].map(|k| t.as_ref().and_then(|t| t["frames"][k].as_u64()).unwrap_or(1) as u32)))
        }),
        ttt_run: None,
        stage,
        intro: if flag("--no-intro") { None } else { Some(arg("--intro").and_then(|v| v.parse().ok()).unwrap_or(0)) },
        sandbox,
        graphics,
        display: save::settings().display,
        graphics_preset,
        graphics_args: args.to_vec(),
        renderer: None,
        scene: None,
        fight: None,
        screen: (!sandbox).then(Screen::title),
        art: None,
        hud,
        vs_fights: 0,
        vs_record: Default::default(),
        run: None,
        ball_cpu: [false; 2],
        arcade_cpu: [false, true],
        ball_counts: Vec::new(),
        force: None,
        force_ko_boss: flag("--ko-boss"),
        tag: None,
        force_data: kumite_sim::data::load::<tekken::force::ForceData>(&gd.join("force.json")).map(Arc::new).map_err(|e| log::warn!("no force.json: {e:#}")).ok(),
        seed: kumite_sdk::random() as u32,
        keys: HashSet::new(),
        tapped: HashSet::new(),
        net_start: [false; 2],
        net_linger: None,
        // (a trace's pad is the PS2's a frame later, as kumite_game's a_ps2_trace_plays_as_pcsx2 plays it)
        script: flag("--trace").then(Pad::default).into_iter().chain(script("--p1")?).collect(),
        p2_script: script("--p2")?,
        p3_script: script("--p3")?,
        p4_script: script("--p4")?,
        t4_cpu: arg("--cpu").and_then(|v| {
            let (d, s) = v.split_once(',')?;
            Some(kumite_sim::t4::cpu::Level { mode: 2, difficulty: d.parse().ok()?, stage: s.parse().ok()? })
        }),
        debug,
        egui: None,
        drag: None,
        drag_pan: false,
        cursor: (0.0, 0.0),
        lag: Duration::ZERO,
        steps: 0,
        records,
        key_script: arg("--keys").map(|k| parse_keys(&k)).transpose()?.unwrap_or_default(),
        quit_after: arg("--quit-after").and_then(|v| v.parse().ok()),
        play_script: arg("--play").map(|s| parse_play(&s)).transpose()?.unwrap_or_default(),
        frames: 0,
        logic_steps: 0,
        replay_rec: None,
        replay_next: None,
        replay_view: None,
        replay_counters_before: None,
        replay_joins: Vec::new(),
        replay_join_next: 0,
        replay_quiet: false,
        replay_tag_stage: None,
        replays: None,
        keys_after: None,
        touch_pad: (false, false),
        video_dialog: None,
        history: Default::default(),
        saved: None,
    });
    // `--arcade N [--player name|id] [--costume C] [--difficulty D]`: arcade from stage N (1.., within the ladder)
    if let Some(n) = arg("--arcade") {
        let level: usize = n.parse().context("--arcade N: a stage number from 1")?;
        let player = match arg("--player") {
            Some(p) => {
                let idx = app.roster.characters.iter().position(|c| p.parse::<usize>().ok() == Some(c.id) || c.name.eq_ignore_ascii_case(&p));
                let idx = idx.with_context(|| format!("--player {p}: no such character (names: {})", app.roster.characters.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")))?;
                Some((idx, arg("--costume").and_then(|c| c.parse().ok()).unwrap_or(0)))
            }
            None => None,
        };
        let difficulty = arg("--difficulty").and_then(|d| d.parse().ok());
        app.screen = None;
        app.arcade_from(level.max(1) - 1, player, difficulty);
    }
    app.hash_every = arg("--hash-log").and_then(|n| n.parse().ok());
    app.round_time = arg("--round-time").and_then(|n| n.parse().ok());
    app.rounds = arg("--rounds").and_then(|n| n.parse().ok());
    if let Some(s) = arg("--signal") {
        app.signal = s;
    }
    {
        app.net = netplay::NetPlay::from_args(args)?;
        // `--online ROOM` / `--host [PORT]` / `--join HOST[:PORT]` with `--name NICK`: meet, then the VS select
        // (the same letters the menu's nickname row takes)
        onlinemenu::set_default_name(&arg("--name").unwrap_or_else(|| app.records.online_name.clone()).to_uppercase());
        let name = onlinemenu::default_name();
        // (`--locals 2`: two players at this computer; `--host-room`: this one creates the room)
        let locals: u8 = arg("--locals").and_then(|n| n.parse().ok()).unwrap_or(1).clamp(1, 2);
        if (arg("--online").is_some() || flag("--host") || arg("--join").is_some()) && (t4 || matches!(arg("--screen").as_deref(), Some("t4" | "t4front"))) {
            app.init_t4_online()?;
        }
        if let Some(room) = arg("--online") {
            let link = online::room_link(&app.signal, &room.to_uppercase(), &name, locals, flag("--host-room"));
            app.enter_room(link);
        }
        if flag("--host") || arg("--join").is_some() {
            let link = match arg("--join") {
                Some(addr) => direct::join(&addr, &name, locals)?,
                None => direct::host(arg("--host").and_then(|p| p.parse().ok()).unwrap_or(direct::DEFAULT_PORT), &name, locals)?,
            };
            app.enter_room(link);
        }
    }
    app.hash_detail = flag("--hash-detail");
    if let Some(seed) = arg("--seed").and_then(|n| n.parse().ok()) {
        app.seed = seed;
    }
    // `--screen online` in a window (testing ONLINE: --variant N the way, --code the room code or address)
    if arg("--shot").is_none() && arg("--screen").as_deref() == Some("online") {
        let mut o = onlinemenu::OnlineMenu::new(app.seed, 1);
        o.preset(arg("--variant").and_then(|v| v.parse().ok()).unwrap_or(0), arg("--code"));
        app.screen = Some(Screen::Online(Box::new(o)));
    }
    // `--mode NAME ...`: that mode straight away (debugging)
    app.pending_launch = launch::from_args(args, &app.roster)?;
    app.pending_replay = arg("--replay");
    if app.pending_launch.is_some() {
        app.screen = None;
    }
    // the attract loop from its first step (boot: request_scene(3))
    if !sandbox && arg("--arcade").is_none() && arg("--shot").is_none() && app.pending_launch.is_none() && arg("--online").is_none() && !flag("--host") && !flag("--join") && arg("--screen").is_none()
    {
        app.request_title();
    }
    if !flag("--mute") {
        app.audio = Some(audio::Audio::default());
    }
    app.gamepads = Some(gamepad::Gamepads::new());
    app.rumble = tekken::rumble::Rumble::new(tekken::rumble::RumbleData::load(&app.assets));
    Ok(app)
}

impl App {
    /// The renderer is ready: the sandbox fight, Tekken 4's front end.
    fn start(&mut self, t4: bool) -> Result<()> {
        if self.sandbox {
            let r = self.renderer.take().context("no renderer")?;
            self.load(&r, None, Vec::new())?;
            self.renderer = Some(r);
        }
        // Tekken 4 the main game: its front end
        if t4 && self.t4_online.is_none() && self.pending_replay.is_none() {
            self.start_t4_front()?;
        }
        self.refit();
        // (applied: later refits keep what the player chooses)
        self.graphics_preset = None;
        Ok(())
    }

    /// A replay for a video, how many steps it has. (`fight`: the sandbox's fight as the command line sets it;
    /// `t4`: Tekken 4 from its front end)
    fn start_film(&mut self, id: &str, hud: bool) -> Result<u64> {
        self.filming = true;
        if self.audio.is_none() {
            self.audio = Some(audio::Audio::default());
        }
        let r = self.renderer.take().context("no renderer")?;
        if id == "fight" {
            self.load(&r, None, Vec::new())?;
        }
        self.renderer = Some(r);
        match id {
            "fight" => Ok(u64::MAX),
            "t4" => self.start_t4_front().map(|()| u64::MAX),
            _ => {
                let entry = replay::list().into_iter().find(|e| e.id == id || id == "latest").with_context(|| format!("no replay {id}"))?;
                let steps = entry.file.steps;
                self.play_replay(entry);
                let v = self.replay_view.as_mut().context("the replay did not load (its game data, or its files)")?;
                (v.hud, v.bar) = (hud, false);
                Ok(steps)
            }
        }
    }

    /// `--graphics recommended|default` for the display as now known, the command line's other options over it.
    fn preset_graphics(&self) -> Option<graphics::Graphics> {
        let base = self.display.preset_over(self.graphics_preset?, &self.graphics);
        let args = &self.graphics_args;
        let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
        let g = base.clone().with_args(arg, |name| args.iter().any(|a| a == name)).unwrap_or(base);
        Some(self.display.fit(g))
    }

    /// Settings the display and the GPU can show, applied (not saved: the save keeps what was chosen).
    fn refit(&mut self) {
        let g = self.preset_graphics().unwrap_or_else(|| self.display.fit(self.graphics.clone()));
        if g != self.graphics {
            log::info!("graphics fitted to the display: {g:?}");
            self.graphics = g;
        }
    }

    /// One tick. True: the player leaves the game.
    fn tick(&mut self) -> bool {
        let devices = kumite_sdk::devices();
        let mut leave = false;
        let mut pressed = Vec::new();
        let mut events = devices.events.into_iter().peekable();
        while let Some(e) = events.next() {
            if let Event::Button { player, button } = e {
                pressed.push((player, button));
                continue;
            }
            let ui = self.egui.as_mut().is_some_and(|s| s.hear(&e));
            if let Event::Key { key, down, repeat } = e {
                let text = match events.peek() {
                    Some(Event::Text(t)) => t.clone(),
                    _ => String::new(),
                };
                if let Some(code) = kumite_settings::key_numbered(key) {
                    leave |= self.key_event(code, down, repeat, &text);
                }
            } else {
                self.other_event(e, ui);
            }
        }
        if let Some(g) = self.gamepads.as_mut() {
            g.take(devices.pads, pressed);
        }
        self.advance() || leave
    }

    fn other_event(&mut self, event: Event, ui_pointer: bool) {
        match event {
            // replay files dropped on the window, or picked
            Event::File { name, data } if name.to_lowercase().ends_with(".okreplay") => {
                self.keys_after = Some(Instant::now() + Duration::from_millis(400));
                self.import_replays(vec![(name, data)]);
            }
            Event::Blurred => {
                self.keys.clear();
                self.debug.rewinding = false;
            }
            Event::Settings => {
                let new = save::settings();
                self.records.controls = new.controls;
                self.records.graphics = new.graphics.clone();
                self.graphics = self.display.fit(new.graphics);
            }
            Event::PointerButton { at, right, down } => {
                self.cursor = at.into();
                self.drag = (down && !ui_pointer && self.debug.free_cam.is_some()).then_some(self.cursor);
                self.drag_pan = right;
            }
            Event::Pointer(at) => {
                self.cursor = at.into();
                if let (Some((x, y)), Some(fc)) = (self.drag, self.debug.free_cam.as_mut()) {
                    let scale = kumite_sdk::scale();
                    let (dx, dy) = ((at[0] - x) * scale, (at[1] - y) * scale);
                    if self.drag_pan {
                        // right drag moves the orbit centre in the view plane
                        let right = glam::Vec3::new(fc.yaw.cos(), 0.0, -fc.yaw.sin());
                        fc.pan += (-right * dx + glam::Vec3::Y * dy) * fc.distance * 0.0015;
                    } else {
                        fc.yaw -= dx * 0.008;
                        // drag up raises the camera; it stays above the floor
                        fc.pitch = (fc.pitch - dy * 0.008).clamp(0.03, 1.5);
                    }
                    self.drag = Some(self.cursor);
                }
            }
            Event::Wheel([_, y]) if !ui_pointer => {
                if let Some(fc) = self.debug.free_cam.as_mut() {
                    fc.distance = (fc.distance * (1.0 + y / 400.0)).clamp(1.0, 40.0);
                }
            }
            _ => {}
        }
    }

    /// A key of the keyboard. True: the player leaves the game.
    fn key_event(&mut self, code: KeyCode, down: bool, repeat: bool, text: &str) -> bool {
        let ui_keyboard = self.egui.as_ref().is_some_and(|e| e.ctx.egui_wants_keyboard_input());
        // (a system dialog just closed: the key that closed it is not the game's)
        if self.keys_after.is_some_and(|t| Instant::now() < t) {
            return false;
        }
        // ONLINE's code / address being typed: the letters and digits go there, not to the controls
        if let Some(Screen::Online(o)) = self.screen.as_mut()
            && o.typing()
            && down
        {
            if code == KeyCode::Backspace {
                o.type_char('\u{8}');
                return false;
            }
            if let Some(c) = text.chars().next().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':')) {
                o.type_char(c);
                return false;
            }
        }
        // R (with --debug): held, the fight runs backwards; a tap while paused goes one frame back
        if code == KeyCode::KeyR && self.debug.enabled && !ui_keyboard && self.net.is_none() {
            self.debug.rewinding = down;
            if down && !repeat && self.debug.paused && !self.rewind() {
                self.debug.say("nothing to rewind");
            }
            return false;
        }
        // the soft reset on the keyboard: a START key held (Enter, the layouts' START) and Esc / Backspace
        if down && !repeat && matches!(code, KeyCode::Escape | KeyCode::Backspace) {
            let starts = self.records.controls.keyboard.iter().flat_map(|l| l.keys_of(controls::Command::Start).to_vec()).chain([KeyCode::Enter]);
            if starts.into_iter().any(|k| self.keys.contains(&k)) && self.soft_reset() {
                return false;
            }
        }
        // KEY CONFIG waiting for a key: the key itself, before any layout
        if down
            && !repeat
            && let Some(Screen::Keyboard(k)) = self.screen.as_mut().filter(|s| matches!(s, Screen::Keyboard(k) if k.waiting))
        {
            if let Some(o) = k.capture(code) {
                self.outcome(o);
            }
            return false;
        }
        if down && !ui_keyboard && self.replay_hotkey(code, repeat) {
            return false;
        }
        if down && !repeat && !ui_keyboard && self.hotkey(code) {
            return false;
        }
        if ui_keyboard && down {
            return false; // typing into the debug panel
        }
        // menus (and the pause menu): Esc / Enter always; the other keys only outside the fight
        let in_menu = self.in_menu();
        if down && !repeat {
            // Force: P2's START key (right Shift / numpad Enter) is the second player's (the co-op join)
            let p2_start = (self.force_fight() || self.arcade_keys().0) && self.records.controls.keyboard[1].commands_of(code).any(|c| c == controls::Command::Start);
            let mapped = self.records.controls.menu_key(code);
            if let Some(k) = if p2_start { Some(Key::Start) } else { mapped.map(|m| m.1) } {
                // on the VS select screen the second keyboard layout moves P2's cursor
                // (KEY CONFIGURATION: each layout drives its player's panel)
                let versus = matches!(&self.screen, Some(Screen::Select(s)) if s.mode == Mode::Versus || s.joined.is_some())
                    || matches!(&self.screen, Some(Screen::Ttt(f)) if matches!(&f.page, ttt::Page::Select(s) if s.sides[1].player == Some(1)))
                    || matches!(&self.screen, Some(Screen::Grid(_) | Screen::KeyConfig(_)));
                let player = usize::from(versus && mapped.is_some_and(|m| m.0 == 1) || p2_start);
                if (in_menu || matches!(k, Key::Back | Key::Start)) && !self.input_key(player, k) {
                    return true;
                }
            }
        }
        if down {
            self.keys.insert(code);
            self.tapped.insert(code);
        } else {
            self.keys.remove(&code);
        }
        false
    }

    /// The on-screen pad's own buttons here: Tekken Tag's TAG, and TARGET with more than two on the stage.
    fn touch_pad(&mut self) {
        let multi = self.tag.is_some() || self.fight.as_ref().is_some_and(|f| f.bout.game.fight.coop.is_some()) || self.force_fight();
        let now = (self.roster.ttt.is_some(), multi);
        if self.touch_pad == now {
            return;
        }
        self.touch_pad = now;
        let button = |on: bool, place, label: &str, b: controls::PadButton| on.then(|| kumite_sdk::TouchButton { place, label: label.into(), buttons: 1 << b as u16 });
        let tag = button(now.0, kumite_sdk::TouchPlace::TopRight, "TAG", controls::PadButton::R1);
        kumite_sdk::touch_pad(tag.into_iter().chain(button(now.1, kumite_sdk::TouchPlace::BottomLeft, "TARGET", controls::PadButton::R3)).collect());
    }

    /// The pads' and scripted keys, then the game's steps. True: the player leaves the game.
    fn advance(&mut self) -> bool {
        self.touch_pad();
        let mut leave = false;
        // gamepad buttons drive the menus like the keyboard; so do scripted keys (--keys)
        let pressed = self.gamepads.as_mut().map(|g| g.poll()).unwrap_or_default();
        // (Tekken Tag's select: a shoulder button is the fifth, costume 4's: 0x3CA428)
        let ttt_select = matches!(&self.screen, Some(Screen::Ttt(f)) if matches!(f.page, ttt::Page::Select(_)));
        let shoulder = |b: controls::PadButton| {
            use controls::PadButton as B;
            (ttt_select && matches!(b, B::L1 | B::R1 | B::L2 | B::R2)).then_some(Key::Button(4))
        };
        let mut keys: Vec<(usize, Key)> = pressed.iter().filter_map(|&(p, b, k)| Some((p, k.or_else(|| shoulder(b))?))).filter(|(p, _)| *p < 4).collect();
        // the soft reset: START held, SELECT pressed (L1 / R1 may be held too)
        if pressed.iter().any(|&(p, b, _)| {
            b == controls::PadButton::Select
                && self.gamepads.as_ref().and_then(|g| g.held()[p].clone()).is_some_and(|held| {
                    use controls::PadButton as B;
                    held.contains(&B::Start) && held.iter().all(|b| matches!(b, B::Start | B::Select | B::L1 | B::R1))
                })
        }) && self.soft_reset()
        {
            keys.clear();
        }
        // KEY CONFIGURATION: the buttons each player's pad holds open their lists
        if let Some(Screen::KeyConfig(k)) = self.screen.as_mut() {
            let held = self.gamepads.as_ref().map(|g| g.held()).unwrap_or_default();
            k.hold([held[0].as_deref(), held[1].as_deref()]);
            // (a pad's face buttons on SETTING hold, they do not pick)
            let on_setting = [k.on_setting(0), k.on_setting(1)];
            keys.retain(|(p, key)| !(matches!(key, Key::Button(_)) && on_setting[(*p).min(1)]));
        }
        self.frames += 1;
        while self.key_script.first().is_some_and(|(f, _, _)| *f <= self.frames) {
            if let (_, p, Some(k)) = self.key_script.remove(0) {
                keys.push((p, k));
            }
        }
        if self.quit_in == Some(0) {
            leave = true;
        }
        if self.quit_after.is_some_and(|q| self.frames >= q) {
            let fight = self.fight.as_ref().map(|f| (f.bout.phase, f.bout.game.fight.frame, f.bout.wins));
            log::info!("quitting after {} drawn frames, {} fight steps; fight {fight:?}", self.frames, self.steps);
            leave = true;
        }
        for (player, k) in keys {
            let in_menu = self.in_menu();
            if (in_menu || matches!(k, Key::Back | Key::Start)) && !self.input_key(player, k) {
                leave = true;
            }
        }
        // (online: no debug pause or speed: the others run at 60 a second)
        if self.net.is_some() {
            (self.debug.paused, self.debug.speed, self.debug.rewinding) = (false, 1.0, false);
        }
        // a match over here: its session a while more, its last inputs sent again
        if let Some(l) = self.net_linger.as_mut() {
            l.net.poll();
            if let (Some(room), Some(session)) = (self.room.as_ref(), l.session)
                && l.sent.is_none_or(|t| t.elapsed() >= Duration::from_millis(100))
            {
                room.link.borrow_mut().resend_inputs(session);
                l.sent = Some(Instant::now());
            }
            if l.since.elapsed() >= LINGER {
                self.net_linger = None;
            }
        }
        let steps = self.debug.steps_for(&mut self.lag, STEP, STEP);
        for _ in 0..steps {
            if self.debug.rewinding {
                self.rewind();
            } else {
                self.step();
            }
        }
        leave
    }
}
