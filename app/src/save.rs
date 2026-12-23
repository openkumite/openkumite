//! What this port keeps between runs: its own settings (graphics, controls) and what each game pak saves, opaque to it.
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
    let text = read(&pak_file(id, name)?)?;
    let (pairs, []) = text.trim().as_bytes().as_chunks::<2>() else { return None };
    pairs.iter().map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok()).collect()
}
/// The names of what a pak saved.
pub(crate) fn pak_saves(id: &str) -> Vec<String> {
    let Some(start) = pak_file(id, "x").map(|f| f[..f.len() - 1].to_owned()) else { return Vec::new() };
    let mut all: Vec<String> = files("").into_iter().filter_map(|f| f.strip_prefix(&start).map(str::to_owned)).collect();
    all.retain(|n| pak_file(id, n).is_some());
    all.sort_unstable();
    all.dedup();
    all
}
pub(crate) fn pak_save_remove(id: &str, name: &str) -> bool {
    let Some(file) = pak_file(id, name).filter(|_| !read_only()) else { return false };
    remove(&file);
    remove(&format!("{file}.bak"));
    true
}

/// What the player set for the pak builders (packages.rs), as JSON.
const BUILDERS: &str = "openkumite_builders";
pub(crate) fn builder_settings() -> Option<String> {
    read(BUILDERS)
}
pub(crate) fn set_builder_settings(text: &str) {
    write(BUILDERS, text);
}

const TAKEN: &str = "openkumite_taken_over_";
/// Whether what this game saved before it was a pak is its pak's by now.
pub(crate) fn taken_over(id: &str) -> bool {
    present(&format!("{TAKEN}{id}"))
}
/// The most saves taken over from one builder, and their text: a page keeps some 5 MB for everything.
const MOST: (usize, usize) = (1000, if cfg!(target_arch = "wasm32") { 2 << 20 } else { 64 << 20 });
/// Those of them that fit in what is `left`.
fn fitting<'a>(saves: &'a [kumite_builders::Moved], left: &mut (usize, usize)) -> &'a [kumite_builders::Moved] {
    let fits = |s: &&kumite_builders::Moved| {
        let after = left.0.checked_sub(1).zip(left.1.checked_sub(s.data.len()));
        after.inspect(|a| *left = *a).is_some()
    };
    let n = saves.iter().take_while(fits).count();
    if n < saves.len() {
        log::warn!("{} old saves are too many or too large, and stay where they are", saves.len() - n);
    }
    &saves[..n]
}
/// [`take_over`], of all a builder's games.
pub(crate) fn take_over_all<'a>(games: impl IntoIterator<Item = (&'a String, &'a Vec<kumite_builders::Moved>)>) {
    let mut left = MOST;
    for (game, saves) in games {
        take_over(game, fitting(saves, &mut left));
    }
}
/// Give a pak what its game saved before it (its builder knew where that lies, which stays there): once, and never over
/// what the pak itself saved.
fn take_over(id: &str, saves: &[kumite_builders::Moved]) {
    if read_only() || taken_over(id) {
        return;
    }
    let files = saves.iter().filter_map(|s| Some((pak_file(id, &s.name)?, &s.data)));
    let mut all = true;
    for (file, data) in files {
        if !present(&file) {
            write(&file, data);
            all &= present(&file);
        }
    }
    // (one that did not fit is tried again when the builder is added again)
    if all {
        write(&format!("{TAKEN}{id}"), "yes");
    }
}
/// The save's folder, for a builder: it knows what its games kept there.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Kept;
#[cfg(not(target_arch = "wasm32"))]
impl kumite_builders::Saves for Kept {
    fn read(&self, file: &str) -> Option<Vec<u8>> {
        (within(file) && foreign(file)).then(|| std::fs::read(at(file)).ok())?
    }
    fn list(&self, start: &str) -> Vec<String> {
        if within(start) {
            files(start).into_iter().filter(|f| foreign(f)).collect()
        } else {
            Vec::new()
        }
    }
}
/// Whether a path stays in the save's folder: a builder may come from anywhere.
#[cfg(not(target_arch = "wasm32"))]
fn within(path: &str) -> bool {
    std::path::Path::new(path).components().all(|c| matches!(c, std::path::Component::Normal(_)))
}
/// Whether a file is no pak's save, which is that pak's alone. (some disks take other cases, other alphabets' letters
/// and short names, `OPENKU~1`, for the same name)
#[cfg(not(target_arch = "wasm32"))]
fn foreign(file: &str) -> bool {
    file.is_ascii() && !file.contains('~') && !file.to_ascii_lowercase().starts_with("openkumite_pak_")
}
/// The page's storage without the paks' own, as JSON: a builder's worker cannot reach it.
#[cfg(target_arch = "wasm32")]
pub(crate) fn kept_before() -> String {
    let all = files("").into_iter().filter(|f| !f.starts_with("openkumite_pak_"));
    serde_json::Value::Object(all.filter_map(|f| Some((f.clone(), read(&f)?.into()))).collect()).to_string()
}

