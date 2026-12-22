//! `--shot`: a screen or a fight set up by the command line, stepped, and what is in the picture told in the log. The
//! engine keeps the picture.
use super::*;

/// How a picture's steps go.
pub enum Steps {
    /// The scripted keys, each at its step.
    Keys,
    Plain,
    /// From a win pose on.
    WinPose,
    T4,
    /// Tekken Bowl, scripted; at the end, this page of its pause.
    Bowl(Option<String>),
}

/// Set the picture up; how its steps go on.
pub fn begin(app: &mut App, args: &[String]) -> Result<Steps> {
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let screen = arg("--screen");
    let screen = screen.as_deref();
    let mut r = app.renderer.take().context("renderer")?;
    app.debug.show_ui = flag("--ui");
    app.debug.no_shadows = flag("--no-shadows");
    // --sound-log: what the game asks to play, noted by step (nothing plays; RUST_LOG=sound=debug logs it)
    if flag("--sound-log") {
        app.audio = Some(audio::Audio::capture());
    }
    // who the previews show (screens.json `previews`: character ids)
    let pv = app.roster.screens["previews"].clone();
    let id = |v: &serde_json::Value| v.as_u64().map_or(0, |i| i as usize);
    let previewed = app.roster.index_of(id(&pv["player"])).unwrap_or(0);
    match screen {
        Some("title") => app.screen = Some(Screen::title()),
        Some("presents") => app.screen = Some(Screen::Presents { frame: 0, next: menu::AttractNext::Embu }),
        // the main menu itself (--keys move its cursor)
        Some("main-menu") => app.screen = Some(Screen::menu(menu::difficulty())),
        Some("menu") => {
            let mut s = Screen::title();
            for _ in 0..2 {
                let _ = s.key(0, Key::Start, &app.roster, &mut app.seed);
            }
            app.screen = Some(s);
        }
        Some("options") => app.screen = Some(Screen::Options { frame: 0, cursor: 0, difficulty: 1 }),
        Some("keyconfig") => app.screen = Some(Screen::KeyConfig(Box::new(keyconfig::KeyConfig::new(app.records.controls.clone(), 1)))),
        Some("keyboard") => app.screen = Some(Screen::Keyboard(Box::new(keyconfig::KeyboardConfig::new(app.records.controls.clone(), 1)))),
        // Force stage --variant N (the stages, the final one, then OpenKumite's extra stages) with the previews'
        // player; --boss: straight to the boss
        Some("force") => {
            let index = arg("--variant").and_then(|v| v.parse().ok()).unwrap_or(0usize);
            let player = (previewed, 0);
            app.outcome(Outcome::StartForce(player, 1, None));
            let mut stage = 0;
            if let Some(run) = app.force.as_mut() {
                let last = run.data.final_index();
                (run.index, run.extra) = if index > last { (last.saturating_sub(1), Some(index - last - 1)) } else { (index, None) };
                stage = run.stage_id();
            }
            app.screen = None;
            let setup = FightSetup { mode: Mode::Force, players: [player, player], stage, difficulty: 1, level: 0, handicap: [100; 2], ball: None, partners: None };
            app.load_force(&r, setup)?;
            if flag("--coop") {
                app.join_force_partner();
            }
            // --chicken: a chicken 1500 ahead of the player and one nearer the camera behind; and the three keys
            if flag("--chicken")
                && let Some(st) = app.force.as_mut().and_then(|r| r.stage.as_mut())
            {
                st.keys = 3;
                st.drop_chicken(1500, 0);
                st.drop_chicken(-1200, -1500);
            }
            if flag("--boss")
                && let (Some(run), Some(fight)) = (app.force.as_mut(), app.fight.as_mut())
                && let Some(st) = run.stage.as_mut()
            {
                st.skip_to_boss(&mut fight.bout.game);
            }
            // --tally: the stage cleared, its tally (with bonus time)
            if flag("--tally")
                && let Some(st) = app.force.as_mut().and_then(|r| r.stage.as_mut())
            {
                st.bonus_time = 1234;
                st.start_tally();
            }
        }
        // Force's results: --variant the run's flags (keys 1 / 2 / 4, the final character saved 8, unlocked before 16)
        Some("force-results") => {
            let flags = arg("--variant").and_then(|v| v.parse().ok()).unwrap_or(7u32);
            let stages = app.force_data.as_ref().map_or(0, |d| d.final_index());
            let bosses = (0..stages).map(|k| pv["force_bosses"].get(k).map(|b| (id(&b[0]), id(&b[1])))).collect();
            let players = if flag("--coop") { vec![(1, 43_210), (2, 30_000), (3, 25_120), (4, 25_120)] } else { Vec::new() };
            let r = forcerun::ForceResults { score: 123_450, hiscore: 123_450, new_hiscore: true, flags, bosses, kills: 99, t: 0, frame: 0, fade: 0, leaving: false, players };
            app.screen = Some(Screen::ForceResults(Box::new(r)));
        }
        // the records screen: --variant 0 / 1 / 2 the page; records-entry: a new Time Attack record's name entry (the
        // previews' player, --variant typed letters as keys after the slide), records-survival: a new Survival record
        Some(m @ ("records" | "records-entry" | "records-survival")) => {
            let variant = arg("--variant").and_then(|v| v.parse().ok()).unwrap_or(0u8);
            if app.records.usage.is_empty() {
                // a spread of plays for the CHARACTERS page
                for u in pv["usage"].as_array().into_iter().flatten() {
                    for _ in 0..id(&u[1]).min(99) {
                        app.records.played(id(&u[0]));
                    }
                }
            }
            match m {
                "records-entry" => {
                    app.records.time_attack(id(&pv["player"]), 2 * 3600 + 13 * 60 + 41);
                }
                "records-survival" => {
                    app.records.survival(id(&pv["survival"]), 25);
                }
                _ => app.records.page = variant % 3,
            }
            app.renderer = Some(r);
            app.start_records();
            r = app.renderer.take().context("renderer")?;
        }
        // THEATER MODE: --variant 0 a fresh save, 1 a few endings seen, 2 everything (the music player's button);
        // theater-music: the music player; staff-roll: the credits N frames in; ending: movie parameters
        // --variant P as the Theater plays it (its captions, letterbox)
        Some(m @ ("theater" | "theater-music")) => {
            let variant = arg("--variant").and_then(|v| v.parse().ok()).unwrap_or(1u8);
            app.records.endings_extra = if variant == 2 { u32::MAX } else { 0 };
            // (screens.json `previews.theater`: the endings seen as character ids, those of everyone and the alternates)
            let bits = |v: &serde_json::Value| v.as_array().into_iter().flatten().filter_map(|b| b.as_u64()).filter(|&b| b < 32).fold(0u32, |a, b| a | 1 << b);
            let th = &pv["theater"];
            (app.records.endings, app.records.alternate) = match (m, variant) {
                ("theater-music", _) | (_, 2) => (bits(&th["all"]), bits(&th["alternates"])),
                (_, 1) => (bits(&th["some"]), 0),
                _ => (0, 0),
            };
            app.outcome(Outcome::OpenTheater);
            if let Some(Screen::Theater(t)) = app.screen.as_mut()
                && m == "theater-music"
            {
                t.key(Key::Down);
                t.key(Key::Down);
                t.key(Key::Down);
                t.key(Key::Down);
                t.key(Key::Start);
            }
        }
        Some("staff-roll") => {
            if let Some(t) = app.roster.theater.clone() {
                app.screen = Some(Screen::StaffRoll(Box::new(theater::StaffRoll::new(t))));
            }
        }
        Some("ending") => {
            let p = arg("--variant").and_then(|v| v.parse().ok()).unwrap_or(10usize);
            let t = app.roster.theater.clone().context("no theater.json")?;
            let params = t.params(p).context("no such movie")?;
            app.screen = Some(Screen::Movie(Box::new(movie::Movie::with(&app.assets.root, &params)?), menu::AfterMovie::Credits));
        }
        // Force's stage card (--variant N: the stage, then the final one, then the extra stages)
        Some("force-card") => {
            let index = arg("--variant").and_then(|v| v.parse().ok()).unwrap_or(0usize);
            app.outcome(Outcome::StartForce((previewed, 0), 1, None));
            if let Some(run) = app.force.as_mut() {
                let last = run.data.final_index();
                (run.index, run.extra) = if index > last { (last.saturating_sub(1), Some(index - last - 1)) } else { (index, None) };
            }
            app.start_force_stage();
        }
        // a movie (--variant N, default the attract cycle's first), N frames in
        Some("movie") => {
            let first = app.attract_steps.iter().find_map(|s| s["movie"].as_str().and_then(|f| Path::new(f).file_stem()?.to_str()?.parse().ok()));
            let index = arg("--variant").and_then(|v| v.parse().ok()).or(first).unwrap_or(0);
            app.screen = Some(Screen::Movie(Box::new(movie::Movie::load(&app.assets.root, index)?), menu::AfterMovie::Title));
        }
        // a mode's result screen after a scripted run: Time Attack cleared, a Survival streak, a Team Battle
        Some(m @ ("results-ta" | "results-survival" | "results-team")) => {
            let roster = &app.roster;
            let data = roster.modes.clone();
            let mut seed = 7;
            let player = (previewed, 0);
            let mut records = save::Records::load(&data.ta_defaults, &data.survival_defaults);
            let mut run = match m {
                "results-ta" => modes::Run::time_attack(roster, player, &mut seed),
                "results-survival" => modes::Run::survival(player),
                _ => {
                    let team = |ids: &[usize], human| modes::Team { members: ids.iter().filter_map(|&i| roster.index_of(i)).map(|i| (i, 0)).collect(), current: 0, picked: ids.len(), human };
                    let ids = |k: usize| pv["teams"][k].as_array().into_iter().flatten().map(id).collect::<Vec<_>>();
                    modes::Run::team([team(&ids(0), true), team(&ids(1), false)], 1)
                }
            };
            let results = (0..40).find_map(|k| {
                let setup = run.setup(roster, &data, &mut seed, k);
                run.frames = 1500 + 37 * k;
                let winner = match m {
                    "results-survival" if k == 12 => Some(1),
                    "results-team" => Some([0, 1, 0, 0, 1, 0][k as usize % 6]),
                    _ => Some(0),
                };
                match run.after(&setup, winner, [40 * kumite_sim::ONE; 2], [140; 2], &data, &mut records, roster) {
                    modes::Next::Results(r) => Some(r),
                    _ => None,
                }
            });
            app.screen = results.map(Screen::Results);
        }
        Some(m @ ("select" | "vs" | "practice" | "force-select")) => {
            let mode = match m {
                "vs" => Mode::Versus,
                "practice" => Mode::Practice,
                "force-select" => Mode::Force,
                _ => Mode::Arcade,
            };
            app.screen = Some(Screen::Select(Box::new(menu::Select::new(mode, 1, &app.roster, app.seed))));
        }
        Some(m @ ("versus" | "versus-vs" | "versus-practice")) => {
            let mode = match m {
                "versus-vs" => Mode::Versus,
                "versus-practice" => Mode::Practice,
                _ => Mode::Arcade,
            };
            let at = |k: usize| app.roster.index_of(id(&pv["versus"][k])).unwrap_or(0);
            let (a, b) = (at(0), at(1));
            app.screen = Some(Screen::Versus {
                setup: FightSetup { mode, players: [(a, 0), (b, 1)], stage: 0, difficulty: 1, level: 0, handicap: [100; 2], ball: None, partners: None },
                ladder: Vec::new(),
                frame: 0,
                number: 1,
                extra: Box::new(menu::VsExtra { humans: 1, ..Default::default() }),
            });
        }
        Some("winpose") => {
            // CPU against CPU (--models, --stage) until the first win pose, then --frames more steps
            let idx = |m: usize| app.roster.characters.iter().position(|c| c.costumes.contains(&m)).unwrap_or(0);
            let cos = |m: usize| app.roster.characters[idx(m)].costumes.iter().position(|&x| x == m).unwrap_or(0);
            let players = [(idx(app.models[0]), cos(app.models[0])), (idx(app.models[1]), cos(app.models[1]))];
            app.load(&r, Some(FightSetup { mode: Mode::Watch, players, stage: app.stage, difficulty: 2, level: 9, handicap: [100; 2], ball: None, partners: None }), Vec::new())?;
            app.renderer = Some(r);
            for _ in 0..60 * 60 * 6 {
                app.step();
                if app.fight.as_ref().is_some_and(|f| matches!(f.bout.phase, Phase::Result { winner: Some(_) })) {
                    break;
                }
            }
            return Ok(Steps::WinPose);
        }
        // Tekken 4's fight (Tekken 4 the main game; --stage a Tekken 4 arena, --p1 / --p2 scripts), N frames in; its
        // front end with `t4front`
        Some("t4" | "t4front") if app.room.is_some() => {}
        Some(s @ ("t4" | "t4front")) => {
            app.renderer = Some(r);
            if s == "t4" {
                app.start_t4()?;
            } else {
                app.start_t4_front()?;
            }
            return Ok(Steps::T4);
        }
        // Tekken Tag's main menu (--keys go on from it)
        Some("ttt-menu") => app.screen = Some(Screen::Ttt(Box::new(ttt::Front::menu()))),
        // Tekken Tag's ending (--variant E, --costume N; --roll: the staff roll first), or its EMBU (--variant: the
        // cast), N frames in
        Some(which @ ("ttt-ending" | "ttt-embu")) => {
            let arg = |k: &str| arg(k).and_then(|v| v.parse().ok());
            app.renderer = Some(r);
            if which == "ttt-embu" {
                app.start_ttt_embu(arg("--variant").unwrap_or(0), ttt::Page::Title);
            } else {
                app.start_ttt_ending(arg("--variant").unwrap_or(1), arg("--costume").unwrap_or(0), flag("--roll"), ttt::Page::Title);
            }
            return Ok(Steps::Plain);
        }
        // Tekken Tag's ranking naming a new record (--variant 1: SURVIVAL's, 4 wins; 2: GAME OVER's CHARACTER USAGE,
        // Xiaoyu 3 picks and Eddy 1; 3: SURVIVAL RESULTS of 4 wins; 4: of none; else TIME ATTACK's, 6'00"00), over the
        // fight's arena (--stage)
        Some("ttt-name") => {
            app.load(&r, None, Vec::new())?;
            let variant = arg("--variant");
            let survival = matches!(variant.as_deref(), Some("1" | "3"));
            let score = match variant.as_deref() {
                Some("4") => 0,
                _ if survival => 4,
                _ => 21600,
            };
            let record = ttt::Record { score, members: vec![7, 4], name: String::new() };
            let page = match variant.as_deref() {
                Some("2") => {
                    ttt::set_progress(ttt::Progress { usage: vec![0, 0, 0, 0, 0, 0, 0, 3, 1], ..ttt::progress() });
                    ttt::Page::Records { page: 0, scroll: 0, attract: true }
                }
                Some("3" | "4") => {
                    let d = app.roster.ttt.clone().context("no Tekken Tag data")?;
                    let place = ttt::progress().survival_place(&d, &record);
                    ttt::Page::SurvivalResults { record, place, out: None, then: Box::new(ttt::Page::Title) }
                }
                _ => ttt::Page::NameEntry { survival, record, letter: 0, then: Box::new(ttt::Page::Title) },
            };
            app.screen = Some(Screen::Ttt(Box::new(ttt::Front { page, frame: 0 })));
        }
        // Tekken Tag's THEATER (--variant: the endings seen, a bit each)
        Some("ttt-theater") => {
            let seen = arg("--variant").and_then(|v| v.parse().ok()).unwrap_or(u64::MAX);
            ttt::set_progress(ttt::Progress { seen, ..ttt::progress() });
            app.screen = Some(Screen::Ttt(Box::new(ttt::Front { page: ttt::Page::Theater { cursor: [0, 0] }, frame: 0 })));
        }
        Some("bowl") => {
            // Tekken Bowl (`--variant 2`: two players, the previews' player and the next character; `3`: one, the
            // next character its partner), each throw scripted: steps until the hand is a little right of the
            // middle, a small turn left, CROSS for the spin and near the power meter's top; N frames in
            let variant = arg("--variant");
            let next = (previewed + 1) % app.roster.characters.len().max(1);
            let teams: Vec<ttt::Team> = match variant.as_deref() {
                Some("2") => vec![vec![(previewed, 0)], vec![(next, 0)]],
                Some("3") => vec![vec![(previewed, 0), (next, 0)]],
                _ => vec![vec![(previewed, 0)]],
            };
            app.renderer = Some(r);
            app.start_bowl(&teams)?;
            return Ok(Steps::Bowl(arg("--page")));
        }
        Some("embu") => {
            // the attract embu (`--variant N`), N frames in
            app.attract.variant = arg("--variant").and_then(|v| v.parse().ok()).unwrap_or(0);
            app.renderer = Some(r);
            app.start_embu()?;
            return Ok(Steps::Plain);
        }
        // TAG BRAWL: its modes; a mode's setup (--variant 0 free for all, 1 two on two, 2 tag arcade, 3 Ball 2 ON 2); tag: a match
        // of four CPUs (--variant 1: slot 1 is 1P; 2: free for all; 3: tag arcade, --level N its pair)
        // ONLINE's screen (--variant N: the way, --code: the room code or address)
        Some("online") => {
            let variant = arg("--variant").and_then(|v| v.parse().ok()).unwrap_or(0usize);
            let code = arg("--code");
            let mut o = onlinemenu::OnlineMenu::new(3, 1);
            o.preset(variant, code);
            app.screen = Some(Screen::Online(Box::new(o)));
        }
        Some("tag-modes") => app.screen = Some(Screen::TagModes { frame: 20, cursor: 0, difficulty: 1 }),
        Some("ball-modes") => app.screen = Some(Screen::BallModes { frame: 20, cursor: 0, difficulty: 1 }),
        Some("tag-setup") => {
            let variant = arg("--variant").and_then(|v| v.parse().ok()).unwrap_or(1usize);
            let mode = [tagrun::TagMode::Free, tagrun::TagMode::Teams, tagrun::TagMode::Arcade, tagrun::TagMode::Ball][variant.min(3)];
            app.screen = Some(Screen::Tag(Box::new(tagrun::TagSelect::new(&app.roster, 1, 1, mode))));
        }
        Some("tag") => {
            let variant = arg("--variant").and_then(|v| v.parse().ok()).unwrap_or(0u8);
            let mode = match variant {
                2 => tagrun::TagMode::Free,
                3 => tagrun::TagMode::Arcade,
                _ => tagrun::TagMode::Teams,
            };
            let slots = tagrun::TagSelect::new(&app.roster, 2, 1, mode).slots;
            let mut setup = tagrun::TagSetup { slots, difficulty: 2, mode, arcade: None };
            if mode == tagrun::TagMode::Arcade {
                let mut seed = 1;
                let mut a = tagrun::TagArcade::new(&app.roster, [(slots[0].character, slots[0].costume), (slots[1].character, slots[1].costume)], &mut seed);
                a.level = arg("--level").and_then(|v| v.parse().ok()).unwrap_or(0);
                setup.arcade = Some(a);
            }
            app.tag_stage = arg("--stage").and_then(|v| v.parse().ok());
            for (k, s) in setup.slots.iter_mut().enumerate() {
                s.player = (variant == 1 && k == 0).then_some(0);
            }
            app.renderer = Some(r);
            app.start_tag(setup);
            r = app.renderer.take().context("renderer")?;
        }
        Some("grid") => {
            let record = grid::VsRecord { wins: [3, 5], draws: 1 };
            app.screen = Some(Screen::Grid(Box::new(grid::GridSelect::new(app.roster.grid.clone(), 1, record))));
        }
        Some("practice-fight") => {
            let at = |k: usize| app.roster.index_of(id(&pv["practice"][k])).unwrap_or(0);
            let (a, b) = (at(0), at(1));
            let stage = app.roster.home_stage(app.roster.characters[b].id, 0);
            app.load(&r, Some(FightSetup { mode: Mode::Practice, players: [(a, 0), (b, 0)], stage, difficulty: 1, level: 5, handicap: [100; 2], ball: None, partners: None }), Vec::new())?;
        }
        Some("hud") => {
            let roster = &app.roster;
            let mut s = Screen::Select(Box::new(menu::Select::new(Mode::Arcade, 1, roster, app.seed)));
            let _ = s.key(0, Key::Button(0), roster, &mut app.seed);
            let fight = (0..200).find_map(|_| match s.tick(roster, &mut app.seed) {
                Outcome::Fight(setup, ladder) => Some((setup, ladder)),
                _ => None,
            });
            let Some((setup, ladder)) = fight else { anyhow::bail!("arcade did not start") };
            app.load(&r, Some(setup), ladder)?;
        }
        // --arcade: its VS screen, then the fight; --mode: started at the first step
        None if matches!(app.screen, Some(Screen::Versus { .. })) || app.pending_launch.is_some() || app.pending_replay.is_some() || app.room.is_some() => {}
        _ => app.load(&r, None, Vec::new())?,
    }
    app.renderer = Some(r);
    Ok(Steps::Keys)
}

