//! The save data this port keeps, as the game's memory card save does: the records screen's tables (Time Attack,
//! Survival, Force), what is unlocked and played, and OPTION's settings. The engine keeps the file; the graphics and
//! the controls are its own, for every game.

use kumite_settings::Settings;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

const NAME: &str = "records";

pub fn unlock_all_characters() -> bool {
    // (the tests have no engine to ask: its default)
    cfg!(test) || kumite_sdk::preferences().unlock_all
}

/// The graphics and the controls of every game, and what the display shows.
pub fn settings() -> Settings {
    serde_json::from_str(&kumite_sdk::settings()).unwrap_or_default()
}

/// A new entry waiting for its name (the records screen's name entry).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewRecord {
    /// Time Attack: the character id's row.
    TimeAttack(usize),
    /// Survival: the row 0..9.
    Survival(usize),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Records {
    /// Per character id: best total frames and the name.
    pub time_attack: Vec<(u32, String)>,
    /// Top ten: character id, wins, name.
    pub survival: Vec<(usize, u32, String)>,
    /// A Ball match has been played (save byte 0x80097F1E: the first one is against ball.json's first opponent).
    #[serde(default)]
    pub ball_played: bool,
    /// Force's hi-score (0x80097F14) and keys (0x80097F18).
    #[serde(default)]
    pub force_hiscore: u32,
    #[serde(default)]
    pub force_keys: u32,
    /// Per character id: the usage counters (save +0x108): 1P sessions, 2P wins, 2P losses, 2P draws.
    #[serde(default)]
    pub usage: Vec<[u16; 4]>,
    /// The records screen's next page (0x800980FC) and background stage rotor (0x800980FD).
    #[serde(default)]
    pub page: u8,
    #[serde(default)]
    pub stage_rotor: u8,
    /// Endings seen (0x80097EF8, bit = character id) and the alternate ones (0x80097EFC: the alternate endings and the
    /// long cut's second clear): the Theater's locks.
    #[serde(default)]
    pub endings: u32,
    #[serde(default)]
    pub alternate: u32,
    /// The extra fighters' endings seen (bit = theater.json `ending.extra_bits`; the Theater sees them as bits 32..
    /// of its locks).
    #[serde(default)]
    pub endings_extra: u32,
    /// ONLINE's nickname.
    #[serde(default)]
    pub online_name: String,
    /// OPTION's DIFFICULTY (0 EASY, 1 MEDIUM, 2 HARD).
    #[serde(default = "medium")]
    pub difficulty: usize,
    /// OPTION's FIGHT COUNT and ROUND TIME (`menu::FIGHT_COUNTS`, `menu::ROUND_TIMES` indexes; None: the defaults).
    #[serde(default)]
    pub rules: Option<[usize; 2]>,
    /// OpenKumite's graphics settings (OPTION > GRAPHICS).
    #[serde(skip)]
    pub graphics: kumite_settings::graphics::Graphics,
    /// OpenKumite's controls (OPTION > KEY CONFIG).
    #[serde(skip)]
    pub controls: kumite_settings::controls::Controls,
    /// The unlocking name typed as a record name (unlocks its character, 0x800561B0).
    #[serde(default)]
    pub name_unlock: bool,
    /// Tekken Tag: its unlock stage, play points, endings seen and options.
    #[serde(default)]
    pub ttt: crate::ttt::Progress,
    /// Tekken 4: its difficulty and unlocks (None: a fresh save, the first boot's SET GAME DIFFICULTY to come).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t4: Option<crate::t4front::Progress>,
    #[serde(skip)]
    pub new: Vec<NewRecord>,
}

impl Records {
    /// The rows of the per-character tables (the time-attack records by character id, the usage counters): the
    /// time-attack table's (its defaults, screens.json `modes.records.time_attack`, hold a row per character).
    pub fn characters(&self) -> usize {
        self.time_attack.len().max(1)
    }

    /// The saved records, or the game's defaults.
    pub fn load(ta: &[(u32, String)], survival: &[(usize, u32, String)]) -> Self {
        let mut r = kumite_sdk::saved(NAME).and_then(|b| read(&b)).unwrap_or_else(|| Records { difficulty: 1, ..Default::default() });
        Settings { controls: r.controls, graphics: r.graphics, .. } = settings();
        r.completed(ta, survival)
    }

