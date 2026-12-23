//! A game pak: a ZIP file with a whole game, so the engine runs it without knowing which game it is.
//!
//! - `manifest.json`: the [`Manifest`]
//! - `logic.wasm`: the game's code
//! - `assets/`, `shaders/`: its resources, in the game's own layout
//!
//! A pak stands alone: it names no other pak. The converters write one with [`Writer`], the engine reads it with
//! [`Pak`]. A pak may come from anywhere, so nothing in it is trusted: opening one checks its manifest and every path.

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, Write};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

pub mod builder;

/// The layout this crate reads and writes.
pub const FORMAT: u32 = 1;
pub const MANIFEST: &str = "manifest.json";
pub const LOGIC: &str = "logic.wasm";

const MAX_MANIFEST: u64 = 64 << 10;
const MAX_LOGIC: u64 = 64 << 20;
/// Of any other file: movies are the largest, some hundred MB.
const MAX_FILE: u64 = 1 << 30;
const WASM_MAGIC: &[u8] = b"\0asm";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    /// Names the game's saves and its place in the launcher: `a-z`, `0-9` and `_`, at most 32.
    pub id: String,
    /// The title players see.
    pub name: String,
    /// The game's own version, for players.
    pub version: String,
    /// The version of the engine's API the logic was built for.
    pub api: u32,
    /// The version of its resources: logic for the same one plays with them ([`update`]).
    #[serde(default, skip_serializing_if = "is_first")]
    pub data: u32,
}

// (a pak from before this was in it has the first)
#[allow(clippy::trivially_copy_pass_by_ref)] // serde's
fn is_first(data: &u32) -> bool {
    *data == 0
}

impl Manifest {
    fn check(&self) -> Result<()> {
        ensure!(self.format == FORMAT, "this pak has format {}, this version of OpenKumite reads format {FORMAT}", self.format);
        let id = self.id.as_bytes();
        ensure!((1..=32).contains(&id.len()) && id.iter().all(|c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'_')), "invalid game id {:?}", self.id);
        for (what, text) in [("name", &self.name), ("version", &self.version)] {
            ensure!(!text.trim().is_empty() && text.len() <= 128 && !text.contains(char::is_control), "invalid game {what} {text:?}");
        }
        Ok(())
    }
}

/// A path inside a pak: relative, with `/`, the same on every system.
fn check_path(path: &str) -> Result<()> {
    let part = |p: &str| !p.is_empty() && p != "." && p != "..";
    ensure!(path.len() <= 512 && !path.contains(['\\', ':']) && !path.contains(char::is_control) && path.split('/').all(part), "invalid path in the pak: {path:?}");
    Ok(())
}

fn limit(path: &str) -> u64 {
    match path {
        MANIFEST => MAX_MANIFEST,
        LOGIC | builder::CODE => MAX_LOGIC,
        _ => MAX_FILE,
    }
}

/// Text and code are compressed. The rest (PNG, FLAC, GLB, movies) is stored: it is packed already or read in parts.
fn method(path: &str) -> CompressionMethod {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("json" | "wasm" | "wgsl" | "txt") => CompressionMethod::Deflated,
        _ => CompressionMethod::Stored,
    }
}

/// Writes a pak. The same files in the same order give the same bytes.
pub struct Writer<W: Write + Seek>(ZipWriter<W>);

impl<W: Write + Seek> Writer<W> {
    pub fn new(out: W, manifest: &Manifest, logic: &[u8]) -> Result<Self> {
        manifest.check()?;
        ensure!(logic.starts_with(WASM_MAGIC), "the game's logic is not a WASM module");
        let mut w = Self(ZipWriter::new(out));
        w.put(MANIFEST, &serde_json::to_vec_pretty(manifest)?)?;
        w.put(LOGIC, logic)?;
        Ok(w)
    }

    /// Add a resource, under `assets/` or `shaders/`.
    pub fn add(&mut self, path: &str, data: &[u8]) -> Result<()> {
        ensure!(path.starts_with("assets/") || path.starts_with("shaders/"), "{path:?} is not under assets/ or shaders/");
        self.put(path, data)
    }

    fn put(&mut self, path: &str, data: &[u8]) -> Result<()> {
        check_path(path)?;
        ensure!(data.len() as u64 <= limit(path), "{path} is too large");
        self.0.start_file(path, SimpleFileOptions::default().compression_method(method(path))).with_context(|| path.to_string())?;
        self.0.write_all(data).with_context(|| path.to_string())
    }

