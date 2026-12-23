//! The Game data screen's host natively (the desktops' datascreen.rs, Android's android.rs): the player's copies as
//! chosen, the job making a pak of them on its thread (a [`PakBuilder`](kumite_builders::PakBuilder)'s), the space
//! check before it, its outcome; as the screen ([`crate::gamedata`]) shows them. How a copy is chosen is the
//! platform's (a system dialog; Android's picker and copy).

use crate::gamedata::{self, Abilities, Command, JobView, Outcome, Pending, Slot, Status};
use kumite_builders::{Files, Game, Input, InputKind, Source, Sources, CANCELLED};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// A job running: its log, its cancel flag, what it wrote, and the thread.
struct Running {
    game: &'static Game,
    log: Arc<Mutex<Vec<String>>>,
    cancel: Arc<AtomicBool>,
    written: Arc<AtomicU64>,
    expected: u64,
    thread: Option<JoinHandle<anyhow::Result<()>>>,
    started: web_time::Instant,
}

/// The player's copy of an input.
struct Chosen {
    path: PathBuf,
    /// The folder it was copied to (Android), removed with it.
    scratch: Option<PathBuf>,
}

/// The game data's state and its job.
pub struct Jobs {
    pub paks: crate::paks::Paks,
    games: Vec<&'static Game>,
    /// By the input's id: the same copy serves every game that takes it.
    chosen: BTreeMap<&'static str, Chosen>,
    /// The parts to leave out, by the input's id.
    skip: BTreeMap<&'static str, Vec<String>>,
    running: Option<Running>,
    /// The last job's, until seen.
    pub outcome: Option<Outcome>,
    /// A job waiting for the player: the space looks short.
    pub pending: Option<Pending>,
    /// What went wrong outside a job (a pick), until the next command.
    pub message: Option<String>,
}

/// The space free where `path` is (its nearest folder that exists).
fn free_space(path: &Path) -> Option<u64> {
    path.ancestors().find(|p| p.exists()).and_then(|p| fs4::available_space(p).ok())
}

impl Drop for Jobs {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Jobs {
    /// The paks kept in `root`.
    pub fn new(root: &Path) -> Self {
        Self { paks: crate::paks::Paks::new(root), games: kumite_builders::games(), chosen: BTreeMap::new(), skip: BTreeMap::new(), running: None, outcome: None, pending: None, message: None }
    }

    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    fn game(&self, id: &str) -> Option<&'static Game> {
        self.games.iter().copied().find(|g| g.id == id)
    }

    /// The player's copy for an input (`scratch`: the folder it was copied to). A game of one input is converted now.
    pub fn choose(&mut self, slot: Slot, path: PathBuf, scratch: Option<PathBuf>) {
        self.message = None;
        self.forget(slot.input);
        self.chosen.insert(slot.input, Chosen { path, scratch });
        if self.game(slot.game).is_some_and(|g| g.inputs.len() == 1) {
            self.convert(slot.game, false);
        }
    }

