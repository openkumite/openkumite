//! Runs a builder with wasmtime.

use crate::{manifest, Copied, InputKind, Moved, Saves, Wanted, CANCELLED};
use anyhow::{anyhow, bail, ensure, Context, Result};
use ok_pak_common::module::{FAILED, LOG, PAK, SAVES, UNPACKED};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wasmtime::{Caller, Config, Engine, Extern, ExternType, Instance, Linker, Module, Store, StoreLimits, StoreLimitsBuilder, UpdateDeadline, Val};

/// How soon a cancelled job stops.
const BEAT: Duration = Duration::from_millis(50);
/// The most memory a builder may take: whole movies and sounds are in it while they are converted.
const MAX_MEMORY: usize = 2 << 30;
/// How long a builder may take to say what its games saved: it is asked unattended, as an update is added.
const ASKED: Duration = if cfg!(test) { Duration::from_secs(1) } else { Duration::from_secs(30) };

type Log = Arc<dyn Fn(&str) + Send + Sync>;
type Cancelled = Arc<dyn Fn() -> bool + Send + Sync>;

/// The player's copy of an input.
pub struct Copy {
    pub path: PathBuf,
    pub kind: InputKind,
    /// The parts to leave out.
    pub skip: Vec<String>,
}

/// What a pak is made of.
pub enum MadeOf {
    /// By the input's id.
    Copies(BTreeMap<String, Copy>),
    /// The game's pak that is there: only its logic is new.
    Pak,
}

/// A file read and written at places.
struct Opened(File);

impl Opened {
    fn read(&mut self, at: u64, buf: &mut [u8]) -> Result<()> {
        self.0.seek(SeekFrom::Start(at))?;
        Ok(self.0.read_exact(buf)?)
    }
    fn write(&mut self, at: u64, data: &[u8]) -> Result<()> {
        self.0.seek(SeekFrom::Start(at))?;
        Ok(self.0.write_all(data)?)
    }
}

struct Host {
    log: Log,
    cancelled: Cancelled,
    written: Arc<AtomicU64>,
    kept: Option<Box<dyn Saves + Send>>,
    /// The player's files by number, the last one open. (a folder has thousands)
    inputs: Vec<PathBuf>,
    input: Option<(u32, Opened)>,
    /// The pak's file, and the folder of the work files; none: the module may write nothing.
    out: Option<(PathBuf, PathBuf)>,
    /// How many files the job has.
    most: u32,
    files: BTreeMap<u32, Opened>,
    reply: Vec<u8>,
    failed: Option<String>,
    saves: Vec<Moved>,
    limits: StoreLimits,
}

impl Host {
    fn new(log: Log, cancelled: Cancelled) -> Self {
        let limits = StoreLimitsBuilder::new().memory_size(MAX_MEMORY).memories(1).tables(1).table_elements(1 << 20).build();
        Self {
            log,
            cancelled,
            written: Arc::default(),
            kept: None,
            inputs: Vec::new(),
            input: None,
            out: None,
            most: 0,
            files: BTreeMap::new(),
            reply: Vec::new(),
            failed: None,
            saves: Vec::new(),
            limits,
        }
    }
    fn input(&mut self, id: u32) -> Result<&mut Opened> {
        if self.input.as_ref().is_none_or(|i| i.0 != id) {
            let path = self.inputs.get(id as usize).context("there is no such file")?;
            self.input = Some((id, Opened(File::open(path).with_context(|| path.display().to_string())?)));
        }
        Ok(&mut self.input.as_mut().context("no file")?.1)
    }
    fn file(&mut self, id: u32) -> Result<&mut Opened> {
        let (Some((pak, work)), true) = (&self.out, id < self.most) else { bail!("there is no file {id}") };
        let path = if id == PAK { pak.clone() } else { work.join(id.to_string()) };
        Ok(match self.files.entry(id) {
            std::collections::btree_map::Entry::Occupied(f) => f.into_mut(),
            std::collections::btree_map::Entry::Vacant(v) => v.insert(Opened(File::options().read(true).write(true).create(true).truncate(true).open(path)?)),
        })
    }
    fn say(&mut self, what: u32, text: &[u8]) {
        let words = String::from_utf8_lossy(text);
        match what {
            LOG => (self.log)(&words),
            FAILED => {
                self.failed.get_or_insert(words.into_owned());
            }
            SAVES => self.saves = serde_json::from_slice(text).unwrap_or_default(),
            _ => {}
        }
    }
    /// A function's answer: below 0 the reason is the reply, so many bytes long.
    fn answer(&mut self, done: Result<u64>) -> i64 {
        done.map(|n| n as i64).unwrap_or_else(|e| {
            self.reply = format!("{e:#}").into_bytes();
            -(self.reply.len() as i64)
        })
    }
    fn some(&mut self, reply: Option<Vec<u8>>) -> i32 {
        let Some(reply) = reply else { return -1 };
        self.reply = reply;
        i32::try_from(self.reply.len()).unwrap_or(-1)
    }
}

