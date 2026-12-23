//! The package manager of the pak builders: what can be downloaded, the player's downloads (the newest release, or one
//! by its version or its hash), and the updates, looked for and added in the background whatever the player does.
//! The rules are kumite_builders'; here is the work, one task at a time beside the program: a thread natively, in a
//! browser a promise with the page's help (web/index.html). [`tick`] starts it, from the program's event loop: over a
//! game as over the Game data screen.

use crate::gamedata::Command;
use anyhow::{Context, Result};
use kumite_builders::packages::{self, Package, Release};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use web_time::Instant;

/// Between two looks for updates.
const EVERY: Duration = Duration::from_secs(3600);
/// What was read this lately is not read again.
const FRESH: Duration = Duration::from_secs(30);

/// What the player set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Look for updates and add them, unasked.
    pub auto: bool,
    /// The builders that stay at their version, by id.
    pub pinned: BTreeSet<String>,
}
impl Default for Settings {
    fn default() -> Self {
        Self { auto: true, pinned: BTreeSet::new() }
    }
}

/// The package manager as the screen shows it.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub settings: Settings,
    /// What can be downloaded, as last read.
    pub packages: Vec<Package>,
    pub checking: bool,
    /// Something asked for, or an update, is being done.
    pub busy: bool,
    /// The builder being downloaded, and how much of it is here (0..1).
    pub getting: Option<(String, f32)>,
    /// Why what the player asked for last did not work.
    pub error: Option<String>,
}

enum Ask {
    Check,
    /// The newest release, or this one.
    Get(String, Option<String>),
    /// The file with this hash, of any builder.
    Hash(String),
    /// Read all releases of a builder.
    Releases(String),
}

struct State {
    view: View,
    asks: Vec<Ask>,
    working: bool,
    /// The bytes of the one being downloaded.
    size: u64,
    read: Option<Instant>,
    next: Option<Instant>,
    added: u32,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    let settings = crate::save::builder_settings().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    Mutex::new(State { view: View { settings, ..Default::default() }, asks: Vec::new(), working: false, size: 0, read: None, next: None, added: 0 })
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn view() -> View {
    let s = state();
    View { busy: s.working || !s.asks.is_empty(), ..s.view.clone() }
}

/// How many builders this added since the start: the screen's host looks at its folder again.
#[cfg(not(target_arch = "wasm32"))]
pub fn added() -> u32 {
    state().added
}

fn set<T>(change: impl FnOnce(&mut Settings) -> T) {
    let mut s = state();
    change(&mut s.view.settings);
    if let Ok(text) = serde_json::to_string(&s.view.settings) {
        crate::save::set_builder_settings(&text);
    }
}

/// The screen's commands for this; the others back.
pub fn command(c: Command) -> Option<Command> {
    let ask = match c {
        Command::CheckBuilders => Ask::Check,
        Command::GetBuilder(id, version) => Ask::Get(id, version),
        Command::GetHash(hash) => Ask::Hash(hash),
        Command::ReadReleases(id) => Ask::Releases(id),
        Command::PinBuilder(id, on) => {
            set(|s| if on { s.pinned.insert(id) } else { s.pinned.remove(&id) });
            // (no longer kept: its update is due)
            state().next = None;
            return None;
        }
        Command::AutoUpdate(on) => {
            set(|s| s.auto = on);
            state().next = None;
            return None;
        }
        Command::RemoveBuilder(ref id) => {
            set(|s| s.pinned.remove(id));
            return Some(c);
        }
        other => return Some(other),
    };
    let mut s = state();
    s.view.error = None;
    s.asks.push(ask);
    None
}

/// Start what is to do, if anything is and nothing is being done. Called again and again.
pub fn tick(root: &Path) {
    let mut s = state();
    let due = s.view.settings.auto && !crate::save::read_only() && s.next.is_none_or(|t| Instant::now() >= t);
    if s.working || (s.asks.is_empty() && !due) {
        return;
    }
    s.working = true;
    if due {
        s.next = Some(Instant::now() + EVERY);
    }
    let asks = std::mem::take(&mut s.asks);
    drop(s);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let host = native::Host::new(root);
        let started = std::thread::Builder::new().name("pak builders".into()).spawn(move || pollster::block_on(work(&host, asks)));
        if let Err(e) = started {
            log::warn!("the pak builders' downloads did not start: {e}");
            state().working = false;
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = root;
        wasm_bindgen_futures::spawn_local(async move { work(&web::Host, asks).await });
    }
}

/// What this needs of the platform.
trait Host {
    /// A file of the network, no longer than `max`; `got` is told how much came.
    async fn get(&self, url: &str, max: u64, got: fn(u64)) -> Result<Vec<u8>>;
    async fn sha256(&self, file: &[u8]) -> Result<String>;
    /// The builders kept: their ids and their files' SHA-256.
    async fn kept(&self) -> Result<Vec<(String, String)>>;
    /// Keep a builder's file, in the place of an older one, once its code is known to run. (`quiet`: a game may be running)
    async fn keep(&self, id: &str, file: &[u8], quiet: bool) -> Result<()>;
}

/// Everything asked for, or the updates.
async fn work(host: &impl Host, asks: Vec<Ask>) {
    // (also when the task ends in a panic)
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            let mut s = state();
            (s.working, s.view.checking, s.view.getting) = (false, false, None);
        }
    }
    let _done = Done;
    if asks.is_empty()
        && let Err(e) = update(host).await
    {
        log::warn!("looking for updates of the pak builders: {e:#}");
    }
    for ask in asks {
        if let Err(e) = answer(host, ask).await {
            log::warn!("pak builders: {e:#}");
            state().view.error = Some(format!("{e:#}"));
        }
    }
}