/// Step number `step`.
pub fn step(app: &mut App, steps: &Steps, step: u64) {
    match steps {
        Steps::Keys => {
            app.keys.remove(&KeyCode::Backspace);
            while app.key_script.first().is_some_and(|(f, _, _)| *f <= step) {
                match app.key_script.remove(0) {
                    (_, p, Some(k)) => {
                        app.input_key(p, k);
                    }
                    (_, SELECT_KEY, None) => {
                        app.keys.insert(KeyCode::Backspace);
                    }
                    _ => {}
                }
            }
            // (a replay's seeks: at once, as each drawn frame does)
            app.replay_requests();
            if let Some(c) = app.audio.as_mut().and_then(|a| a.capture.as_mut()) {
                c.step = step;
            }
            app.step();
            log_in_wall(app, step);
        }
        Steps::Plain | Steps::WinPose => app.step(),
        Steps::T4 => {
            // (its pads read the keyboard: the key the player's layout has for it, held this step; the menus take it too)
            app.keys.clear();
            while app.key_script.first().is_some_and(|(f, _, _)| *f <= step) {
                if let (_, p, Some(k)) = app.key_script.remove(0) {
                    let layout = app.records.controls.keyboard.get(p.min(1)).map(|l| l.keys.clone()).unwrap_or_default();
                    app.keys.extend(layout.iter().filter(|(c, _)| c.menu_key() == Some(k)).filter_map(|(_, codes)| codes.first().copied()).take(1));
                    // (a movie's skip is the menu key's)
                    app.input_key(p, k);
                }
            }
            app.step();
        }
        Steps::Bowl(_) => bowl_step(app, step),
    }
}

