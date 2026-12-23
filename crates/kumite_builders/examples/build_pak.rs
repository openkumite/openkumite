//! Run a builder as OpenKumite does: `cargo run --release -p kumite_builders --example build_pak -- NAME.builder GAME
//! OUT.pak INPUT=PATH ... [without=INPUT/PART]`; with none, OUT.pak is there and is given the builder's logic.
use anyhow::{Context, Result};
use kumite_builders::{build, manifest, Copy, MadeOf};
use std::sync::Arc;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [builder, game, out, rest @ ..] = &args[..] else { anyhow::bail!("NAME.builder GAME OUT.pak INPUT=PATH ... [without=INPUT/PART]") };
    let known = manifest(std::fs::File::open(builder)?)?;
    let made = known.games.iter().find(|g| g.id == game).context("no such game")?;
    let pairs = rest.iter().map(|a| a.split_once('=').context("NAME=VALUE")).collect::<Result<Vec<_>>>()?;
    let copy = |&(id, path): &(&str, &str)| {
        let input = made.inputs.iter().find(|i| i.id == id).with_context(|| format!("no input {id}"))?;
        let skip = pairs.iter().filter(|p| p.0 == "without").filter_map(|p| p.1.strip_prefix(id)?.strip_prefix('/')).map(str::to_owned).collect();
        Ok((id.to_owned(), Copy { path: path.into(), kind: input.kind, skip }))
    };
    let from = pairs.iter().filter(|p| p.0 != "without").map(copy).collect::<Result<_>>()?;
    let from = if pairs.is_empty() { MadeOf::Pak } else { MadeOf::Copies(from) };
    let started = std::time::Instant::now();
    build(builder.as_ref(), game, from, out.as_ref(), Arc::new(move |line| println!("{:6.1} {line}", started.elapsed().as_secs_f32())), Arc::new(|| false), Arc::default())?;
    println!("{:6.1} done", started.elapsed().as_secs_f32());
    Ok(())
}
