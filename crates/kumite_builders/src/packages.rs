//! The pak builders published for download, as the index names them: one file of text (openkumite/ok_pak_index, or one the
//! player chose) with every version of each, where its file is and its SHA-256. The files are GitHub releases; the
//! download CDN has them for browsers, which may not read GitHub's. Here is only what is decided about them; the host
//! fetches and keeps the files.

use crate::{manifest, API};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::io::Cursor;

/// Where the index is, unless the player chose another.
pub const INDEX: &str = "https://raw.githubusercontent.com/openkumite/ok_pak_index/main/index.json";
/// The most the index, and a builder, may have.
pub const MAX_INDEX: u64 = 16 << 20;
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
    /// Where its file is, and where a browser finds it.
    pub url: String,
    pub web: String,
}

/// A builder that can be downloaded, its releases the newest first.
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

/// An address nobody on the way can change: https, or this device's own http.
fn web(s: &str) -> bool {
    let local = |r: &str| {
        let host = r.split(['/', '?', '#']).next().unwrap_or_default();
        ["localhost", "127.0.0.1", "[::1]"].iter().any(|l| host.strip_prefix(l).is_some_and(|p| p.is_empty() || p.strip_prefix(':').is_some_and(|p| p.bytes().all(|b| b.is_ascii_digit()))))
    };
    let named = |r: &str| !r.is_empty() && !r.starts_with(['/', '?', '#']);
    let good = s.strip_prefix("https://").is_some_and(named) || s.strip_prefix("http://").is_some_and(local);
    good && s.len() <= 500 && s.bytes().all(|b| b.is_ascii_graphic() && b != b'\\')
}

/// The address of an index as a player writes one.
pub fn read_url(s: &str) -> Option<String> {
    Some(s.trim().to_string()).filter(|s| web(s))
}

/// A whole SHA-256 as a player writes one.
pub fn read_hash(s: &str) -> Option<String> {
    let s = s.trim();
    Some(s.strip_prefix("sha256:").unwrap_or(s).to_ascii_lowercase()).filter(|s| hash(s))
}

impl Release {
    /// What is shown, and what is asked of the network, can be.
    fn sound(&self) -> bool {
        let text = |s: &String| (1..=100).contains(&s.len()) && !s.contains(char::is_control);
        hash(&self.sha256) && self.size <= MAX_BUILDER && web(&self.url) && web(&self.web) && text(&self.version) && self.games.iter().all(text)
    }

    /// Where this platform downloads it.
    pub fn address(&self) -> &str {
        if cfg!(target_arch = "wasm32") {
            &self.web
        } else {
            &self.url
        }
    }

    /// Whether what was downloaded is this release of the builder `id`; `sha256`: the file's.
    pub fn check(&self, id: &str, sha256: &str, file: &[u8]) -> Result<()> {
        ensure!(file.len() as u64 == self.size && sha256 == self.sha256, "the download is damaged: it is not the file that was published");
        let m = manifest(Cursor::new(file))?;
        ensure!(m.id == id && m.version == self.version, "this file is {} {}, not {id} {}", m.id, m.version, self.version);
        Ok(())
    }
}

/// The builders of the index. (a bad entry is left out: the others still work)
pub fn index(file: &[u8]) -> Result<Vec<Package>> {
    #[derive(Deserialize)]
    struct Index {
        builders: Vec<Package>,
    }
    let Index { mut builders } = serde_json::from_slice(file).context("the index of the pak builders is damaged")?;
    for b in &mut builders {
        b.releases.retain(Release::sound);
        b.releases.sort_by_key(|r| std::cmp::Reverse(order(&r.version)));
    }
    builders.retain(|b| id(&b.id) && !b.releases.is_empty());
    builders.sort_by(|a, b| a.id.cmp(&b.id));
    builders.dedup_by(|a, b| a.id == b.id);
    Ok(builders)
}

impl Package {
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

/// A file's SHA-256, as the index has it. (a browser's page has its own)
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
        let of = |(v, api): &(&str, u32)| serde_json::json!({ "version": v, "api": api, "sha256": sha256(&file(v)), "size": file(v).len(), "games": ["Demo"], "url": "https://a.b/demo", "web": "https://c.d/demo" });
        let releases: Vec<_> = versions.iter().map(of).collect();
        index(serde_json::json!({ "builders": [{ "id": "demo", "repo": "x/y", "releases": releases }] }).to_string().as_bytes()).unwrap().remove(0)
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
    fn a_download_must_be_the_file_and_the_builder_the_index_names() {
        let p = package(&[("0.1.0", API), ("0.2.0", API)]);
        let r = p.find("0.1.0").unwrap();
        r.check("demo", &r.sha256, &file("0.1.0")).unwrap();
        let said = |r: &Release, f: &[u8]| r.check("demo", &sha256(f), f).unwrap_err().to_string();
        assert!(said(r, &file("0.2.0")).contains("damaged") && said(r, b"").contains("damaged"));
        // an index that names another builder's file
        let lie = Release { version: "0.3.0".into(), ..r.clone() };
        assert!(said(&lie, &file("0.1.0")).contains("not demo 0.3.0"));
    }

    #[test]
    fn a_bad_index_reaches_no_other_address_or_file() {
        let sum = "ab".repeat(32);
        let entry = |id: &str, sha256: &str, size: u64, url: &str| serde_json::json!({ "id": id, "repo": "x/y", "releases": [{ "version": "1.0.0", "api": API, "sha256": sha256, "size": size, "games": ["Demo"], "url": url, "web": "https://c.d/e" }] });
        let good = "https://a.b/c";
        let all = [
            entry("two", &sum, 1, good),
            entry("one", &sum, 1, good),
            entry("one", &sum, 2, good),
            entry("../x", &sum, 1, good),
            entry("", &sum, 1, good),
            entry("three", "../../x", 1, good),
            entry("four", &sum, MAX_BUILDER + 1, good),
            entry("five", &sum, 1, "file:///etc/passwd"),
        ];
        let all = index(serde_json::json!({ "builders": all }).to_string().as_bytes()).unwrap();
        assert_eq!(all.iter().map(|p| (&*p.id, p.releases.len())).collect::<Vec<_>>(), [("one", 1), ("two", 1)]);
        assert!(index(b"<html>").is_err() && index(b"404").is_err());
        assert_eq!(read_hash(&format!(" sha256:{}\n", sum.to_uppercase())), Some(sum));
        assert!(["", "abababab", "../x"].iter().all(|s| read_hash(s).is_none()));
        assert_eq!(read_url(" https://a.b/index.json\n").as_deref(), Some("https://a.b/index.json"));
        assert!(["http://localhost/i", "http://127.0.0.1:8791/index.json", "http://[::1]:1/"].iter().all(|s| read_url(s).is_some()));
        assert!([
            "",
            "a.b/c",
            "https://",
            "https:///x",
            "ftp://a.b",
            "https://a b",
            "http://a.b/c",
            "http://localhost.a.b",
            "http://localhost@a.b",
            "http://localhost:1@a.b",
            "http://127.0.0.1\\@a.b"
        ]
        .iter()
        .all(|s| read_url(s).is_none()));
    }
}
