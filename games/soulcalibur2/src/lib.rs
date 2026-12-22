//! Soulcalibur II as a game pak: menus, modes, cinematics, matches and their picture. The match's rules are
//! `kumite_game::soulcalibur2`; the disc's data is the pak's `assets`.
mod cinema;
mod cloth;
mod correctives;
mod effects;
mod expression;
pub mod gpu;
mod hair;
mod hud;
mod light;
mod master;
mod performance;
mod portrait;
mod practice;
mod replay;
pub mod roster;
mod scenery;
pub mod soundtrack;
pub mod view;
mod voices;
use anyhow::{Context, Result};
use gpu::Sdk;
use kumite_game::soulcalibur2::{
    data,
    series::{arcade_opponent, Mode, Pick, Series},
    Fight, STAGES,
};
use kumite_sdk::ui::{vec2, Align2, Color32, FontId, Painter};
use kumite_sdk::{
    button,
    versus::{Kind, Rollback, Versus},
    Input, Key,
};
use kumite_sim::input::Pad;
use ok_soulcalibur2_converter::{fighter_slot, FIGHTER_IDS};
use performance::{Cut, Shot};
use std::path::{Path, PathBuf};

const ROOT: &str = "assets";
/// Interleaved stereo at 48 kHz.
type Clip = std::sync::Arc<[f32]>;

pub(crate) fn touch() -> bool {
    kumite_sdk::preferences().touch
}
pub(crate) fn saved<T: serde::de::DeserializeOwned + Default>(name: &str) -> T {
    kumite_sdk::saved(name).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
pub(crate) fn keep(name: &str, value: &impl serde::Serialize) {
    if let Ok(b) = serde_json::to_vec(value) {
        kumite_sdk::save(name, &b);
    }
}
fn pad(bits: u16) -> Pad {
    let on = |b| bits & b != 0;
    Pad { up: on(button::UP), down: on(button::DOWN), left: on(button::LEFT), right: on(button::RIGHT), buttons: (bits & 15) as u8, start: on(button::START) }
}
fn bits(p: Pad) -> u16 {
    let flags = [p.up, p.down, p.left, p.right, p.start];
    flags.iter().enumerate().fold(u16::from(p.buttons & 15), |bits, (i, on)| bits | u16::from(*on) << (4 + i))
}

/// The best runs, as the engine kept them before: names are for the games that ask for them.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Records {
    /// Each fighter's fewest ticks.
    time_attack: Vec<(u32, String)>,
    /// The fighter and the wins, best first.
    survival: Vec<(usize, u32, String)>,
}
impl Records {
    fn load(fighters: usize) -> Self {
        let mut r: Self = saved("records");
        r.time_attack.resize(fighters, (u32::MAX, String::new()));
        r.survival.resize(10, (0, 0, String::new()));
        r
    }
    fn time_attack(&mut self, fighter: usize, ticks: u32) -> bool {
        let Some(best) = self.time_attack.get_mut(fighter).filter(|r| ticks < r.0) else { return false };
        *best = (ticks, "   ".into());
        true
    }
    fn survival(&mut self, fighter: usize, wins: u32) -> bool {
        let Some(i) = self.survival.iter().position(|e| e.1 < wins) else { return false };
        self.survival.insert(i, (fighter, wins, "   ".into()));
        self.survival.truncate(10);
        true
    }
}

