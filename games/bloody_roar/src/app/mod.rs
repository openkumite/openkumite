//! The two PS1 games: the session's 60 Hz loop, loading, sound, drawing the state.
//!
//! `mod.rs`: `App`, `begin_session`, `start_up`, `tick`; `stepping.rs`: a step; `requests.rs`: what a step asks for;
//! `keys.rs`: the debug keys; `overlay.rs`: the lines over the picture; `draw.rs`: a picture; `net_menu.rs`: the NETWORK
//! menu's page (its other side in `netplay.rs`); `br3.rs`: the PS2 game's own loop; `shell.rs`: the pak's entry.

pub mod br3;
mod debug_env;
mod draw;
mod input;
mod keys;
mod net_menu;
mod netplay;
mod overlay;
mod playback;
mod replay_menu;
mod replay_store;
mod replays;
mod requests;
mod saves;
mod shell;
mod stepping;
mod tools;

use crate::fight::fight_data;
use crate::frontend::options;
use crate::present::{fight_scene, front_vram};
use crate::session::{self, Cheat, FrameInput};
use crate::{assets, audio, formats, frontend, render};
use debug_env::DebugEnv;
use overlay::wrap;
use std::{cell::RefCell, collections::VecDeque, rc::Rc, sync::Arc};

/// What a load brought, taken before the next step.
enum UserEvent {
    /// the startup's data (netplay: a direct fight's match alone): the session starts
    Ready(Box<(Option<frontend::FrontData>, Option<fight_data::Loaded>)>),
    /// the match asked for (`Request::Load`); dropped, as `Music` and `Fetched` are, when a state was put back since
    /// it was asked for (`epoch` ≠ `App::restore_gen`), and, as `Fetched` is, when a later request replaced it (its
    /// number ≠ `App::load_seq` / `fetch_seq`)
    Loaded(Box<fight_data::Loaded>, u32, u32),
    /// a music track loaded: played from `secs` in, looped when `looped`
    Music {
        m: Arc<formats::music::Music>,
        looped: bool,
        secs: f64,
        epoch: u32,
    },
    /// files asked for by the front end (`frontend::Event::Fetch`)
    Fetched(Vec<(String, Vec<u8>)>, u32, u32),
    Failed(String),
    /// a direct fight's match for a replay played from the list (dropped when `epoch` ≠ `App::restore_gen`)
    ReplayData(Box<fight_data::Loaded>, u32),
    /// that match did not load (dropped as `ReplayData`)
    ReplayFailed(String, u32),
}

#[derive(Clone, Default)]
struct Queue(Rc<RefCell<VecDeque<UserEvent>>>);
impl Queue {
    fn send(&self, e: UserEvent) {
        self.0.borrow_mut().push_back(e);
    }
    fn next(&self) -> Option<UserEvent> {
        self.0.borrow_mut().pop_front()
    }
}

