//! The game paks, `paks/ID.pak` in the game data's folder, and the builders that make them, `builders/ID.builder`. Each
//! names itself in its manifest, so a new game needs nothing here.
use crate::gamedata::PakView;
use crate::games::pak;
use anyhow::{Context, Result};
use kumite_builders::{Game, Manifest, Moved};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;

pub fn is_pak(path: &Path) -> bool {
    path.extension().is_some_and(|x| x.eq_ignore_ascii_case("pak"))
}

/// Whether this is a pak or a builder, by its name.
pub fn is_ours(path: &Path) -> bool {
    is_pak(path) || path.extension().is_some_and(|x| x.eq_ignore_ascii_case("builder"))
}

/// A builder kept here. (its games are named all over the screen: what it says of them stays in memory)
struct Builder {
    path: PathBuf,
    about: &'static Manifest,
}

fn builder_path(root: &Path, id: &str) -> PathBuf {
    root.join("builders").join(format!("{id}.builder"))
}

fn about(path: &Path) -> Result<Manifest> {
    let file = std::fs::File::open(path).with_context(|| path.display().to_string())?;
    kumite_builders::manifest(BufReader::new(file))
}

/// The files of the builders kept here.
pub fn builder_files(root: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(root.join("builders")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "builder")).collect();
    paths.sort();
    paths
}

fn builders(root: &Path) -> Vec<Builder> {
    let read = |path: PathBuf| {
        let about = about(&path).map_err(|e| log::warn!("{}: {e:#}", path.display())).ok()?;
        (builder_path(root, &about.id) == path).then(|| Builder { path, about: Box::leak(Box::new(about)) })
    };
    builder_files(root).into_iter().filter_map(read).collect()
}

fn dir(root: &Path) -> PathBuf {
    root.join("paks")
}

/// Where the pak of this id is kept.
pub fn path(root: &Path, id: &str) -> PathBuf {
    dir(root).join(format!("{id}.pak"))
}

/// Whether a pak is kept here.
pub fn any(root: &Path) -> bool {
    std::fs::read_dir(dir(root)).into_iter().flatten().flatten().any(|e| is_pak(&e.path()))
}

fn list(root: &Path) -> Vec<PakView> {
    let files = std::fs::read_dir(dir(root)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_pak(p));
    let mut paks: Vec<PakView> = files
        .filter_map(|p| {
            let file = pak::open(&p).map_err(|e| log::warn!("{e:#}")).ok()?;
            let m = file.manifest();
            // (the file's name is the id: one renamed by hand could not be found again)
            (path(root, &m.id) == p).then(|| PakView { id: m.id.clone(), name: m.name.clone(), version: m.version.clone(), data: m.data, size: p.metadata().map_or(0, |m| m.len()) })
        })
        .collect();
    paks.sort_by(|a, b| a.name.cmp(&b.name));
    paks
}

/// What a builder's games saved before they were paks, by game.
type Before = Vec<(String, Vec<Moved>)>;

/// Copy a pak or a builder in, checked whole before it takes an older one's place. (`quiet`: a game may be running)
pub fn add(root: &Path, from: &Path, quiet: bool) -> Result<Before> {
    // (one at a time: the package manager adds them too)
    static ADDING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ADDING.lock();
    let open = |path: &Path| std::fs::File::open(path).map(BufReader::new).with_context(|| path.display().to_string());
    let builder = if kumite_pak::builder::is(open(from)?) { Some(about(from)?) } else { None };
    if let Some(new) = &builder {
        let here: Vec<Manifest> = builder_files(root).iter().filter_map(|p| about(p).ok()).collect();
        kumite_builders::takes_no_other(new, &here, &list(root).into_iter().map(|p| p.id).collect::<Vec<_>>())?;
    }
    let to = match &builder {
        Some(b) => builder_path(root, &b.id),
        None => path(root, &pak::open(from)?.manifest().id),
    };
    let part = to.with_extension("part");
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let copied = (|| {
        std::fs::copy(from, &part).context("It could not be copied")?;
        let before = match &builder {
            // (its code is compiled for this, so one that cannot run is found now)
            Some(b) => {
                let games: Vec<&str> = b.games.iter().map(|g| g.id).filter(|id| !crate::save::taken_over(id)).collect();
                kumite_builders::old_saves(&part, &games, quiet, || Box::new(crate::save::Kept))?
            }
            None => pak::open(&part)?.verify().map(|()| Vec::new())?,
        };
        std::fs::rename(&part, &to)?;
        anyhow::Ok(before)
    })();
    if copied.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    copied
}

pub struct Paks {
    root: PathBuf,
    pub list: Vec<PakView>,
    builders: Vec<Builder>,
    adding: Option<JoinHandle<Result<Before>>>,
}

