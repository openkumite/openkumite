//! A game's pak made in the browser (web/convert_worker.js runs this in a Web Worker, one thread) by its pak builder:
//! the player's files, picked on the page, read by id through functions the worker gives (`okc_*` on its global
//! scope); the pak and the job's work files are files of the site's storage (OPFS, through sync access handles), by
//! number: 0 the pak, 1 and 2 the work files and their index, from 3 on one for each archive to unpack.

use anyhow::{anyhow, bail, ensure, Context, Result};
use kumite_builders::{Files, InputKind, Job, Source, Sources};
use ok_converter_common::disc::Folder;
use ok_converter_common::io::{list_paths, path_exists, DiscFile, Entry, PackVfs, ReadSeek, Store, Vfs};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    fn okc_input_name(id: u32) -> String;
    fn okc_input_size(id: u32) -> f64;
    /// fills `buf` from `at` of the file
    #[wasm_bindgen(catch)]
    fn okc_input_read(id: u32, at: f64, buf: &mut [u8]) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    fn okc_store_read(store: u32, at: f64, buf: &mut [u8]) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    fn okc_store_write(store: u32, at: f64, data: &[u8]) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    fn okc_store_size(store: u32) -> Result<f64, JsValue>;
    #[wasm_bindgen(catch)]
    fn okc_store_truncate(store: u32, len: f64) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    fn okc_store_flush(store: u32) -> Result<(), JsValue>;
    fn okc_log(line: &str);
    /// Bytes written so far (`Job::written`).
    fn okc_written(bytes: f64);
    fn okc_panic(message: &str);
}

/// A JavaScript exception as an error (the worker throws "Name: message" strings).
fn js(e: JsValue) -> anyhow::Error {
    anyhow!(e.as_string().unwrap_or_else(|| format!("{e:?}")))
}

/// A picked file.
struct Input(u32);

impl DiscFile for Input {
    fn name(&self) -> String {
        okc_input_name(self.0)
    }
    fn open(&self) -> Result<Box<dyn ReadSeek>> {
        let reader = Reader { id: self.0, pos: 0, size: okc_input_size(self.0) as u64 };
        Ok(Box::new(std::io::BufReader::with_capacity(1 << 16, reader)))
    }
}

struct Reader {
    id: u32,
    pos: u64,
    size: u64,
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = buf.len().min(self.size.saturating_sub(self.pos) as usize);
        let Some(part) = buf.get_mut(..n).filter(|_| n > 0) else { return Ok(0) };
        okc_input_read(self.id, self.pos as f64, part).map_err(|e| std::io::Error::other(js(e)))?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::End(d) => self.size.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = pos.ok_or_else(|| std::io::Error::other("a seek before the start of the file"))?;
        Ok(self.pos)
    }
}

/// The files picked for a disc image (a .cue with its .bin files, a .chd, ...), by name.
struct Picked(BTreeMap<String, u32>);

impl Folder for Picked {
    fn files(&self) -> Vec<(String, u64)> {
        self.0.iter().map(|(n, &id)| (n.clone(), okc_input_size(id) as u64)).collect()
    }
    fn file(&self, name: &str) -> Option<Arc<dyn DiscFile>> {
        self.0.get(name).map(|&id| Arc::new(Input(id)) as Arc<dyn DiscFile>)
    }
}

/// A picked folder: its files by the path below it, read only.
struct GameFolder(BTreeMap<String, u32>);

impl Vfs for GameFolder {
    fn read(&self, path: &str) -> Result<Vec<u8>> {
        let &id = self.0.get(path).with_context(|| format!("no {path} in the folder"))?;
        let mut buf = vec![0; okc_input_size(id) as usize];
        okc_input_read(id, 0.0, &mut buf).map_err(js).with_context(|| format!("cannot read {path}"))?;
        Ok(buf)
    }
    fn write(&self, path: &str, _: &[u8]) -> Result<()> {
        bail!("cannot write {path}: the folder is read only")
    }
    fn exists(&self, path: &str) -> bool {
        path_exists(&self.0, path)
    }
    fn list(&self, dir: &str) -> Result<Vec<Entry>> {
        Ok(list_paths(&self.0, dir))
    }
    fn remove_all(&self, path: &str) -> Result<()> {
        bail!("cannot remove {path}: the folder is read only")
    }
}

