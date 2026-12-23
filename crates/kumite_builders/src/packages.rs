//! The pak builders published for download. Their files are GitHub releases; the download CDN has them for every
//! platform (packaging/cdn/builders.sh; a browser may not read GitHub's): each file named by its SHA-256, every
//! builder's releases, and one catalogue with the newest release of each, all that is read to look for updates.
//! Here is only what is decided about them; the host fetches and keeps the files.

use crate::{manifest, API};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::io::Cursor;

/// Where the files are. (a build of OpenKumite may be given another place, to try one out)
const SITE: &str = match option_env!("OPENKUMITE_BUILDERS_SITE") {
    Some(site) => site,
    None => "https://download.openkumiteengine.dev",
};

/// The newest release of every builder that runs here.
pub fn catalogue_url() -> String {
    format!("{SITE}/builders/api-{API}.json")
}
/// All releases of one.
pub fn releases_url(id: &str) -> String {
    format!("{SITE}/builders/{id}.json")
}
/// The file with this SHA-256.
pub fn file_url(sha256: &str) -> String {
    format!("{SITE}/builders/{sha256}.builder")
}
/// The most a list or an index, and a builder, may have.
pub const MAX_INDEX: u64 = 1 << 20;
pub const MAX_BUILDER: u64 = 100 << 20;

/// One published version of a builder.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Release {
    pub version: String,
    /// The version of the builders' calls it needs.
    pub api: u32,
    pub sha256: String,
    pub size: u64,
    /// The names of the games it makes paks of.
    pub games: Vec<String>,
}

/// A builder that can be downloaded, its releases the newest first (the newest alone until the others are read).
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Package {
    pub id: String,
    pub releases: Vec<Release>,
}