/// A match as both players must see it.
#[derive(Clone)]
struct Bout(Fight);
impl Rollback for Bout {
    fn hash(&self) -> u64 {
        self.0.checksum(0)
    }
    fn play(&mut self, pads: [u16; 2]) {
        self.0.step(pads.map(pad));
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    Title,
    Mode,
    TeamSize,
    Master,
    Roster,
    Arena,
    Fight,
}

struct Play {
    polished: bool,
    root: PathBuf,
    names: Vec<String>,
    screen: Screen,
    mode: Mode,
    campaign: master::Campaign,
    cpu_level: usize,
    picks: [usize; 2],
    unlock_all: bool,
    skip_intro: bool,
    outfits: [usize; 2],
    p2_outfit_selected: bool,
    ready: [bool; 2],
    stage: usize,
    fight: Option<Fight>,
    versus: Option<Versus<Bout>>,
    replay: replay::Replay,
    training: practice::Training,
    scene: Option<view::Scene>,
    cut: Option<Cut>,
    preview: Option<view::Preview<Sdk>>,
    art: hud::Art,
    paused: bool,
    tick: usize,
    series: Series,
    team_size: usize,
    new_record: bool,
    records: Records,
    announcer: voices::Announcer,
    sounds: [Option<Clip>; 8],
    voices: [voices::Bank; 2],
    name: Option<Clip>,
    cue: Option<usize>,
    cinema: Option<Box<cinema::Player>>,
    reel: usize,
    track: soundtrack::Background,
    demo: Option<Demo>,
}
// The first eight slots are full-detail costumes. The next eight contain
// their low-detail counterparts, which do not belong in the picker.
pub fn costume_count(root: &Path, fighter: usize) -> usize {
    let base = ok_soulcalibur2_converter::fighter_slot(fighter);
    (1..8).find(|i| !kumite_fs::exists(&root.join(format!("olk/4-{}.bin", base + i)))).unwrap_or(8)
}

fn default_outfit(mode: Mode, picks: [usize; 2], seat: usize, count: usize) -> usize {
    // A CPU rival and the Practice dummy use their primary model. Keep
    // the second colour for a mirror and for two-controller selection.
    if mode.versus() || picks[0] == picks[1] {
        seat.min(count.saturating_sub(1))
    } else {
        0
    }
}

impl Play {
    fn new(root: &Path, args: &[String]) -> Result<Self> {
        let names = data::roster(root)?;
        let opt = |key: &str| args.windows(2).find(|p| p[0] == key).map(|p| p[1].as_str());
        let mut picks = [0, 2];
        for (i, key) in ["--p1", "--p2"].into_iter().enumerate() {
            if let Some(name) = opt(key) {
                picks[i] = names.iter().position(|s| s.eq_ignore_ascii_case(name)).context("unknown Soulcalibur II fighter")?;
            }
        }
        let stage = if let Some(v) = opt("--arena") {
            let id = v.parse::<usize>()?;
            STAGES.iter().position(|s| *s == id).context("unknown stage record")?
        } else {
            0
        };
        let flag = |k: &str| args.iter().any(|s| s == k);
        let unlock_all = kumite_sdk::preferences().unlock_all;
        let screen = if flag("--modes") {
            Screen::Mode
        } else if flag("--select") {
            Screen::Roster
        } else if flag("--stages") {
            Screen::Arena
        } else if flag("--fight") {
            Screen::Fight
        } else {
            Screen::Title
        };
        let mode = if flag("--weapon-master") {
            Mode::WeaponMaster
        } else if flag("--vs-team") {
            Mode::VersusTeam
        } else if flag("--team-battle") {
            Mode::Team
        } else if flag("--time-attack") {
            Mode::TimeAttack
        } else if flag("--survival") {
            Mode::Survival
        } else if flag("--vs") {
            Mode::Versus
        } else if flag("--practice") {
            Mode::Practice
        } else if flag("--watch") {
            Mode::Watch
        } else {
            Mode::Arcade
        };
        let mut outfits = [0; 2];
        for (seat, flag) in ["--p1-costume", "--p2-costume"].iter().enumerate() {
            let count = costume_count(root, picks[seat]);
            let selected = opt(flag).map(str::parse::<usize>).transpose()?.unwrap_or_else(|| 1 + default_outfit(mode, picks, seat, count));
            anyhow::ensure!((1..=count).contains(&selected), "expected costume 1 to {count} for {}", names[picks[seat]]);
            outfits[seat] = selected - 1;
        }
        let cpu_level = opt("--cpu-level").map(str::parse::<usize>).transpose()?;
        anyhow::ensure!(cpu_level.is_none_or(|level| (1..=10).contains(&level)), "--cpu-level expects 1 to 10");
        let team_size = opt("--team-size").map(str::parse::<usize>).transpose()?.unwrap_or(3);
        anyhow::ensure!((2..=mode.max_team()).contains(&team_size), "invalid team size");
        let mut game = Self {
            root: root.to_owned(),
            polished: opt("--look") != Some("original"),
            records: Records::load(names.len()),
            names,
            screen,
            mode,
            cpu_level: cpu_level.unwrap_or_default(),
            picks,
            unlock_all,
            campaign: master::Campaign::new(root)?,
            skip_intro: flag("--no-intro"),
            outfits,
            p2_outfit_selected: opt("--p2-costume").is_some(),
            ready: [false; 2],
            stage,
            fight: None,
            versus: None,
            replay: Default::default(),
            training: Default::default(),
            scene: None,
            cut: None,
            preview: None,
            art: hud::Art::default(),
            paused: false,
            tick: 0,
            team_size,
            series: Series::default(),
            new_record: false,
            announcer: voices::Announcer::load(root),
            sounds: voices::effects(root),
            voices: Default::default(),
            name: None,
            cue: None,
            cinema: None,
            reel: 0,
            track: Default::default(),
            demo: None,
        };
        if let Some(item) = opt("--movie").map(|v| v.parse::<usize>()).transpose()?.map(cinema::Item::Movie).or_else(|| flag("--ending").then_some(cinema::Item::Story(picks[0]))) {
            game.screen = Screen::Title;
            game.cinema = Some(cinema::Player::new(root, item)?);
        }
        if game.screen == Screen::Roster {
            game.roster();
        }
        if mode == Mode::WeaponMaster {
            if let Some(id) = opt("--mission") {
                let number = id.parse::<usize>()?;
                anyhow::ensure!(number > 0 && game.campaign.profile.open(number - 1), "mission is locked or out of range");
                game.campaign.index = number - 1;
            }
            if !game.available(game.picks[0]) {
                game.pick(0, 0);
            }
            if flag("--fight") {
                game.campaign.begin();
                if game.campaign.run.is_some() {
                    game.screen = Screen::Master;
                } else {
                    game.mission_opponent();
                }
            } else if !flag("--select") {
                game.screen = Screen::Master;
            }
        }
        if opt("--frames").is_some() {
            // a picture for the documents: straight into the fight, unless it is of another screen
            game.skip_intro |= !flag("--intro");
            let other = ["--modes", "--select", "--title", "--stages", "--map"].into_iter().any(flag);
            if game.cinema.is_none() && game.campaign.run.is_none() && !other {
                if mode == Mode::WeaponMaster && game.screen != Screen::Fight {
                    anyhow::ensure!(game.campaign.book.missions[game.campaign.index].dungeon.is_none(), "use --fight to enter a dungeon or --map for the campaign");
                    game.mission_opponent();
                }
                game.screen = Screen::Fight;
            }
            game.demo = Some(Demo::new(args)?);
        }
        if mode == Mode::Versus && game.cinema.is_none() {
            let key = fingerprint(&game)?;
            game.versus = Versus::open(&format!("{key:016x}")).map_err(anyhow::Error::msg)?;
        }
        if game.live() {
            game.screen = Screen::Fight;
            game.skip_intro = true;
        }
        Ok(game)
    }
    fn stage_model(&mut self, r: &Sdk) -> Result<()> {
        let id = STAGES[self.stage];
        if self.preview.as_ref().is_none_or(|p| p.id != id) {
            self.preview = Some(view::Preview::load(&self.root, r, id, self.polished)?);
        }
        Ok(())
    }
    fn start_bout(&mut self) -> Result<Fight> {
        if self.series.teams[0].is_empty() || self.screen != Screen::Fight {
            let picks = std::array::from_fn(|i| Pick { fighter: self.picks[i], outfit: self.outfits[i] });
            self.series.begin(self.mode, picks, self.names.len(), self.team_size);
            self.new_record = false;
        }
        for (seat, pick) in self.series.entrants().context("missing team member")?.into_iter().enumerate() {
            self.picks[seat] = pick.fighter;
            self.outfits[seat] = pick.outfit;
        }
        let weapon = if self.mode == Mode::WeaponMaster { self.campaign.profile.weapon(self.picks[0]) } else { 0 };
        let mut fight = Fight::equipped(&self.root, self.picks, STAGES[self.stage], [weapon, 0])?;
        fight.training = self.mode == Mode::Practice;
        if fight.training {
            self.training = practice::Training::new(&fight);
        }
        fight.cpu_profile(self.cpu_level.checked_sub(1).unwrap_or(4 + self.series.cleared.min(5) as usize));
        if self.mode.one_round() {
            fight.target_wins = 1;
        }
        for (actor, life) in fight.actors.iter_mut().zip(self.series.life) {
            actor.life = life;
        }
        if self.mode == Mode::WeaponMaster {
            self.campaign.configure(&mut fight, self.cpu_level == 0);
        }
        Ok(fight)
    }
    fn start(&mut self, r: &Sdk) -> Result<()> {
        let fight = self.start_bout()?;
        self.stage_model(r)?;
        let scene = view::Scene::load(&self.root, r, self.preview.take().context("missing stage")?, &fight, self.outfits)?;
        // Play the full entrance for fresh lineups, keeping rapid
        // replacement bouts and Survival streaks moving.
        self.cut = if self.skip_intro || self.series.current != [0, 0] || (self.mode == Mode::Survival && self.series.cleared > 0) { None } else { Cut::opening(self.mode, self.tick) };
        self.announcer.reset();
        self.voices = self.picks.map(|slot| voices::Bank::read(&self.root, slot));
        self.replay = Default::default();
        self.fight = Some(fight);
        self.scene = Some(scene);
        self.screen = Screen::Fight;
        self.paused = false;
        Ok(())
    }
    fn live(&self) -> bool {
        self.versus.is_some()
    }
    fn leave(&mut self) {
        self.scene = None;
        self.cut = None;
        self.fight = None;
        self.versus = None;
        self.replay = Default::default();
        self.voices = Default::default();
        self.paused = false;
        self.ready = [false; 2];
        self.roster();
        self.series = Series::default();
        self.new_record = false;
    }
    fn available(&self, id: usize) -> bool {
        roster::available(id, self.unlock_all) || self.campaign.profile.unlocked(id)
    }
    fn roster(&mut self) {
        for (i, default) in [0, 2].into_iter().enumerate() {
            if !self.available(self.picks[i]) {
                self.pick(i, default);
            }
        }
        self.screen = Screen::Roster;
    }
    // Selecting a mode in the menu can change the default even if
    // neither player moved their cursor. Keep explicit player choices.
    fn default_second_outfit(&mut self) {
        if !self.p2_outfit_selected {
            self.outfits[1] = default_outfit(self.mode, self.picks, 1, costume_count(&self.root, self.picks[1]));
        }
    }
    fn pick(&mut self, seat: usize, fighter: usize) {
        if self.picks[seat] != fighter {
            self.picks[seat] = fighter;
            if seat == 1 {
                self.p2_outfit_selected = false;
            } else {
                self.outfits[0] = 0;
            }
            self.default_second_outfit();
        }
    }
    fn choose_member(&mut self, seat: usize) {
        let pick = Pick { fighter: self.picks[seat], outfit: self.outfits[seat] };
        if !self.series.push(seat, pick, self.team_size) {
            return;
        }
        self.ready[seat] = self.series.teams[seat].len() == self.team_size;
        if !self.ready[seat] {
            let cursor = roster::GRID.iter().position(|&id| id == pick.fighter).unwrap_or(0);
            let next = roster::GRID.iter().cycle().skip(cursor + 1).take(roster::GRID.len()).copied().find(|&id| self.available(id) && self.series.teams[seat].iter().all(|p| p.fighter != id));
            if let Some(id) = next {
                self.pick(seat, id);
            }
        }
    }
    fn update_record(&mut self) {
        let Some(fight) = &self.fight else {
            return;
        };
        if !self.mode.timed() || !fight.match_over() || fight.finished != 0 {
            return;
        }
        let wins = self.series.cleared.saturating_add(1);
        if fight.result != Some(0) || (self.mode == Mode::TimeAttack && wins != 8) {
            return;
        }
        let records = &mut self.records;
        let improved = if self.mode == Mode::TimeAttack {
            records.time_attack(self.picks[0], self.series.elapsed)
        } else {
            if records.survival.first().is_some_and(|v| v.1 >= wins) {
                return;
            }
            // Keep one entry for this run when it beats its previous high.
            if self.new_record && !records.survival.is_empty() {
                records.survival.remove(0);
                records.survival.push((0, 0, String::new()));
            }
            records.survival(self.picks[0], wins)
        };
        if improved {
            keep("records", records);
            self.new_record = true;
        }
    }
    fn next_bout(&mut self) -> bool {
        let Some(fight) = &self.fight else {
            return false;
        };
        let Some(winner) = fight.result.filter(|&i| i < 2) else {
            return false;
        };
        if self.mode == Mode::WeaponMaster {
            return self.mission_result(winner == 0, fight.actors[0].life, fight.time_limit().saturating_sub(fight.time));
        }
        let cleared = self.series.cleared;
        if !self.series.advance(winner, fight.actors[winner].life) {
            let finale = self.mode == Mode::Arcade && self.series.cleared == 8 && winner == 0;
            let hero = self.picks[0];
            self.leave();
            if finale {
                self.cinema = cinema::Player::finale(&self.root, hero).ok();
            }
            return false;
        }
        if self.series.cleared > cleared {
            self.stage = match (self.mode, self.series.cleared) {
                (Mode::Arcade, 6) => STAGES.iter().position(|&s| s == 62).unwrap_or_default(),
                (Mode::Arcade, 7) => STAGES.iter().position(|&s| s == 160).unwrap_or_default(),
                _ => (self.stage + 1) % STAGES.len(),
            };
        }
        true
    }
    fn end_cinema(&mut self, all: bool) {
        let ended = self.cinema.take();
        if !all {
            self.cinema = ended.and_then(|player| player.next(&self.root))
        }
        self.track.reset();
        self.cue = None;
    }
    fn choose(&mut self, side: usize, key: Key) -> bool {
        if let Some(player) = self.cinema.as_mut() {
            if player.input(key) {
                self.end_cinema(key == Key::Back)
            }
            return false;
        }

        let confirm = matches!(key, Key::Start | Key::Button(0..=2));
        let back = matches!(key, Key::Back | Key::Button(3));
        let advance = |i: usize, n: usize, vertical: usize| match key {
            Key::Left => (i + n - 1) % n,
            Key::Right => (i + 1) % n,
            Key::Up => (i + n - vertical) % n,
            Key::Down => (i + vertical) % n,
            _ => i,
        };
        let s = side.min(1);
        match self.screen {
            Screen::Title => {
                if matches!(key, Key::Left | Key::Right) {
                    self.reel = 1 - self.reel;
                }
                if key == Key::Button(3) {
                    self.cinema = cinema::Player::new(&self.root, cinema::Item::Movie(self.reel)).ok();
                }
                if confirm {
                    self.screen = Screen::Mode
                }
            }
            Screen::Mode => {
                if matches!(key, Key::Left | Key::Right) && !matches!(self.mode, Mode::Practice | Mode::Versus | Mode::VersusTeam) {
                    self.cpu_level = advance(self.cpu_level, 11, 1);
                } else {
                    self.mode = Mode::ALL[advance(self.mode as usize, Mode::ALL.len(), 1)];
                }
                if confirm {
                    self.ready = [false; 2];
                    self.series = Series::default();
                    self.default_second_outfit();
                    self.team_size = self.team_size.min(self.mode.max_team());
                    if self.mode.team() {
                        self.screen = Screen::TeamSize;
                    } else {
                        self.roster();
                    }
                }
                if back {
                    self.screen = Screen::Title;
                }
            }
            Screen::Master => return self.master_menu(key),
            Screen::TeamSize => {
                self.team_size = 2 + advance(self.team_size - 2, self.mode.max_team() - 1, 1);
                if confirm {
                    self.roster();
                }
                if back {
                    self.screen = Screen::Mode;
                }
            }
            Screen::Roster => {
                let seat = if self.mode.versus() { s } else { usize::from(self.ready[0]) };
                if back {
                    if self.mode.team() {
                        if let Some(last) = self.series.teams[seat].pop() {
                            self.picks[seat] = last.fighter;
                            self.outfits[seat] = last.outfit;
                            self.p2_outfit_selected |= seat == 1;
                            self.ready[seat] = false;
                        } else if self.series.teams[1 - seat].is_empty() {
                            self.screen = Screen::TeamSize;
                        }
                    } else if self.ready[seat] {
                        self.ready[seat] = false
                    } else if self.ready[0] && !self.mode.versus() {
                        self.ready[0] = false
                    } else {
                        self.screen = Screen::Mode;
                        self.ready = [false; 2]
                    }
                } else if !self.ready[seat] {
                    if key == Key::Button(0) {
                        self.p2_outfit_selected |= seat == 1;
                        self.outfits[seat] = (self.outfits[seat] + 1) % costume_count(&self.root, self.picks[seat]);
                        return false;
                    }
                    self.pick(seat, roster::navigate(self.picks[seat], key, |n| self.available(n)));
                    if confirm {
                        let chosen = self.picks[seat];
                        if self.mode.team() {
                            let len = self.series.teams[seat].len();
                            self.choose_member(seat);
                            if self.series.teams[seat].len() == len {
                                return false;
                            }
                        } else {
                            self.ready[seat] = true;
                        }
                        self.name = voices::name(&self.root, chosen, seat);
                        if self.mode == Mode::WeaponMaster {
                            self.campaign.shop = false;
                            self.campaign.run = None;
                            self.campaign.message.clear();
                            self.screen = Screen::Master;
                            return false;
                        }
                        if self.mode.single() && self.ready[0] {
                            let mut opponent = (self.picks[0] + 2) % self.names.len();
                            if self.mode == Mode::Arcade {
                                opponent = arcade_opponent(self.picks[0], 0).unwrap_or(opponent);
                            }
                            self.pick(1, opponent);
                            self.ready[1] = true;
                        }
                        if self.ready == [true; 2] {
                            for (i, team) in self.series.teams.iter().enumerate() {
                                if let Some(lead) = team.first() {
                                    self.picks[i] = lead.fighter;
                                    self.outfits[i] = lead.outfit;
                                }
                            }
                            self.screen = Screen::Arena
                        }
                    }
                }
            }
            Screen::Arena => {
                self.stage = advance(self.stage, STAGES.len(), 1);
                if back {
                    self.series = Series::default();
                    self.ready = [false; 2];
                    self.roster()
                }
                if confirm {
                    return true;
                }
            }
            Screen::Fight => {
                if self.live() {
                    if key == Key::Back || (confirm && self.fight.as_ref().is_some_and(|f| f.match_over() && f.finished > 55)) {
                        self.leave();
                    }
                    return false;
                }
                if key == Key::Back {
                    self.leave()
                } else if self.paused && key == Key::Start {
                    self.paused = false;
                } else if self.paused && self.mode == Mode::Practice {
                    if let Some(f) = &mut self.fight {
                        self.paused = !self.training.key(key, f);
                    }
                } else if confirm && self.replay.skip() {
                    return false;
                } else if let (Some(cut), Some(fight)) = (self.cut, &self.fight) {
                    if cut.holding(fight) {
                        if confirm {
                            return self.next_bout();
                        }
                    } else if key == Key::Start {
                        self.cut = match cut.shot {
                            Shot::Victory(_) => Some(Cut { tick: cut.duration(fight) - 1, ..cut }),
                            _ => None,
                        };
                    }
                } else if let Some(fight) = &self.fight
                    && fight.match_over()
                {
                    if confirm && fight.finished > 20 {
                        return self.next_bout();
                    }
                } else if key == Key::Start && !self.mode.timed() {
                    self.paused = true
                }
            }
        }
        false
    }
    fn draw(&mut self, size: [f32; 2]) -> Result<()> {
        let r = Sdk { aspect: size[0] / size[1] };
        if self.screen == Screen::Arena {
            self.stage_model(&r)?;
        } else {
            self.preview = None;
        }
        let camera = if let (Some(fight), Some(scene)) = (&self.fight, &mut self.scene) {
            let (state, progress) = self.replay.current().map_or((fight, None), |(f, t)| (f, Some(t)));
            let speech = self.cut.map_or(0., |c| voices::Bank::speech(&self.voices, c, state));
            Some(scene.prepare(&r, state, self.cut, progress, speech)?)
        } else {
            None
        };
        let p = Painter::new(size);
        hud::paint(self, &p)?;
        if let Some(text) = self.versus.as_ref().map(|v| v.status().text).filter(|t| !t.is_empty()) {
            let (at, font) = (p.screen.center_bottom() - vec2(0., 14.), FontId::proportional(15.));
            p.text(at + vec2(1., 1.), Align2::CENTER_CENTER, &text, font, Color32::BLACK);
            p.text(at, Align2::CENTER_CENTER, &text, font, Color32::WHITE);
        }
        p.show();
        kumite_sdk::scene::show(match (camera, &self.scene, &self.preview) {
            (Some(camera), Some(scene), _) => Some(scene.draw(camera)),
            (_, _, Some(arena)) => Some(arena.draw(self.tick)),
            _ => None,
        });
        Ok(())
    }
}
/// What both players of a match must have the same.
fn fingerprint(game: &Play) -> Result<u64> {
    let stage = STAGES[game.stage];
    let mut styles = std::collections::BTreeSet::new();
    for (i, id) in game.picks.into_iter().enumerate() {
        if matches!(id, 18 | 19) {
            let seed = stage + 3 * i + game.picks[1 - i] % 18;
            styles.extend([0, 7, 13].map(|delta| (seed + delta) % 18));
        } else {
            styles.insert(id);
        }
    }
    let key = format!("sc2-pak|{:?}|{:?}|{}", game.picks, game.outfits, stage);
    assets_hash(&game.root, &key, Some(stage), &game.picks, styles)
}

// The pack manifest alone cannot distinguish different revisions of a style's
// commands, hit shapes and motion bank. Use the same inputs for guest fighters.
pub fn assets_hash(root: &Path, key: &str, stage: Option<usize>, fighters: &[usize], styles: std::collections::BTreeSet<usize>) -> Result<u64> {
    let mut hash = 0xcbf29ce484222325_u64;
    let mut add = |data: &[u8]| {
        for &v in data {
            hash = (hash ^ u64::from(v)).wrapping_mul(0x100000001b3);
        }
    };
    // Game revisions can share a Cargo version. Mix the simulation
    // revision into Versus, spectator and Cross-fight sessions so older
    // combat rules cannot enter the same match.
    add(b"sc2-combat-v7");
    add(key.as_bytes());
    if let Some(stage) = stage {
        add(&data::record(root, 3, if stage == 398 { 370 } else { stage })?);
    }
    if !fighters.is_empty() {
        add(&data::record(root, 4, 0)?);
    }
    for &id in fighters {
        add(&data::record(root, 4, fighter_slot(id))?);
    }
    for id in styles {
        add(&data::record(root, 1, FIGHTER_IDS[id] as usize)?);
        for offset in [16, 28] {
            add(&data::record(root, 4, fighter_slot(id) + offset)?);
        }
    }
    Ok(hash)
}

// The stage records and S BGM banks are arranged in families. The music
// selection within a family is provisional until the event tables are mapped.
pub fn battle_music(stage: usize) -> usize {
    match stage {
        20..=146 => 27 + (stage - 20) / 14,
        160 => 37,
        174 | 181 => 41,
        194 | 201 => 42,
        214..=235 => 43,
        246..=316 => 44 + ((stage - 246) / 7) % 6,
        328..=398 => 50 + ((stage - 328) / 7) % 5,
        _ => 55,
    }
}
impl Play {
    /// A key. True: a menu took it, and what is held with it.
    fn command(&mut self, side: usize, key: Key) -> Result<bool> {
        // (in a match the attacks and directions are the fighter's)
        let menu = self.screen != Screen::Fight || self.paused || matches!(key, Key::Start | Key::Back) || self.fight.as_ref().is_some_and(Fight::match_over);
        if side > 1 || !menu {
            return Ok(false);
        }
        if self.cinema.is_none() && self.screen == Screen::Title && key == Key::Back {
            kumite_sdk::exit("");
            return Ok(true);
        }
        if self.cinema.is_none() && self.screen != Screen::Fight {
            self.cue = Some(0);
        }
        if self.screen == Screen::Fight && matches!(key, Key::Start | Key::Back) {
            voices::quiet();
        }
        if self.choose(side, key) {
            // (the picture's shape matters only when it is drawn)
            self.start(&Sdk::default())?;
        }
        Ok(true)
    }