struct App {
    assets: assets::Assets,
    events: Queue,
    renderer: render::ConsolePass,
    /// what the session started from (built once in `run`; the fights take its debug setup)
    start: crate::session::SessionStart,
    /// the game data's content id once the start read it (`UserEvent::Content`, `content_found`): the new sessions'
    /// (`SessionStart::content`), a replay's check; None before
    content: Option<u32>,
    audio: audio::Audio,
    /// the logic: changed only by `session::step`
    state: session::GameState,
    /// the static data the steps read: the front end's, the fight's (or the loaded match), the backdrop's, the
    /// fetched files
    store: session::AssetStore,
    /// the GPU objects of the fight and of the attract demo's fight kept behind the ranking
    view: Option<fight_scene::FightView>,
    backdrop_view: Option<fight_scene::FightView>,
    /// the next step's `FrameInput` flags: the load / fetch that completed, the card store
    flags: u8,
    /// the debug key cheats for the next step, in the order pressed
    cheats: Vec<Cheat>,
    /// the front end's VRAM image and movie media, derived from the state (`present::front_vram::VramView`)
    vram_view: front_vram::VramView,
    /// fight requested by the front end, loaded after the VS screen has been drawn
    load_req: Option<frontend::LoadSpec>,
    load_wait: u32,
    paused: bool,
    keys: u16,
    keys2: u16,
    /// Shift is held
    shift: bool,
    /// keys pressed since the last game tick (a press and release inside one frame still count)
    latch: [u16; 2],
    /// pads 3 / 4 as read (gamepads only; engine addition, the team battle: `FrameInput::ext`)
    ext: [u16; 2],
    /// the debug env hooks (OKB_SCRIPT, OKB_FESCRIPT, OKB_SHOTS, OKB_LOCKSTEP…), read once at start
    env: DebugEnv,
    // debug tools (platform/support.rs, tools.rs)
    overlay: bool,
    fast: bool,
    /// a short message on screen: (text, frames left)
    toast: Option<(String, u32)>,
    /// engine-only preferences (OPTIONS → GRAPHICS, F5, Alt+Enter), saved apart from the memory card data
    prefs: options::Prefs,
    /// EXIT GAME was chosen: quit after this frame's steps (engine addition)
    exit_req: bool,
    /// `--replay`, until the game is there
    replay_asked: Option<String>,
    /// debug OKB_STATEHASH: the state's hash after every step
    hashes: session::HashTrace,
    /// debug OKB_ROLLBACK=N (desktop): the rollback test after every step; a frame's log is its input and cheats
    rollback: Option<session::rollback::Rollback<(FrameInput, Vec<Cheat>)>>,
    /// the debug tools (OKB_DEBUG=1 / --debug / `?debug=1`: pause and step everywhere, save slots, rewind)
    tools: Option<tools::Tools>,
    /// +1 whenever the debug tools put a state back: a load, fetch or music asked for before is dropped when it
    /// completes (the restored state asks again for what it waits on)
    restore_gen: u32,
    /// a direct fight's costumes (debug OKB_COSTUME; a replay's)
    costume: [u8; 2],
    /// the numbers of the last `Request::Load` and `Request::Fetch`: a completion of an earlier one is dropped
    load_seq: u32,
    fetch_seq: u32,
    /// the session's always-on recording (`replays`); None in a playback and once stopped
    rec: Option<session::replay::Recorder>,
    /// the replay played back (--replay, or PLAY on the replay list)
    player: Option<replays::Playback>,
    /// the replay files (desktop folder, browser storage)
    replays: replay_store::Store,
    /// the replay list (the mode menu's REPLAY; the session waits meanwhile)
    browser: Option<replay_menu::Browser>,
    /// the live session put aside while a replay from the list plays
    live: Option<Box<replays::Live>>,
    /// pad bits held when the list closed: kept from the session until released
    swallow: u16,
    /// 60 Hz frames of the list and the playback controls (debug OKB_UISCRIPT / OKB_UISHOTS)
    ui_frame: u64,
    /// the netplay session (`--host` / `--join`, `--signal` + `--room`): every step's input comes from it
    net: Option<crate::net::Netplay>,
    net_ui: netplay::NetUi,
}

impl App {
    /// OKB_TEAM's battle (engine addition, debug): not in netplay or a playback.
    fn team_debug(&self) -> Option<debug_env::TeamDebug> {
        self.env.team.clone().filter(|_| self.player.is_none() && !self.net_ui.netplay)
    }