fn error(e: wasmtime::Error) -> anyhow::Error {
    anyhow!("{e:#}")
}

/// So many bytes of the module's memory, and the host.
fn at<'a>(c: &'a mut Caller<'_, Host>, ptr: u32, len: u32) -> wasmtime::Result<(&'a mut [u8], &'a mut Host)> {
    let Some(Extern::Memory(m)) = c.get_export("memory") else { return Err(wasmtime::Error::msg("the builder has no memory")) };
    let (bytes, host) = m.data_and_store_mut(c);
    let part = bytes.get_mut(ptr as usize..).and_then(|b| b.get_mut(..len as usize));
    Ok((part.ok_or_else(|| wasmtime::Error::msg("the builder named memory it does not have"))?, host))
}

fn link(engine: &Engine, module: &Module) -> wasmtime::Result<Linker<Host>> {
    type C<'a> = Caller<'a, Host>;
    let (mut l, own, wasi) = (Linker::<Host>::new(engine), "kumite_builder", "wasi_snapshot_preview1");
    l.func_wrap(own, "read", |mut c: C, id: u32, from: u64, ptr: u32, len: u32| -> wasmtime::Result<i32> {
        let (buf, host) = at(&mut c, ptr, len)?;
        let done = host.input(id).and_then(|f| f.read(from, buf));
        Ok(host.answer(done.map(|()| 0)) as i32)
    })?;
    l.func_wrap(own, "load", |mut c: C, id: u32, from: u64, ptr: u32, len: u32| -> wasmtime::Result<i32> {
        let (buf, host) = at(&mut c, ptr, len)?;
        let done = host.file(id).and_then(|f| f.read(from, buf));
        Ok(host.answer(done.map(|()| 0)) as i32)
    })?;
    l.func_wrap(own, "store", |mut c: C, id: u32, to: u64, ptr: u32, len: u32| -> wasmtime::Result<i32> {
        let (data, host) = at(&mut c, ptr, len)?;
        let done = host.file(id).and_then(|f| f.write(to, data));
        Ok(host.answer(done.map(|()| 0)) as i32)
    })?;
    l.func_wrap(own, "size", |mut c: C, id: u32| {
        let host = c.data_mut();
        let done = host.file(id).and_then(|f| Ok(f.0.metadata()?.len()));
        host.answer(done)
    })?;
    l.func_wrap(own, "cut", |mut c: C, id: u32, len: u64| {
        let host = c.data_mut();
        let done = host.file(id).and_then(|f| Ok(f.0.set_len(len)?));
        host.answer(done.map(|()| 0)) as i32
    })?;
    // (the pak is synced when it is whole)
    l.func_wrap(own, "flush", |_: u32| 0i32)?;
    l.func_wrap(own, "say", |mut c: C, what: u32, ptr: u32, len: u32| -> wasmtime::Result<()> {
        let (text, host) = at(&mut c, ptr, len)?;
        host.say(what, text);
        Ok(())
    })?;
    l.func_wrap(own, "written", |c: C, bytes: u64| c.data().written.store(bytes, Ordering::Relaxed))?;
    l.func_wrap(own, "kept", |mut c: C, ptr: u32, len: u32| -> wasmtime::Result<i32> {
        let (name, host) = at(&mut c, ptr, len)?;
        let found = std::str::from_utf8(name).ok().and_then(|n| host.kept.as_ref()?.read(n));
        Ok(host.some(found))
    })?;
    l.func_wrap(own, "kept_names", |mut c: C, ptr: u32, len: u32| -> wasmtime::Result<i32> {
        let (start, host) = at(&mut c, ptr, len)?;
        let found = std::str::from_utf8(start).ok().and_then(|s| serde_json::to_vec(&host.kept.as_ref()?.list(s)).ok());
        Ok(host.some(found))
    })?;
    l.func_wrap(own, "reply", |mut c: C, ptr: u32| -> wasmtime::Result<()> {
        let reply = std::mem::take(&mut c.data_mut().reply);
        at(&mut c, ptr, reply.len() as u32)?.0.copy_from_slice(&reply);
        Ok(())
    })?;
    // WASI, where Rust's library looks: nothing is there
    l.allow_shadowing(true);
    for i in module.imports().filter(|i| i.module() == wasi) {
        if let ExternType::Func(ty) = i.ty() {
            // (8: no such folder; 52: not supported)
            let code = if i.name() == "fd_prestat_get" { 8 } else { 52 };
            l.func_new(wasi, i.name(), ty, move |_, _, out| {
                out.iter_mut().for_each(|v| *v = Val::I32(code));
                Ok(())
            })?;
        }
    }
    // what a converter prints goes to the program's log
    l.func_wrap(wasi, "fd_write", |mut c: C, _: u32, parts: u32, n: u32, wrote: u32| -> wasmtime::Result<i32> {
        let mut total = 0u32;
        for i in 0..n.min(64) {
            let part = at(&mut c, parts.saturating_add(i * 8), 8)?.0;
            let word = |k: usize| u32::from_le_bytes([part[k], part[k + 1], part[k + 2], part[k + 3]]);
            let (ptr, len) = (word(0), word(4));
            let text = String::from_utf8_lossy(at(&mut c, ptr, len)?.0);
            if !text.trim().is_empty() {
                log::info!("{}", text.trim_end());
            }
            total = total.saturating_add(len);
        }
        at(&mut c, wrote, 4)?.0.copy_from_slice(&total.to_le_bytes());
        Ok(0)
    })?;
    l.func_wrap(wasi, "clock_time_get", |mut c: C, _: u32, _: u64, ptr: u32| -> wasmtime::Result<i32> {
        at(&mut c, ptr, 8)?.0.fill(0);
        Ok(0)
    })?;
    l.func_wrap(wasi, "random_get", |mut c: C, ptr: u32, len: u32| -> wasmtime::Result<i32> {
        // (the same pak every time)
        at(&mut c, ptr, len)?.0.fill(0x5a);
        Ok(0)
    })?;
    for name in ["environ_sizes_get", "args_sizes_get"] {
        l.func_wrap(wasi, name, |mut c: C, a: u32, b: u32| -> wasmtime::Result<i32> {
            at(&mut c, a, 4)?.0.fill(0);
            at(&mut c, b, 4)?.0.fill(0);
            Ok(0)
        })?;
    }
    for name in ["environ_get", "args_get"] {
        l.func_wrap(wasi, name, |_: u32, _: u32| 0i32)?;
    }
    l.func_wrap(wasi, "proc_exit", |code: u32| -> wasmtime::Result<()> { Err(wasmtime::Error::msg(format!("the builder stopped itself ({code})"))) })?;
    Ok(l)
}