    fn music(&mut self) {
        if let Some(movie) = self.cinema.as_mut().filter(|m| matches!(m.item, cinema::Item::Movie(_))) {
            if self.track.reset() {
                kumite_sdk::music(48000, None, 1., &[]);
            }
            movie.play_sound();
        } else {
            let id = if self.cinema.is_some() {
                75
            } else {
                match self.screen {
                    Screen::Title | Screen::Mode => 1,
                    Screen::Master | Screen::TeamSize | Screen::Roster | Screen::Arena => 2,
                    Screen::Fight => battle_music(STAGES[self.stage]),
                }
            };
            self.track.update(&self.root, id);
        }
        kumite_sdk::duck(self.paused);
    }

    fn update(&mut self, input: &Input) -> Result<()> {
        if input.blurred && self.screen == Screen::Fight && !self.live() {
            self.paused = true;
        }
        if self.screen == Screen::Fight && self.fight.is_none() {
            self.start(&Sdk::default())?;
            if let (Some(demo), Some(fight)) = (&self.demo, &mut self.fight) {
                demo.begin(fight)?;
                self.cut = demo.cut.or_else(|| self.cut.map(|c| Cut { take: demo.take, ..c }));
            }
        }
        let mut taken = false;
        for &(side, key) in &input.keys {
            taken |= self.command(usize::from(side), key)?;
        }
        if taken {
            kumite_sdk::release_keys();
        }
        kumite_sdk::share_keyboard(self.mode.versus());
        if let Some(Err(e)) = self.cinema.as_mut().map(|m| m.load(true)) {
            kumite_sdk::log(&format!("cinematic: {e:#}"));
            self.end_cinema(false);
        }
        self.music();
        if let Some(movie) = &mut self.cinema {
            if movie.step().unwrap_or_else(|e| {
                kumite_sdk::log(&format!("cinematic: {e:#}"));
                true
            }) {
                self.end_cinema(false);
            }
            return Ok(());
        }
        self.tick = self.tick.wrapping_add(1);
        if !self.paused && self.replay.tick() {
            return Ok(());
        }
        let pads = if taken { [0; 2] } else { [input.pads[0], input.pads[1]] };
        self.advance(pads.map(pad))?;
        if self.demo.as_ref().is_some_and(|d| d.commands && d.frames == self.tick) {
            self.paused = true;
        }
        if let Some(name) = self.name.take() {
            kumite_sdk::voice(4, &name);
        }
        if let Some(sound) = self.cue.take().and_then(|i| self.sounds.get(i)?.as_ref()) {
            kumite_sdk::sound(sound);
        }
        Ok(())
    }