/// A throw, scripted.
fn bowl_step(app: &mut App, f: u64) {
    let Some(b) = app.bowl.as_mut() else { return };
    let g = &b.scene.bowl;
    let press = |go: bool| if go && f.is_multiple_of(2) { kumite_sim::bowl::CROSS } else { 0 };
    let spot = 100.0 - g.players.get(g.current).map_or(0.0, |p| p.hand.x);
    let pad = match g.phase {
        kumite_sim::bowl::Phase::Position => Pad { left: g.x > spot, buttons: press(g.x <= spot), ..Pad::default() },
        kumite_sim::bowl::Phase::Aim => Pad { left: g.angle > -0x20, buttons: press(g.angle <= -0x20), ..Pad::default() },
        kumite_sim::bowl::Phase::Power => Pad { buttons: press(g.power >= 90.0), ..Pad::default() },
        _ => Pad::default(),
    };
    // (as played: recorded, SPECIAL EFFECTS' burst; and the hall's smoke)
    app.bowl_step(pad);
    if let Some(w) = app.scene.as_mut().and_then(|s| s.weather.as_mut()) {
        w.step();
    }
}

/// After the last step, before the picture.
pub fn end(app: &mut App, steps: &Steps) {
    if let Steps::Bowl(page) = steps {
        if let Some(b) = app.bowl.as_mut() {
            b.place();
        }
        // (`--page pause|top|options`: the pause, TOP 5 BOWLERS or BOWLING OPTIONS open)
        if let (Some(b), Some(page)) = (app.bowl.as_mut(), page.clone()) {
            b.pause = matches!(page.as_str(), "pause" | "top" | "options").then_some((0, 0));
            b.page = match page.as_str() {
                "top" => Some(BowlPage::Top(1, false)),
                "sheet" => Some(BowlPage::Top(0, true)),
                "options" => Some(BowlPage::Options(0)),
                "card" => Some(BowlPage::Card),
                "records" => Some(BowlPage::Records(Some((0, 3)))),
                _ => None,
            };
        }
    }
}