/// A builder's code, compiled.
struct Code {
    engine: Engine,
    module: Module,
}

impl Code {
    /// `quiet`: compiled on one core, as something else needs the others.
    fn load(builder: &Path, quiet: bool) -> Result<Self> {
        let code = kumite_pak::builder::code(BufReader::new(File::open(builder)?))?;
        let mut config = Config::new();
        config.epoch_interruption(true);
        config.parallel_compilation(!quiet);
        let engine = Engine::new(&config).map_err(error)?;
        let module = Module::new(&engine, code).map_err(error)?;
        Ok(Self { engine, module })
    }
    /// Call one of its functions with what it is told.
    fn run(&self, name: &str, told: &[u8], host: Host) -> Result<Host> {
        let mut store = Store::new(&self.engine, host);
        store.limiter(|h| &mut h.limits);
        store.set_epoch_deadline(1);
        store.epoch_deadline_callback(|c| if (c.data().cancelled)() { Err(wasmtime::Error::msg(CANCELLED)) } else { Ok(UpdateDeadline::Continue(1)) });
        let running = Arc::new(());
        let (weak, engine) = (Arc::downgrade(&running), self.engine.clone());
        std::thread::spawn(move || {
            while weak.strong_count() > 0 {
                engine.increment_epoch();
                std::thread::sleep(BEAT);
            }
        });
        let called = link(&self.engine, &self.module).and_then(|l| l.instantiate(&mut store, &self.module)).and_then(|i| call(&mut store, i, name, told));
        drop(running);
        let mut host = store.into_data();
        ensure!(!(host.cancelled)(), CANCELLED);
        match (host.failed.take(), called) {
            (Some(why), _) => Err(anyhow!(why)),
            (None, Ok(0)) => Ok(host),
            (None, Ok(n)) => Err(anyhow!("the builder failed ({n})")),
            (None, Err(e)) => Err(error(e)),
        }
    }
}

