//! The pak builders published for download. Each builder's repository has a branch `dist` with an `index.json`, its
//! releases, and every release's file named by its SHA-256; one list names the repositories. Read from
//! raw.githubusercontent.com, which a browser's page may read too (GitHub's release files it may not).
//! Here is only what is decided about them; the host fetches and keeps the files.

use crate::{manifest, API};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::io::Cursor;

/// Where the files are. (a build of OpenKumite may be given another place, to try one out)
const SITE: &str = match option_env!("OPENKUMITE_BUILDERS_SITE") {
    Some(site) => site,
    None => "https://raw.githubusercontent.com",
};

/// The repositories of the builders OpenKumite offers.
pub fn list_url() -> String {
    format!("{SITE}/openkumite/ok_pak_common/main/builders.json")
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

/// A builder that can be downloaded, its releases the newest first.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub repo: String,
    pub id: String,
    pub releases: Vec<Release>,
}

fn hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `OWNER/NAME`, as it goes into an address.
fn repo(s: &str) -> bool {
    let plain = |p: &str| (1..=100).contains(&p.len()) && !p.starts_with('.') && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    s.split_once('/').is_some_and(|(owner, name)| plain(owner) && plain(name))
}

/// A version's order: its numbers, then a pre-release (`-...`) before its release.
fn order(version: &str) -> (Vec<u64>, bool) {
    let (numbers, pre) = version.split_once('-').map_or((version, false), |(n, _)| (n, true));
    (numbers.split('.').map(|n| n.parse().unwrap_or(0)).collect(), !pre)
}

/// The repositories a list names. (one that is no repository's name is left out: the others still work)
pub fn repos(list: &[u8]) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct List {
        builders: Vec<String>,
    }
    let List { mut builders } = serde_json::from_slice(list).context("the list of builders is damaged")?;
    builders.retain(|r| repo(r));
    Ok(builders)
}

pub fn index_url(repo: &str) -> String {
    format!("{SITE}/{repo}/dist/index.json")
}

impl Package {
    /// What a repository's index says, checked.
    pub fn read(from: &str, index: &[u8]) -> Result<Self> {
        #[derive(Deserialize)]
        struct Index {
            id: String,
            releases: Vec<Release>,
        }
        ensure!(repo(from), "{from:?} is no repository");
        let Index { id, mut releases } = serde_json::from_slice(index).with_context(|| format!("{from}: its index is damaged"))?;
        ensure!((1..=32).contains(&id.len()) && id.bytes().all(|c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'_')), "{from}: its builder has no id");
        let text = |s: &String| (1..=100).contains(&s.len()) && !s.contains(char::is_control);
        releases.retain(|r| hash(&r.sha256) && r.size <= MAX_BUILDER && text(&r.version) && r.games.iter().all(text));
        releases.sort_by_key(|r| std::cmp::Reverse(order(&r.version)));
        Ok(Self { repo: from.into(), id, releases })
    }

    pub fn url(&self, r: &Release) -> String {
        format!("{SITE}/{}/dist/{}.builder", self.repo, r.sha256)
    }

    /// The newest release this OpenKumite can run, no pre-release.
    pub fn newest(&self) -> Option<&Release> {
        self.releases.iter().find(|r| r.api == API && order(&r.version).1)
    }

    pub fn find(&self, want: &str) -> Option<&Release> {
        self.releases.iter().find(|r| r.version == want)
    }

    /// The release whose hash starts so (8 digits or more, of one release alone).
    pub fn find_hash(&self, want: &str) -> Option<&Release> {
        let start = want.strip_prefix("sha256:").unwrap_or(want).to_ascii_lowercase();
        let mut of = self.releases.iter().filter(|r| start.len() >= 8 && r.sha256.starts_with(&start));
        of.next().filter(|first| of.all(|r| r.sha256 == first.sha256))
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

    /// Whether what was downloaded is this release; `sha256`: the file's.
    pub fn check(&self, r: &Release, sha256: &str, file: &[u8]) -> Result<()> {
        ensure!(file.len() as u64 == r.size && sha256 == r.sha256, "the download is damaged: it is not the file its index names");
        let m = manifest(Cursor::new(file))?;
        ensure!(m.id == self.id && m.version == r.version, "{}: this file is {} {}, not {} {}", self.repo, m.id, m.version, self.id, r.version);
        Ok(())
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
        Package::read("someone/demo", &serde_json::to_vec(&serde_json::json!({ "id": "demo", "releases": releases })).unwrap()).unwrap()
    }

    #[test]
    fn the_newest_release_that_runs_here_is_offered() {
        let p = package(&[("0.9.0", API), ("0.10.0", API), ("0.11.0-rc1", API), ("1.0.0", API + 1)]);
        assert_eq!(p.releases.iter().map(|r| &*r.version).collect::<Vec<_>>(), ["1.0.0", "0.11.0-rc1", "0.10.0", "0.9.0"]);
        assert_eq!(p.newest().unwrap().version, "0.10.0");
        assert!(package(&[("1.0.0", API + 1)]).newest().is_none());
    }

    #[test]
    fn a_release_is_found_by_its_version_or_its_hash() {
        let p = package(&[("0.1.0", API), ("0.2.0", API)]);
        let h = &p.releases[1].sha256;
        assert!(p.find("0.1.0").unwrap().sha256 == *h && p.find("0.3.0").is_none());
        for want in [h, &h[..8], &h.to_uppercase(), &format!("sha256:{h}")] {
            assert_eq!(p.find_hash(want).unwrap().version, "0.1.0", "{want}");
        }
        assert!(["0.1.0", &h[..7], "", "00000000"].iter().all(|w| p.find_hash(w).is_none()));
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
    fn a_download_must_be_the_file_and_the_builder_its_index_names() {
        let p = package(&[("0.1.0", API), ("0.2.0", API)]);
        let r = p.find("0.1.0").unwrap();
        p.check(r, &r.sha256, &file("0.1.0")).unwrap();
        let said = |r: &Release, f: &[u8]| p.check(r, &sha256(f), f).unwrap_err().to_string();
        assert!(said(r, &file("0.2.0")).contains("damaged") && said(r, b"").contains("damaged"));
        // an index that names another builder's file
        let lie = Release { version: "0.3.0".into(), ..r.clone() };
        assert!(said(&lie, &file("0.1.0")).contains("not demo 0.3.0"));
        assert!(p.url(r).ends_with(&format!("someone/demo/dist/{}.builder", r.sha256)));
    }

    #[test]
    fn a_bad_list_or_index_reaches_no_other_address_or_file() {
        assert_eq!(repos(br#"{"builders":["a/b","../x","a/b/c","a/..","a b/c","","a/b?x"]}"#).unwrap(), ["a/b"]);
        assert!(repos(b"<html>").is_err() && Package::read("a/b", b"404").is_err());
        assert!(Package::read("a/../b", br#"{"id":"demo","releases":[]}"#).is_err());
        assert!(Package::read("a/b", br#"{"id":"../demo","releases":[]}"#).is_err());
        let p = Package::read("a/b", br#"{"id":"demo","releases":[{"version":"1","api":1,"sha256":"../../x","size":1,"games":[]}]}"#).unwrap();
        assert!(p.releases.is_empty());
    }
}