/// What the picture shows, for the checks that read the log.
pub fn tell(app: &App, steps: &Steps, frames: u64, size: [u32; 2]) {
    match steps {
        Steps::Keys => tell_match(app, frames, size),
        Steps::WinPose => {
            if let Some(f) = &app.fight {
                let w = match f.bout.phase {
                    Phase::Result { winner: Some(w) } => w,
                    _ => 0,
                };
                let fi = &f.bout.game.fight.fighters[w];
                log::info!("winpose: winner P{} {:?} pos {:?} camera {:?}", w + 1, fi.animation(&f.bout.game.fight.data), fi.position, f.bout.game.camera.view);
            }
        }
        Steps::T4 => {
            if let Some(run) = &app.t4 {
                let f = &run.fight;
                log::info!(
                    "t4 frame {}: moves {:?} frames {:?} health {:?} round {} wins {:?} {:?} hips {:?} camera {:?}",
                    run.frame,
                    f.fight.p.iter().map(|x| x.mv).collect::<Vec<_>>(),
                    f.fight.p.iter().map(|x| x.frame).collect::<Vec<_>>(),
                    f.fight.p.iter().map(|x| x.health).collect::<Vec<_>>(),
                    f.round,
                    f.wins,
                    f.phase,
                    f.hips(),
                    f.fight.camera()
                );
            }
        }
        Steps::Plain => {
            if let Some(s) = app.ttt_ending.as_ref().and_then(|e| e.scene.as_ref()) {
                log::info!("ending {:?} frame {}: camera {:?}, slots {:?}", s.ending, s.frame(), s.camera(), (0..2).map(|k| s.pose(k).map(|p| (p.0, p.1[0].w_axis))).collect::<Vec<_>>());
            }
            if let Some(e) = &app.embu {
                log::info!("embu frame {}: models {:?}", e.scene.frame(), e.scene.models);
            }
        }
        Steps::Bowl(_) => {
            if let Some(b) = &app.bowl {
                let g = &b.scene.bowl;
                log::info!(
                    "bowl frame {}: {:?}, player {}, ball {:?}, standing {}, replay {}/{}, cards {:?}",
                    g.frame,
                    g.phase,
                    g.current,
                    g.ball.pos,
                    g.standing(),
                    g.replay.on,
                    g.replay.left,
                    g.cards
                );
            }
        }
    }
}

