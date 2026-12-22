//! The save data this port keeps, as the game's memory card save does: the records screen's tables (Time Attack,
//! Survival, Force), what is unlocked and played, and the settings (DIFFICULTY, graphics, controls).
//! Natively a JSON file in the system's folder for application data ([`save_dir`]: on macOS
//! `~/Library/Application Support/OpenKumite`, on Windows `%APPDATA%\OpenKumite`, elsewhere
//! `$XDG_DATA_HOME/openkumite` or `~/.local/share/openkumite`; `OPENKUMITE_SAVE_DIR` overrides it), in a browser the
//! page's local storage.
//!
//! A save never leaves a broken file behind: natively the new text goes to a temporary file, flushed to the disk,
//! the last save is kept as `.bak`, and the temporary file is renamed over the save (atomic), the folder flushed
//! too; a crash at any point leaves the old save or the new one whole. Loading takes the save, else the `.bak`;
//! one that does not read is kept aside (`.corrupt-<time>`), not written over.
//!
//! Each window writes the whole save: natively the first one holds the folder's lock (`openkumite_save.lock`) while it
//! runs, and another saves nothing (it would drop the first one's records). Browser tabs share the page's storage
//! with no such lock: the last tab to save wins.

use kumite_game::virtua_fighter::vf4;
use serde::{Deserialize, Serialize};

/// The file of a pak's save. Both names come from the game, so only plain ones are taken.
fn pak_file(id: &str, name: &str) -> Option<String> {
    let plain = |s: &str| (1..=32).contains(&s.len()) && s.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'));
    (plain(id) && plain(name)).then(|| format!("openkumite_pak_{id}-{name}"))
}
/// (kept as text, for a browser's storage: the bytes in hexadecimal)
pub(crate) fn pak_save(id: &str, name: &str, data: &[u8]) -> bool {
    let Some(file) = pak_file(id, name) else { return false };
    write(&file, &data.iter().map(|b| format!("{b:02x}")).collect::<String>());
    true
}
pub(crate) fn pak_saved(id: &str, name: &str) -> Option<Vec<u8>> {
    let Some(text) = read(&pak_file(id, name)?) else { return before_paks(id, name) };
    let (pairs, []) = text.trim().as_bytes().as_chunks::<2>() else { return None };
    pairs.iter().map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok()).collect()
}
/// The names of what a pak saved.
pub(crate) fn pak_saves(id: &str) -> Vec<String> {
    let Some(start) = pak_file(id, "x").map(|f| f[..f.len() - 1].to_owned()) else { return Vec::new() };
    let mut all: Vec<String> = files().into_iter().filter_map(|f| f.strip_prefix(&start).map(str::to_owned)).collect();
    if TEKKEN.contains(&id) {
        all.extend(replays::ids().iter().map(|r| format!("{REPLAY}{}", r.replace('-', "_"))));
    }
    if BEAST.contains(&id) {
        all.extend(beast::replays().into_iter().map(|(name, _)| name));
    }
    all.retain(|n| pak_file(id, n).is_some());
    all.sort_unstable();
    all.dedup();
    all
}
pub(crate) fn pak_save_remove(id: &str, name: &str) -> bool {
    let Some(file) = pak_file(id, name).filter(|_| !read_only()) else { return false };
    remove(&file);
    remove(&format!("{file}.bak"));
    if let Some(r) = old_replay(id, name) {
        replays::remove(&r);
    }
    if BEAST.contains(&id) {
        beast::remove_replay(name);
    }
    true
}
/// The two Bloody Roar games on one engine, which shared what they saved.
const BEAST: [&str; 2] = ["br1", "br2"];
/// What the Bloody Roar games saved before the paks.
#[cfg(not(target_arch = "wasm32"))]
mod beast {
    use std::path::{Path, PathBuf};
    pub const REPLAY: &str = "r_";

    fn dir() -> PathBuf {
        super::save_dir().join("beast")
    }

    pub fn saved(id: &str, name: &str) -> Option<Vec<u8>> {
        match (id, name) {
            ("br3", "card") => card(&dir().join("br3/memcard")),
            ("br3", _) => None,
            (_, "card") => std::fs::read(dir().join("save.json")).ok(),
            (_, "prefs") => std::fs::read(dir().join("prefs.json")).ok(),
            (_, "net") => std::fs::read(dir().join("net.json")).ok(),
            _ => None,
        }
    }

    /// The replays by the names a pak gives them, and where they are.
    pub fn replays() -> Vec<(String, PathBuf)> {
        let paths = std::fs::read_dir(dir().join("replays")).into_iter().flatten().flatten().map(|e| e.path());
        paths.filter(|p| p.extension().is_some_and(|x| x == "okbr" || x == "br2r")).filter_map(|p| Some((super::beast_name(p.file_stem()?.to_str()?), p))).collect()
    }

