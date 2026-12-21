//! Make a pak: `pack GAME_DIR LOGIC.wasm OUT.pak`. GAME_DIR holds `manifest.json` and the `assets/` and `shaders/`
//! folders.
use anyhow::{Context, Result};
use kumite_pak::{Pak, Writer, MANIFEST};
use std::path::{Path, PathBuf};

fn files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    let mut entries = std::fs::read_dir(dir)?.map(|e| Ok(e?.path())).collect::<Result<Vec<_>>>()?;
    entries.sort();
    for p in entries {
        if p.is_dir() {
            files(&p, out)?;
        } else {
            out.push(p);
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [dir, logic, out] = &args[..] else { anyhow::bail!("usage: pack GAME_DIR LOGIC.wasm OUT.pak") };
    let manifest = serde_json::from_slice(&std::fs::read(dir.join(MANIFEST)).context(MANIFEST)?)?;
    let file = std::io::BufWriter::new(std::fs::File::create(out)?);
    let mut w = Writer::new(file, &manifest, &std::fs::read(logic)?)?;
    let mut list = Vec::new();
    for sub in ["assets", "shaders"] {
        files(&dir.join(sub), &mut list)?;
    }
    for p in &list {
        let name = p.strip_prefix(dir)?.to_string_lossy().replace('\\', "/");
        w.add(&name, &std::fs::read(p)?)?;
    }
    drop(w.finish()?);
    Pak::open(std::io::BufReader::new(std::fs::File::open(out)?))?.verify()?;
    println!("{}: {} files, {} KB", out.display(), list.len() + 2, std::fs::metadata(out)?.len() / 1024);
    Ok(())
}
