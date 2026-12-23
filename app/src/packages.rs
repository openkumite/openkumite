//! The package manager of the pak builders: what can be downloaded, the player's downloads (the newest release, or one
//! by its version or its hash), and the updates, looked for and added in the background whatever the player does.
//! What there is, the index says: one file, read at the start and every hour, its last copy kept for when there is no
//! network. The rules are kumite_builders'; here is the work, one task at a time beside the program: a thread natively, in a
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
    /// The address of the index read in the place of OpenKumite's own; empty: none.
    pub index: String,
}
impl Settings {
    pub fn index_url(&self) -> &str {
        if packages::read_url(&self.index).is_some() {
            &self.index
        } else {
            packages::INDEX
        }
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self { auto: true, pinned: BTreeSet::new(), index: String::new() }
    }
}

/// The package manager as the screen shows it.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub settings: Settings,
    /// The index, as last read.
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
}

/// The index as last read, kept.
#[derive(Default, Serialize, Deserialize)]
struct Copy {
    url: String,
    /// What the server calls this state of it: it is sent again only when it changed.
    etag: String,
    file: String,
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
        Command::SetIndex(url) => {
            set(|s| s.index = if url == packages::INDEX { String::new() } else { url });
            let mut s = state();
            s.view.packages.clear();
            s.read = None;
            Ask::Check
        }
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
    /// The index and its ETag; none when it is still the one with this ETag.
    async fn index(&self, url: &str, etag: &str) -> Result<Option<(Vec<u8>, String)>>;
    /// The copy of the index, as JSON.
    async fn copy(&self) -> Option<String>;
    async fn keep_copy(&self, copy: &str) -> Result<()>;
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
    let read = refresh(host).await;
    let packages = state().view.packages.clone();
    // (without the network the copy still says what there is)
    if packages.is_empty() || matches!(ask, Ask::Check) {
        read?;
    }
    let of = |id: &str| packages.iter().find(|p| p.id == id).context("That builder can no longer be downloaded");
    let (id, release) = match ask {
        Ask::Check if state().view.settings.auto => return update(host).await,
        Ask::Check => return Ok(()),
        Ask::Get(id, None) => {
            let release = of(&id)?.newest().context("That builder can no longer be downloaded")?;
            (id, release)
        }
        Ask::Get(id, Some(version)) => {
            let release = of(&id)?.find(&version).context("That version can no longer be downloaded")?;
            (id, release)
        }
        Ask::Hash(hash) => {
            let hash = packages::read_hash(&hash).context("That is no SHA-256: it has 64 digits")?;
            let mut all = packages.iter().flat_map(|p| p.releases.iter().map(move |r| (p.id.clone(), r)));
            all.find(|(_, r)| r.sha256 == hash).context("No version of a builder has this hash")?
        }
    };
    anyhow::ensure!(release.api == kumite_builders::API, "Version {} needs another version of OpenKumite", release.version);
    get(host, &id, release, false).await?;
    // (an older one was chosen to be kept)
    let old = of(&id).is_ok_and(|p| p.newest().is_some_and(|n| n.sha256 != release.sha256));
    set(|s| if old { s.pinned.insert(id) } else { s.pinned.remove(&id) });
    Ok(())
}

/// Add the updates there are, each by itself: one that fails holds back no other.
async fn update(host: &impl Host) -> Result<()> {
    refresh(host).await?;
    let packages = state().view.packages.clone();
    for package in packages {
        // (looked at again each time: the player may have removed or pinned one meanwhile)
        let kept = host.kept().await?;
        let Some((_, sha256)) = kept.iter().find(|k| k.0 == package.id) else { continue };
        if state().view.settings.pinned.contains(&package.id) {
            continue;
        }
        if let Some(release) = package.update(sha256)
            && let Err(e) = get(host, &package.id, release, true).await
        {
            log::warn!("updating the pak builder {}: {e:#}", package.id);
        }
    }
    Ok(())
}