    /// The tables' rows past the saved ones from the defaults; the controls whole; every value in range.
    fn completed(mut self, ta: &[(u32, String)], survival: &[(usize, u32, String)]) -> Self {
        if let Some(rest) = ta.get(self.time_attack.len()..) {
            self.time_attack.extend_from_slice(rest);
        }
        if let Some(rest) = survival.get(self.survival.len()..) {
            self.survival.extend_from_slice(rest);
            self.survival.sort_by_key(|e| std::cmp::Reverse(e.1)); // (most wins first; a stable sort keeps ties' order)
        }
        self.controls = std::mem::take(&mut self.controls).complete();
        self.sanitize();
        self
    }

    /// Every value in range: the save is the player's file (or the browser's storage), edited or broken any way;
    /// what reads it must not meet a number it cannot use (on the web a panic cannot be caught).
    fn sanitize(&mut self) {
        let name = |n: &mut String, max: usize| *n = n.chars().filter(|c| !c.is_control()).take(max).collect();
        self.difficulty = self.difficulty.min(crate::menu::DIFFICULTIES.len() - 1);
        self.rules = self.rules.map(|[c, t]| [c.min(crate::menu::FIGHT_COUNTS.len() - 1), t.min(crate::menu::ROUND_TIMES.len() - 1)]);
        self.page %= 3;
        self.time_attack.truncate(MAX_ROWS);
        self.survival.truncate(MAX_ROWS);
        for (_, n) in &mut self.time_attack {
            name(n, MAX_NAME);
        }
        for (c, _, n) in &mut self.survival {
            if *c >= self.time_attack.len().max(1) {
                *c = 0;
            }
            name(n, MAX_NAME);
        }
        self.usage.truncate(MAX_ROWS);
        name(&mut self.online_name, crate::room::MAX_NAME);
        self.graphics = std::mem::take(&mut self.graphics).sane();
    }

    /// (every fighter by its id: the imported ones, past Tekken 3's table, too)
    fn count(&mut self, id: usize, k: usize) {
        if id >= MAX_ROWS {
            return;
        }
        let n = self.characters().max(id + 1);
        if self.usage.len() < n {
            self.usage.resize(n, [0; 4]);
        }
        let c = &mut self.usage[id][k];
        *c = c.saturating_add(1);
    }

    /// A one-player session ended with this character (0x800513B4).
    pub fn played(&mut self, id: usize) {
        self.count(id, 0);
    }

    /// A two-player match: the winner's and the loser's characters (0x80051458), or a draw (0x80051550).
    pub fn two_player(&mut self, ids: [usize; 2], winner: Option<usize>) {
        match winner {
            Some(w) => {
                self.count(ids[w], 1);
                self.count(ids[1 - w], 2);
            }
            None => {
                self.count(ids[0], 3);
                self.count(ids[1], 3);
            }
        }
    }

    pub fn save(&self) {
        if READ_ONLY.load(Relaxed) {
            return;
        }
        kumite_sdk::set_settings(&serde_json::json!({"controls": self.controls, "graphics": self.graphics}).to_string());
        if !serde_json::to_vec(self).is_ok_and(|t| kumite_sdk::save(NAME, &t)) {
            FAILED.store(true, Relaxed);
        }
    }

    /// A Time Attack total for character `id`: a new best when below the record (0x800B46B8), with a blank name.
    pub fn time_attack(&mut self, id: usize, frames: u32) -> bool {
        match self.time_attack.get_mut(id) {
            Some(r) if frames < r.0 => {
                *r = (frames, "   ".into());
                self.new.push(NewRecord::TimeAttack(id));
                true
            }
            _ => false,
        }
    }

    /// The rank `wins` would take (0x800B467C): the first entry with fewer wins, 1-based; 0 = none.
    pub fn survival_rank(&self, wins: u32) -> u32 {
        self.survival.iter().position(|e| e.1 < wins).map_or(0, |i| i as u32 + 1)
    }