async fn answer(host: &impl Host, ask: Ask) -> Result<()> {
    let packages = catalogue(host).await?;
    let of = |id: &str| packages.iter().find(|p| p.id == id).context("That builder can no longer be downloaded");
    let (id, release) = match ask {
        Ask::Check if state().view.settings.auto => return update(host).await,
        Ask::Check => return Ok(()),
        Ask::Releases(id) => return releases(host, &id).await.map(drop),
        Ask::Get(id, None) => {
            let release = of(&id)?.newest().context("That builder can no longer be downloaded")?.clone();
            (id, release)
        }
        Ask::Get(id, Some(version)) => {
            let release = releases(host, &id).await?.find(&version).context("That version can no longer be downloaded")?.clone();
            (id, release)
        }
        Ask::Hash(hash) => {
            let hash = packages::read_hash(&hash).context("That is no SHA-256: it has 64 digits")?;
            // (what it is, the file itself says)
            state().size = 0;
            let file = host.get(&packages::file_url(&hash), packages::MAX_BUILDER, |_| {}).await.context("No version of a builder with this hash could be downloaded")?;
            let m = kumite_builders::manifest(std::io::Cursor::new(&file))?;
            let release = releases(host, &m.id).await?.releases.into_iter().find(|r| r.sha256 == hash).context("No version of a builder has this hash")?;
            (m.id, release)
        }
    };
    anyhow::ensure!(release.api == kumite_builders::API, "Version {} needs another version of OpenKumite", release.version);
    get(host, &id, &release, false).await?;
    // (an older one was chosen to be kept)
    let old = of(&id).is_ok_and(|p| p.newest().is_some_and(|n| n.sha256 != release.sha256));
    set(|s| if old { s.pinned.insert(id) } else { s.pinned.remove(&id) });
    Ok(())
}

/// Add the updates there are.
async fn update(host: &impl Host) -> Result<()> {
    for package in catalogue(host).await? {
        // (looked at again each time: the player may have removed or pinned one meanwhile)
        let kept = host.kept().await?;
        let Some((_, sha256)) = kept.iter().find(|k| k.0 == package.id) else { continue };
        if state().view.settings.pinned.contains(&package.id) || package.newest().is_none_or(|r| r.sha256 == *sha256) {
            continue;
        }
        let added = async {
            // (whether the file here was published, its releases say)
            match releases(host, &package.id).await?.update(sha256) {
                Some(release) => get(host, &package.id, release, true).await,
                None => Ok(()),
            }
        };
        if let Err(e) = added.await {
            log::warn!("updating the pak builder {}: {e:#}", package.id);
        }
    }
    Ok(())
}