fn call(store: &mut Store<Host>, i: Instance, name: &str, told: &[u8]) -> wasmtime::Result<i32> {
    if let Ok(start) = i.get_typed_func::<(), ()>(&mut *store, "_initialize") {
        start.call(&mut *store, ())?;
    }
    let to = i.get_typed_func::<u32, u32>(&mut *store, "kumite_alloc")?.call(&mut *store, u32::try_from(told.len())?)?;
    let memory = i.get_memory(&mut *store, "memory").ok_or_else(|| wasmtime::Error::msg("the builder has no memory"))?;
    memory.write(&mut *store, to as usize, told)?;
    i.get_typed_func::<(), i32>(&mut *store, name)?.call(store, ())
}

/// The files of a copy by path, each with its number in `all`; and the one chosen.
fn copied(copy: Copy, all: &mut Vec<PathBuf>) -> Result<Copied> {
    let Copy { path, kind, skip } = copy;
    ensure!(path.exists(), "there is nothing at {}", path.display());
    let mut out = Copied { skip, ..Copied::default() };
    let mut dirs = vec![(path.clone(), String::new())];
    let mut only = None;
    if !path.is_dir() {
        ensure!(kind == InputKind::Image, "{} is no folder", path.display());
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        out.chosen = path.file_name().map(|n| n.to_string_lossy().into_owned());
        only = out.chosen.as_ref().map(|chosen| crate::beside::of(dir, chosen));
        dirs = vec![(dir.to_path_buf(), String::new())];
    }
    while let Some((dir, under)) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).with_context(|| dir.display().to_string())? {
            let entry = entry?;
            let (at, name) = (entry.path(), format!("{under}{}", entry.file_name().to_string_lossy()));
            // (what else is in the image's folder is no builder's business)
            if only.as_ref().is_some_and(|o| !o.contains(&name)) {
                continue;
            }
            let Ok(about) = at.metadata() else { continue };
            // (a link to a folder may lead back here)
            if about.is_dir() && kind == InputKind::Folder && !entry.file_type()?.is_symlink() {
                dirs.push((at, format!("{name}/")));
            } else if about.is_file() {
                out.files.insert(name, (u32::try_from(all.len())?, about.len()));
                all.push(at);
            }
        }
    }
    Ok(out)
}