fn hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn id(s: &str) -> bool {
    (1..=32).contains(&s.len()) && s.bytes().all(|c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

/// A version's order: its numbers, then a pre-release (`-...`) before its release.
fn order(version: &str) -> (Vec<u64>, bool) {
    let (numbers, pre) = version.split_once('-').map_or((version, false), |(n, _)| (n, true));
    (numbers.split('.').map(|n| n.parse().unwrap_or(0)).collect(), !pre)
}

/// A whole SHA-256 as a player writes one.
pub fn read_hash(s: &str) -> Option<String> {
    let s = s.trim();
    Some(s.strip_prefix("sha256:").unwrap_or(s).to_ascii_lowercase()).filter(|s| hash(s))
}

impl Release {
    /// What is shown, and what goes into an address, can be.
    fn sound(&self) -> bool {
        let text = |s: &String| (1..=100).contains(&s.len()) && !s.contains(char::is_control);
        hash(&self.sha256) && self.size <= MAX_BUILDER && text(&self.version) && self.games.iter().all(text)
    }

    /// Whether what was downloaded is this release of the builder `id`; `sha256`: the file's.
    pub fn check(&self, id: &str, sha256: &str, file: &[u8]) -> Result<()> {
        ensure!(file.len() as u64 == self.size && sha256 == self.sha256, "the download is damaged: it is not the file that was published");
        let m = manifest(Cursor::new(file))?;
        ensure!(m.id == id && m.version == self.version, "this file is {} {}, not {id} {}", m.id, m.version, self.version);
        Ok(())
    }
}

/// The builders of the catalogue, each with its newest release. (a bad entry is left out: the others still work)
pub fn catalogue(file: &[u8]) -> Result<Vec<Package>> {
    #[derive(Deserialize)]
    struct Entry {
        id: String,
        #[serde(flatten)]
        release: Release,
    }
    #[derive(Deserialize)]
    struct List {
        builders: Vec<Entry>,
    }
    let List { mut builders } = serde_json::from_slice(file).context("the list of builders is damaged")?;
    builders.retain(|b| id(&b.id) && b.release.sound());
    builders.sort_by(|a, b| a.id.cmp(&b.id));
    builders.dedup_by(|a, b| a.id == b.id);
    Ok(builders.into_iter().map(|b| Package { id: b.id, releases: vec![b.release] }).collect())
}

impl Package {
    /// The file of its releases, checked.
    pub fn read(want: &str, file: &[u8]) -> Result<Self> {
        let Self { id, mut releases } = serde_json::from_slice(file).with_context(|| format!("{want}: its list of versions is damaged"))?;
        ensure!(id == want, "{want}: its list of versions is another builder's");
        releases.retain(Release::sound);
        releases.sort_by_key(|r| std::cmp::Reverse(order(&r.version)));
        Ok(Self { id, releases })
    }

    /// The newest release this OpenKumite can run, no pre-release.
    pub fn newest(&self) -> Option<&Release> {
        self.releases.iter().find(|r| r.api == API && order(&r.version).1)
    }

    pub fn find(&self, want: &str) -> Option<&Release> {
        self.releases.iter().find(|r| r.version == want)
    }

    /// The newest release, when it is newer than this version.
    pub fn newer(&self, version: &str) -> Option<&Release> {
        self.newest().filter(|r| order(&r.version) > order(version))
    }

    /// The release to put in the place of the file with this SHA-256. A file that is no release of this package was
    /// added by hand, and is left alone.
    pub fn update(&self, sha256: &str) -> Option<&Release> {
        self.newer(&self.releases.iter().find(|r| r.sha256 == sha256)?.version)
    }
}

/// A file's SHA-256, as an index has it. (a browser's page has its own)
#[cfg(not(target_arch = "wasm32"))]
pub fn sha256(file: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(file).iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(version: &str) -> Vec<u8> {
        let input = serde_json::json!({ "id": "disc", "name": "Disc", "about": "", "choose": "", "required": true, "kind": "Image", "types": [], "bytes": 9, "optional": [] });
        let m = serde_json::json!({ "api": API, "id": "demo", "version": version, "games": [{ "id": "demo", "name": "Demo", "version": "1", "data": 0, "stage": null, "inputs": [input] }] });
        kumite_pak::builder::write(Cursor::new(vec![]), &serde_json::to_vec(&m).unwrap(), b"\0asm\x01\0\0\0").unwrap().into_inner()
    }
    fn package(versions: &[(&str, u32)]) -> Package {
        let releases: Vec<_> = versions.iter().map(|(v, api)| serde_json::json!({ "version": v, "api": api, "sha256": sha256(&file(v)), "size": file(v).len(), "games": ["Demo"] })).collect();
        Package::read("demo", &serde_json::to_vec(&serde_json::json!({ "id": "demo", "repo": "x/y", "releases": releases })).unwrap()).unwrap()
    }

    #[test]
    fn the_newest_release_that_runs_here_is_offered() {
        let p = package(&[("0.9.0", API), ("0.10.0", API), ("0.11.0-rc1", API), ("1.0.0", API + 1)]);
        assert_eq!(p.releases.iter().map(|r| &*r.version).collect::<Vec<_>>(), ["1.0.0", "0.11.0-rc1", "0.10.0", "0.9.0"]);
        assert_eq!(p.newest().unwrap().version, "0.10.0");
        assert!(package(&[("1.0.0", API + 1)]).newest().is_none());
    }

    #[test]
    fn only_a_file_of_the_package_is_updated_and_only_to_a_newer_release() {
        let p = package(&[("0.1.0", API), ("0.2.0-rc1", API), ("0.2.0", API)]);
        assert_eq!(p.update(&sha256(&file("0.1.0"))).unwrap().version, "0.2.0");
        assert_eq!(p.update(&sha256(&file("0.2.0-rc1"))).unwrap().version, "0.2.0");
        assert!(p.update(&sha256(&file("0.2.0"))).is_none() && p.update(&sha256(b"made at home")).is_none());
        assert!(p.newer("0.1.9").is_some() && p.newer("0.2.0").is_none() && p.newer("0.3.0").is_none());
    }

    #[test]
    fn a_download_must_be_the_file_and_the_builder_its_list_names() {
        let p = package(&[("0.1.0", API), ("0.2.0", API)]);
        let r = p.find("0.1.0").unwrap();
        r.check("demo", &r.sha256, &file("0.1.0")).unwrap();
        let said = |r: &Release, f: &[u8]| r.check("demo", &sha256(f), f).unwrap_err().to_string();
        assert!(said(r, &file("0.2.0")).contains("damaged") && said(r, b"").contains("damaged"));
        // a list that names another builder's file
        let lie = Release { version: "0.3.0".into(), ..r.clone() };
        assert!(said(&lie, &file("0.1.0")).contains("not demo 0.3.0"));
    }

    #[test]
    fn a_bad_list_reaches_no_other_address_or_file() {
        let sum = "ab".repeat(32);
        let entry = |id: &str, sha256: &str, size: u64| serde_json::json!({ "id": id, "version": "1.0.0", "api": API, "sha256": sha256, "size": size, "games": ["Demo"] });
        let list = serde_json::json!({ "builders": [entry("two", &sum, 1), entry("one", &sum, 1), entry("one", &sum, 2), entry("../x", &sum, 1), entry("", &sum, 1), entry("three", "../../x", 1), entry("four", &sum, MAX_BUILDER + 1)] });
        let all = catalogue(list.to_string().as_bytes()).unwrap();
        assert_eq!(all.iter().map(|p| (&*p.id, p.releases.len())).collect::<Vec<_>>(), [("one", 1), ("two", 1)]);
        assert!(catalogue(b"<html>").is_err() && Package::read("demo", b"404").is_err());
        assert!(Package::read("demo", br#"{"id":"other","releases":[]}"#).is_err());
        assert!(Package::read("demo", br#"{"id":"demo","releases":[{"version":"1","api":1,"sha256":"../x","size":1,"games":[]}]}"#).unwrap().releases.is_empty());
        assert_eq!(read_hash(&format!(" sha256:{}\n", sum.to_uppercase())), Some(sum));
        assert!(["", "abababab", "../x"].iter().all(|s| read_hash(s).is_none()));
    }
}
