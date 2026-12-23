//! A pak builder's file, `NAME.builder`: a ZIP file with its `manifest.json` (what it says is the builders' interface's:
//! ok_pak_common) and its code, `builder.wasm`. Like a pak it may come from anywhere.

use crate::{read, MANIFEST, MAX_LOGIC, WASM_MAGIC};
use anyhow::{ensure, Context, Result};
use std::io::{Read, Seek, Write};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

/// (in kumite_pak's table of sizes too)
pub const CODE: &str = "builder.wasm";

/// The most its code may have.
pub const MAX_CODE: u64 = MAX_LOGIC;

/// The same code gives the same bytes.
pub fn write<W: Write + Seek>(out: W, manifest: &[u8], code: &[u8]) -> Result<W> {
    ensure!(code.starts_with(WASM_MAGIC), "the builder is not a WASM module");
    let mut zip = ZipWriter::new(out);
    for (name, data) in [(MANIFEST, manifest), (CODE, code)] {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(data)?;
    }
    Ok(zip.finish()?)
}

/// Whether this is a builder's file, not a pak.
pub fn is<R: Read + Seek>(from: R) -> bool {
    ZipArchive::new(from).is_ok_and(|zip| zip.index_for_name(CODE).is_some())
}

/// Its manifest.
pub fn manifest<R: Read + Seek>(from: R) -> Result<Vec<u8>> {
    let mut zip = ZipArchive::new(from).context("not a pak builder")?;
    ensure!(zip.index_for_name(CODE).is_some(), "not a pak builder: it has no {CODE}");
    read(&mut zip, MANIFEST)
}

/// Its code, the checksum verified.
pub fn code<R: Read + Seek>(from: R) -> Result<Vec<u8>> {
    let code = read(&mut ZipArchive::new(from).context("not a pak builder")?, CODE)?;
    ensure!(code.starts_with(WASM_MAGIC), "its {CODE} is not a WASM module");
    Ok(code)
}

/// Where its code lies in the file, compressed (raw deflate), and how long that is: a browser unpacks it aside,
/// no further than `MAX_CODE`.
pub fn packed_code<R: Read + Seek>(from: R) -> Result<(u64, u64)> {
    let mut zip = ZipArchive::new(from).context("not a pak builder")?;
    let code = zip.by_name(CODE)?;
    ensure!(code.size() <= MAX_LOGIC, "its {CODE} is too large");
    ensure!(code.compression() == zip::CompressionMethod::Deflated, "its {CODE} is packed in another way");
    Ok((code.data_start().context("its code is not where it should be")?, code.compressed_size()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // tests: a failure stops them
    use super::*;
    use std::io::Cursor;

    /// A small file may hold endless code: a browser is not given it to unpack.
    #[test]
    fn code_that_unpacks_too_large_is_refused() {
        let mut code = vec![0; MAX_CODE as usize + 1];
        code[..8].copy_from_slice(b"\0asm\x01\0\0\0");
        let file = write(Cursor::new(vec![]), b"{}", &code).unwrap().into_inner();
        assert!(file.len() < 1 << 20 && packed_code(Cursor::new(&file)).is_err() && super::code(Cursor::new(&file)).is_err());
    }

    #[test]
    fn a_builder_is_written_and_read_and_is_no_pak() {
        let wasm = b"\0asm\x01\0\0\0";
        let file = write(Cursor::new(vec![]), b"{}", wasm).unwrap().into_inner();
        let open = || Cursor::new(&file[..]);
        assert_eq!((manifest(open()).unwrap(), code(open()).unwrap(), is(open())), (b"{}".to_vec(), wasm.to_vec(), true));
        assert!(crate::Pak::open(open()).is_err() && !is(Cursor::new(b"text")));
        assert!(write(Cursor::new(vec![]), b"{}", b"text").is_err());
        let (at, len) = packed_code(open()).unwrap();
        // (raw deflate's end is the entry's: its CRC, then the directory)
        assert!(len > 0 && file[..at as usize].ends_with(CODE.as_bytes()) && file.len() as u64 > at + len);
        let mut bad = file.clone();
        let at = bad.windows(CODE.len()).position(|w| w == CODE.as_bytes()).unwrap() + CODE.len();
        bad[at + 4] ^= 1;
        assert!(code(Cursor::new(bad)).is_err());
        assert!((0..file.len()).all(|n| manifest(Cursor::new(&file[..n])).is_err()));
    }
}