    /// The match or its cinematic, one tick on.
    fn advance(&mut self, mut input: [Pad; 2]) -> Result<()> {
        if self.paused {
            return Ok(());
        }
        let live = self.live();
        let Some(fight) = &mut self.fight else { return Ok(()) };
        if let Some(cut) = self.cut {
            voices::Bank::cut(&self.voices, cut, fight);
            self.cut = cut.step(fight);
            return Ok(());
        }
        if self.mode == Mode::Watch || self.demo.as_ref().is_some_and(|d| d.cpu && !fight.training) {
            input[0] = fight.cpu(0)
        }
        if self.mode.single() || self.mode == Mode::Watch {
            input[1] = fight.cpu(1)
        }
        if let Some(demo) = &mut self.demo {
            demo.play(&mut input);
        }
        if fight.result.is_none() {
            self.series.elapsed = self.series.elapsed.saturating_add(1);
        }
        let before = fight.actors.each_ref().map(|p| (p.action, p.frame));
        if fight.training {
            self.training.inputs(fight, &mut input);
        }
        if let Some(versus) = &mut self.versus {
            if let Kind::Apart { seat } = versus.kind {
                input[usize::from(seat)] = input[0];
            }
            let mut bout = Bout(fight.clone());
            let fresh = versus.tick(&mut bout, input.map(bits)).map_err(anyhow::Error::msg)?;
            *fight = bout.0;
            if !fresh {
                return Ok(());
            }
        } else {
            fight.step(input);
        }
        if fight.training {
            self.training.after(fight);
        }
        if !live && !fight.training && !self.mode.timed() && !self.mode.team() {
            self.replay.capture(fight);
        }
        let pending = self.versus.as_ref().map_or(0, |v| v.status().pending as usize);
        if let Some(pcm) = self.announcer.call(fight, pending) {
            kumite_sdk::voice(5, &pcm);
        }
        for (i, prev) in before.into_iter().enumerate() {
            self.voices[i].battle(i, fight, prev);
        }
        // One sound per contact tick. A trade must not replay on every
        // frame of the round-end hold.
        if let Some(cue) = fight.impacts.iter().flatten().filter(|hit| hit.age == 0).map(|hit| voices::effect_index(hit, fight.time)).max() {
            self.cue = Some(cue);
        }
        if !live
            && fight.finished == 58
            && fight.match_over()
            && let Some(winner) = fight.result.filter(|&i| i < 2)
            && (!self.mode.team() || self.series.remaining(1 - winner) == 1)
            && (self.mode != Mode::Survival || winner != 0)
        {
            self.cut = Some(Cut::winner(winner, self.tick));
        }
        self.update_record();
        Ok(())
    }
}

/// What the command line asks of a picture's fight (`docs/soulcalibur2.md`).
struct Demo {
    frames: usize,
    distance: Option<f32>,
    attack: Option<usize>,
    /// The grab's buttons, pressed at the first tick.
    throw: u8,
    guard: bool,
    cpu: bool,
    commands: bool,
    take: usize,
    cut: Option<Cut>,
}
impl Demo {
    fn new(args: &[String]) -> Result<Self> {
        let opt = |key: &str| args.windows(2).find(|p| p[0] == key).map(|p| p[1].as_str());
        let flag = |k: &str| args.iter().any(|s| s == k);
        let take = opt("--take").map(str::parse).transpose()?.unwrap_or(0);
        let victory = opt("--victory").map(str::parse::<usize>).transpose()?;
        anyhow::ensure!(victory.is_none_or(|seat| (1..=2).contains(&seat)), "--victory expects 1 or 2");
        let throw = match opt("--throw") {
            None => 0,
            Some("a") if flag("--practice") => 9,
            Some("b") if flag("--practice") => 10,
            Some(_) => anyhow::bail!("--throw expects a or b in Practice"),
        };
        Ok(Self {
            frames: opt("--frames").context("--frames")?.parse()?,
            distance: opt("--distance").map(str::parse).transpose()?,
            attack: opt("--attack").map(str::parse).transpose()?,
            throw,
            guard: flag("--practice") && flag("--guard"),
            cpu: flag("--cpu-demo"),
            commands: flag("--practice") && flag("--commands"),
            take,
            cut: victory.filter(|_| !flag("--intro")).map(|seat| Cut::winner(seat - 1, take)),
        })
    }
    fn begin(&self, fight: &mut Fight) -> Result<()> {
        if let Some(distance) = self.distance {
            fight.practice_distance(distance)?;
        }
        if let Some(i) = self.attack {
            anyhow::ensure!(i < fight.actors[0].style.strikes.len(), "unknown move");
            fight.actors[0].action = kumite_game::soulcalibur2::Action::Strike(i);
        }
        Ok(())
    }
    fn play(&mut self, input: &mut [Pad; 2]) {
        input[0].buttons |= std::mem::take(&mut self.throw);
        if self.guard {
            input[1].buttons = 8;
        }
    }
}

/// None: it could not start, and said so.
pub struct Soulcalibur(Option<Box<Play>>);
fn told<T>(r: Result<T>) -> Option<T> {
    r.map_err(|e| kumite_sdk::exit(&format!("Soulcalibur II stopped. {e:#}"))).ok()
}
impl kumite_sdk::Game for Soulcalibur {
    fn new() -> Self {
        kumite_fs::set_source(|path| kumite_sdk::file(path.to_str()?), |path| kumite_sdk::file_size(path.to_str()?));
        Self(told(Play::new(Path::new(ROOT), &kumite_sdk::args())).map(Box::new))
    }
    fn tick(&mut self, input: &Input) {
        if let Some(play) = &mut self.0 {
            told(play.update(input));
        }
    }
    fn draw(&mut self, size: [f32; 2]) {
        if let Some(play) = &mut self.0 {
            told(play.draw(size));
        }
    }
}
// (the engine also links this crate, for Cross-fight: only a pak exports the game)
#[cfg(target_os = "wasi")]
kumite_sdk::game!(Soulcalibur);

#[cfg(test)]
mod mode_tests {
    use super::*;
    use kumite_game::soulcalibur2::LIFE;
    use kumite_sdk::Call;