    /// The pak is readable only after this.
    pub fn finish(self) -> Result<W> {
        Ok(self.0.finish()?)
    }
}

/// Write the pak `from` again with other logic, its resources as they are: what a new one of the same resources would
/// be. `each` is told every file's size before it is copied.
pub fn update<R: Read + Seek, W: Write + Seek>(from: R, manifest: &Manifest, logic: &[u8], out: W, mut each: impl FnMut(u64) -> Result<()>) -> Result<W> {
    let Pak { mut zip, manifest: old } = Pak::open(from)?;
    ensure!(old.id == manifest.id, "this is a pak of {}, not of {}", old.id, manifest.id);
    ensure!(old.data == manifest.data, "this pak's resources are of another version: it is made again from the disc");
    let mut w = Writer::new(out, manifest, logic)?;
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i)?;
        if !matches!(&*f.name()?, MANIFEST | LOGIC) {
            each(f.compressed_size())?;
            w.0.raw_copy_file(f)?;
        }
    }
    w.finish()
}

/// An open pak. Only its list of files is kept in memory.
pub struct Pak<R> {
    zip: ZipArchive<R>,
    manifest: Manifest,
}

impl<R: Read + Seek> Pak<R> {
    pub fn open(from: R) -> Result<Self> {
        let mut zip = ZipArchive::new(from).context("not a game pak")?;
        for name in zip.file_names() {
            let name = name?;
            // (an archive tool adds entries for the folders)
            check_path(name.strip_suffix('/').unwrap_or(&name))?;
        }
        ensure!(zip.index_for_name(LOGIC).is_some(), "not a game pak: it has no {LOGIC}");
        let manifest: Manifest = serde_json::from_slice(&read(&mut zip, MANIFEST)?).context(MANIFEST)?;
        manifest.check()?;
        Ok(Self { zip, manifest })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn names(&self) -> Result<Vec<String>> {
        self.zip.file_names().map(|n| Ok(n?.into_owned())).collect()
    }

    pub fn logic(&mut self) -> Result<Vec<u8>> {
        let logic = self.read(LOGIC)?;
        ensure!(logic.starts_with(WASM_MAGIC), "the pak's {LOGIC} is not a WASM module");
        Ok(logic)
    }

    pub fn exists(&self, path: &str) -> bool {
        self.zip.index_for_name(path).is_some()
    }

    /// The whole file, its checksum verified.
    pub fn read(&mut self, path: &str) -> Result<Vec<u8>> {
        read(&mut self.zip, path)
    }

    pub fn size(&self, path: &str) -> Option<u64> {
        self.zip.by_index_data(self.zip.index_for_name(path)?).ok().map(|f| f.size())
    }

    /// A part of a file.
    pub fn read_part(&mut self, path: &str, from: u64, len: u32) -> Result<Vec<u8>> {
        let mut f = self.zip.by_name(path).with_context(|| format!("{path} in the pak"))?;
        ensure!(from.checked_add(u64::from(len)).is_some_and(|to| to <= f.size()), "{path} is shorter");
        // shortcut: what comes before is read and dropped, seek in stored files when a game streams movies
        std::io::copy(&mut (&mut f).take(from), &mut std::io::sink())?;
        let mut data = Vec::new();
        f.take(u64::from(len)).read_to_end(&mut data)?;
        ensure!(data.len() == len as usize, "{path} is damaged");
        Ok(data)
    }

    /// The same for the same files: players online compare it before they play.
    pub fn fingerprint(&self) -> Result<u64> {
        let mut files = Vec::new();
        for i in 0..self.zip.len() {
            // (from the list of files in memory: opening each one reads the pak thousands of times)
            let f = self.zip.by_index_data(i)?;
            files.push(format!("{} {} {:08x}", f.name()?, f.size(), f.crc32()));
        }
        files.sort();
        Ok(files.join("\n").bytes().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3)))
    }

    /// Read every file once: a damaged copy or download fails here and not in the middle of a game.
    pub fn verify(&mut self) -> Result<()> {
        for i in 0..self.zip.len() {
            let mut f = self.zip.by_index(i)?;
            let (name, size) = (f.name()?.into_owned(), f.size());
            ensure!(size <= limit(&name), "{name} is too large");
            let n = std::io::copy(&mut (&mut f).take(size + 1), &mut std::io::sink()).with_context(|| format!("{name} is damaged"))?;
            ensure!(n == size, "{name} is damaged");
        }
        self.logic().map(drop)
    }
}