    fn forget(&mut self, input: &str) {
        if let Some(Chosen { scratch: Some(dir), .. }) = self.chosen.remove(input) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Make the game's pak of the copies chosen; first a question when the space looks short (`anyway`: asked already).
    fn convert(&mut self, id: &str, anyway: bool) {
        let (None, Some(game)) = (&self.running, self.game(id)) else { return };
        let none = Vec::new();
        let chosen = || game.inputs.iter().filter_map(|i| Some((i, self.chosen.get(i.id)?, self.skip.get(i.id).unwrap_or(&none))));
        let expected = chosen().map(|(i, _, skip)| i.written(skip)).sum::<u64>();
        let name = |c: &Chosen| c.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let needed = chosen().map(|(i, c, skip)| i.room(&name(c), skip)).sum::<u64>();
        if let Some(free) = free_space(self.paks.root()).filter(|free| !anyway && *free < needed) {
            self.pending = Some(Pending { game, needed, free });
            return;
        }
        let from: anyhow::Result<Sources> = chosen().map(|(i, c, skip)| Ok((i.id.to_string(), Source { files: Files::at(&c.path, i.kind)?, skip: skip.clone() }))).collect();
        match from {
            Ok(from) => self.start(game, from, expected),
            Err(e) => self.message = Some(format!("{e:#}")),
        }
    }

    fn start(&mut self, game: &'static Game, from: Sources, expected: u64) {
        let Some(builder) = kumite_builders::builder(game.id) else { return };
        let (log, cancel, written) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
        let (say, stop, count, out) = (log.clone(), cancel.clone(), written.clone(), self.paks.path_for(game.id));
        let thread = std::thread::Builder::new().name("game data".into()).spawn(move || {
            let say = move |line: &str| {
                log::info!("{line}");
                if let Ok(mut l) = say.lock() {
                    l.push(line.to_string());
                }
            };
            if let Some(dir) = out.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // (left when the program ended during a job)
            let _ = std::fs::remove_dir_all(out.with_extension("work"));
            kumite_builders::build_file(builder, game.id, &from, &out, &say, &|| stop.load(Ordering::Relaxed), &count)
        });
        self.message = None;
        self.outcome = None;
        match thread {
            Ok(t) => self.running = Some(Running { game, log, cancel, written, expected, thread: Some(t), started: web_time::Instant::now() }),
            Err(e) => self.message = Some(format!("The job could not start: {e}")),
        }
    }

    pub fn cancel(&mut self) {
        if let Some(r) = &self.running {
            r.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// A job finished: its outcome kept.
    pub fn follow(&mut self) {
        if let Some(failed) = self.paks.follow() {
            self.message = failed.err().map(|e| format!("The pak was not added. {e:#}"));
        }
        let Some(r) = self.running.take_if(|r| r.thread.as_ref().is_some_and(|t| t.is_finished())) else { return };
        let log = r.log.lock().map(|l| l.clone()).unwrap_or_default();
        self.paks.refresh();
        let result = match r.thread.map(|t| t.join()) {
            Some(Ok(result)) => result.map_err(|e| {
                log::error!("{e:#}");
                (e.root_cause().to_string() == CANCELLED, format!("{e:#}"))
            }),
            _ => Err((false, "The conversion stopped unexpectedly.".into())),
        };
        if result.is_ok() {
            // (what was copied for it is not needed twice)
            for i in r.game.inputs {
                if self.chosen.get(i.id).is_some_and(|c| c.scratch.is_some()) {
                    self.forget(i.id);
                }
            }
            if self.main().is_none() {
                crate::save::set_main_game(r.game.id);
            }
        }
        self.outcome = Some(gamedata::outcome(r.game, result, log));
    }

    /// The game Play starts: the player's choice while its pak is here, else none.
    pub fn main(&self) -> Option<String> {
        crate::save::main_game().filter(|id| self.paks.list.iter().any(|p| p.id == *id))
    }

    pub fn open_pak(&self, id: &str) -> anyhow::Result<crate::games::pak::File> {
        crate::games::pak::open(&self.paks.path_for(id))
    }

    /// The state as the screen shows it.
    pub fn status(&self, can: Abilities) -> Status {
        // (a folder copied to the app has no name of its own there)
        let name = |c: &Chosen| match c.path.file_name() {
            Some(n) if c.scratch.as_ref() != Some(&c.path) => n.to_string_lossy().into_owned(),
            _ => "CHOSEN".into(),
        };
        Status {
            games: self.games.clone(),
            chosen: self.chosen.iter().map(|(id, c)| (id.to_string(), name(c))).collect(),
            skip: self.skip.iter().map(|(id, s)| (id.to_string(), s.clone())).collect(),
            main: crate::save::main_game(),
            job: self.running.as_ref().map(|r| JobView {
                game: r.game,
                seconds: r.started.elapsed().as_secs_f64(),
                log: r.log.lock().map(|l| l.clone()).unwrap_or_default(),
                fraction: r.written.load(Ordering::Relaxed) as f32 / r.expected.max(1) as f32,
                cancelling: r.cancel.load(Ordering::Relaxed),
            }),
            outcome: self.outcome.clone(),
            pending: self.pending.clone(),
            paks: self.paks.list.clone(),
            adding_pak: self.paks.busy(),
            message: self.message.clone(),
            can,
            ..Default::default()
        }
    }

    /// The screen's commands every platform does alike; the others back (picking, playing, quitting: the
    /// platform's).
    pub fn command(&mut self, c: Command) -> Option<Command> {
        match c {
            Command::RemovePak(id) if !self.busy() => self.message = self.paks.remove(&id),
            Command::Drop(_, paths) if paths.first().is_some_and(|p| crate::paks::is_pak(p)) => self.paks.add(paths[0].clone(), None),
            Command::Drop(None, _) => self.message = Some("Drop it on the game it is for.".into()),
            Command::Skip(input, parts) => drop(self.skip.insert(input, parts)),
            Command::Forget(input) if !self.busy() => self.forget(input),
            Command::Convert(game) => self.convert(game, false),
            Command::Cancel => self.cancel(),
            Command::ConvertAnyway => {
                if let Some(p) = self.pending.take() {
                    self.convert(p.game.id, true);
                }
            }
            Command::DropPending => self.pending = None,
            Command::Seen => self.outcome = None,
            Command::MainGame(id) => crate::save::set_main_game(&id),
            other => return Some(other),
        }
        None
    }
}

/// What a builder says of an input.
pub fn input(slot: Slot) -> Option<&'static Input> {
    let game = kumite_builders::games().into_iter().find(|g| g.id == slot.game)?;
    game.inputs.iter().find(|i| i.id == slot.input)
}

/// In a folder (dropped; Android's picker's copy, a .zip unpacked), what to choose for an input: the disc image (a
/// sheet, .cue, .ccd or .mds, else a .chd or .pbp, else the image named Track 1, else the largest:
/// ok_converter_common's `main_image`; the folder's own files first, then its sub-folders'), or the folder itself.
pub fn input_in(dir: &Path, kind: InputKind, types: &[&str]) -> anyhow::Result<PathBuf> {
    use ok_converter_common::disc::{main_image, StdFolder};
    if kind == InputKind::Folder {
        return Ok(dir.to_path_buf());
    }
    let mut dirs = vec![dir.to_path_buf()];
    let mut k = 0;
    while let Some(d) = dirs.get(k).cloned() {
        let (mut files, mut subs) = (Vec::new(), Vec::new());
        for path in std::fs::read_dir(&d)?.flatten().map(|e| e.path()) {
            if path.is_dir() { &mut subs } else { &mut files }.push(path);
        }
        files.sort();
        subs.sort();
        let wanted = files.iter().find(|p| p.extension().is_some_and(|x| types.iter().any(|t| x.eq_ignore_ascii_case(t))));
        let image = || main_image(&StdFolder(d.clone())).map(|name| d.join(name));
        if let Some(path) = wanted.cloned().or_else(|| types.is_empty().then(image).flatten()) {
            return Ok(path);
        }
        // (the one file it is, unpacked)
        if !types.is_empty() && !files.is_empty() {
            return Ok(d);
        }
        dirs.extend(subs);
        k += 1;
    }
    anyhow::bail!("There is no disc image in that folder (.cue, .bin, .chd, .iso, .ccd, .mds, .ecm, .pbp, or an archive of it).")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_input_in_a_copied_folder() {
        let dir = std::env::temp_dir().join(format!("ok_dataui_input_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let image = || input_in(&dir, InputKind::Image, &[]);
        assert!(image().is_err());
        std::fs::write(dir.join("sub/game.chd"), vec![0u8; 10]).unwrap();
        assert_eq!(image().unwrap(), dir.join("sub/game.chd"), "in a sub-folder");
        std::fs::write(dir.join("other.BIN"), vec![0u8; 5]).unwrap();
        std::fs::write(dir.join("big.bin"), vec![0u8; 9]).unwrap();
        assert_eq!(image().unwrap(), dir.join("big.bin"), "the folder's own, the largest");
        std::fs::write(dir.join("Game (Track 1).bin"), vec![0u8; 1]).unwrap();
        assert_eq!(image().unwrap(), dir.join("Game (Track 1).bin"), "track 1 first");
        std::fs::write(dir.join("Game.cue"), b"FILE").unwrap();
        assert_eq!(image().unwrap(), dir.join("Game.cue"), "the sheet first");
        assert_eq!(input_in(&dir, InputKind::Folder, &[]).unwrap(), dir);
        // an input of its own type: that file, or its files unpacked
        assert_eq!(input_in(&dir, InputKind::Image, &["rom"]).unwrap(), dir);
        std::fs::write(dir.join("set.ROM"), b"x").unwrap();
        assert_eq!(input_in(&dir, InputKind::Image, &["rom"]).unwrap(), dir.join("set.ROM"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Every game offered on this system can be asked for and, without a true copy, fails with its reason and leaves
    /// nothing behind.
    #[test]
    fn a_wrong_copy_is_refused_and_leaves_no_pak() {
        let root = std::env::temp_dir().join(format!("ok_dataui_wrong_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("wrong.iso");
        std::fs::write(&file, vec![7u8; 40 * 2048]).unwrap();
        for game in kumite_builders::games() {
            let mut jobs = Jobs::new(&root);
            for i in game.inputs {
                let path = if i.kind == InputKind::Folder { root.clone() } else { file.clone() };
                jobs.chosen.insert(i.id, Chosen { path, scratch: None });
            }
            jobs.convert(game.id, true);
            assert!(jobs.busy(), "{}: {:?}", game.id, jobs.message);
            while jobs.busy() {
                jobs.follow();
                std::thread::yield_now();
            }
            let o = jobs.outcome.clone().unwrap();
            assert!(!o.ok && !o.cancelled && !o.message.is_empty(), "{}: {}", game.id, o.message);
            assert!(jobs.paks.list.is_empty());
            assert_eq!(std::fs::read_dir(root.join("paks")).unwrap().count(), 0, "{}", game.id);
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