/// Read the index, unless it was a moment ago: the copy first, then what changed since.
async fn refresh(host: &impl Host) -> Result<()> {
    let url = {
        let mut s = state();
        if s.read.is_some_and(|t| t.elapsed() < FRESH) {
            return Ok(());
        }
        s.view.checking = true;
        s.view.settings.index_url().to_string()
    };
    // (the player may have chosen another index meanwhile)
    let show = |new: Vec<Package>| {
        let mut s = state();
        let same = s.view.settings.index_url() == url;
        if same {
            s.view.packages = new;
        }
        same
    };
    let read = async {
        let kept: Option<Copy> = host.copy().await.and_then(|c| serde_json::from_str(&c).ok());
        let mut copy = kept.filter(|c| c.url == url).unwrap_or_default();
        match packages::index(copy.file.as_bytes()) {
            Ok(old) => drop(show(old)),
            Err(_) => copy = Copy::default(),
        }
        if let Some((file, etag)) = host.index(&url, &copy.etag).await? {
            let new = packages::index(&file)?;
            if !show(new) {
                return Ok(false);
            }
            let new = Copy { url: url.clone(), etag, file: String::from_utf8(file)? };
            if (&new.etag, &new.file) != (&copy.etag, &copy.file)
                && let Err(e) = host.keep_copy(&serde_json::to_string(&new)?).await
            {
                log::warn!("the index of the pak builders was not kept: {e:#}");
            }
        }
        anyhow::Ok(true)
    }
    .await;
    let mut s = state();
    s.view.checking = false;
    if read.context("The index of the pak builders could not be read")? {
        s.read = Some(Instant::now());
    }
    Ok(())
}

