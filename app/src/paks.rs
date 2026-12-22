//! The game paks: `paks/ID.pak` in the game data's folder. Each names itself in its
//! manifest, so a new game needs nothing here.
use crate::gamedata::PakView;
use crate::games::pak;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;

pub fn is_pak(path: &Path) -> bool {
    path.extension().is_some_and(|x| x.eq_ignore_ascii_case("pak"))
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
            (path(root, &m.id) == p).then(|| PakView { id: m.id.clone(), name: m.name.clone(), version: m.version.clone(), size: p.metadata().map_or(0, |m| m.len()) })
        })
        .collect();
    paks.sort_by(|a, b| a.name.cmp(&b.name));
    paks
}

/// Copy a pak in, checked whole before it takes an older one's place.
fn add(root: &Path, from: &Path) -> Result<()> {
    let m = pak::open(from)?.manifest().clone();
    std::fs::create_dir_all(dir(root))?;
    let (to, part) = (path(root, &m.id), dir(root).join(format!("{}.part", m.id)));
    let copied = (|| {
        std::fs::copy(from, &part).context("The pak could not be copied")?;
        pak::open(&part)?.verify()?;
        std::fs::rename(&part, &to)?;
        anyhow::Ok(())
    })();
    if copied.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    copied
}

pub struct Paks {
    root: PathBuf,
    pub list: Vec<PakView>,
    adding: Option<JoinHandle<Result<()>>>,
}

impl Paks {
    pub fn new(root: &Path) -> Self {
        Self { root: root.to_path_buf(), list: list(root), adding: None }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where the pak of this id is kept.
    pub fn path_for(&self, id: &str) -> PathBuf {
        path(&self.root, id)
    }

    /// Look again: a pak was made.
    pub fn refresh(&mut self) {
        self.list = list(&self.root);
    }

    pub fn busy(&self) -> bool {
        self.adding.is_some()
    }

    /// Start copying a pak in (`scratch`: a folder of its copy, removed after).
    pub fn add(&mut self, from: PathBuf, scratch: Option<PathBuf>) {
        if self.busy() {
            return;
        }
        let root = self.root.clone();
        self.adding = Some(std::thread::spawn(move || {
            let added = add(&root, &from);
            if let Some(s) = scratch {
                let _ = std::fs::remove_dir_all(s);
            }
            added
        }));
    }

    /// The pak copied in since, or why it was not.
    pub fn follow(&mut self) -> Option<Result<()>> {
        let done = self.adding.take_if(|t| t.is_finished())?;
        self.list = list(&self.root);
        Some(done.join().unwrap_or_else(|_| Err(anyhow::anyhow!("The copy stopped"))))
    }

    pub fn remove(&mut self, id: &str) -> Option<String> {
        // (only one of the list: the id names a file)
        let known = self.list.iter().any(|p| p.id == id);
        let r = if known { std::fs::remove_file(path(&self.root, id)) } else { Ok(()) };
        self.list = list(&self.root);
        r.err().map(|e| format!("The pak could not be removed: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pak_file(at: &Path, name: &str) {
        let m = kumite_pak::Manifest { format: 1, id: "demo".into(), name: name.into(), version: "1".into(), api: 1 };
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
        pak_file(&root.join("one.pak"), "First");
        pak_file(&root.join("two.pak"), "Second");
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