pub const FILE: &str = "openkumite_save.json";
/// The main game (the Game data screen's MAIN GAME), an item beside the save: its pak's id.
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

/// The main game's id, as kept.
pub fn main_game() -> Option<String> {
    read(GAME).map(|g| g.trim().to_string())
}

/// Held by the tests that change the main game, or read the save's file (the tests share a save folder).
#[cfg(test)]
pub static GAME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Records {
    /// OpenKumite's graphics settings (OPTION > GRAPHICS).
    #[serde(default)]
    pub graphics: crate::graphics::Graphics,
    /// OpenKumite's controls (OPTION > KEY CONFIG); one that does not read is the defaults (the records stay).
    #[serde(default, deserialize_with = "lenient")]
    pub controls: crate::controls::Controls,
    /// Over everything a game plays (0..1).
    #[serde(deserialize_with = "lenient")]
    pub volume: Volume,
    /// What the games kept here before their paks did, for those to take over.
    #[serde(flatten)]
    games: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Volume(pub f32);

impl Default for Volume {
    fn default() -> Self {
        Self(1.)
    }
}

impl Records {
    /// The saved records, or a new player's.
    pub fn load() -> Self {
        let mut r = load_text().unwrap_or_default();
        r.controls = std::mem::take(&mut r.controls).complete();
        r.graphics = std::mem::take(&mut r.graphics).sane();
        r.volume.0 = r.volume.0.clamp(0., 1.);
        r
    }

    pub fn save(&self) {
        if let Ok(t) = serde_json::to_string_pretty(self) {
            write(FILE, &t);
        }
    }
}

/// The saved records: the save, else its backup; one that does not read is kept aside.
fn load_text() -> Option<Records> {
    // (each main game had its own before: its settings go on, what the game kept there stays there)
    let before = || load_named(&format!("openkumite_save_{}.json", main_game()?)).map(|r| Records { games: Default::default(), ..r });
    load_named(FILE).or_else(before)
}
fn load_named(name: &str) -> Option<Records> {
    let backup = read(&format!("{name}.bak"));
    let main = read(name);
    let (records, broken) = choose(name, main.as_deref(), backup.as_deref());
    // (one there that does not read as text at all: not UTF-8, no permission)
    let broken = broken || (main.is_none() && present(name));
    if broken && !read_only() && !keep_aside(name, main.as_deref().unwrap_or_default()) {
        failed("The save does not read and could not be kept aside: nothing is saved this time".into());
        set_read_only();
    }
    records
}

/// The save's text, else the backup's: the records, and whether the save was there but did not read.
fn choose(name: &str, main: Option<&str>, backup: Option<&str>) -> (Option<Records>, bool) {
    let parse = |t: &str| serde_json::from_str::<Records>(t).map_err(|e| e.to_string());
    let broken = match main.map(parse) {
        Some(Ok(r)) => return (Some(r), false),
        Some(Err(e)) => {
            log::warn!("{name} does not read ({e}): kept aside, the backup instead");
            true
        }
        None => false,
    };
    match backup.map(parse) {
        Some(Ok(r)) => {
            log::warn!("{name}: loaded from its backup");
            (Some(r), broken)
        }
        Some(Err(e)) => {
            log::warn!("{name}.bak does not read either ({e}): a new save");
            (None, broken)
        }
        None => (None, broken),
    }
}

#[cfg(not(target_arch = "wasm32"))]
const LOCK: &str = "openkumite_save.lock";

/// Tool runs (`--shot`) never write the save.
static READ_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_read_only() {
    READ_ONLY.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn read_only() -> bool {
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

/// The names in the save's folder, or in the one `start` names, that begin with it; a folder's ends with `/`.
#[cfg(not(target_arch = "wasm32"))]
fn files(start: &str) -> Vec<String> {
    let folder = &start[..start.rfind('/').map_or(0, |k| k + 1)];
    let name = |e: std::fs::DirEntry| Some(format!("{folder}{}{}", e.file_name().to_str()?, if e.file_type().ok()?.is_dir() { "/" } else { "" }));
    std::fs::read_dir(at(folder)).into_iter().flatten().flatten().filter_map(name).filter(|n| n.starts_with(start)).collect()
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

/// The main game chosen.
#[cfg(not(target_arch = "wasm32"))]
pub fn set_main_game(kind: &str) {
    let r = std::fs::create_dir_all(save_dir()).and_then(|_| std::fs::write(at(GAME), kind));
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
fn files(start: &str) -> Vec<String> {
    storage().map(|s| (0..s.length().unwrap_or(0)).filter_map(|i| s.key(i).ok().flatten()).filter(|k| k.starts_with(start)).collect()).unwrap_or_default()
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
    let r = storage().map(|s| s.set_item(GAME, kind));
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

    fn with(difficulty: usize) -> Records {
        Records { games: [("difficulty".to_owned(), difficulty.into())].into_iter().collect(), ..Default::default() }
    }
    fn difficulty(r: &Records) -> u64 {
        r.games["difficulty"].as_u64().unwrap()
    }

    /// A builder is told of what games kept before, not of what paks save, and hands over only so much.
    #[test]
    fn a_builder_reaches_no_paks_saves_and_brings_no_endless_ones() {
        use kumite_builders::{Moved, Saves};
        assert!(pak_save("secret", "records", b"mine"));
        write("old_records.json", "{}");
        assert_eq!(Kept.read("old_records.json").as_deref(), Some(&b"{}"[..]));
        for name in ["openkumite_pak_secret-records", "OpenKumite_PAK_secret-records", "open\u{212a}umite_pak_secret-records", "OPENKU~1", "../old_records.json"] {
            assert!(Kept.read(name).is_none(), "{name}");
        }
        assert!(Kept.list("openkumite_").iter().chain(&Kept.list("")).all(|f| !f.starts_with("openkumite_pak_")));
        assert!(Kept.list("old_").contains(&"old_records.json".to_owned()));
        let saves = |n: usize, len: usize| (0..n).map(|k| Moved { name: format!("s{k}"), data: "0".repeat(len) }).collect::<Vec<_>>();
        let fit = |n, len| fitting(&saves(n, len), &mut MOST.clone()).len();
        assert_eq!((fit(3, 10), fit(MOST.0 + 5, 2), fit(3, MOST.1 / 2)), (3, MOST.0, 2));
        // (one limit for all the games of a builder)
        let mut left = MOST;
        assert_eq!([(); 3].map(|()| fitting(&saves(2, MOST.1 / 4), &mut left).len()), [2, 2, 0]);
        remove("old_records.json");
    }

    /// What a game saved before its pak becomes the pak's once: neither over a newer save nor after its removal.
    #[test]
    fn a_pak_takes_over_what_its_game_saved_before_it() {
        let moved = |name: &str, data: &str| kumite_builders::Moved { name: name.into(), data: data.into() };
        assert!(pak_save("was", "records", b"new") && !taken_over("was"));
        // (the first of a name is the one to keep)
        let saves = [moved("records", "00"), moved("replay_5", "35"), moved("replay_5", "36"), moved("../x", "00")];
        take_over("was", &saves);
        assert_eq!((pak_saved("was", "records").unwrap(), pak_saved("was", "replay_5").unwrap()), (b"new".to_vec(), b"5".to_vec()));
        assert_eq!((pak_saves("was"), taken_over("was")), (vec!["records".to_owned(), "replay_5".to_owned()], true));
        assert!(pak_save_remove("was", "replay_5"));
        take_over("was", &saves);
        assert!(pak_saved("was", "replay_5").is_none());
    }

    #[test]
    fn a_builder_sees_the_folder_of_before() {
        use kumite_builders::Saves;
        std::fs::create_dir_all(save_dir().join("before/one")).unwrap();
        std::fs::write(save_dir().join("before/two.txt"), "2").unwrap();
        let mut names = Kept.list("before/");
        names.sort();
        assert_eq!((names, Kept.read("before/two.txt"), Kept.read("before/three")), (vec!["before/one/".to_owned(), "before/two.txt".to_owned()], Some(b"2".to_vec()), None));
        // (nothing outside the folder, though it is there)
        let outside = std::env::current_exe().unwrap();
        assert!(outside.exists() && Kept.read(outside.to_str().unwrap()).is_none() && Kept.read("before/../before/two.txt").is_none());
        assert!(Kept.list("/").is_empty() && Kept.list("../").is_empty() && Kept.list("before/../").is_empty());
        std::fs::remove_dir_all(save_dir().join("before")).unwrap();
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
        let good = serde_json::to_string(&with(2)).unwrap();
        let (r, broken) = choose(FILE, Some(&good), None);
        assert_eq!((r.map(|r| difficulty(&r)), broken), (Some(2), false));
        // cut off mid-write (the old non-atomic save), the backup whole
        let (r, broken) = choose(FILE, Some(&good[..good.len() / 2]), Some(&good));
        assert_eq!((r.map(|r| difficulty(&r)), broken), (Some(2), true));
        let (r, broken) = choose(FILE, Some("{"), Some("garbage"));
        assert!(r.is_none() && broken);
        assert!(choose(FILE, None, None).0.is_none());
        // a save without the settings reads, with their defaults
        let (r, _) = choose(FILE, Some("{\"name_unlock\": true}"), None);
        assert_eq!(r.map(|r| (r.games["name_unlock"].clone(), r.graphics)), Some((true.into(), Default::default())));
    }

    /// A save edited by hand (or broken) with numbers out of every range: loaded, then all in range.
    #[test]
    fn a_hostile_save_is_brought_into_range() {
        let text = r#"{"graphics": {"display": "Window", "resolution": [0, 4294967295], "scale": 1e30, "vsync": true, "smooth_textures": false, "stats": false}}"#;
        let (r, broken) = choose(FILE, Some(text), None);
        assert!(!broken);
        let g = r.expect("it reads").graphics.sane();
        assert!((0.25..=2.0).contains(&g.scale));
        assert!(g.resolution.iter().all(|&d| (crate::graphics::MIN_SIDE..=crate::graphics::MAX_SIDE).contains(&d)));
        assert_eq!(crate::graphics::Graphics { scale: f32::NAN, ..Default::default() }.sane().scale, 1.0);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn saving_replaces_the_file_whole_and_keeps_the_last_one() {
        let dir = std::env::temp_dir().join(format!("openkumite_save_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("save.json");
        let text = |d: usize| serde_json::to_string(&with(d)).unwrap();
        write_atomic(&path, text(0).as_bytes()).unwrap();
        write_atomic(&path, text(2).as_bytes()).unwrap();
        let read = |p: &std::path::Path| serde_json::from_str::<Records>(&std::fs::read_to_string(p).unwrap()).unwrap();
        let read = |p| difficulty(&read(p));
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