    pub fn replay(name: &str) -> Option<Vec<u8>> {
        std::fs::read(replays().into_iter().find(|(n, _)| n == name)?.1).ok()
    }

    pub fn remove_replay(name: &str) {
        for (_, path) in replays().into_iter().filter(|(n, _)| n == name) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Bloody Roar 3's memory card, which was a folder, as its pak keeps it.
    fn card(root: &Path) -> Option<Vec<u8>> {
        use kumite_game::bloody_roar::fight::br3::memcard::{CardStore, MemoryCard};
        fn add(card: &mut MemoryCard, root: &Path, at: &str) -> Option<()> {
            for e in std::fs::read_dir(root.join(at)).ok()?.flatten() {
                let path = format!("{at}{}{}", if at.is_empty() { "" } else { "/" }, e.file_name().to_str()?);
                if e.file_type().ok()?.is_dir() {
                    card.make_dir(&path);
                    add(card, root, &path)?;
                } else {
                    card.write(&path, &std::fs::read(e.path()).ok()?);
                }
            }
            Some(())
        }
        let mut card = MemoryCard::default();
        add(&mut card, root, "")?;
        serde_json::to_vec(&card).ok()
    }
}
#[cfg(target_arch = "wasm32")]
mod beast {
    pub const REPLAY: &str = "r_";
    const REPLAYS: &str = "br2r/";

    pub fn saved(id: &str, name: &str) -> Option<Vec<u8>> {
        let key = match (id, name) {
            ("br3", "card") => return super::read("openkumite_br3_card").map(String::into_bytes),
            ("br3", _) => return None,
            (_, "card") => "okb_save",
            (_, "prefs") => "okb_prefs",
            (_, "net") => "okb_net",
            _ => return None,
        };
        // (`br2_` in the first builds)
        super::read(key).or_else(|| super::read(&key.replacen("okb", "br2", 1))).map(String::into_bytes)
    }

    pub fn replays() -> Vec<(String, String)> {
        super::files().into_iter().filter_map(|k| Some((super::beast_name(k.strip_prefix(REPLAYS)?.rsplit_once('.')?.0), k))).collect()
    }

    pub fn replay(name: &str) -> Option<Vec<u8>> {
        let text = super::read(&replays().into_iter().find(|(n, _)| n == name)?.1)?;
        Some(web_sys::window()?.atob(&text).ok()?.chars().map(|c| c as u8).collect())
    }

    pub fn remove_replay(name: &str) {
        for (_, key) in replays().into_iter().filter(|(n, _)| n == name) {
            super::remove(&key);
        }
    }
}
/// A replay file's name as a pak's save (`games/bloody_roar`'s `save_name`).
fn beast_name(stem: &str) -> String {
    let name = stem.bytes().filter(u8::is_ascii_alphanumeric).map(|c| char::from(c.to_ascii_lowercase()));
    beast::REPLAY.chars().chain(name).take(32).collect()
}
/// The Tekken games shared their replays, in files of their own; a pak's name for one has `_` for its `-`.
const TEKKEN: [&str; 3] = ["t3", "ttt", "t4"];
const REPLAY: &str = "replay_";
fn old_replay(id: &str, name: &str) -> Option<String> {
    let r = name.strip_prefix(REPLAY).filter(|_| TEKKEN.contains(&id))?;
    replays::ids().into_iter().find(|i| i.replace('-', "_") == r)
}
/// The Tekken games' replays from before the paks.
#[cfg(not(target_arch = "wasm32"))]
mod replays {
    fn file(id: &str) -> std::path::PathBuf {
        super::save_dir().join("replays").join(format!("{id}.okreplay"))
    }

    pub fn ids() -> Vec<String> {
        let paths = std::fs::read_dir(super::save_dir().join("replays")).into_iter().flatten().flatten().map(|e| e.path());
        paths.filter(|p| p.extension().is_some_and(|x| x == "okreplay")).filter_map(|p| Some(p.file_stem()?.to_str()?.to_owned())).collect()
    }

    pub fn text(id: &str) -> Option<String> {
        std::fs::read_to_string(file(id)).ok()
    }

    pub fn remove(id: &str) {
        let _ = std::fs::remove_file(file(id));
    }
}

#[cfg(target_arch = "wasm32")]
mod replays {
    const PREFIX: &str = "openkumite_replay:";

    pub fn ids() -> Vec<String> {
        super::files().iter().filter_map(|k| k.strip_prefix(PREFIX).map(str::to_owned)).collect()
    }