    /// An engine that keeps the saves, and whose command line asks for no match of two.
    fn engine() {
        let mut saves = std::collections::HashMap::new();
        kumite_sdk::set_handler(move |call| match call {
            Call::SaveRead(name) => saves.get(name).cloned(),
            Call::SaveWrite { name, data } => {
                saves.insert(name.to_owned(), data.to_vec());
                Some(vec![])
            }
            // (`Ok(Kind::None)` in postcard)
            Call::VersusOpen { .. } => Some(vec![0, 0]),
            _ => None,
        });
    }

    #[test]
    #[ignore = "uses a US pack in OK_SC2"]
    fn controller_and_cli_select_cpu_level() -> Result<()> {
        let root = PathBuf::from(std::env::var_os("OK_SC2").context("set OK_SC2")?);
        for value in ["0", "11", "-1", "high"] {
            assert!(Play::new(&root, &["--cpu-level".into(), value.into()]).is_err());
        }
        let mut g = Play::new(&root, &["--cpu-level".into(), "10".into()])?;
        g.choose(0, Key::Start);
        assert_eq!(g.cpu_level, 10);
        g.choose(0, Key::Right);
        assert_eq!(g.cpu_level, 0);
        g.choose(0, Key::Left);
        assert_eq!(g.cpu_level, 10);
        assert_eq!(g.mode, Mode::Arcade);
        Ok(())
    }
    fn game(mode: Mode) -> Result<Play> {
        let root = PathBuf::from(std::env::var_os("OK_SC2").context("set OK_SC2")?);
        let mut g = Play::new(&root, &[])?;
        g.mode = mode;
        g.unlock_all = true;
        g.choose(0, Key::Start);
        assert!(g.screen == Screen::Mode);
        g.choose(0, Key::Start);
        Ok(g)
    }