fn tell_match(app: &App, frames: u64, size: [u32; 2]) {
    // where each fighter's shadow lies in the picture (pixels): the floor under its hips and where the light carries
    // them onto the floor (the shadow test measures what darkens there against the same shot --no-shadows)
    if let (Some(fight), Some(vp)) = (&app.fight, app.hud.view_proj) {
        let [w, h] = size.map(|v| v as f32);
        let px = |p: glam::Vec3| {
            let s = vp.project_point3(p);
            [(s.x + 1.0) * w / 2.0, (1.0 - s.y) * h / 2.0]
        };
        let t = app.scene.as_ref().and_then(|s| s.shadow).map_or(glam::Vec3::Y, |s| s.toward);
        let g = &fight.bout.game;
        let spots: Vec<[[f32; 2]; 2]> = (0..2)
            .map(|i| {
                let (pose, place) = g.pose(i);
                let hips = place.transform_point3(pose.get(g.bodies[i].root).map_or(glam::Vec3::ZERO, |m| m.w_axis.truncate()));
                [px(hips.with_y(0.0)), px(hips - t * (hips.y / t.y.max(0.01)))]
            })
            .collect();
        log::info!("shadow spots {spots:?}");
    }
    if let Some(fight) = &app.fight {
        let g = &fight.bout.game;
        let f = &g.fight;
        let hp = |i: usize| f.fighters[i].health / kumite_sim::ONE;
        let (a0, f0) = f.fighters[0].animation(&f.data);
        let (a1, f1) = f.fighters[1].animation(&f.data);
        log::info!("after {frames} frames: P1 {a0}@{f0} hp {} | P2 {a1}@{f1} hp {} | {:?} | {:?} wins {:?}", hp(0), hp(1), f.state, fight.bout.phase, fight.bout.wins);
        log::info!("camera {:?} (intro {}); samples {:?}", g.camera.view, g.camera.in_intro(), g.camera_samples());
        // (a Tekken 4 arena: each fighter's lowest node and the ground under its root, m; t4_feet's test reads them)
        if let Some(s) = app.scene.as_ref().filter(|s| !s.ground.is_empty()) {
            for i in 0..2 {
                let (mut pose, place) = g.pose(i);
                fight.sway(i, &mut pose, place);
                let place = g.plant_feet(i, &mut pose, place);
                let feet = pose.iter().map(|m| (place * *m).w_axis.y).fold(f32::MAX, f32::min);
                let ground = kumite_assets::ground_at(s.ground.as_chunks::<3>().0, place.w_axis.x, place.w_axis.z, 0.6);
                let (root, floor) = (f.fighters[i].root(), f.fighters[i].floor);
                let out = f.walls.as_ref().is_some_and(|w| w.blocked(root));
                log::info!("feet {i}: {feet:.3} ground {ground:?} at {:.2} {:.2} floor {floor:.0} out {out}", place.w_axis.x, place.w_axis.z);
                // (each foot's skin: its lowest vertex against the ground under that vertex, m, + floats, - sinks; and
                // its lowest vertex over the fight's floor in the motion as it is, its own clearance)
                let ch = &g.bodies[i].character;
                let (own_pose, own_place) = g.pose(i);
                for foot in ["foot_A", "foot_B", "head", "forearm_A", "forearm_B"] {
                    let Some(j) = ch.joints.iter().position(|&n| ch.nodes.get(n).is_some_and(|n| n.name == foot)) else { continue };
                    let skinned = |skin: &[glam::Mat4]| {
                        (ch.vertices.iter())
                            .filter(|v| v.joints.iter().zip(v.weights).any(|(&k, w)| k as usize == j && w > 0.5))
                            .map(|v| (0..4).map(|k| skin.get(v.joints[k] as usize).map_or(glam::Vec3::ZERO, |m| m.transform_point3(v.pos.into()) * v.weights[k])).sum::<glam::Vec3>())
                            .collect::<Vec<_>>()
                    };
                    let own = skinned(&ch.skin_matrices(&own_pose, own_place)).iter().map(|p| p.y).fold(f32::MAX, f32::min) - g.shown_floor(i);
                    let points = skinned(&ch.skin_matrices(&pose, place));
                    let actor = g.display.map_or(root, |d| d[i].root) / tekken::UNITS;
                    let mut wall = f32::INFINITY;
                    for &[x, z, bx, bz, nx, nz] in f.walls.iter().flat_map(|w| &w.segments) {
                        let a = glam::Vec2::new(x, z);
                        let n = glam::Vec2::new(nx, nz);
                        let ab = glam::Vec2::new(bx, bz) - a;
                        if (glam::Vec2::new(actor.x, actor.z) - a).dot(n) < 0. || ab.length_squared() < 1e-9 {
                            continue;
                        }
                        for p in &points {
                            let q = glam::Vec2::new(p.x, p.z) - a;
                            if (0.0..=ab.length_squared()).contains(&q.dot(ab)) {
                                wall = wall.min(q.dot(n));
                            }
                        }
                    }
                    let low = points
                        .into_iter()
                        .map(|p| (p, kumite_assets::ground_at(s.ground.as_chunks::<3>().0, p.x, p.z, p.y + 0.6).unwrap_or(0.0)))
                        .min_by(|a, b| (a.0.y - a.1).total_cmp(&(b.0.y - b.1)));
                    if let Some((p, gr)) = low {
                        log::info!("skin contact {i} {foot} floor {:.4} wall {wall:.4}", p.y - gr);
                        if !foot.starts_with("foot_") {
                            continue;
                        }
                        log::info!("sole {i} {foot}: {:.3} ground {gr:.3} gap {:.3} own {own:.3} at {:.2} {:.2}", p.y, p.y - gr, p.x, p.z);
                    }
                }
            }
        }
    }
    // a replay: where it is, and what shows (the seek's integration test compares these)
    if app.replay_view.is_some() {
        let hud = app.tag.as_ref().map_or_else(|| format!("{:?}", app.hud.state), |t| format!("{:?}", t.hud));
        log::info!("replay at step {}, state {:016x}, HUD {hud}", app.replay_played(), app.match_hash());
    }
    if let Some(t) = &app.tag {
        let g = &t.game;
        let hp: Vec<i32> = g.melee.actors.iter().map(|f| f.health / kumite_sim::ONE).collect();
        log::info!("tag after {frames} frames: hp {hp:?} targets {:?} {:?} wins {:?} round {}", g.melee.target, g.phase, g.wins, g.round);
    }
}