impl Paks {
    pub fn new(root: &Path) -> Self {
        Self { root: root.to_path_buf(), list: list(root), builders: builders(root), adding: None }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where the pak of this id is kept.
    pub fn path_for(&self, id: &str) -> PathBuf {
        path(&self.root, id)
    }

    /// Every game a pak can be made of.
    pub fn games(&self) -> Vec<&'static Game> {
        kumite_builders::games(self.builders.iter().map(|b| b.about))
    }

    /// The builder of this game.
    pub fn builder(&self, game: &str) -> Option<&Path> {
        self.builders.iter().find(|b| b.about.games.iter().any(|g| g.id == game)).map(|b| &*b.path)
    }

    pub fn builders(&self) -> Vec<PakView> {
        self.builders.iter().map(|b| crate::gamedata::builder_view(b.about, b.path.metadata().map_or(0, |m| m.len()))).collect()
    }

    /// Look again: a pak was made, or the package manager added a builder.
    pub fn refresh(&mut self) {
        self.list = list(&self.root);
        self.builders = builders(&self.root);
    }

    pub fn busy(&self) -> bool {
        self.adding.is_some()
    }

    /// Start copying a pak or a builder in (`scratch`: a folder of its copy, removed after).
    pub fn add(&mut self, from: PathBuf, scratch: Option<PathBuf>) {
        if self.busy() {
            return;
        }
        let root = self.root.clone();
        self.adding = Some(std::thread::spawn(move || {
            let added = add(&root, &from, false);
            if let Some(s) = scratch {
                let _ = std::fs::remove_dir_all(s);
            }
            added
        }));
    }

    /// It was copied in since, or why it was not.
    pub fn follow(&mut self) -> Option<Result<()>> {
        let done = self.adding.take_if(|t| t.is_finished())?;
        let added = done.join().unwrap_or_else(|_| Err(anyhow::anyhow!("The copy stopped")));
        self.list = list(&self.root);
        self.builders = builders(&self.root);
        Some(added.map(|before| crate::save::take_over_all(before.iter().map(|(game, saves)| (game, saves)))))
    }

    pub fn remove(&mut self, id: &str) -> Option<String> {
        // (only one of the list: the id names a file)
        let known = self.list.iter().any(|p| p.id == id);
        let r = if known { std::fs::remove_file(path(&self.root, id)) } else { Ok(()) };
        self.list = list(&self.root);
        r.err().map(|e| format!("The pak could not be removed: {e}"))
    }