    fn load(g: &mut Play) -> Result<()> {
        g.fight = Some(g.start_bout()?);
        g.screen = Screen::Fight;
        Ok(())
    }

    fn result(g: &mut Play, winner: usize, life: i32) {
        let f = g.fight.as_mut().unwrap();
        f.result = Some(winner);
        f.wins[winner] = f.target_wins;
        f.actors[winner].life = life;
        f.actors[1 - winner].life = 0;
        f.finished = 28;
    }

    #[test]
    #[ignore = "requires OK_SC2"]
    fn default_costumes_respect_the_match_and_explicit_overrides() -> Result<()> {
        let root = std::path::PathBuf::from(std::env::var_os("OK_SC2").unwrap());
        engine();
        for (args, pair) in [(vec!["--practice"], [0, 0]), (vec!["--vs"], [0, 1]), (vec!["--p2", "MITSURUGI"], [0, 1]), (vec!["--p2-costume", "2"], [0, 1])] {
            let mut g = Play::new(&root, &args.into_iter().map(String::from).collect::<Vec<_>>())?;
            assert_eq!(g.outfits, pair);
            g.choose(0, Key::Start);
            g.choose(0, Key::Start);
            assert_eq!(g.outfits, pair);
        }
        let mut g = game(Mode::Practice)?;
        g.pick(0, g.picks[1]);
        assert_eq!(g.outfits, [0, 1]);
        g.pick(0, 0);
        assert_eq!(g.outfits, [0, 0]);
        Ok(())
    }
    #[test]
    #[ignore = "requires OK_SC2"]
    fn weapon_master_dungeon_and_team_carryover() -> Result<()> {
        let mut g = game(Mode::WeaponMaster)?;
        g.campaign.profile = Default::default();
        g.choose(0, Key::Start);
        g.campaign.index = 5;
        assert!(!g.choose(0, Key::Start));
        assert_eq!(g.campaign.run.as_ref().unwrap().position, 15);
        assert!(!g.choose(0, Key::Start));
        g.choose(0, Key::Down);
        assert!(g.choose(0, Key::Start));
        load(&mut g)?;
        assert_eq!(g.picks[1], 2);
        result(&mut g, 0, 100);
        assert!(!g.next_bout());
        assert_eq!(g.campaign.run.as_ref().unwrap().position, 21);
        assert!(!g.campaign.profile.done(5));
        g.choose(0, Key::Up);
        assert_eq!(g.campaign.run.as_ref().unwrap().position, 15);
        g.choose(0, Key::Down);
        g.choose(0, Key::Down);
        assert!(g.choose(0, Key::Start));
        load(&mut g)?;
        assert_eq!(g.fight.as_ref().unwrap().actors[0].life, 100);
        result(&mut g, 1, 50);
        assert!(!g.next_bout());
        assert!(g.campaign.run.is_none() && !g.campaign.profile.done(5));
        g.campaign.index = 12;
        assert!(g.choose(0, Key::Start));
        load(&mut g)?;
        let f = g.fight.as_mut().unwrap();
        assert_eq!(f.time_limit(), 30 * 60);
        f.time = 6 * 60;
        result(&mut g, 0, 134);
        assert!(g.next_bout());
        load(&mut g)?;
        assert_eq!(g.fight.as_ref().unwrap().time_limit(), 39 * 60);
        Ok(())
    }
    #[test]
    #[ignore = "requires OK_SC2"]
    fn weapon_master_roster_shop_and_retry_keep_the_fighter() -> Result<()> {
        let mut g = game(Mode::WeaponMaster)?;
        g.campaign.profile = Default::default();
        g.campaign.index = 0;
        g.choose(0, Key::Start);
        assert!(g.screen == Screen::Master);
        let hero = g.picks[0];
        g.choose(0, Key::Button(0));
        assert!(g.campaign.shop);
        g.choose(0, Key::Down);
        assert_eq!(g.campaign.item, 1);
        g.choose(0, Key::Back);
        assert!(g.choose(0, Key::Start));
        load(&mut g)?;
        assert_eq!(g.fight.as_ref().unwrap().mission.as_ref().unwrap().id, 0);
        result(&mut g, 1, 40);
        assert!(!g.next_bout());
        assert!(g.screen == Screen::Master && !g.campaign.profile.done(0));
        assert_eq!(g.picks[0], hero);
        Ok(())
    }
    #[test]
    #[ignore = "requires OK_SC2"]
    fn two_controllers_can_draft_and_replace_team_members() -> Result<()> {
        let mut g = game(Mode::VersusTeam)?;
        assert!(g.screen == Screen::TeamSize);
        g.choose(0, Key::Left);
        assert_eq!(g.team_size, 2);
        g.choose(0, Key::Start);
        g.choose(0, Key::Button(0));
        g.choose(0, Key::Start);
        g.choose(1, Key::Start);
        g.choose(0, Key::Left);
        g.choose(0, Key::Start);
        assert_eq!(g.series.teams[0].len(), 1);
        g.choose(1, Key::Back);
        assert!(g.series.teams[1].is_empty());
        g.choose(1, Key::Start);
        g.choose(0, Key::Right);
        g.choose(0, Key::Start);
        assert!(g.ready[0] && !g.ready[1]);
        g.choose(1, Key::Start);
        assert!(g.screen == Screen::Arena && g.choose(0, Key::Start));
        assert_eq!(g.picks, [0, 2]);
        assert_eq!(g.outfits, [1, 1]);
        load(&mut g)?;
        assert_eq!(g.picks, [0, 2]);
        assert_eq!(g.outfits, [1, 1]);
        assert_eq!(g.fight.as_ref().unwrap().target_wins, 1);
        result(&mut g, 0, 88);
        assert!(g.choose(0, Key::Start));
        load(&mut g)?;
        assert_eq!(g.picks, [0, 14]);
        assert_eq!(g.fight.as_ref().unwrap().actors[0].life, 88);
        result(&mut g, 0, 7);
        assert!(!g.choose(0, Key::Start));
        assert!(g.screen == Screen::Roster && g.fight.is_none());
        Ok(())
    }