/// Build the pak file `out`, whole or not at all: one cut short never takes the place of a good one.
pub fn build(builder: &Path, game: &str, from: MadeOf, out: &Path, log: Log, cancelled: Cancelled, written: Arc<AtomicU64>) -> Result<()> {
    let known = manifest(BufReader::new(File::open(builder)?))?;
    ensure!(known.games.iter().any(|g| g.id == game), "this builder has no game {game}");
    let (part, work) = (out.with_extension("part"), out.with_extension("work"));
    std::fs::create_dir(&work).with_context(|| format!("cannot make {}", work.display()))?;
    let made = (|| {
        let mut host = Host::new(log, cancelled);
        let (call, inputs) = match from {
            MadeOf::Copies(from) => ("kumite_build", from.into_iter().map(|(id, copy)| Ok((id, copied(copy, &mut host.inputs)?))).collect::<Result<BTreeMap<_, _>>>()?),
            MadeOf::Pak => {
                host.inputs = vec![out.into()];
                let files = BTreeMap::from([("pak".into(), (0, out.metadata()?.len()))]);
                ("kumite_update", BTreeMap::from([("pak".into(), Copied { files, ..Copied::default() })]))
            }
        };
        host.most = UNPACKED + inputs.len() as u32;
        (host.written, host.out) = (written, Some((part.clone(), work.clone())));
        let wanted = serde_json::to_vec(&Wanted { game: game.into(), inputs })?;
        let host = Code::load(builder, false)?.run(call, &wanted, host)?;
        host.files.get(&PAK).context("the builder wrote no pak")?.0.sync_all()?;
        drop(host);
        let id = kumite_pak::Pak::open(BufReader::new(File::open(&part)?))?.manifest().id.clone();
        ensure!(id == game, "the builder made a pak of {id}, not of {game}");
        std::fs::rename(&part, out).with_context(|| out.display().to_string())
    })();
    let _ = std::fs::remove_dir_all(&work);
    if made.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    made
}