    pub fn text(id: &str) -> Option<String> {
        super::read(&format!("{PREFIX}{id}"))
    }

    pub fn remove(id: &str) {
        super::remove(&format!("{PREFIX}{id}"));
    }
}

/// What a game saved while the engine still played it itself, in the files it had then.
fn before_paks(id: &str, name: &str) -> Option<Vec<u8>> {
    match (id, name) {
        ("sc2", "records") => serde_json::to_vec(&load_named(SC2)?).ok(),
        ("sc2", "weapon_master") => read(WEAPON_MASTER).map(String::into_bytes),
        ("tobal2", "progress") => serde_json::to_vec(&load_named(TOBAL2)?.tobal2?).ok(),
        ("tobal2", _) => read(&format!("openkumite_tobal2_{}.json", name.strip_prefix("party_")?)).map(String::into_bytes),
        ("vf4", "records") => serde_json::to_vec(&load_named(VF4)?).ok(),
        ("t3", "records") => serde_json::to_vec(&load_named(FILE)?).ok(),
        ("ttt", "records") => serde_json::to_vec(&load_named(TTT)?).ok(),
        ("t4", "records") => serde_json::to_vec(&load_named(T4)?).ok(),
        ("t3" | "ttt" | "t4", _) => replays::text(&old_replay(id, name)?).map(String::into_bytes),
        ("br1" | "br2", _) if name.starts_with(beast::REPLAY) => beast::replay(name),
        ("br1" | "br2" | "br3", _) => beast::saved(id, name),
        _ => None,
    }
}
const WEAPON_MASTER: &str = "openkumite_weapon_master.json";
/// What Soulcalibur II's pak kept, for Cross-fight's roster.
pub(crate) fn sc2_weapon_master() -> kumite_game::soulcalibur2::master::Progress {
    pak_saved("sc2", "weapon_master").and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
const SC2: &str = "openkumite_save_sc2.json";
const TOBAL2: &str = "openkumite_save_tobal2.json";
const VF4: &str = "openkumite_save_vf4.json";
const TTT: &str = "openkumite_save_ttt.json";
const T4: &str = "openkumite_save_t4.json";
pub const FILE: &str = "openkumite_save.json";
/// The main game (the Game data screen's MAIN GAME), an item beside the save: its pack's kind, "ttt" for Tekken Tag
/// Tournament, "t4" for Tekken 4, "vf4" for Virtua Fighter 4; absent, Tekken 3.
const GAME: &str = "openkumite_game";

/// A roster preference, separate from every game's earned progress.
const UNLOCK: &str = "openkumite_unlock_all_characters";
fn roster_switch() -> &'static std::sync::atomic::AtomicBool {
    use std::sync::{atomic::AtomicBool, OnceLock};
    static SWITCH: OnceLock<AtomicBool> = OnceLock::new();
    SWITCH.get_or_init(|| AtomicBool::new(read(UNLOCK).as_deref().map(str::trim) != Some("off")))
}
pub fn unlock_all_characters() -> bool {
    roster_switch().load(std::sync::atomic::Ordering::Relaxed)
}
pub fn toggle_characters() {
    let was_open = roster_switch().fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
    write(UNLOCK, if was_open { "off" } else { "on" });
}

/// The main game's kind, as kept (None: Tekken 3).
pub fn main_game() -> Option<String> {
    read(GAME).map(|g| g.trim().to_string())
}

/// The save's file: the main game's own (Tekken 3's [`FILE`]).
pub fn file() -> &'static str {
    match main_game().as_deref() {
        Some("ttt") => TTT,
        Some("t4") => T4,
        Some("vf4") => VF4,
        Some("tobal2") => TOBAL2,
        Some("doa2") => "openkumite_save_doa2.json",
        _ => FILE,
    }
}

impl Records {
    pub(crate) fn cross_tekken_unlocks() -> (u32, u32) {
        let saved = |id| pak_saved(id, "records").and_then(|b| serde_json::from_slice::<Records>(&b).ok());
        let stage = saved("ttt").map_or(0, |s| s.ttt.stage);
        let earned = saved("t4").and_then(|s| s.t4).map_or(0, |p| p.earned);
        (stage, earned)
    }
}