    /// The session's state from `start` and the store (the startup's data in it): the recording, the debug tools'
    /// history and the rollback test start from it; netplay's timeout counts from here.
    fn begin_session(&mut self) {
        let mut out = session::Out::new(self.audio.logging());
        let prefs = self.logic_prefs();
        self.state = match (self.team_debug(), self.store.fight.as_deref()) {
            // OKB_TEAM (engine addition, debug): the team battle (not recorded: a replay holds a match or the front end)
            (Some(t), Some(data)) if data.team.is_some() => {
                let cpu = std::array::from_fn(|k| k >= t.humans);
                session::new_team_state(&self.start, data, t.mode, cpu)
            }
            _ => session::new_state(&self.start, &self.store.assets(prefs), &mut out),
        };
        log::info!("session: started ({:?}, simulation v{})", self.start.entry, self.start.sim_version);
        if let Some(n) = &mut self.net {
            n.begin(crate::perf_now());
        }
        self.net_ui.started = true;
        // the recording (none in a playback)
        if self.player.is_some() {
            self.playback_started();
        } else if self.state.team.is_none() {
            self.rec = Some(session::replay::Recorder::new(&self.start, prefs, self.costume));
        }
        if let Some(rb) = &mut self.rollback {
            rb.start(&self.state);
        }
        if let Some(t) = &mut self.tools {
            t.rewind.start(&self.state);
        }
        self.audio.apply(&mut out.audio);
    }
}

impl App {
    /// The session waiting for its data (`start_up`). `br1`: the first game's own ladder over the second's engine.
    /// `fight`: a match at once (P1, P2, the stage), no menus.
    fn new(assets: assets::Assets, br1: bool, locked: bool, debug: bool, rate: f64, fight: Option<(String, String, String)>) -> Self {
        let mut env = DebugEnv::read();
        let tools = debug.then(|| tools::Tools::new(std::mem::take(&mut env.debugkeys)));
        if tools.is_some() {
            log::info!("debug tools on: {}", tools::HELP);
        }
        let mut start = env.start(fight, locked, assets::extras::present(&assets), assets::manifest::br1_install_id(&assets));
        if br1 && matches!(start.entry, session::Entry::Intro | session::Entry::Title) {
            start.entry = session::Entry::BloodyRoar;
        }
        let prefs = options::Prefs::from_stored(saves::prefs());
        let mut app = App {
            assets,
            events: Queue::default(),
            renderer: render::ConsolePass::new([1280, 720]),
            start,
            content: None,
            audio: audio::Audio::offline(rate),
            state: session::GameState::default(),
            store: session::AssetStore::default(),
            view: None,
            backdrop_view: None,
            flags: 0,
            cheats: Vec::new(),
            vram_view: Default::default(),
            load_req: None,
            load_wait: 0,
            paused: false,
            keys: 0,
            keys2: 0,
            shift: false,
            latch: [0; 2],
            ext: [0; 2],
            env,
            overlay: debug,
            fast: false,
            toast: None,
            prefs,
            exit_req: false,
            replay_asked: None,
            hashes: session::HashTrace::from_env(&crate::base::env::name("STATEHASH")),
            rollback: session::rollback::Rollback::from_env(&crate::base::env::name("ROLLBACK")),
            tools,
            restore_gen: 0,
            costume: fight_data::direct_costume(),
            load_seq: 0,
            fetch_seq: 0,
            rec: None,
            player: None,
            replays: replay_store::Store,
            browser: None,
            live: None,
            swallow: 0,
            ui_frame: 0,
            net: None,
            net_ui: netplay::NetUi::default(),
        };
        app.present_prefs();
        app
    }

    /// The front end's data (or a debug fight's), then `UserEvent::Ready`.
    fn start_up(&mut self) {
        let (assets, team, sim_version, costume) = (&self.assets, self.team_debug(), self.start.sim_version, self.costume);
        let loaded = pollster::block_on(async {
            // (data without a content id: convert it again)
            let content = assets::manifest::install_id(assets).await?;
            let data = if let Some(t) = team {
                let chr = [0, 1, 2, 3].map(|k| t.chars[k].as_str());
                (None, Some(fight_data::load_team(assets, chr, t.costumes(), &t.stage, sim_version).await?))
            } else if let session::Entry::DirectFight { p1, p2, stage } = &self.start.entry {
                (None, Some(fight_data::load_match(assets, [p1, p2], costume, stage, false, sim_version).await?))
            } else {
                (Some(frontend::load(assets).await?), None)
            };
            Ok::<_, String>((content, data))
        });
        self.events.send(match loaded {
            Ok((id, data)) => {
                log::info!("game data: content id {id:08x}");
                (self.content, self.start.content) = (Some(id), Some(id));
                UserEvent::Ready(Box::new(data))
            }
            Err(e) => UserEvent::Failed(e),
        });
    }