/// What a player saved of the builder's games before they were paks, by game. (`quiet`: a game may be running)
pub fn old_saves(builder: &Path, games: &[&str], quiet: bool, kept: impl Fn() -> Box<dyn Saves + Send>) -> Result<Vec<(String, Vec<Moved>)>> {
    let code = Code::load(builder, quiet)?;
    let until = Instant::now() + ASKED;
    let of = |game: &&str| {
        let host = Host { kept: Some(kept()), ..Host::new(Arc::new(|line| log::info!("{line}")), Arc::new(move || Instant::now() > until)) };
        let said = code.run("kumite_old_saves", game.as_bytes(), host);
        ensure!(Instant::now() <= until, "the builder did not answer in time");
        Ok((game.to_string(), said?.saves))
    };
    games.iter().map(of).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("kumite_builders_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A builder of the game `demo` whose functions are these lines. What it is told is at 1024.
    fn builder(dir: &Dir, lines: &str) -> PathBuf {
        let text = format!(
            r#"(module
            (import "kumite_builder" "read" (func $read (param i32 i64 i32 i32) (result i32)))
            (import "kumite_builder" "load" (func $load (param i32 i64 i32 i32) (result i32)))
            (import "kumite_builder" "store" (func $store (param i32 i64 i32 i32) (result i32)))
            (import "kumite_builder" "size" (func $size (param i32) (result i64)))
            (import "kumite_builder" "cut" (func $cut (param i32 i64) (result i32)))
            (import "kumite_builder" "say" (func $say (param i32 i32 i32)))
            (import "kumite_builder" "written" (func $written (param i64)))
            (import "kumite_builder" "kept" (func $kept (param i32 i32) (result i32)))
            (import "kumite_builder" "reply" (func $reply (param i32)))
            (import "wasi_snapshot_preview1" "fd_write" (func $print (param i32 i32 i32 i32) (result i32)))
            (import "wasi_snapshot_preview1" "path_open" (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (func (export "kumite_alloc") (param i32) (result i32) (i32.const 1024))
            {lines})"#
        );
        let input = |id: &str, kind: &str| serde_json::json!({ "id": id, "name": id, "about": "", "choose": "", "required": true, "kind": kind, "types": [], "bytes": 9, "optional": [] });
        let game = serde_json::json!({ "id": "demo", "name": "Demo", "version": "1", "data": 0, "stage": null, "inputs": [input("disc", "Image"), input("maps", "Folder")] });
        let said = serde_json::json!({ "api": 1, "id": "demo", "version": "1", "games": [game] });
        let path = dir.0.join("demo.builder");
        kumite_pak::builder::write(File::create(&path).unwrap(), &serde_json::to_vec(&said).unwrap(), &wat::parse_str(text).unwrap()).unwrap();
        path
    }

    fn make(dir: &Dir, body: &str, cancelled: bool) -> (Result<()>, Vec<String>, u64) {
        let builder = builder(dir, &format!(r#"(func (export "kumite_build") (result i32) {body})"#));
        std::fs::create_dir_all(dir.0.join("game/maps")).unwrap();
        std::fs::write(dir.0.join("game/disc.cue"), b"cue").unwrap();
        std::fs::write(dir.0.join("game/maps/one"), b"map").unwrap();
        let copy = |path: &str, kind| Copy { path: dir.0.join(path), kind, skip: vec!["music".into()] };
        let from = BTreeMap::from([("disc".into(), copy("game/disc.cue", InputKind::Image)), ("maps".into(), copy("game", InputKind::Folder))]);
        let (log, written) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicU64::new(0)));
        let say = log.clone();
        let made = build(&builder, "demo", MadeOf::Copies(from), &dir.0.join("demo.pak"), Arc::new(move |l| say.lock().unwrap().push(l.into())), Arc::new(move || cancelled), written.clone());
        assert!(!dir.0.join("demo.part").exists() && !dir.0.join("demo.work").exists(), "nothing is left of a job");
        let log = log.lock().unwrap().clone();
        (made, log, written.load(Ordering::Relaxed))
    }

    /// The bytes at 40000 are this pak's.
    fn pak(id: &str) -> (String, usize) {
        let m = kumite_pak::Manifest { format: 1, id: id.into(), name: "Demo".into(), version: "1".into(), api: 1, data: 0 };
        let bytes = kumite_pak::Writer::new(std::io::Cursor::new(vec![]), &m, b"\0asm\x01\0\0\0").unwrap().finish().unwrap().into_inner();
        let text = bytes.iter().map(|b| format!("\\{b:02x}")).collect::<String>();
        (format!(r#"(data (i32.const 40000) "{text}")"#), bytes.len())
    }

    #[test]
    fn a_builder_reads_the_copies_and_writes_the_pak() {
        let dir = Dir::new("build");
        let (data, len) = pak("demo");
        // it says what it was told, reads the first file, keeps it in work file 1 and says it from there
        let body = format!(
            r#"(call $say (i32.const 0) (i32.const 1024) (i32.const 200))
            (if (call $read (i32.const 0) (i64.const 1) (i32.const 8) (i32.const 2)) (then unreachable))
            (if (call $store (i32.const 1) (i64.const 3) (i32.const 8) (i32.const 2)) (then unreachable))
            (if (i64.ne (call $size (i32.const 1)) (i64.const 5)) (then unreachable))
            (if (call $load (i32.const 1) (i64.const 3) (i32.const 16) (i32.const 2)) (then unreachable))
            (if (call $cut (i32.const 1) (i64.const 0)) (then unreachable))
            (call $say (i32.const 0) (i32.const 16) (i32.const 2))
            (call $written (i64.const 77))
            (call $store (i32.const 0) (i64.const 0) (i32.const 40000) (i32.const {len})))
            {data} (func (export "nothing")"#
        );
        let (made, log, written) = make(&dir, &body, false);
        made.unwrap();
        assert_eq!((&*log[1], written), ("ue", 77));
        let told: serde_json::Value = serde_json::from_str(log[0].trim_end_matches('\0')).unwrap();
        assert_eq!((&told["game"], &told["inputs"]["disc"]["chosen"], &told["inputs"]["disc"]["files"]), (&"demo".into(), &"disc.cue".into(), &serde_json::json!({ "disc.cue": [0, 3] })));
        assert_eq!((told["inputs"]["maps"]["files"]["maps/one"][1].as_u64(), told["inputs"]["maps"]["skip"][0].as_str()), (Some(3), Some("music")));
        assert!(dir.0.join("demo.pak").exists());
    }

    /// An update is told of the old pak only, and takes its place.
    #[test]
    fn a_pak_is_updated_from_itself() {
        let dir = Dir::new("update");
        let (data, len) = pak("demo");
        let old = dir.0.join("demo.pak");
        let update = |body: &str| {
            let b = builder(&dir, &format!("(func (export \"kumite_update\") (result i32) {body})"));
            build(&b, "demo", MadeOf::Pak, &old, Arc::new(|_| {}), Arc::new(|| false), Arc::default())
        };
        assert!(update("(i32.const 0)").is_err(), "there is no pak yet");
        std::fs::write(&old, b"why").unwrap();
        let read = "(call $read (i32.const 0) (i64.const 0) (i32.const 8) (i32.const 3)) (drop)";
        let said = update(&format!("{read} (call $say (i32.const 1) (i32.const 8) (i32.const 3)) (i32.const 1)")).unwrap_err();
        assert_eq!((said.to_string(), std::fs::read(&old).unwrap()), ("why".into(), b"why".to_vec()));
        update(&format!("(call $store (i32.const 0) (i64.const 0) (i32.const 40000) (i32.const {len}))) {data} (func (export \"nothing\")")).unwrap();
        assert_eq!(std::fs::metadata(&old).unwrap().len(), len as u64);
    }

    #[test]
    fn a_failed_or_bad_builder_leaves_the_old_pak() {
        let dir = Dir::new("bad");
        std::fs::write(dir.0.join("demo.pak"), b"old").unwrap();
        let fails = |body: &str, cancelled: bool, why: &str| {
            let said = make(&dir, body, cancelled).0.err().map(|e| format!("{e:#}")).unwrap_or_default();
            assert!(said.contains(why), "{body}: {said:?}");
            assert_eq!(std::fs::read(dir.0.join("demo.pak")).unwrap(), b"old");
        };
        fails("(loop $l (br $l)) (i32.const 0)", true, CANCELLED);
        fails("(i32.const 3)", false, "failed (3)");
        fails("(i32.const 0)", false, "wrote no pak");
        fails("unreachable", false, "unreachable");
        fails("(call $store (i32.const 0) (i64.const 0) (i32.const 0) (i32.const 9)) (drop) (i32.const 0)", false, "not a game pak");
        fails("(call $read (i32.const 0) (i64.const 0) (i32.const 65530) (i32.const 100))", false, "memory it does not have");
        fails(r#"(i32.store (i32.const 0) (i32.const 0x796877)) (call $say (i32.const 1) (i32.const 0) (i32.const 3)) (i32.const 1)"#, false, "why");
        // what does not work has its reason: no such file, past its end, a file of no job's
        for call in ["$read (i32.const 99) (i64.const 0)", "$read (i32.const 0) (i64.const 2)", "$load (i32.const 9999) (i64.const 0)", "$store (i32.const 9999) (i64.const 0)"] {
            let body = format!(
                "(local $n i32) (local.set $n (call {call} (i32.const 8) (i32.const 2))) (if (i32.ge_s (local.get $n) (i32.const 0)) (then unreachable))
                (call $reply (i32.const 8)) (call $say (i32.const 1) (i32.const 8) (i32.sub (i32.const 0) (local.get $n))) (i32.const 1)"
            );
            let said = format!("{:#}", make(&dir, &body, false).0.unwrap_err());
            assert!(said.len() > 5 && !said.contains("unreachable"), "{call}: {said}");
        }
        // no files but those
        let open = "(call $open (i32.const 3) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i64.const 0) (i64.const 0) (i32.const 0) (i32.const 0))";
        fails(open, false, "failed (52)");
        // (printed text is taken, all 5 + 2 bytes of it; from memory it does not have, the job fails)
        let print = |to: u32| {
            format!(
                "(i32.store (i32.const 0) (i32.const {to})) (i32.store (i32.const 4) (i32.const 5)) (i32.store (i32.const 8) (i32.const 96)) (i32.store (i32.const 12) (i32.const 2))
                (if (call $print (i32.const 2) (i32.const 0) (i32.const 2) (i32.const 16)) (then unreachable)) (i32.load (i32.const 16))"
            )
        };
        fails(&print(64), false, "failed (7)");
        fails(&print(65534), false, "memory it does not have");
        let (data, len) = pak("other");
        fails(&format!("(call $store (i32.const 0) (i64.const 0) (i32.const 40000) (i32.const {len}))) {data} (func (export \"nothing\")"), false, "a pak of other");
    }

    /// Beside the image chosen the builder sees the files of the image, and no other.
    #[test]
    fn a_builder_sees_nothing_else_of_the_images_folder() {
        let dir = Dir::new("others");
        let builder = builder(&dir, r#"(func (export "kumite_build") (result i32) (call $say (i32.const 0) (i32.const 1024) (i32.const 300)) (i32.const 1))"#);
        for (name, text) in [("Game.cue", "FILE \"Game.bin\" BINARY\n TRACK 01 MODE2/2352"), ("Game.bin", "x"), ("passwords.txt", "x"), ("Other.bin", "x")] {
            std::fs::write(dir.0.join(name), text).unwrap();
        }
        let said = Arc::new(Mutex::new(String::new()));
        let say = said.clone();
        let from = BTreeMap::from([("disc".into(), Copy { path: dir.0.join("Game.cue"), kind: InputKind::Image, skip: vec![] })]);
        let _ = build(&builder, "demo", MadeOf::Copies(from), &dir.0.join("demo.pak"), Arc::new(move |l| say.lock().unwrap().push_str(l)), Arc::new(|| false), Arc::default());
        let told: serde_json::Value = serde_json::from_str(said.lock().unwrap().trim_end_matches('\0')).unwrap();
        let files: Vec<_> = told["inputs"]["disc"]["files"].as_object().unwrap().keys().cloned().collect();
        assert_eq!(files, ["Game.bin", "Game.cue"]);
    }

    /// The unattended question ends by itself, and memory has one limit however it is asked for.
    #[test]
    fn a_builder_cannot_take_all_the_time_or_memory() {
        struct NoSaves;
        impl Saves for NoSaves {
            fn read(&self, _: &str) -> Option<Vec<u8>> {
                None
            }
            fn list(&self, _: &str) -> Vec<String> {
                Vec::new()
            }
        }
        let dir = Dir::new("greedy");
        let ask = |lines: &str| old_saves(&builder(&dir, lines), &["demo", "demo"], true, || Box::new(NoSaves)).map(|_| ()).map_err(|e| format!("{e:#}"));
        let quiet = r#"(func (export "kumite_old_saves") (result i32) (i32.const 0))"#;
        assert_eq!(ask(quiet), Ok(()));
        let begun = Instant::now();
        assert!(ask(r#"(func (export "kumite_old_saves") (result i32) (loop $l (br $l)) (i32.const 0))"#).unwrap_err().contains("in time"));
        assert!(begun.elapsed() < ASKED * 5);
        for more in ["(table 30000000 funcref)", "(memory 1)", "(table 1 funcref) (table 1 funcref)"] {
            assert!(ask(&format!("{quiet} {more}")).is_err(), "{more}");
        }
    }

    #[test]
    fn old_saves_are_said() {
        struct Kept;
        impl Saves for Kept {
            fn read(&self, file: &str) -> Option<Vec<u8>> {
                (file == "old").then(|| br#"[{"name":"records","data":"00ff"}]"#.to_vec())
            }
            fn list(&self, _: &str) -> Vec<String> {
                Vec::new()
            }
        }
        let dir = Dir::new("saves");
        let b = builder(
            &dir,
            r#"(data (i32.const 0) "oldnone")
            (func (export "kumite_old_saves") (result i32) (local $n i32)
                (if (i32.ne (call $kept (i32.const 3) (i32.const 4)) (i32.const -1)) (then unreachable))
                (local.set $n (call $kept (i32.const 0) (i32.const 3)))
                (call $reply (i32.const 8)) (call $say (i32.const 2) (i32.const 8) (local.get $n)) (i32.const 0))"#,
        );
        let saves = old_saves(&b, &["demo"], false, || Box::new(Kept)).unwrap();
        assert_eq!((&*saves[0].0, &*saves[0].1[0].name, &*saves[0].1[0].data), ("demo", "records", "00ff"));
    }
}