    #[test]
    #[ignore = "requires OK_SC2"]
    fn locked_roster_skips_hidden_team_members_after_a_cpu_fight() -> Result<()> {
        let mut g = game(Mode::VersusTeam)?;
        g.unlock_all = false;
        g.team_size = 8;
        g.picks = [19, 18];
        g.choose(0, Key::Start);
        assert_eq!(g.picks, [0, 2]);
        for i in 0..8 {
            for seat in 0..2 {
                g.choose(seat, Key::Start);
                assert!(roster::available(g.series.teams[seat][i].fighter, false));
            }
        }
        assert!(g.screen == Screen::Arena);
        Ok(())
    }

    #[test]
    #[ignore = "requires OK_SC2"]
    fn skipping_an_entrance_or_victory_does_not_pause_or_restart() -> Result<()> {
        assert!(Cut::opening(Mode::Practice, 0).is_none());
        let mut g = game(Mode::TimeAttack)?;
        g.choose(0, Key::Start);
        load(&mut g)?;
        let fight = g.fight.as_ref().unwrap();
        let mut cut = Cut::opening(g.mode, 0);
        let mut stages = Vec::new();
        while let Some(frame) = cut {
            if frame.tick == 0 {
                stages.push(frame.shot);
            }
            cut = frame.step(fight);
        }
        assert_eq!(stages, [Shot::Arena, Shot::Entrance(0), Shot::Entrance(1)]);
        g.cut = Cut::opening(g.mode, 0);
        assert!(!g.choose(0, Key::Start));
        assert!(g.cut.is_none() && !g.paused);
        assert_eq!(g.fight.as_ref().unwrap().time, 0);
        assert_eq!(g.series.elapsed, 0);
        result(&mut g, 1, 20);
        g.cut = Some(Cut::winner(1, 0));
        assert!(!g.choose(0, Key::Start));
        assert!(g.screen == Screen::Fight && g.fight.as_ref().unwrap().match_over());
        assert!(g.cut.unwrap().holding(g.fight.as_ref().unwrap()) && !g.paused);
        assert!(!g.choose(0, Key::Start));
        assert!(g.screen == Screen::Roster && g.cut.is_none());
        Ok(())
    }

