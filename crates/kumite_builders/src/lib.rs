//! Loads pak builders. A builder is a file, `NAME.builder`: what games it makes paks of, what it needs for them and its
//! code, a WASM module (ok_pak_common's `module` is the other side of this). It is not trusted: it has its own memory
//! and reaches only the player's copies it is given, its work files and the pak. A browser's page runs it itself, in
//! web/build_worker.js.

use anyhow::{ensure, Context, Result};
pub use ok_pak_common::builder::{Game, Input, InputKind, Part, Saves, CANCELLED, NOTE};
pub use ok_pak_common::module::API;
pub use ok_pak_common::module::{Copied, Manifest, Moved, Wanted};
use std::io::{Read, Seek};

pub mod packages;

#[cfg(not(target_arch = "wasm32"))]
mod beside;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::{build, old_saves, Copy, MadeOf};

/// What a builder's file says of itself, checked: its ids name files.
pub fn manifest<R: Read + Seek>(from: R) -> Result<Manifest> {
    let m: Manifest = serde_json::from_slice(&kumite_pak::builder::manifest(from)?).context("this builder's manifest is damaged")?;
    ensure!(m.api == API, "the builder needs version {} of the builders' calls, this OpenKumite has {API}", m.api);
    let plain = |s: &str| (1..=32).contains(&s.len()) && s.bytes().all(|c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'_'));
    let text = |s: &str| s.len() <= 1000 && !s.contains(char::is_control);
    ensure!(plain(&m.id) && text(&m.version) && !m.games.is_empty(), "the builder has no id or no games");
    for (k, g) in m.games.iter().enumerate() {
        ensure!(plain(g.id) && text(g.name) && text(g.version) && g.stage.is_none_or(text), "invalid game {:?}", g.id);
        ensure!(m.games[..k].iter().all(|o| o.id != g.id), "the game {} is there twice", g.id);
        ensure!(!g.inputs.is_empty(), "{} needs no disc", g.id);
        for (k, i) in g.inputs.iter().enumerate() {
            ensure!(plain(i.id) && [i.name, i.about, i.choose].into_iter().all(text) && i.types.iter().all(|t| text(t)), "{}: invalid copy {:?}", g.id, i.id);
            ensure!(g.inputs[..k].iter().all(|o| o.id != i.id), "{}: the copy {} is there twice", g.id, i.id);
            // (sizes are added up: a terabyte is no game's)
            ensure!(i.bytes <= 1 << 40 && i.optional.iter().all(|p| p.bytes <= i.bytes && plain(p.id) && text(p.name)), "{}: {} has invalid parts", g.id, i.id);
        }
    }
    Ok(m)
}

/// Refuse a builder with a game of another one that is here, or an update with a new game whose pak is here (`paks`:
/// their ids): that game's pak and saves are not its.
pub fn takes_no_other(new: &Manifest, here: &[Manifest], paks: &[String]) -> Result<()> {
    if let Some(old) = here.iter().find(|o| o.id == new.id) {
        let had = |id: &str| old.games.iter().any(|g| g.id == id);
        if let Some(g) = new.games.iter().find(|g| !had(g.id) && paks.iter().any(|p| p == g.id)) {
            anyhow::bail!("this version of the builder {} is new to {}, whose pak you have from elsewhere: to use it, remove the builder and add it again", new.id, g.name);
        }
    }
    for other in here.iter().filter(|o| o.id != new.id) {
        if let Some(g) = other.games.iter().find(|g| new.games.iter().any(|n| n.id == g.id)) {
            anyhow::bail!("{} is the game of the builder {}, which is here: remove that one first", g.name, other.id);
        }
    }
    Ok(())
}

/// Every game these builders make a pak of. (a game of two builders: the first's)
pub fn games(builders: impl IntoIterator<Item = &'static Manifest>) -> Vec<&'static Game> {
    let mut games: Vec<&'static Game> = Vec::new();
    for game in builders.into_iter().flat_map(|b| &b.games) {
        if games.iter().all(|g| g.id != game.id) {
            games.push(game);
        }
    }
    games
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn check(change: impl FnOnce(&mut serde_json::Value)) -> Result<Manifest> {
        let input = serde_json::json!({ "id": "disc", "name": "Its \"disc\"", "about": "", "choose": "", "required": true, "kind": "Image", "types": ["chd"], "bytes": 9, "optional": [{ "id": "music", "name": "MUSIC", "bytes": 4 }] });
        let mut m = serde_json::json!({ "api": API, "id": "demo", "version": "1", "games": [{ "id": "demo", "name": "Demo", "version": "1", "data": 0, "stage": null, "inputs": [input] }] });
        change(&mut m);
        let file = kumite_pak::builder::write(Cursor::new(vec![]), &serde_json::to_vec(&m)?, b"\0asm\x01\0\0\0")?;
        manifest(file)
    }

    #[test]
    fn a_builder_says_what_it_makes_and_a_bad_one_is_refused() {
        let m = check(|_| {}).unwrap();
        let i = m.games[0].inputs[0];
        assert_eq!((m.games[0].id, i.name, i.types, i.optional[0].id, i.written(&["music".into()])), ("demo", "Its \"disc\"", &["chd"][..], "music", 5));
        let refused = |change: fn(&mut serde_json::Value), why: &str| {
            let said = check(change).err().map(|e| format!("{e:#}")).unwrap_or_default();
            assert!(said.contains(why), "{said:?}, not {why:?}");
        };
        refused(|m| m["api"] = 9.into(), "version 9");
        refused(|m| m["id"] = "../x".into(), "no id");
        refused(|m| m["games"] = serde_json::json!([]), "no games");
        refused(|m| m["games"][0]["id"] = "../../save".into(), "invalid game");
        refused(|m| m["games"][0]["inputs"] = serde_json::json!([]), "no disc");
        refused(|m| m["games"][0]["inputs"][0]["id"] = "a/b".into(), "invalid copy");
        refused(|m| m["games"][0]["inputs"][0]["optional"][0]["bytes"] = 10.into(), "invalid parts");
        refused(|m| m["games"] = serde_json::json!([m["games"][0], m["games"][0]]), "twice");
        refused(|m| *m = 1.into(), "damaged");
        assert!(manifest(Cursor::new(b"text")).is_err());
    }

    /// An update brings a new game, but not one whose pak came from elsewhere; a game another builder has is refused.
    #[test]
    fn a_builder_takes_no_game_of_others() {
        let of = |id: &str, games: &[&str]| -> Manifest {
            let game = |g: &&str| serde_json::json!({ "id": g, "name": g, "version": "1", "data": 0, "stage": null, "inputs": [] });
            serde_json::from_value(serde_json::json!({ "api": 1, "id": id, "version": "1", "games": games.iter().map(game).collect::<Vec<_>>() })).unwrap()
        };
        let (here, paks) = ([of("one", &["a"]), of("two", &["b"])], ["a".to_owned(), "c".to_owned()]);
        let good = |id: &str, games: &[&str]| takes_no_other(&of(id, games), &here, &paks).is_ok();
        assert!(good("one", &["a", "new"]) && good("three", &["c"]) && good("three", &["new"]));
        assert!(!good("one", &["a", "c"]) && !good("one", &["a", "b"]) && !good("three", &["a"]));
    }
}