    /// What the loads brought. Loading is an input: the next step applies it (`FrameInput::LOADED` / `FETCHED`).
    fn arrived(&mut self) {
        while let Some(ev) = self.events.next() {
            match ev {
                UserEvent::Ready(b) => {
                    let (front, loaded) = *b;
                    if let Some(loaded) = loaded {
                        self.view = Some(fight_scene::FightView::new(&mut self.renderer, &loaded, &mut self.audio));
                        self.store.fight = Some(Arc::new(loaded));
                    }
                    if let Some(data) = front {
                        self.audio.load_front_banks(&data.banks);
                        self.store.front = Some(Arc::new(data));
                    }
                    self.begin_session();
                    if let Some(name) = self.replay_asked.take()
                        && let Err(e) = self.play_asked(&name)
                    {
                        kumite_sdk::exit(&e);
                    }
                }
                UserEvent::Loaded(_, epoch, _) | UserEvent::Fetched(_, epoch, _) if epoch != self.restore_gen => {
                    log::info!("debug: a load / fetch asked for before a state was put back: dropped");
                }
                UserEvent::Loaded(_, _, n) if n != self.load_seq => log::info!("a match load replaced by a later one: dropped"),
                UserEvent::Fetched(_, _, n) if n != self.fetch_seq => log::info!("a fetch replaced by a later one: dropped"),
                // a load finishing while a fight runs would swap its data: nothing asks for one then
                UserEvent::Loaded(..) if self.state.fight.is_some() || self.state.team.is_some() => log::warn!("a match loaded during a fight: ignored"),
                UserEvent::Loaded(b, ..) => {
                    self.store.fight = Some(Arc::from(b));
                    self.flags |= FrameInput::LOADED;
                }
                UserEvent::Music { m, looped, secs, epoch } => {
                    if epoch == self.restore_gen {
                        self.audio.play_music_from(m, looped, secs);
                    }
                }
                UserEvent::Fetched(files, ..) => {
                    self.audio.log(|| format!("fetched {}", files.len()));
                    self.store.files.extend(files.into_iter().map(|(n, b)| (n, b.into())));
                    self.flags |= FrameInput::FETCHED;
                }
                UserEvent::Failed(e) => {
                    log::error!("{e}");
                    kumite_sdk::exit(&e);
                }
                UserEvent::ReplayData(l, epoch) => {
                    if epoch == self.restore_gen && self.player.is_some() {
                        self.store.fight = Some(Arc::from(l));
                        self.start_session();
                    }
                }
                UserEvent::ReplayFailed(_, epoch) if epoch != self.restore_gen || self.player.is_none() => {}
                UserEvent::ReplayFailed(e, _) => {
                    log::warn!("replay: {e}");
                    self.toast = Some((format!("cannot play: {e}"), 300));
                    let held = [self.keys, self.keys2];
                    self.exit_req |= self.end_playback(held);
                }
            }
        }
    }