/// The builders there are, each with its newest release: one file, however many they are.
/// shortcut: read whole every hour (about 300 bytes a builder), ask with its ETag once there are thousands.
async fn catalogue(host: &impl Host) -> Result<Vec<Package>> {
    {
        let mut s = state();
        if s.read.is_some_and(|t| t.elapsed() < FRESH) {
            return Ok(s.view.packages.clone());
        }
        s.view.checking = true;
    }
    let read = host.get(&packages::catalogue_url(), packages::MAX_INDEX, |_| {}).await.and_then(|file| packages::catalogue(&file));
    let mut s = state();
    s.view.checking = false;
    let mut new = read.context("The list of pak builders could not be read")?;
    // (the versions read before are still a builder's when its newest is)
    for p in &mut new {
        if let Some(old) = s.view.packages.iter().find(|o| o.id == p.id && p.releases.iter().all(|r| o.newest() == Some(r))) {
            p.releases.clone_from(&old.releases);
        }
    }
    s.view.packages = new;
    s.read = Some(Instant::now());
    Ok(s.view.packages.clone())
}

/// A builder with all its releases, which the screen shows from then on.
async fn releases(host: &impl Host, id: &str) -> Result<Package> {
    let file = host.get(&packages::releases_url(id), packages::MAX_INDEX, |_| {}).await;
    let all = file.and_then(|file| Package::read(id, &file)).context("The builder's versions could not be read")?;
    if let Some(p) = state().view.packages.iter_mut().find(|p| p.id == id) {
        p.releases.clone_from(&all.releases);
    }
    Ok(all)
}

async fn get(host: &impl Host, id: &str, release: &Release, quiet: bool) -> Result<()> {
    {
        let mut s = state();
        (s.view.getting, s.size) = (Some((id.to_string(), 0.0)), release.size);
    }
    let kept = async {
        let file = host.get(&packages::file_url(&release.sha256), release.size, got).await?;
        release.check(id, &host.sha256(&file).await?, &file)?;
        // (removed or pinned while it came: not brought back)
        if quiet {
            let here = host.kept().await?.iter().any(|k| k.0 == id);
            if !here || state().view.settings.pinned.contains(id) {
                return Ok(());
            }
        }
        host.keep(id, &file, quiet).await?;
        log::info!("the pak builder {} {} was added", id, release.version);
        state().added += 1;
        Ok(())
    }
    .await;
    state().view.getting = None;
    kept
}

