//! File reads: from the disk, or from a pak ([`set_source`]). Everything goes through here, so the same code runs in both.
//!
//! Layers ([`set_layers`]): a game's base folder and, over it, folders with more of its files; a path in the base folder is read from
//! the first layer that has the file ([`resolve`]).

use std::io;
use std::path::{Path, PathBuf};

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use web::blob_part;

/// The base folder and the layers over it (first wins).
static LAYERS: std::sync::RwLock<Option<(PathBuf, Vec<PathBuf>)>> = std::sync::RwLock::new(None);

/// From now on a path in `base` is read from the first of `layers` that has the file, else from `base` (natively;
/// none: no layers).
pub fn set_layers(base: &Path, layers: Vec<PathBuf>) {
    if let Ok(mut l) = LAYERS.write() {
        *l = (!layers.is_empty()).then(|| (base.to_path_buf(), layers));
    }
}

/// Where the file of `path` is: in the first layer that has it (a path in the base folder), else `path`. For the
/// readers that open files themselves (natively: sound, movies).
pub fn resolve(path: &Path) -> PathBuf {
    if let Ok(l) = LAYERS.read() {
        if let Some((base, layers)) = l.as_ref() {
            if let Ok(rel) = path.strip_prefix(base) {
                if let Some(p) = layers.iter().map(|d| d.join(rel)).find(|p| p.is_file()) {
                    return p;
                }
            }
        }
    }
    path.to_path_buf()
}

type Source = (fn(&Path) -> Option<Vec<u8>>, fn(&Path) -> Option<u64>);
static SOURCE: std::sync::OnceLock<Source> = std::sync::OnceLock::new();

/// From now on [`read`] asks `file`, [`size`] and [`exists`] ask `size`: the game runs from its pak.
pub fn set_source(file: fn(&Path) -> Option<Vec<u8>>, size: fn(&Path) -> Option<u64>) {
    let _ = SOURCE.set((file, size));
}

/// The whole file.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    if let Some((file, _)) = SOURCE.get() {
        return file(path).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, path.display().to_string()));
    }
    if let Ok(mut r) = RECORDED.lock() {
        if let Some(list) = r.as_mut() {
            if !list.contains(&path.to_path_buf()) {
                list.push(path.to_path_buf());
            }
        }
    }
    imp::read(&resolve(path))
}

/// The files read, in order, while recording.
static RECORDED: std::sync::Mutex<Option<Vec<PathBuf>>> = std::sync::Mutex::new(None);

/// Start recording the files read.
pub fn record() {
    if let Ok(mut r) = RECORDED.lock() {
        r.get_or_insert_with(Vec::new);
    }
}

/// The files read since [`record`].
pub fn recorded() -> Vec<PathBuf> {
    RECORDED.lock().ok().and_then(|r| r.clone()).unwrap_or_default()
}

/// The file as UTF-8 text.
pub fn read_to_string(path: &Path) -> io::Result<String> {
    String::from_utf8(read(path)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// The file is there.
pub fn exists(path: &Path) -> bool {
    if let Some((_, size)) = SOURCE.get() {
        return size(path).is_some();
    }
    imp::exists(&resolve(path))
}

/// How many bytes the file has, if it is there (in a browser: of an installed pack).
pub fn size(path: &Path) -> Option<u64> {
    if let Some((_, size)) = SOURCE.get() {
        return size(path);
    }
    std::fs::metadata(resolve(path)).ok().filter(|m| m.is_file()).map(|m| m.len())
}

/// Start fetching these files in the background (a browser; natively nothing to do).
pub fn prefetch<P: AsRef<Path>>(paths: &[P]) {
    for p in paths {
        imp::prefetch(p.as_ref());
    }
}

/// These files have arrived (or failed: their reads will say so).
pub fn ready<P: AsRef<Path>>(paths: &[P]) -> bool {
    paths.iter().all(|p| imp::ready(p.as_ref()))
}

/// What is still arriving: bytes received and expected (0 when unknown), files.
pub fn progress() -> (u64, u64, usize) {
    imp::progress()
}

/// A file read as it arrives.
pub struct Stream {
    path: PathBuf,
    /// Bytes handed out so far.
    pos: usize,
    done: bool,
    total: Option<usize>,
    /// Bytes per second while arriving.
    rate: f64,
    data: Option<Vec<u8>>,
}

impl Stream {
    pub fn open(path: &Path) -> io::Result<Self> {
        imp::stream_open(&resolve(path))
    }

    /// Append what arrived since the last call to `out`. An error: the file is not there (or broke off).
    pub fn poll(&mut self, out: &mut Vec<u8>) -> io::Result<()> {
        imp::stream_poll(self, out)
    }

    /// All of it has arrived.
    pub fn done(&self) -> bool {
        self.done
    }

    /// Its whole size, when known.
    pub fn total(&self) -> Option<usize> {
        self.total
    }

    /// Bytes per second while arriving (0 before any; infinite natively).
    pub fn rate(&self) -> f64 {
        self.rate
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        imp::stream_close(self);
    }
}

mod imp {
    use super::Stream;
    use std::io;
    use std::path::Path;

    pub fn read(path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    pub fn exists(path: &Path) -> bool {
        path.exists()
    }

    pub fn prefetch(_: &Path) {}

    pub fn ready(_: &Path) -> bool {
        true
    }

    pub fn progress() -> (u64, u64, usize) {
        (0, 0, 0)
    }

    pub fn stream_open(path: &Path) -> io::Result<Stream> {
        // (a pak's files too: whatever `read` reads)
        let data = super::read(path)?;
        Ok(Stream { path: path.to_path_buf(), pos: 0, done: true, total: Some(data.len()), rate: f64::INFINITY, data: Some(data) })
    }

    pub fn stream_poll(s: &mut Stream, out: &mut Vec<u8>) -> io::Result<()> {
        if let Some(d) = s.data.take() {
            s.pos = d.len();
            out.extend_from_slice(&d);
        }
        Ok(())
    }

    pub fn stream_close(_: &mut Stream) {}
}

/// A part of a file the player chose in a browser.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web {
    use std::io;
    use wasm_bindgen::JsValue;
    use web_sys::XmlHttpRequest;

    /// `len` bytes of a blob: URL from `from`, waited for.
    pub fn blob_part(url: &str, from: u64, len: usize) -> io::Result<Vec<u8>> {
        let err = |e: JsValue| io::Error::other(format!("{url}: {e:?}"));
        let x = XmlHttpRequest::new().map_err(err)?;
        x.open_with_async("GET", url, false).map_err(err)?;
        x.override_mime_type("text/plain; charset=x-user-defined").map_err(err)?;
        x.set_request_header("Range", &format!("bytes={from}-{}", from + len as u64 - 1)).map_err(err)?;
        x.send().map_err(err)?;
        let data: Vec<u8> = x.response_text().ok().flatten().unwrap_or_default().encode_utf16().map(|c| c as u8).collect();
        if x.status().map_err(err)? != 206 || data.len() != len {
            return Err(io::Error::other("the browser did not read a part of the file"));
        }
        Ok(data)
    }
}