    /// 1/60 s with what the players did.
    fn tick(&mut self, d: &kumite_sdk::Devices) {
        self.arrived();
        let gamepads = input::pads(d);
        let taps = input::pressed(d);
        self.ext = [gamepads[2] | taps[2], gamepads[3] | taps[3]];
        self.device_events(d);
        let held = [self.keys | gamepads[0], self.keys2 | gamepads[1]];
        let pads: [u16; 2] = std::array::from_fn(|k| held[k] | self.latch[k] | taps[k]);
        // debug OKB_DEBUGKEYS: the tools' keys due at this tick
        for a in self.tools.as_ref().map(|t| t.due()).unwrap_or_default() {
            self.tool_action(a);
        }
        // Backspace held (the debug tools): back instead of on, at the same 60 Hz
        let rewinding = self.tools.as_ref().is_some_and(|t| t.rewinding.is_some());
        self.net_connect_tick();
        if let Some(n) = &mut self.net {
            n.poll(crate::perf_now());
        }
        if rewinding {
            self.rewind_tick();
        } else if self.net_ui.started && !self.paused {
            self.steps(pads);
            self.latch = [0; 2];
        }
        self.net_tick();
        if let Some((_, n)) = &mut self.toast {
            *n = n.saturating_sub(1);
            if *n == 0 {
                self.toast = None;
            }
        }
        if let Some(t) = &mut self.tools {
            t.drawn += 1;
        }
        // a replay played to its end: back to the list it was played from
        if self.player.as_ref().is_some_and(|pb| pb.ended) && self.end_playback(held) {
            self.exit_req = true;
        }
        // the fight loads after the VS screen has been drawn (the PS1 keeps that frame up while loading); not while the
        // debug tools rewind (each step back puts back what was under way)
        if self.load_req.is_some() && !rewinding {
            self.load_wait += 1;
            if self.load_wait >= 3 {
                self.start_load();
            }
        }
    }

    /// This tick's steps: of the page that is up, or of the session (several while a replay skips or seeks).
    fn steps(&mut self, pads: [u16; 2]) {
        // netplay: this side's clock leads the other's, this step slot passes
        if self.net.as_mut().is_some_and(|n| n.ahead()) {
            return;
        }
        // the NETWORK menu and the replay list: no session steps, the page's frame
        if self.net_ui.menu.is_some() {
            return self.net_menu_tick(pads);
        }
        // a netplay session of the NETWORK menu that ends after this frame: no more steps of it
        if self.net_ui.leaving() {
            return;
        }
        if self.browser.is_some() {
            return self.list_tick(pads);
        }
        let mut n = if self.fast { 4 } else { 1 };
        // a playback: its controls (the pads) give the steps; a skip to its match or a seek runs fast
        if self.player.is_some() {
            n = self.playback_tick(pads);
            if self.player.is_none() {
                return;
            }
        }
        // netplay: the slots a stall held back are caught up after it, a few at most
        if self.net.is_some() {
            n = 1 + std::mem::take(&mut self.net_ui.behind);
        }
        let skipping = self.replay_skipping();
        if skipping {
            n = replays::SKIP_STEPS;
        }
        for k in 0..n {
            let ran = self.step(pads);
            if self.net.is_some() && !ran {
                self.net_ui.behind = (n - k).min(netplay::CATCH_UP);
                return;
            }
            // a playback that waits for a load or fetch (delivered before the next tick), or whose skip just reached the
            // match: no more steps in this tick; nor once the session asked for a page or left its netplay session
            if self.player.is_some() && (!ran || skipping && !self.replay_skipping()) || self.browser.is_some() || self.net_ui.menu.is_some() || self.net_ui.leaving() {
                return;
            }
        }
    }

    /// The keyboard since the last tick: the pads' keys held and tapped, the debug keys.
    fn device_events(&mut self, d: &kumite_sdk::Devices) {
        // (all the files picked at once: one message)
        let files: Vec<_> = d.events.iter().filter_map(|e| if let kumite_sdk::Event::File { name, data } = e { Some((name.clone(), data.clone())) } else { None }).collect();
        if !files.is_empty() {
            self.imported(files);
        }
        for e in &d.events {
            if *e == kumite_sdk::Event::Blurred {
                (self.keys, self.keys2, self.latch, self.shift) = (0, 0, [0; 2], false);
                self.end_rewind();
            }
            if let Some((k, down, repeat)) = input::key(e) {
                self.key(k, down, repeat);
            }
        }
    }
}

/// Each pad's big and small motor as a step gives them, the second number its level: on until the next one.
fn rumble(vib: [[(u8, u8); 2]; 2]) {
    for (port, [big, small]) in vib.into_iter().enumerate() {
        kumite_sdk::rumble(port as u8, f32::from(big.1) / 255., if small.1 != 0 { 0.75 } else { 0. });
    }
}