const PAK: u32 = 0;
const WORK: u32 = 1;
const INDEX: u32 = 2;
const UNPACKED: u32 = 3;

/// A file of the job's.
struct Opfs(u32);

static WRITTEN: AtomicU64 = AtomicU64::new(0);
static TOLD: AtomicU64 = AtomicU64::new(0);

impl Store for Opfs {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<()> {
        okc_store_read(self.0, off as f64, buf).map_err(js)
    }
    fn write_at(&self, off: u64, data: &[u8]) -> Result<()> {
        okc_store_write(self.0, off as f64, data).map_err(js)?;
        let written = WRITTEN.load(Ordering::Relaxed);
        // (a message for every few MB, not for every file)
        if written - TOLD.load(Ordering::Relaxed) > 4_000_000 {
            TOLD.store(written, Ordering::Relaxed);
            okc_written(written as f64);
        }
        Ok(())
    }
    fn size(&self) -> Result<u64> {
        Ok(okc_store_size(self.0).map_err(js)? as u64)
    }
    fn truncate(&self, len: u64) -> Result<()> {
        okc_store_truncate(self.0, len as f64).map_err(js)
    }
    fn flush(&self) -> Result<()> {
        okc_store_flush(self.0).map_err(js)
    }
}

/// The pak as it is written.
struct PakFile {
    pos: u64,
}

impl Write for PakFile {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        Opfs(PAK).write_at(self.pos, data).map_err(std::io::Error::other)?;
        self.pos += data.len() as u64;
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Opfs(PAK).flush().map_err(std::io::Error::other)
    }
}

impl Seek for PakFile {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::End(d) => Opfs(PAK).size().map_err(std::io::Error::other)?.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = pos.ok_or_else(|| std::io::Error::other("a seek before the start of the file"))?;
        Ok(self.pos)
    }
}

#[derive(Deserialize)]
struct Wanted {
    game: String,
    /// How many archives can be unpacked.
    unpacked: u32,
    /// By the input's id.
    inputs: BTreeMap<String, Copied>,
}

/// The player's copy: its files by path, each with its id, and the parts to leave out.
#[derive(Deserialize)]
struct Copied {
    files: BTreeMap<String, u32>,
    skip: Vec<String>,
}

#[wasm_bindgen(start)]
fn start() {
    std::panic::set_hook(Box::new(|info| okc_panic(&info.to_string())));
}

/// Make a pak (`job`: [`Wanted`] as JSON).
#[wasm_bindgen]
pub fn build(job: &str) -> Result<(), String> {
    make(job).map_err(|e| format!("{e:#}"))
}

fn make(job: &str) -> Result<()> {
    let wanted: Wanted = serde_json::from_str(job)?;
    let builder = kumite_builders::builder(&wanted.game).with_context(|| format!("no game {}", wanted.game))?;
    let game = kumite_builders::game(builder.games(), &wanted.game)?;
    let mut from = Sources::new();
    for (id, Copied { files, skip }) in wanted.inputs {
        let input = game.inputs.iter().find(|i| i.id == id).with_context(|| format!("{} takes no {id}", game.name))?;
        let files = match input.kind {
            InputKind::Image => Files::image(Box::new(Picked(files)))?,
            InputKind::Folder => Files::Folder(Box::new(GameFolder(files))),
        };
        from.insert(id, Source { files, skip });
    }
    let unpacked = AtomicU32::new(0);
    let scratch = || -> Result<Arc<dyn Store>> {
        let n = unpacked.fetch_add(1, Ordering::Relaxed);
        ensure!(n < wanted.unpacked, "too many archives");
        Ok(Arc::new(Opfs(UNPACKED + n)))
    };
    let work = PackVfs::open(Box::new(Opfs(WORK)), Box::new(Opfs(INDEX)))?;
    // (the page stops the worker itself)
    let job = Job { log: &|line| okc_log(line), cancelled: &|| false, work: &work, scratch: &scratch, jobs: 1, written: &WRITTEN };
    let mut out = BufWriter::with_capacity(1 << 20, PakFile { pos: 0 });
    builder.build(game.id, &from, &job, &mut out)?;
    Ok(out.flush()?)
}