    pub fn remove_builder(&mut self, id: &str) -> Option<String> {
        let gone = self.builders.iter().find(|b| b.about.id == id).map_or(Ok(()), |b| std::fs::remove_file(&b.path));
        self.builders = builders(&self.root);
        gone.err().map(|e| format!("The builder could not be removed: {e}"))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A builder of the game `demo`: from its disc it makes a pak, or says it is not its disc. Its game had one save.
    pub(crate) fn builder_file(at: &Path, version: &str, works: bool) {
        builder_named(at, "demos", "demo", version, works);
    }
    fn builder_named(at: &Path, id: &str, game: &str, version: &str, works: bool) {
        pak_file(&at.with_extension("made"), "Made", version);
        let pak = std::fs::read(at.with_extension("made")).unwrap();
        std::fs::remove_file(at.with_extension("made")).unwrap();
        let text = |bytes: &[u8]| bytes.iter().map(|b| format!("\\{b:02x}")).collect::<String>();
        let (why, save) = (&b"not its disc"[..], &br#"[{"name":"progress","data":"07"}]"#[..]);
        let build = if works {
            format!("(call $store (i32.const 0) (i64.const 0) (i32.const 40000) (i32.const {}))", pak.len())
        } else {
            format!("(call $say (i32.const 1) (i32.const 8) (i32.const {})) (i32.const 1)", why.len())
        };
        let code = format!(
            r#"(module
            (import "kumite_builder" "store" (func $store (param i32 i64 i32 i32) (result i32)))
            (import "kumite_builder" "say" (func $say (param i32 i32 i32)))
            (memory (export "memory") 1)
            (data (i32.const 8) "{}") (data (i32.const 512) "{}") (data (i32.const 40000) "{}")
            (func (export "kumite_alloc") (param i32) (result i32) (i32.const 1024))
            (func (export "kumite_build") (result i32) {build})
            (func (export "kumite_update") (result i32) {build})
            (func (export "kumite_old_saves") (result i32) (call $say (i32.const 2) (i32.const 512) (i32.const {})) (i32.const 0)))"#,
            text(why),
            text(save),
            text(&pak),
            save.len()
        );
        let disc = serde_json::json!({ "id": "disc", "name": "Disc", "about": "", "choose": "", "required": true, "kind": "Image", "types": [], "bytes": 9, "optional": [] });
        let about = serde_json::json!({ "api": 1, "id": id, "version": version, "games": [{ "id": game, "name": "Demo", "version": version, "data": 0, "stage": null, "inputs": [disc] }] });
        kumite_pak::builder::write(std::fs::File::create(at).unwrap(), &serde_json::to_vec(&about).unwrap(), &wat::parse_str(code).unwrap()).unwrap();
    }

    #[test]
    fn a_builder_is_added_replaced_and_removed_and_brings_the_old_saves() {
        let root = std::env::temp_dir().join(format!("openkumite_test_builders_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut p = Paks::new(&root);
        assert!(p.games().is_empty() && p.builder("demo").is_none());
        let add = |p: &mut Paks, file: &str| {
            p.add(root.join(file), None);
            loop {
                if let Some(m) = p.follow() {
                    return m;
                }
                std::thread::yield_now();
            }
        };
        builder_file(&root.join("one.builder"), "1", true);
        builder_file(&root.join("two"), "2", true);
        add(&mut p, "one.builder").unwrap();
        assert_eq!((p.games()[0].id, &*p.builders()[0].name, &*p.builders()[0].version), ("demo", "DEMOS BUILDER", "1"));
        assert!(p.builder("demo").is_some() && p.list.is_empty() && crate::save::taken_over("demo"));
        // (by what it holds, whatever its name: Android copies it in under another)
        add(&mut p, "two").unwrap();
        assert_eq!((p.builders().len(), &*p.builders()[0].version), (1, "2"));
        // another builder does not take its game, whatever its name
        builder_named(&root.join("thief"), "another", "demo", "9", true);
        let said = add(&mut p, "thief").unwrap_err().to_string();
        assert!(said.contains("demos") && p.builders().len() == 1, "{said}");
        // one whose code is no code changes nothing
        let bad = kumite_pak::builder::manifest(std::fs::File::open(root.join("two")).unwrap()).unwrap();
        kumite_pak::builder::write(std::fs::File::create(root.join("bad.builder")).unwrap(), &bad, b"\0asm\x01\0\0\0\xff").unwrap();
        assert!(add(&mut p, "bad.builder").is_err() && std::fs::read_dir(root.join("builders")).unwrap().count() == 1);
        assert_eq!((&*p.builders()[0].version, p.remove_builder("../two"), p.remove_builder("demos")), ("2", None, None));
        assert!(p.games().is_empty() && root.join("two").exists() && std::fs::read_dir(root.join("builders")).unwrap().next().is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn pak_file(at: &Path, name: &str, version: &str) {
        let m = kumite_pak::Manifest { format: 1, id: "demo".into(), name: name.into(), version: version.into(), api: 1, data: 0 };
        let mut w = kumite_pak::Writer::new(std::io::Cursor::new(vec![]), &m, b"\0asm\x01\0\0\0").unwrap();
        w.add("assets/a.png", b"picture bytes").unwrap();
        std::fs::write(at, w.finish().unwrap().into_inner()).unwrap();
    }

    #[test]
    fn a_pak_is_added_replaced_and_removed_and_a_broken_one_changes_nothing() {
        let root = std::env::temp_dir().join(format!("openkumite_test_paks_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut p = Paks::new(&root);
        assert!(p.list.is_empty());
        let mut add = |file: &str| {
            p.add(root.join(file), None);
            loop {
                if let Some(m) = p.follow() {
                    return (m, p.list.clone());
                }
                std::thread::yield_now();
            }
        };
        pak_file(&root.join("one.pak"), "First", "1");
        pak_file(&root.join("two.pak"), "Second", "1");
        assert_eq!(add("one.pak").1[0].name, "First");
        // a damaged picture: opens, but does not verify
        let mut bad = std::fs::read(root.join("two.pak")).unwrap();
        let at = bad.windows(7).position(|w| w == b"picture").unwrap();
        bad[at] ^= 1;
        std::fs::write(root.join("bad.pak"), bad).unwrap();
        let (added, list) = add("bad.pak");
        let said = format!("{:#}", added.unwrap_err());
        assert!(said.contains("a.png"), "{said}");
        assert_eq!((list.len(), &*list[0].name), (1, "First"));
        let (added, list) = add("two.pak");
        added.unwrap();
        assert_eq!((list.len(), &*list[0].id, &*list[0].name), (1, "demo", "Second"));
        assert_eq!(p.remove("../one"), None);
        assert!(root.join("one.pak").exists());
        assert_eq!(p.remove("demo"), None);
        assert!(p.list.is_empty() && std::fs::read_dir(root.join("paks")).unwrap().next().is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