    /// A Survival run's wins: into the top ten when above an entry (0x800B47CC), with a blank name.
    pub fn survival(&mut self, id: usize, wins: u32) -> bool {
        let Some(i) = self.survival.iter().position(|e| e.1 < wins) else { return false };
        self.survival.insert(i, (id, wins, "   ".into()));
        self.survival.truncate(10);
        self.new.push(NewRecord::Survival(i));
        self.page = 1;
        true
    }
}

fn medium() -> usize {
    1
}

fn read(bytes: &[u8]) -> Option<Records> {
    serde_json::from_slice(bytes).map_err(|e| log::warn!("the save does not read ({e}): a new one")).ok()
}

/// A records table's longest kept, and a record name's (the game's are three letters).
const MAX_ROWS: usize = 100;
const MAX_NAME: usize = 8;

/// A check that ends by itself saves nothing.
static READ_ONLY: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);

pub fn set_read_only() {
    READ_ONLY.store(true, Relaxed);
}

/// A save that failed since the last call: what to tell the player (records, unlocks and options not kept).
pub fn take_failure() -> Option<String> {
    FAILED.swap(false, Relaxed).then(|| "The game could not be saved".into())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// This thread's saves, in memory from now on.
    pub(crate) fn keep_in_memory() {
        use kumite_sdk::Call;
        let mut kept = std::collections::BTreeMap::<String, Vec<u8>>::new();
        kumite_sdk::set_handler(move |call| match call {
            Call::SaveRead(name) => kept.get(name).cloned(),
            Call::SaveWrite { name, data } => {
                kept.insert(name.into(), data.into());
                Some(Vec::new())
            }
            Call::SaveRemove(name) => kept.remove(name).map(|_| Vec::new()),
            Call::Saves => Some(postcard::to_allocvec(&kept.keys().collect::<Vec<_>>()).unwrap()),
            _ => None,
        });
    }

    /// A save edited by hand (or broken) with numbers out of every range: loaded, then all in range.
    #[test]
    fn a_hostile_save_is_brought_into_range() {
        let long = "X".repeat(100_000);
        let text = format!(
            r#"{{"time_attack": [[4294967295, "{long}"]], "survival": [[18446744073709551615, 7, "{long}"]], "usage": {usage},
               "page": 255, "stage_rotor": 255, "difficulty": 18446744073709551615, "online_name": "{long}"}}"#,
            usage = serde_json::to_string(&vec![[u16::MAX; 4]; 5000]).unwrap()
        );
        let mut r = read(text.as_bytes()).expect("it reads");
        r.sanitize();
        assert_eq!((r.page, r.difficulty, r.usage.len()), (0, 2, MAX_ROWS));
        assert_eq!(r.survival[0].0, 0);
        assert!(r.survival[0].2.len() <= MAX_NAME && r.time_attack[0].1.len() <= MAX_NAME && r.online_name.len() <= crate::room::MAX_NAME);
        let mut nan = Records::default();
        nan.graphics.scale = f32::NAN;
        nan.sanitize();
        assert_eq!(nan.graphics.scale, 1.0);
    }

    /// A save from before a table grew keeps its rows; the defaults fill the rest.
    #[test]
    fn short_tables_keep_their_rows() {
        let saved = Records { time_attack: vec![(5, "AAA".into())], survival: vec![(1, 1, "BBB".into())], ..Default::default() };
        let r = saved.completed(&[(100, "X".into()), (200, "Y".into())], &[(0, 3, "C".into()), (0, 2, "D".into())]);
        assert_eq!(r.time_attack, [(5, "AAA".to_string()), (200, "Y".to_string())]);
        assert_eq!(r.survival, [(0, 2, "D".to_string()), (1, 1, "BBB".to_string())], "by wins");
    }

    #[test]
    fn survival_top_ten() {
        let mut r = Records { time_attack: vec![(100, "AAA".into())], survival: (0..10).map(|i| (i, 10 - i as u32, "X".into())).collect(), ..Default::default() };
        assert_eq!(r.survival_rank(11), 1);
        assert_eq!(r.survival_rank(1), 0);
        assert!(r.survival(3, 5));
        assert_eq!(r.survival[6], (3, 5, "   ".to_string()), "inserted after the entries with as many wins or more");
        assert_eq!(r.survival.len(), 10);
        assert!(r.time_attack(0, 99));
        assert!(!r.time_attack(0, 99));
    }
}