    #[test]
    #[ignore = "requires OK_SC2"]
    fn arcade_ends_with_the_rival_then_inferno() -> Result<()> {
        let mut g = game(Mode::Arcade)?;
        g.choose(0, Key::Start);
        for n in 0..8 {
            load(&mut g)?;
            if n == 6 {
                assert_eq!((g.names[g.picks[1]].as_str(), STAGES[g.stage]), ("TAKI", 62));
            }
            if n == 7 {
                assert_eq!((g.names[g.picks[1]].as_str(), STAGES[g.stage]), ("INFERNO", 160));
            }
            result(&mut g, 0, 10);
            assert_eq!(g.choose(0, Key::Start), n < 7);
        }
        assert!(g.screen == Screen::Roster);
        assert_eq!(g.cinema.as_ref().unwrap().item, cinema::Item::Movie(2));
        g.choose(0, Key::Start);
        assert_eq!(g.cinema.as_ref().unwrap().item, cinema::Item::Story(0));
        g.choose(0, Key::Back);
        assert!(g.cinema.is_none() && g.screen == Screen::Roster);
        Ok(())
    }
    #[test]
    #[ignore = "requires OK_SC2"]
    fn time_attack_and_survival_records_persist_separately() -> Result<()> {
        engine();
        let mut g = game(Mode::TimeAttack)?;
        g.choose(0, Key::Start);
        load(&mut g)?;
        for stage in 0..8 {
            assert_eq!(g.series.cleared, stage);
            g.series.elapsed += 77;
            result(&mut g, 0, 100);
            g.fight.as_mut().unwrap().finished = 0;
            g.update_record();
            assert_eq!(g.new_record, stage == 7);
            g.fight.as_mut().unwrap().finished = 31;
            if stage < 7 {
                assert!(g.choose(0, Key::Start));
                load(&mut g)?;
            }
        }
        let mut g = game(Mode::Survival)?;
        g.choose(0, Key::Start);
        load(&mut g)?;
        for n in 1..=4 {
            result(&mut g, 0, 33);
            g.fight.as_mut().unwrap().finished = 0;
            g.update_record();
            assert_eq!(g.records.survival[0].1, n);
            g.fight.as_mut().unwrap().finished = 31;
            assert!(g.choose(0, Key::Start));
            load(&mut g)?;
            assert_eq!(g.fight.as_ref().unwrap().actors[0].life, 33 + LIFE / 4);
        }
        result(&mut g, 1, LIFE);
        assert!(!g.choose(0, Key::Start));
        let records = Records::load(24);
        assert_eq!(records.time_attack[0].0, 616);
        assert_eq!(records.survival[0].1, 4);
        assert_eq!(records.survival[1].1, 0);
        Ok(())
    }
}