/// Held by the tests that change the main game, or read the save's file (the tests share a save folder).
#[cfg(test)]
pub static GAME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Records {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tobal2: Option<serde_json::Value>,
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
    #[serde(default)]
    pub graphics: crate::graphics::Graphics,
    /// OpenKumite's controls (OPTION > KEY CONFIG); one that does not read is the defaults (the records stay).
    #[serde(default, deserialize_with = "lenient")]
    pub controls: crate::controls::Controls,
    /// The unlocking name typed as a record name (unlocks its character, 0x800561B0).
    #[serde(default)]
    pub name_unlock: bool,
    /// Tekken Tag: its unlock stage, play points, endings seen and options.
    #[serde(default)]
    pub ttt: tekken_pak::ttt::Progress,
    /// Tekken 4: its difficulty and unlocks (None: a fresh save, the first boot's SET GAME DIFFICULTY to come).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t4: Option<tekken_pak::t4front::Progress>,
    /// Evolution's per-player, per-character VS personal records.
    #[serde(default)]
    pub vf4: vf4::versus::Records,
    /// Command Training clears and fastest full-list time, keyed by CMTR bank.
    #[serde(default)]
    pub vf4_command: std::collections::BTreeMap<String, vf4::command::Record>,
    #[serde(default)]
    pub vf4_actions: Vec<vf4::training_files::ActionFile>,
}

impl Records {
    /// The saved records, or a new player's.
    pub fn load() -> Self {
        let mut r = load_text().unwrap_or_else(|| Records { difficulty: 1, ..Default::default() });
        r.controls = std::mem::take(&mut r.controls).complete();
        r.sanitize();
        r
    }

    /// Every value in range: the save is the player's file (or the browser's storage), edited or broken any way;
    /// what reads it must not meet a number it cannot use (on the web a panic cannot be caught).
    fn sanitize(&mut self) {
        let name = |n: &mut String, max: usize| *n = n.chars().filter(|c| !c.is_control()).take(max).collect();
        self.difficulty = self.difficulty.min(tekken_pak::menu::DIFFICULTIES.len() - 1);
        self.rules = self.rules.map(|[c, t]| [c.min(tekken_pak::menu::FIGHT_COUNTS.len() - 1), t.min(tekken_pak::menu::ROUND_TIMES.len() - 1)]);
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
        name(&mut self.online_name, tekken_pak::room::MAX_NAME);
        self.graphics = std::mem::take(&mut self.graphics).sane();
    }

    pub fn save(&self) {
        if let Ok(t) = serde_json::to_string_pretty(self) {
            write(file(), &t);
        }
    }
}

fn medium() -> usize {
    1
}

/// The saved records: the save, else its backup; one that does not read is kept aside.
fn load_text() -> Option<Records> {
    load_named(file())
}
fn load_named(name: &str) -> Option<Records> {
    let backup = read(&format!("{name}.bak"));
    let main = read(name);
    let (records, broken) = choose(main.as_deref(), backup.as_deref());
    // (one there that does not read as text at all: not UTF-8, no permission)
    let broken = broken || (main.is_none() && present(name));
    if broken && !read_only() && !keep_aside(name, main.as_deref().unwrap_or_default()) {
        failed("The save does not read and could not be kept aside: nothing is saved this time".into());
        set_read_only();
    }
    records
}

/// The save's text, else the backup's: the records, and whether the save was there but did not read.
fn choose(main: Option<&str>, backup: Option<&str>) -> (Option<Records>, bool) {
    let parse = |t: &str| serde_json::from_str::<Records>(t).map_err(|e| e.to_string());
    let broken = match main.map(parse) {
        Some(Ok(r)) => return (Some(r), false),
        Some(Err(e)) => {
            log::warn!("{} does not read ({e}): kept aside, the backup instead", file());
            true
        }
        None => false,
    };
    match backup.map(parse) {
        Some(Ok(r)) => {
            log::warn!("{}: loaded from its backup", file());
            (Some(r), broken)
        }
        Some(Err(e)) => {
            log::warn!("{}.bak does not read either ({e}): a new save", file());
            (None, broken)
        }
        None => (None, broken),
    }
}

#[cfg(not(target_arch = "wasm32"))]
const LOCK: &str = "openkumite_save.lock";
/// A records table's longest kept, and a record name's (the game's are three letters).
const MAX_ROWS: usize = 100;
const MAX_NAME: usize = 8;