async fn get(host: &impl Host, id: &str, release: &Release, quiet: bool) -> Result<()> {
    {
        let mut s = state();
        (s.view.getting, s.size) = (Some((id.to_string(), 0.0)), release.size);
    }
    let kept = async {
        let file = host.get(release.address(), release.size, got).await?;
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
                .https_only(state().view.settings.index_url().starts_with("https:"))
                .timeout_connect(Some(Duration::from_secs(20)))
                .timeout_recv_response(Some(Duration::from_secs(30)))
                .timeout_recv_body(Some(Duration::from_secs(900)))
                .tls_config(tls)
                .build();
            Self { root: root.into(), agent: config.into() }
        }
    }

    fn read(url: &str, answer: &mut ureq::http::Response<ureq::Body>, max: u64, got: fn(u64)) -> Result<Vec<u8>> {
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

    impl super::Host for Host {
        async fn get(&self, url: &str, max: u64, got: fn(u64)) -> Result<Vec<u8>> {
            let mut answer = self.agent.get(url).call().with_context(|| url.to_string())?;
            read(url, &mut answer, max, got)
        }

        async fn index(&self, url: &str, etag: &str) -> Result<Option<(Vec<u8>, String)>> {
            let ask = self.agent.get(url);
            let ask = if etag.is_empty() { ask } else { ask.header("If-None-Match", etag) };
            let mut answer = ask.call().with_context(|| url.to_string())?;
            if answer.status() == 304 {
                return Ok(None);
            }
            let etag = answer.headers().get("etag").and_then(|e| e.to_str().ok()).unwrap_or_default().to_string();
            Ok(Some((read(url, &mut answer, packages::MAX_INDEX, |_| {})?, etag)))
        }

        async fn copy(&self) -> Option<String> {
            std::fs::read_to_string(self.root.join("builders/index.json")).ok()
        }

        async fn keep_copy(&self, copy: &str) -> Result<()> {
            let dir = self.root.join("builders");
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join("index.new"), copy)?;
            Ok(std::fs::rename(dir.join("index.new"), dir.join("index.json"))?)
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

        // (the browser keeps the ETag itself)
        async fn index(&self, url: &str, _: &str) -> Result<Option<(Vec<u8>, String)>> {
            Ok(Some((self.get(url, packages::MAX_INDEX, |_| {}).await?, String::new())))
        }

        async fn copy(&self) -> Option<String> {
            page("keptIndex", &[]).await.ok()?.as_string()
        }

        async fn keep_copy(&self, copy: &str) -> Result<()> {
            page("keepIndex", &[copy.into()]).await.map(drop)
        }

        async fn sha256(&self, file: &[u8]) -> Result<String> {
            page("sha256", &[Uint8Array::from(file).into()]).await?.as_string().context("no checksum")
        }

        async fn kept(&self) -> Result<Vec<(String, String)>> {
            Ok(serde_json::from_str(&page("builderSums", &[]).await?.as_string().unwrap_or_default())?)
        }

        async fn keep(&self, id: &str, file: &[u8], _: bool) -> Result<()> {
            let about = kumite_builders::manifest(Cursor::new(file))?;
            crate::gamedata::web::takes_no_other(&about)?;
            let (at, len) = kumite_pak::builder::packed_code(Cursor::new(file))?;
            let games: Vec<&str> = about.games.iter().map(|g| g.id).filter(|id| !crate::save::taken_over(id)).collect();
            let most = kumite_pak::builder::MAX_CODE as f64;
            let args = [id.into(), Uint8Array::from(file).into(), (at as f64).into(), (len as f64).into(), most.into(), serde_json::to_string(&games)?.into(), crate::save::kept_before().into()];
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
        copy: RefCell<Option<String>>,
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
        async fn index(&self, url: &str, etag: &str) -> Result<Option<(Vec<u8>, String)>> {
            let file = self.get(url, packages::MAX_INDEX, |_| {}).await?;
            let now = packages::sha256(&file);
            Ok((etag != now).then_some((file, now)))
        }
        async fn copy(&self) -> Option<String> {
            self.copy.borrow().clone()
        }
        async fn keep_copy(&self, copy: &str) -> Result<()> {
            self.copy.replace(Some(copy.into()));
            Ok(())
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
        let address = |v: &str| format!("https://files.test/{v}");
        let of = |(f, v): (&Vec<u8>, &&str)| serde_json::json!({ "version": v, "api": 1, "sha256": packages::sha256(f), "size": f.len(), "games": ["Demo"], "url": address(v), "web": "https://web.test/x" });
        let releases: Vec<_> = made.iter().zip(versions).map(of).collect();
        f.files.insert(packages::INDEX.into(), serde_json::json!({ "builders": [{ "id": "demos", "repo": "x/y", "releases": releases }] }).to_string().into());
        for (file, v) in made.iter().zip(versions) {
            f.files.insert(address(v), file.clone());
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
        assert_eq!((f.asked.borrow().clone(), here(&f)), (vec![packages::INDEX.to_string()], None));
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
        // no network: said, and the copy of the index still tells what there is
        f.files.clear();
        let mut s = state();
        s.read = None;
        s.view.packages.clear();
        drop(s);
        assert!(said(&f, Ask::Check).contains("could not be read"));
        assert!(!state().working && !state().view.checking && here(&f).is_some());
        assert_eq!(state().view.packages[0].newest().unwrap().version, "0.4.0");
        // another index takes the place of OpenKumite's: its copy too, and nothing of the other is shown
        let other = "https://other.test/index.json";
        assert!(command(Command::SetIndex(other.into())).is_none());
        let asks = std::mem::take(&mut state().asks);
        assert!(run(&f, asks).error.is_some() && state().view.packages.is_empty());
        f.files.insert(other.into(), br#"{"builders":[]}"#.to_vec());
        run(&f, vec![Ask::Check]);
        assert!(f.copy.borrow().as_ref().unwrap().contains(other) && here(&f).is_some());
        command(Command::SetIndex(packages::INDEX.into()));
        assert_eq!(state().view.settings, Settings::default());
        state().asks.clear();
    }
}