fn read<R: Read + Seek>(zip: &mut ZipArchive<R>, path: &str) -> Result<Vec<u8>> {
    let f = zip.by_name(path).with_context(|| format!("{path} in the pak"))?;
    let size = f.size();
    if size > limit(path) {
        bail!("{path} is too large");
    }
    // (the size is the pak's word: memory is taken as the data comes, and no more than it said)
    let mut data = Vec::new();
    f.take(size + 1).read_to_end(&mut data).with_context(|| format!("{path} is damaged"))?;
    ensure!(data.len() as u64 == size, "{path} is damaged");
    Ok(data)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // tests: a failure stops them
    use super::*;
    use std::io::Cursor;

    const WASM: &[u8] = b"\0asm\x01\0\0\0";
    const PNG: &[u8] = b"the picture's bytes";

    fn manifest() -> Manifest {
        Manifest { format: FORMAT, id: "demo_1".into(), name: "Demo".into(), version: "1.0".into(), api: 1, data: 0 }
    }

    fn pak() -> Vec<u8> {
        let mut w = Writer::new(Cursor::new(vec![]), &manifest(), WASM).unwrap();
        w.add("assets/rules.json", br#"{"rounds":3}"#).unwrap();
        w.add("assets/ui/logo.png", PNG).unwrap();
        w.finish().unwrap().into_inner()
    }

    /// A ZIP file any tool could make, with none of the writer's checks.
    fn raw(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = ZipWriter::new(Cursor::new(vec![]));
        for (name, data) in files {
            z.start_file(*name, SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn error(bytes: Vec<u8>) -> String {
        Pak::open(Cursor::new(bytes)).err().map(|e| format!("{e:#}")).unwrap_or_default()
    }

    #[test]
    fn what_is_written_is_read_back() {
        let bytes = pak();
        assert_eq!(bytes, pak(), "the same files give the same bytes");
        let mut p = Pak::open(Cursor::new(bytes)).unwrap();
        assert_eq!(p.manifest(), &manifest());
        assert_eq!(p.logic().unwrap(), WASM);
        assert_eq!(p.read("assets/rules.json").unwrap(), br#"{"rounds":3}"#);
        assert_eq!(p.read("assets/ui/logo.png").unwrap(), PNG);
        assert!(p.exists("assets/ui/logo.png") && !p.exists("assets/ui/none.png"));
        assert!(p.read("assets/ui/none.png").is_err());
        p.verify().unwrap();
        assert_eq!(p.size("assets/ui/logo.png"), Some(PNG.len() as u64));
        assert_eq!(p.read_part("assets/ui/logo.png", 4, 7).unwrap(), PNG[4..11]);
        assert!(p.read_part("assets/ui/logo.png", 4, 99).is_err() && p.read_part("assets/ui/logo.png", u64::MAX, 1).is_err());
        let mut w = Writer::new(Cursor::new(vec![]), &manifest(), WASM).unwrap();
        w.add("assets/ui/logo.png", b"another picture").unwrap();
        let other = Pak::open(w.finish().unwrap()).unwrap();
        assert_ne!(p.fingerprint().unwrap(), other.fingerprint().unwrap());
    }

    #[test]
    fn a_pak_repacked_with_an_archive_tool_opens() {
        let m = serde_json::to_vec(&manifest()).unwrap();
        let mut z = ZipWriter::new(Cursor::new(vec![]));
        z.add_directory("assets/", SimpleFileOptions::default()).unwrap();
        for (name, data) in [("assets/a.png", PNG), (LOGIC, WASM), (MANIFEST, &m[..])] {
            z.start_file(name, SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)).unwrap();
            z.write_all(data).unwrap();
        }
        let mut p = Pak::open(z.finish().unwrap()).unwrap();
        p.verify().unwrap();
        assert_eq!(p.read("assets/a.png").unwrap(), PNG);
    }

    #[test]
    fn damage_is_found() {
        let good = pak();
        let at = good.windows(PNG.len()).position(|w| w == PNG).unwrap();
        let mut bad = good.clone();
        bad[at] ^= 1;
        let mut p = Pak::open(Cursor::new(bad)).unwrap();
        assert!(p.read("assets/ui/logo.png").is_err());
        assert!(format!("{:#}", p.verify().unwrap_err()).contains("assets/ui/logo.png"));
        for n in 0..good.len() {
            assert!(Pak::open(Cursor::new(good[..n].to_vec())).is_err(), "cut at {n}");
        }
    }

    #[test]
    fn files_that_are_no_pak_are_refused_with_the_reason() {
        let m = serde_json::to_vec(&manifest()).unwrap();
        let with = |change: fn(&mut Manifest)| {
            let mut other = manifest();
            change(&mut other);
            raw(&[(MANIFEST, &serde_json::to_vec(&other).unwrap()), (LOGIC, WASM)])
        };
        assert!(error(b"hello".to_vec()).contains("not a game pak"));
        assert!(error(raw(&[(MANIFEST, &m)])).contains("no logic.wasm"));
        assert!(error(raw(&[(LOGIC, WASM)])).contains(MANIFEST));
        assert!(error(raw(&[(MANIFEST, b"{}"), (LOGIC, WASM)])).contains(MANIFEST));
        assert!(error(raw(&[(MANIFEST, &vec![b' '; 70 << 10]), (LOGIC, WASM)])).contains("too large"));
        assert!(error(with(|m| m.format = 2)).contains("format 2"));
        assert!(error(with(|m| m.id = "../save".into())).contains("game id"));
        assert!(error(with(|m| m.name = " ".into())).contains("game name"));
        for path in ["../x", "/etc/x", "a//b", "a/./b", "a\\b", "C:x", "a\nb"] {
            assert!(error(raw(&[(MANIFEST, &m), (LOGIC, WASM), (path, b"")])).contains("invalid path"), "{path:?}");
        }
        let mut no_code = Pak::open(Cursor::new(raw(&[(MANIFEST, &m), (LOGIC, b"text")]))).unwrap();
        assert!(no_code.logic().is_err() && no_code.verify().is_err());
    }

    #[test]
    fn the_writer_refuses_what_the_reader_would() {
        assert!(Writer::new(Cursor::new(vec![]), &manifest(), b"text").is_err());
        assert!(Writer::new(Cursor::new(vec![]), &Manifest { id: "A".into(), ..manifest() }, WASM).is_err());
        let mut w = Writer::new(Cursor::new(vec![]), &manifest(), WASM).unwrap();
        for path in ["music.flac", "assets/../x", "assets/", MANIFEST] {
            assert!(w.add(path, b"").is_err(), "{path:?}");
        }
        w.add("assets/a", b"").unwrap();
        assert!(w.add("assets/a", b"").is_err(), "the same path twice");
    }

    #[test]
    fn an_updated_pak_is_as_one_made_anew() {
        let made = |m: &Manifest, logic: &[u8]| {
            let mut w = Writer::new(Cursor::new(vec![]), m, logic).unwrap();
            w.add("assets/a.png", PNG).unwrap();
            w.add("assets/b.json", &[b' '; 9000]).unwrap();
            w.finish().unwrap()
        };
        let (new, logic) = (Manifest { version: "1.1".into(), ..manifest() }, [WASM, &[0; 100]].concat());
        let old = made(&manifest(), WASM);
        let update = |m: &Manifest, logic: &[u8]| {
            let mut told = 0;
            let out = super::update(old.clone(), m, logic, Cursor::new(vec![]), |n| {
                told += n;
                Ok(())
            });
            out.map(|o| (o.into_inner(), told))
        };
        let (updated, told) = update(&new, &logic).unwrap();
        assert!(updated == made(&new, &logic).into_inner());
        assert!((PNG.len() as u64 + 1..9000).contains(&told));
        // other resources or another game: made again from the disc
        assert!(update(&Manifest { data: 1, ..new.clone() }, &logic).is_err());
        assert!(update(&Manifest { id: "other".into(), ..new.clone() }, &logic).is_err());
        assert!(super::update(old.clone(), &new, &logic, Cursor::new(vec![]), |_| bail!("stopped")).is_err());
        // (a pak from before `data` reads as the first)
        assert!(!serde_json::to_string(&manifest()).unwrap().contains("data"));
    }
}