/// Tool runs (`--shot`) never write the save.
static READ_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_read_only() {
    READ_ONLY.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn read_only() -> bool {
    READ_ONLY.load(std::sync::atomic::Ordering::Relaxed)
}

/// The last save that failed, not yet told the player.
static FAILED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// A save failed: logged, and kept for the player ([`take_failure`]).
fn failed(why: String) {
    log::warn!("{why}");
    *FAILED.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(why);
}

/// A save that failed since the last call: what to tell the player (records, unlocks and options not kept).
pub fn take_failure() -> Option<String> {
    FAILED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
}

/// The folder of the save: `OPENKUMITE_SAVE_DIR`, else the system's folder for application data.
#[cfg(not(target_arch = "wasm32"))]
pub fn save_dir() -> std::path::PathBuf {
    // (tests never touch the player's save)
    if cfg!(test) {
        return std::env::temp_dir().join(format!("openkumite_test_save_{}", std::process::id()));
    }
    #[cfg(target_os = "android")]
    if let Some(dir) = crate::android::FILES_DIR.get().filter(|d| !d.as_os_str().is_empty()) {
        return dir.clone();
    }
    env_dir("OPENKUMITE_SAVE_DIR").or_else(|| system_dir("OpenKumite", "openkumite")).unwrap_or_else(|| ".".into())
}

#[cfg(not(target_arch = "wasm32"))]
fn env_dir(k: &str) -> Option<std::path::PathBuf> {
    std::env::var_os(k).filter(|v| !v.is_empty()).map(Into::into)
}

/// The system's folder for application data called `name` (`linux` elsewhere than on macOS and Windows).
#[cfg(not(target_arch = "wasm32"))]
fn system_dir(name: &str, linux: &str) -> Option<std::path::PathBuf> {
    let home = env_dir("HOME").or_else(|| env_dir("USERPROFILE"));
    if cfg!(target_os = "macos") {
        home.map(|h| h.join("Library/Application Support").join(name))
    } else if cfg!(windows) {
        env_dir("APPDATA").map(|a| a.join(name))
    } else {
        env_dir("XDG_DATA_HOME").filter(|d| d.is_absolute()).or_else(|| home.map(|h| h.join(".local/share"))).map(|d| d.join(linux))
    }
}

/// The save's file `name` in its folder.
#[cfg(not(target_arch = "wasm32"))]
fn at(name: &str) -> std::path::PathBuf {
    save_dir().join(name)
}

#[cfg(not(target_arch = "wasm32"))]
fn read(name: &str) -> Option<String> {
    std::fs::read_to_string(at(name)).ok()
}

/// The names in the save's folder.
#[cfg(not(target_arch = "wasm32"))]
fn files() -> Vec<String> {
    std::fs::read_dir(save_dir()).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect()
}

#[cfg(not(target_arch = "wasm32"))]
fn remove(name: &str) {
    if let Err(e) = std::fs::remove_file(at(name)).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }) {
        failed(format!("{name} could not be removed: {e}"));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn present(name: &str) -> bool {
    at(name).exists()
}

/// The main game chosen ("t3": the item removed, as before there was a choice).
#[cfg(not(target_arch = "wasm32"))]
pub fn set_main_game(kind: &str) {
    let r = match kind {
        "t3" => std::fs::remove_file(at(GAME)).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
        _ => std::fs::create_dir_all(save_dir()).and_then(|_| std::fs::write(at(GAME), kind)),
    };
    if let Err(e) = r {
        failed(format!("The main game could not be kept: {e}"));
    }
}

/// A save that does not read: its bytes copied to `.corrupt-<unix time>` (never written over); whether they are.
#[cfg(not(target_arch = "wasm32"))]
fn keep_aside(file: &str, _text: &str) -> bool {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    std::fs::copy(at(file), at(&format!("{file}.corrupt-{t}"))).map_err(|e| log::warn!("keeping {file} aside: {e}")).is_ok()
}

/// The save folder's lock, held from the first call to the end of the run; when another window holds it, saving
/// is off and this is what to tell the player.
#[cfg(not(target_arch = "wasm32"))]
pub fn lock() -> Option<&'static str> {
    static HELD: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();
    if read_only() || HELD.get().is_some() {
        return None;
    }
    let file = std::fs::create_dir_all(save_dir()).and_then(|_| std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(at(LOCK)));
    match file.map(|f| (f.try_lock(), f)) {
        Ok((Ok(()), f)) => {
            let _ = HELD.set(f);
            None
        }
        Ok((Err(std::fs::TryLockError::WouldBlock), _)) => {
            log::warn!("another window has {}: this one saves nothing", save_dir().display());
            set_read_only();
            Some("another game window has the save: this one saves nothing")
        }
        // (a folder without locks: saved as before)
        Ok((Err(std::fs::TryLockError::Error(e)), _)) | Err(e) => {
            log::warn!("locking {}: {e}", at(LOCK).display());
            None
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn write(file: &str, text: &str) {
    if read_only() {
        return;
    }
    if let Err(e) = std::fs::create_dir_all(save_dir()).and_then(|_| write_atomic(&at(file), text.as_bytes())) {
        log::warn!("saving {}: {e}", at(file).display());
        failed(format!("The game could not be saved: {e}"));
    }
}

/// `path` replaced by `bytes` so that a crash at any point leaves the old file or the new one whole: the new
/// text to `<path>.tmp` (flushed), the old file copied to `.bak` (through `.bak.tmp`, flushed), the temporary
/// file renamed over the save, the folder flushed.
#[cfg(not(target_arch = "wasm32"))]
fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let with = |ext: &str| {
        let mut p = path.as_os_str().to_owned();
        p.push(ext);
        std::path::PathBuf::from(p)
    };
    let flushed = |p: &std::path::Path, data: &[u8]| -> std::io::Result<()> {
        let mut f = std::fs::File::create(p)?;
        f.write_all(data)?;
        f.sync_all()
    };
    let tmp = with(".tmp");
    flushed(&tmp, bytes)?;
    // the last save, whole, as the backup
    if let Ok(old) = std::fs::read(path)
        && serde_json::from_slice::<Records>(&old).is_ok()
    {
        let bak_tmp = with(".bak.tmp");
        flushed(&bak_tmp, &old)?;
        std::fs::rename(&bak_tmp, with(".bak"))?;
    }
    std::fs::rename(&tmp, path)?;
    // the renames themselves on the disk (the folder's entries)
    #[cfg(unix)]
    if let Some(dir) = path.parent().map(|d| if d.as_os_str().is_empty() { std::path::Path::new(".") } else { d }) {
        std::fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

#[cfg(target_arch = "wasm32")]
fn read(name: &str) -> Option<String> {
    storage()?.get_item(name).ok().flatten()
}

#[cfg(target_arch = "wasm32")]
fn files() -> Vec<String> {
    storage().map(|s| (0..s.length().unwrap_or(0)).filter_map(|i| s.key(i).ok().flatten()).collect()).unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
fn remove(name: &str) {
    if let Some(s) = storage() {
        let _ = s.remove_item(name);
    }
}

#[cfg(target_arch = "wasm32")]
fn present(name: &str) -> bool {
    read(name).is_some()
}

#[cfg(target_arch = "wasm32")]
pub fn set_main_game(kind: &str) {
    let r = storage().map(|s| if kind == "t3" { s.remove_item(GAME) } else { s.set_item(GAME, kind) });
    if !matches!(r, Some(Ok(()))) {
        failed("The main game could not be kept: this browser keeps no storage for the page".into());
    }
}

#[cfg(target_arch = "wasm32")]
fn keep_aside(file: &str, text: &str) -> bool {
    storage().is_some_and(|s| s.set_item(&format!("{}.corrupt-{}", file, js_sys::Date::now() as u64), text).is_ok())
}

/// In a browser each item is written whole (local storage); the last save is kept as the backup item first.
#[cfg(target_arch = "wasm32")]
fn write(file: &str, text: &str) {
    if read_only() {
        return;
    }
    let Some(s) = storage() else {
        failed("The game could not be saved: this browser keeps no storage for the page".into());
        return;
    };
    if let Some(old) = s.get_item(file).ok().flatten().filter(|o| serde_json::from_str::<Records>(o).is_ok()) {
        let _ = s.set_item(&format!("{file}.bak"), &old);
    }
    // (the page's storage is shared with the replays: full, some of them go)
    if s.set_item(file, text).is_err() {
        failed("The game could not be saved: the browser's storage for this page is full (delete some replays)".into());
    }
}

/// A value that does not read as `T`: T's default (a setting must not lose the records with it).
fn lenient<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    let v = <serde_json::Value as serde::Deserialize>::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or_else(|e| {
        log::warn!("save: a setting does not read ({e}); its defaults");
        T::default()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vf4_training_records_round_trip_without_losing_vs_records() {
        let mut records = Records::default();
        records.vf4.finish(["AKI", "LAU"], [0, 1], Some(0));
        records.vf4_command.insert("aki".to_owned(), vf4::command::Record { cleared: [32, 34].into(), best_frames: Some(3600) });
        let text = serde_json::to_string(&records).unwrap();
        let (loaded, broken) = choose(Some(&text), None);
        assert!(!broken);
        let loaded = loaded.unwrap();
        assert_eq!(loaded.vf4.get(0, "AKI").wins, 1);
        assert_eq!(loaded.vf4.get(1, "LAU").losses, 1);
        assert_eq!(loaded.vf4_command, records.vf4_command);
        assert!(choose(Some("{}"), None).0.unwrap().vf4_command.is_empty());
    }

    #[test]
    fn a_pak_takes_over_what_its_game_saved_in_the_engine() {
        write("openkumite_save_tobal2.json", r#"{"difficulty":2,"tobal2":{"mono":true}}"#);
        write("openkumite_tobal2_local_3.json", "[1]");
        let progress = pak_saved("tobal2", "progress").unwrap();
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&progress).unwrap()["mono"], true);
        assert_eq!(pak_saved("tobal2", "party_local_3").unwrap(), b"[1]");
        assert_eq!(pak_saved("tobal2", "party_local_4"), None);
        assert_eq!(pak_saved("ledge", "party_local_3"), None);
        write(SC2, r#"{"time_attack":[[616,"AAA"]],"survival":[[3,4,"BBB"]]}"#);
        write(WEAPON_MASTER, r#"{"gold":77}"#);
        let records: serde_json::Value = serde_json::from_slice(&pak_saved("sc2", "records").unwrap()).unwrap();
        assert!(records["time_attack"][0][0] == 616 && records["survival"][0][1] == 4);
        assert_eq!(sc2_weapon_master().gold, 77);
        write(TTT, r#"{"difficulty":2,"ttt":{"stage":3}}"#);
        assert_eq!(Records::cross_tekken_unlocks().0, 3);
        assert!(pak_save("ttt", "records", br#"{"difficulty":2,"ttt":{"stage":5}}"#));
        assert_eq!(Records::cross_tekken_unlocks().0, 5);
        // its own save comes first from then on
        assert!(pak_save("tobal2", "party_local_3", b"[2]"));
        assert_eq!(pak_saved("tobal2", "party_local_3").unwrap(), b"[2]");
    }

    #[test]
    fn a_pak_lists_reads_and_removes_the_engines_replays() {
        let folder = save_dir().join("replays");
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["5", "5-1"] {
            std::fs::write(folder.join(format!("{name}.okreplay")), name).unwrap();
        }
        let replays = |id| pak_saves(id).into_iter().filter(|n| n.starts_with(REPLAY)).collect::<Vec<_>>();
        assert_eq!(replays("t3"), ["replay_5", "replay_5_1"]);
        assert!(replays("vf4").is_empty() && pak_saved("vf4", "replay_5").is_none());
        assert_eq!(pak_saved("ttt", "replay_5_1").unwrap(), b"5-1");
        // one the pak wrote again is listed once, and gone when removed
        assert!(pak_save("t3", "replay_5", b"{}"));
        assert_eq!((replays("t3").len(), pak_saved("t3", "replay_5").unwrap()), (2, b"{}".to_vec()));
        assert!(pak_save_remove("t3", "replay_5"));
        assert_eq!((replays("t3"), replays::ids()), (vec!["replay_5_1".to_owned()], vec!["5-1".to_owned()]));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_bloody_roar_paks_take_over_the_card_and_the_replays() {
        use kumite_game::bloody_roar::fight::br3::memcard::{CardStore, MemoryCard};
        let folder = save_dir().join("beast");
        std::fs::create_dir_all(folder.join("replays")).unwrap();
        std::fs::create_dir_all(folder.join("br3/memcard/BASLUS-1/empty")).unwrap();
        for (file, text) in [("save.json", "card"), ("prefs.json", "{}"), ("replays/20260102-030405_YUG-ALI.okbr", "new"), ("replays/old.br2r", "old"), ("replays/note.txt", "-")] {
            std::fs::write(folder.join(file), text).unwrap();
        }
        std::fs::write(folder.join("br3/memcard/BASLUS-1/icon.sys"), [0, 255]).unwrap();
        for id in ["br1", "br2"] {
            assert_eq!((pak_saved(id, "card").unwrap(), pak_saved(id, "prefs").unwrap(), pak_saved(id, "net")), (b"card".to_vec(), b"{}".to_vec(), None));
            assert_eq!(pak_saves(id).into_iter().filter(|n| n.starts_with(beast::REPLAY)).collect::<Vec<_>>(), ["r_20260102030405yugali", "r_old"]);
            assert_eq!(pak_saved(id, "r_20260102030405yugali").unwrap(), b"new");
        }
        assert!(pak_save_remove("br2", "r_old") && pak_saved("br2", "r_old").is_none());
        let card: MemoryCard = serde_json::from_slice(&pak_saved("br3", "card").unwrap()).unwrap();
        assert_eq!(card.read("BASLUS-1/icon.sys").unwrap(), [0, 255]);
        assert_eq!(card.list("BASLUS-1").unwrap().len(), 2);
        assert!(pak_saved("br3", "r_old").is_none() && pak_saved("vf4", "card").is_none());
    }

    #[test]
    fn a_paks_saves_are_its_own() {
        assert!(pak_save("one", "progress", &[0, 9, 255]) && pak_save("two", "progress", b""));
        assert_eq!(pak_saved("one", "progress").unwrap(), [0, 9, 255]);
        assert_eq!(pak_saved("two", "progress").unwrap(), b"");
        assert_eq!(pak_saved("one", "other"), None);
        for bad in ["", "../x", "a/b", "A", "a-b"] {
            assert!(!pak_save("one", bad, b"x") && !pak_save(bad, "x", b"x"));
        }
    }

    #[test]
    fn a_broken_save_falls_back_to_the_backup() {
        let good = serde_json::to_string(&Records { difficulty: 2, ..Default::default() }).unwrap();
        let (r, broken) = choose(Some(&good), None);
        assert_eq!((r.map(|r| r.difficulty), broken), (Some(2), false));
        // cut off mid-write (the old non-atomic save), the backup whole
        let (r, broken) = choose(Some(&good[..good.len() / 2]), Some(&good));
        assert_eq!((r.map(|r| r.difficulty), broken), (Some(2), true));
        let (r, broken) = choose(Some("{"), Some("garbage"));
        assert!(r.is_none() && broken);
        assert!(choose(None, None).0.is_none());
        // a save from before a field existed reads, with its default
        let (r, _) = choose(Some("{\"name_unlock\": true}"), None);
        assert_eq!(r.map(|r| (r.name_unlock, r.difficulty)), Some((true, 1)));
    }

    /// A save edited by hand (or broken) with numbers out of every range: loaded, then all in range.
    #[test]
    fn a_hostile_save_is_brought_into_range() {
        let long = "X".repeat(100_000);
        let text = format!(
            r#"{{"time_attack": [[4294967295, "{long}"]], "survival": [[18446744073709551615, 7, "{long}"]], "usage": {usage},
               "page": 255, "stage_rotor": 255, "difficulty": 18446744073709551615, "online_name": "{long}",
               "graphics": {{"display": "Window", "resolution": [0, 4294967295], "scale": 1e30, "vsync": true, "smooth_textures": false, "stats": false}}}}"#,
            usage = serde_json::to_string(&vec![[u16::MAX; 4]; 5000]).unwrap()
        );
        let (r, broken) = choose(Some(&text), None);
        assert!(!broken);
        let mut r = r.expect("it reads");
        r.sanitize();
        assert_eq!((r.page, r.difficulty, r.usage.len()), (0, 2, MAX_ROWS));
        assert_eq!(r.survival[0].0, 0);
        assert!(r.survival[0].2.len() <= MAX_NAME && r.time_attack[0].1.len() <= MAX_NAME && r.online_name.len() <= tekken_pak::room::MAX_NAME);
        assert!((0.25..=2.0).contains(&r.graphics.scale));
        assert!(r.graphics.resolution.iter().all(|&d| (crate::graphics::MIN_SIDE..=crate::graphics::MAX_SIDE).contains(&d)));
        let mut nan = Records::default();
        nan.graphics.scale = f32::NAN;
        nan.sanitize();
        assert_eq!(nan.graphics.scale, 1.0);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn saving_replaces_the_file_whole_and_keeps_the_last_one() {
        let dir = std::env::temp_dir().join(format!("openkumite_save_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("save.json");
        let text = |d: usize| serde_json::to_string(&Records { difficulty: d, ..Default::default() }).unwrap();
        write_atomic(&path, text(0).as_bytes()).unwrap();
        write_atomic(&path, text(2).as_bytes()).unwrap();
        let read = |p: &std::path::Path| serde_json::from_str::<Records>(&std::fs::read_to_string(p).unwrap()).unwrap().difficulty;
        assert_eq!(read(&path), 2);
        assert_eq!(read(&dir.join("save.json.bak")), 0, "the last save kept");
        assert!(!dir.join("save.json.tmp").exists() && !dir.join("save.json.bak.tmp").exists(), "no temporary files left");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A save there that is not text is kept aside, byte for byte, before anything is written over it.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_save_not_text_is_kept_aside() {
        let _game = GAME_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        std::fs::create_dir_all(save_dir()).unwrap();
        let bytes = b"{\"name_unlock\": \xff}";
        std::fs::write(at(FILE), bytes).unwrap();
        assert!(load_text().is_none() && !read_only());
        let kept: Vec<_> = std::fs::read_dir(save_dir()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&format!("{FILE}.corrupt-"))).map(|e| e.path()).collect();
        assert_eq!(kept.iter().map(|p| std::fs::read(p).unwrap()).collect::<Vec<_>>(), [bytes.to_vec()]);
        for p in kept.iter().chain([&at(FILE)]) {
            std::fs::remove_file(p).unwrap();
        }
    }

    /// The first window holds the folder's lock; another one cannot take it.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_save_folder_is_locked() {
        assert!(lock().is_none() && !read_only());
        let other = std::fs::OpenOptions::new().write(true).open(at(LOCK)).unwrap();
        assert!(matches!(other.try_lock(), Err(std::fs::TryLockError::WouldBlock)));
    }
}