fn got(bytes: u64) {
    let mut s = state();
    let size = s.size.max(1);
    if let Some((_, share)) = &mut s.view.getting {
        *share = (bytes as f32 / size as f32).min(1.0);
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::*;
    use std::io::Read;
    use std::path::PathBuf;
    use std::sync::Arc;

    pub struct Host {
        root: PathBuf,
        agent: ureq::Agent,
    }

    impl Host {
        pub fn new(root: &Path) -> Self {
            let tls = ureq::tls::TlsConfig::builder().unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider())).build();
            let config = ureq::Agent::config_builder()
                .https_only(packages::catalogue_url().starts_with("https"))
                .timeout_connect(Some(Duration::from_secs(20)))
                .timeout_recv_response(Some(Duration::from_secs(30)))
                .timeout_recv_body(Some(Duration::from_secs(900)))
                .tls_config(tls)
                .build();
            Self { root: root.into(), agent: config.into() }
        }
    }

    impl super::Host for Host {
        async fn get(&self, url: &str, max: u64, got: fn(u64)) -> Result<Vec<u8>> {
            let mut answer = self.agent.get(url).call().with_context(|| url.to_string())?;
            let mut from = answer.body_mut().as_reader().take(max + 1);
            let (mut all, mut part) = (Vec::new(), vec![0; 1 << 16]);
            loop {
                match from.read(&mut part).with_context(|| url.to_string())? {
                    0 => break,
                    n => all.extend_from_slice(&part[..n]),
                }
                got(all.len() as u64);
            }
            anyhow::ensure!(all.len() as u64 <= max, "{url}: it is longer than it should be");
            Ok(all)
        }

        async fn sha256(&self, file: &[u8]) -> Result<String> {
            Ok(packages::sha256(file))
        }

        async fn kept(&self) -> Result<Vec<(String, String)>> {
            let of = |p: PathBuf| Some((p.file_stem()?.to_str()?.to_string(), packages::sha256(&std::fs::read(&p).ok()?)));
            Ok(crate::paks::builder_files(&self.root).into_iter().filter_map(of).collect())
        }

        async fn keep(&self, id: &str, file: &[u8], quiet: bool) -> Result<()> {
            let dir = self.root.join("builders");
            let new = dir.join(format!("{id}.new"));
            let added = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&new, file)).map_err(anyhow::Error::from).and_then(|()| crate::paks::add(&self.root, &new, quiet));
            let _ = std::fs::remove_file(&new);
            added?.iter().for_each(|(game, saves)| crate::save::take_over(game, saves));
            Ok(())
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use super::*;
    use js_sys::Uint8Array;
    use kumite_builders::Moved;
    use std::collections::BTreeMap;
    use std::io::Cursor;
    use wasm_bindgen::{prelude::Closure, JsCast, JsValue};

    pub struct Host;

    /// What `okData[name](...args)` promises.
    async fn page(name: &str, args: &[JsValue]) -> Result<JsValue> {
        let promise = crate::gamedata::web::call(name, args).and_then(|p| p.dyn_into::<js_sys::Promise>().ok()).context("the page cannot do this")?;
        let said = |e: JsValue| e.dyn_ref::<js_sys::Error>().map_or_else(|| format!("{e:?}"), |e| String::from(e.message()));
        wasm_bindgen_futures::JsFuture::from(promise).await.map_err(|e| anyhow::anyhow!(said(e)))
    }

    impl super::Host for Host {
        async fn get(&self, url: &str, max: u64, got: fn(u64)) -> Result<Vec<u8>> {
            let told = Closure::<dyn Fn(f64)>::new(move |n: f64| got(n as u64));
            let file = page("download", &[url.into(), (max as f64).into(), told.as_ref().clone()]).await?;
            Ok(Uint8Array::new(&file).to_vec())
        }

        async fn sha256(&self, file: &[u8]) -> Result<String> {
            page("sha256", &[Uint8Array::from(file).into()]).await?.as_string().context("no checksum")
        }

        async fn kept(&self) -> Result<Vec<(String, String)>> {
            Ok(serde_json::from_str(&page("builderSums", &[]).await?.as_string().unwrap_or_default())?)
        }

        async fn keep(&self, id: &str, file: &[u8], _: bool) -> Result<()> {
            let about = kumite_builders::manifest(Cursor::new(file))?;
            let (at, len) = kumite_pak::builder::packed_code(Cursor::new(file))?;
            let games: Vec<&str> = about.games.iter().map(|g| g.id).filter(|id| !crate::save::taken_over(id)).collect();
            let args = [id.into(), Uint8Array::from(file).into(), (at as f64).into(), (len as f64).into(), serde_json::to_string(&games)?.into(), crate::save::kept_before().into()];
            let saves: BTreeMap<String, Vec<Moved>> = serde_json::from_str(&page("keepBuilder", &args).await?.as_string().unwrap_or_default())?;
            saves.iter().for_each(|(game, saves)| crate::save::take_over(game, saves));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    /// A network and a folder of builders in memory.
    #[derive(Default)]
    struct Fake {
        files: BTreeMap<String, Vec<u8>>,
        kept: RefCell<BTreeMap<String, Vec<u8>>>,
        asked: RefCell<Vec<String>>,
        quiet: RefCell<bool>,
    }
    impl Host for Fake {
        async fn get(&self, url: &str, max: u64, got: fn(u64)) -> Result<Vec<u8>> {
            self.asked.borrow_mut().push(url.into());
            let file = self.files.get(url).context("HTTP 404")?;
            assert!(file.len() as u64 <= max);
            got(file.len() as u64);
            Ok(file.clone())
        }
        async fn sha256(&self, file: &[u8]) -> Result<String> {
            Ok(packages::sha256(file))
        }
        async fn kept(&self) -> Result<Vec<(String, String)>> {
            Ok(self.kept.borrow().iter().map(|(id, f)| (id.clone(), packages::sha256(f))).collect())
        }
        async fn keep(&self, id: &str, file: &[u8], quiet: bool) -> Result<()> {
            self.quiet.replace(quiet);
            self.kept.borrow_mut().insert(id.into(), file.into());
            Ok(())
        }
    }

    /// These versions of the builder `demos` are published.
    fn publish(f: &mut Fake, versions: &[&str]) -> Vec<Vec<u8>> {
        let at = std::env::temp_dir().join(format!("openkumite_test_packages_{}", std::process::id()));
        let made: Vec<Vec<u8>> = versions
            .iter()
            .map(|v| {
                crate::paks::tests::builder_file(&at, v, true);
                std::fs::read(&at).unwrap()
            })
            .collect();
        std::fs::remove_file(&at).unwrap();
        let releases: Vec<_> = made.iter().zip(versions).map(|(f, v)| serde_json::json!({ "version": v, "api": 1, "sha256": packages::sha256(f), "size": f.len(), "games": ["Demo"] })).collect();
        f.files.insert(packages::releases_url("demos"), serde_json::json!({ "id": "demos", "releases": releases }).to_string().into());
        let mut newest = releases.last().unwrap().clone();
        newest["id"] = "demos".into();
        f.files.insert(packages::catalogue_url(), serde_json::json!({ "builders": [newest] }).to_string().into());
        for file in &made {
            f.files.insert(packages::file_url(&packages::sha256(file)), file.clone());
        }
        state().read = None;
        made
    }

    /// (one test: the manager is the program's only one)
    #[test]
    fn builders_are_downloaded_updated_pinned_and_a_damaged_one_changes_nothing() {
        state().view.settings = Settings::default();
        let run = |f: &Fake, asks| {
            pollster::block_on(work(f, asks));
            state().view.clone()
        };
        let here = |f: &Fake| f.kept.borrow().get("demos").cloned();
        let mut f = Fake::default();
        let one = publish(&mut f, &["0.1.0"]).remove(0);
        // nothing here: what there is is read, one file, and nothing is added
        run(&f, vec![]);
        assert_eq!((f.asked.borrow().clone(), here(&f)), (vec![packages::catalogue_url()], None));
        let v = run(&f, vec![Ask::Get("demos".into(), None)]);
        assert_eq!((v.error, v.getting, here(&f), *f.quiet.borrow()), (None, None, Some(one.clone()), false));
        // a newer one comes by itself, quietly
        let two = publish(&mut f, &["0.1.0", "0.2.0"]).remove(1);
        run(&f, vec![]);
        assert_eq!((here(&f), *f.quiet.borrow()), (Some(two.clone()), true));
        // the older one, by its hash, stays
        let v = run(&f, vec![Ask::Hash(packages::sha256(&one))]);
        assert!(v.settings.pinned.contains("demos") && v.error.is_none());
        run(&f, vec![]);
        assert_eq!(here(&f), Some(one.clone()));
        // until the newest is asked for
        assert!(run(&f, vec![Ask::Get("demos".into(), Some("0.2.0".into()))]).settings.pinned.is_empty());
        assert_eq!(here(&f), Some(two.clone()));
        // a damaged download, a hash of none, no network: said, and nothing changes
        let three = publish(&mut f, &["0.1.0", "0.2.0", "0.3.0"]).remove(2);
        for file in f.files.values_mut().filter(|file| **file == three) {
            file[40] ^= 1;
        }
        let said = |f: &Fake, ask| run(f, vec![ask]).error.unwrap();
        assert!(said(&f, Ask::Get("demos".into(), None)).contains("damaged"));
        assert!(said(&f, Ask::Hash("12345678".into())).contains("64 digits") && said(&f, Ask::Hash("12".repeat(32))).contains("hash"));
        run(&f, vec![]);
        assert_eq!(here(&f), Some(two));
        // one added by hand is left alone
        f.kept.borrow_mut().insert("demos".into(), b"made at home".to_vec());
        publish(&mut f, &["0.4.0"]);
        run(&f, vec![]);
        assert_eq!(here(&f).unwrap(), b"made at home");
        state().read = None;
        f.files.clear();
        assert!(said(&f, Ask::Check).contains("could not be read"));
        assert!(!state().working && !state().view.checking && here(&f).is_some());
    }
}
