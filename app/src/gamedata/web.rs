//! The Game data screen's host in a browser: the page (web/index.html, `window.okData`) lets the player pick files and
//! keeps the paks in the site's storage; with the pak builders, which its worker (build_worker.js) runs. This
//! reads the page's state each frame (`okData.snapshot()`, JSON), decides, and passes the player's commands on.

use super::{Abilities, Command, JobView, Outcome, PakView, Pending, Slot, Status};
use crate::games::pak::{blob, open_blob, File};
use anyhow::{Context, Result};
use kumite_builders::{Game, Input, InputKind, Manifest, Moved};
use serde::Deserialize;
use std::collections::BTreeMap;
use wasm_bindgen::{JsCast, JsValue};

const CAN: Abilities = Abilities { quit: false, folders: false, copy: true, drop: true };

/// The page's state (`okData.snapshot()`).
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Page {
    loading: bool,
    paks: Vec<Kept>,
    builders: Vec<Kept>,
    /// What a new builder's games saved before they were paks.
    before: Option<Before>,
    /// A pak or a builder just copied in, not yet named.
    new_pak: Option<Kept>,
    adding_pak: bool,
    /// The name of the file or folder chosen, by the input's id.
    chosen: BTreeMap<String, String>,
    picking: bool,
    /// An input's files were just picked: its id.
    picked: Option<String>,
    /// Space this browser has left for the site; none: it does not say.
    free: Option<u64>,
    job: Option<PageJob>,
    dropped: bool,
    hovering: bool,
    message: Option<String>,
    /// The clipboard's text, asked for.
    pasted: Option<String>,
}

#[derive(Deserialize)]
struct Kept {
    #[serde(default)]
    id: String,
    size: u64,
    url: String,
}

#[derive(Deserialize)]
struct PageJob {
    seconds: f64,
    log: Vec<String>,
    written: f64,
    /// How it ended.
    end: Option<End>,
}

#[derive(Deserialize)]
struct End {
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    cancelled: bool,
}

#[derive(Deserialize)]
struct Before {
    #[serde(default)]
    saves: BTreeMap<String, Vec<Moved>>,
    #[serde(default)]
    error: Option<String>,
}

pub struct WebHost {
    page: Page,
    games: Vec<&'static Game>,
    /// The builders the page keeps, with their URL. (what they say stays in memory: the screen names it all over)
    builders: Vec<(&'static Manifest, String, u64)>,
    /// The id of the builder being added, its code asked for the saves of before.
    adding: Option<String>,
    /// The paks the page keeps, each opened once for its manifest: with its URL.
    paks: Vec<(PakView, String)>,
    skip: BTreeMap<String, Vec<String>>,
    /// The input files were last picked for.
    picking: Option<Slot>,
    pending: Option<Pending>,
    /// The game being converted, and about how much that writes.
    running: Option<(&'static Game, u64)>,
    outcome: Option<Outcome>,
}

fn bridge() -> Option<js_sys::Object> {
    let w = web_sys::window()?;
    js_sys::Reflect::get(&w, &"okData".into()).ok()?.dyn_into().ok()
}

/// `okData[name](...args)`; what it gives back.
pub(crate) fn call(name: &str, args: &[JsValue]) -> Option<JsValue> {
    let o = bridge()?;
    let f: js_sys::Function = js_sys::Reflect::get(&o, &name.into()).ok()?.dyn_into().ok()?;
    let a = js_sys::Array::new();
    for v in args {
        a.push(v);
    }
    f.apply(&o, &a).map_err(|e| log::error!("okData.{name}: {e:?}")).ok()
}

fn snapshot() -> Option<Page> {
    let text = call("snapshot", &[])?.as_string()?;
    serde_json::from_str(&text).map_err(|e| log::error!("the page's state: {e}")).ok()
}

/// The page's Game data button pressed since the last ask (`okData.takeOpen()`).
pub fn open_asked() -> bool {
    call("takeOpen", &[]).is_some_and(|v| v.is_truthy())
}

/// The page's settings button pressed since the last ask (`window.__oksettings`).
pub fn settings_asked() -> bool {
    let Some(w) = web_sys::window() else { return false };
    let asked = js_sys::Reflect::get(&w, &"__oksettings".into()).is_ok_and(|v| v.is_truthy());
    if asked {
        let _ = js_sys::Reflect::set(&w, &"__oksettings".into(), &false.into());
    }
    asked
}

/// A menu takes the fingers or not: the on-screen pad rests meanwhile.
pub fn pad_rests(on: bool) {
    if let Some(body) = web_sys::window().and_then(|w| w.document()?.body()) {
        let _ = body.toggle_attribute_with_force("data-menu", on);
    }
}

/// The main game's pak, when the page keeps it.
pub fn main_pak() -> Option<Result<File>> {
    let id = crate::save::main_game()?;
    let pak = snapshot()?.paks.into_iter().find(|p| p.id == id)?;
    Some(open_blob(&pak.url, pak.size))
}

/// [`kumite_builders::takes_no_other`], of the builders and paks the page keeps.
pub(crate) fn takes_no_other(new: &Manifest) -> Result<()> {
    let page = snapshot().context("the page does not answer")?;
    let paks: Vec<String> = page.paks.into_iter().map(|p| p.id).collect();
    let here: Vec<Manifest> = page.builders.iter().filter_map(|k| kumite_builders::manifest(blob(&k.url, k.size)).ok()).collect();
    kumite_builders::takes_no_other(new, &here, &paks)
}

/// Have a builder just copied in say what its games saved before they were paks (`okData.before`), which also shows
/// that its code runs; its id.
fn add_builder(new: &Kept) -> Result<String> {
    let about = kumite_builders::manifest(blob(&new.url, new.size))?;
    takes_no_other(&about)?;
    let code = kumite_pak::builder::code(blob(&new.url, new.size))?;
    let games: Vec<&str> = about.games.iter().map(|g| g.id).filter(|id| !crate::save::taken_over(id)).collect();
    call("askBefore", &[js_sys::Uint8Array::from(&code[..]).into(), serde_json::to_string(&games)?.into(), crate::save::kept_before().into()]);
    Ok(about.id)
}

/// What the page needs to know of an input, as JSON.
fn asked(input: &Input) -> JsValue {
    serde_json::json!({ "id": input.id, "folder": input.kind == InputKind::Folder, "types": input.types }).to_string().into()
}

impl Default for WebHost {
    fn default() -> Self {
        Self::new()
    }
}

impl WebHost {
    pub fn new() -> Self {
        call("active", &[JsValue::TRUE]);
        Self {
            page: Page { loading: true, ..Default::default() },
            games: Vec::new(),
            builders: Vec::new(),
            adding: None,
            paks: Vec::new(),
            skip: BTreeMap::new(),
            picking: None,
            pending: None,
            running: None,
            outcome: None,
        }
    }

    fn input(&self, slot: Slot) -> Option<&'static Input> {
        self.game(slot.game)?.inputs.iter().find(|i| i.id == slot.input)
    }

    fn game(&self, id: &str) -> Option<&'static Game> {
        self.games.iter().copied().find(|g| g.id == id)
    }

    /// What happened on the page since the last frame.
    fn follow(&mut self) {
        if let Some(page) = snapshot() {
            self.page = page;
        }
        // a pak just copied in: kept under its id once it opens
        if let Some(new) = self.page.new_pak.as_ref().filter(|_| self.adding.is_none()) {
            let added = if kumite_pak::builder::is(blob(&new.url, new.size)) {
                add_builder(new).map(|id| self.adding = Some(id))
            } else {
                open_blob(&new.url, new.size).map(|p| drop(call("keepPak", &[p.manifest().id.as_str().into()])))
            };
            if let Err(e) = added {
                call("refusePak", &[format!("It was not added. {e:#}").into()]);
            }
        }
        if let Some(Before { saves, error }) = self.page.before.take() {
            call("takeBefore", &[]);
            match (self.adding.take(), error) {
                (_, Some(e)) => drop(call("refusePak", &[format!("It was not added. {e}").into()])),
                (Some(id), None) => {
                    crate::save::take_over_all(&saves);
                    call("keepPak", &[id.into(), JsValue::TRUE]);
                }
                (None, None) => {}
            }
        }
        let kept = &self.page.builders;
        if kept.len() != self.builders.len() || kept.iter().zip(&self.builders).any(|(k, b)| k.url != b.1) {
            let read = |k: &Kept| {
                let about = kumite_builders::manifest(blob(&k.url, k.size)).map_err(|e| log::warn!("{}: {e:#}", k.id)).ok()?;
                Some((&*Box::leak(Box::new(about)), k.url.clone(), k.size))
            };
            self.builders = kept.iter().filter_map(read).collect();
            self.builders.sort_by_key(|b| &b.0.id);
            self.games = kumite_builders::games(self.builders.iter().map(|b| b.0));
        }
        let kept = &self.page.paks;
        if kept.len() != self.paks.len() || kept.iter().zip(&self.paks).any(|(k, p)| k.url != p.1) {
            self.paks = kept
                .iter()
                .map(|k| {
                    let m = open_blob(&k.url, k.size).map(|p| p.manifest().clone());
                    let (name, version, data) = m.map_or_else(|e| (k.id.clone(), format!("{e:#}"), 0), |m| (m.name, m.version, m.data));
                    (PakView { id: k.id.clone(), name, version, data, size: k.size }, k.url.clone())
                })
                .collect();
            self.paks.sort_by(|a, b| a.0.name.cmp(&b.0.name));
        }
        if self.page.pasted.is_some() {
            call("takePasted", &[]);
        }
        if let Some(input) = self.page.picked.take() {
            call("takePicked", &[]);
            // a game of one input is converted now
            if let Some(game) = self.picking.filter(|s| s.input == input).and_then(|s| self.game(s.game)).filter(|g| g.inputs.len() == 1) {
                self.convert(game, false);
            }
        }
        if let Some(PageJob { end: Some(end), log, .. }) = self.page.job.take_if(|j| j.end.is_some()) {
            call("takeJob", &[]);
            if let Some((game, _)) = self.running.take() {
                let result = end.error.map_or(Ok(()), |why| Err((end.cancelled, why)));
                if result.is_ok() && self.main().is_none() {
                    crate::save::set_main_game(game.id);
                }
                self.outcome = Some(super::outcome(game, result, log));
            }
        }
    }

    /// The page's state, as the screen shows it.
    pub fn status(&mut self) -> Status {
        self.follow();
        let p = &self.page;
        Status {
            games: self.games.clone(),
            chosen: p.chosen.clone(),
            skip: self.skip.clone(),
            main: crate::save::main_game(),
            loading: p.loading,
            job: p.job.as_ref().zip(self.running).map(|(j, (game, expected))| JobView {
                game,
                seconds: j.seconds,
                log: j.log.clone(),
                fraction: (j.written / expected.max(1) as f64) as f32,
                cancelling: false,
            }),
            outcome: self.outcome.clone(),
            pending: self.pending.clone(),
            picking: self.picking.filter(|_| p.picking),
            dropped: p.dropped,
            hovering: p.hovering,
            paks: self.paks.iter().map(|p| p.0.clone()).collect(),
            builders: self.builders.iter().map(|b| super::builder_view(b.0, b.2)).collect(),
            adding_pak: p.adding_pak,
            message: p.message.clone(),
            store: crate::packages::view(),
            pasted: p.pasted.clone(),
            can: CAN,
            ..Default::default()
        }
    }

    /// Make the game's pak of the copies chosen; first a question when the space looks short (`anyway`: asked already).
    fn convert(&mut self, game: &'static Game, anyway: bool) {
        if self.busy() {
            return;
        }
        let none = Vec::new();
        let chosen = || game.inputs.iter().filter_map(|i| Some((i, self.page.chosen.get(i.id)?, self.skip.get(i.id).unwrap_or(&none))));
        let expected: u64 = chosen().map(|(i, _, skip)| i.written(skip)).sum();
        // (twice: the work files keep their space until the pak is whole)
        let needed = chosen().map(|(i, name, skip)| i.room(name, skip)).sum::<u64>() + expected;
        if let Some(free) = self.page.free.filter(|free| !anyway && *free < needed) {
            self.pending = Some(Pending { game, needed, free });
            return;
        }
        let inputs: BTreeMap<_, _> = chosen().map(|(i, _, skip)| (i.id, skip)).collect();
        let job = serde_json::json!({ "game": game.id, "inputs": inputs });
        self.start(game, &job, expected);
    }

    /// Give the game's pak its builder's logic.
    fn update(&mut self, game: &'static Game) {
        let Some(size) = self.page.paks.iter().find(|p| p.id == game.id).map(|p| p.size) else { return };
        if self.busy() {
            return;
        }
        // (the old one stays until the new one is whole)
        match self.page.free.filter(|free| *free < size) {
            Some(free) => drop(call("say", &[format!("The update needs {:.1} GB free, and {:.1} GB is.", size as f64 / 1e9, free as f64 / 1e9).into()])),
            None => self.start(game, &serde_json::json!({ "game": game.id, "update": true }), size),
        }
    }

    fn start(&mut self, game: &'static Game, job: &serde_json::Value, expected: u64) {
        self.outcome = None;
        let builder = self.builders.iter().find(|b| b.0.games.iter().any(|g| g.id == game.id));
        match builder.context("its builder is gone").and_then(|b| kumite_pak::builder::code(blob(&b.1, b.2))) {
            Ok(code) => {
                self.running = Some((game, expected));
                call("convert", &[job.to_string().into(), js_sys::Uint8Array::from(&code[..]).into()]);
            }
            Err(e) => drop(call("say", &[format!("{e:#}").into()])),
        }
    }

    /// The game Play starts: the player's choice while its pak is here, else none.
    pub fn main(&self) -> Option<String> {
        crate::save::main_game().filter(|id| self.page.paks.iter().any(|p| p.id == *id))
    }

    pub fn open_pak(&self, id: &str) -> Result<File> {
        let (view, url) = self.paks.iter().find(|p| p.0.id == id).context("That pak is gone")?;
        open_blob(url, view.size)
    }

    pub fn busy(&self) -> bool {
        self.running.is_some() || self.page.loading
    }

    pub fn cancel(&mut self) {
        call("cancel", &[]);
    }

    /// Does the screen's command; those of the screen's host (playing, the settings) back.
    pub fn command(&mut self, c: Command) -> Option<Command> {
        call("say", &[JsValue::NULL]);
        match crate::packages::command(c)? {
            Command::Paste => drop(call("paste", &[])),
            Command::Pick { slot, .. } => {
                if let Some(input) = self.input(slot) {
                    self.picking = Some(slot);
                    call("pick", &[asked(input)]);
                }
            }
            Command::Drop(Some(slot), _) => {
                if let Some(input) = self.input(slot) {
                    self.picking = Some(slot);
                    call("dropFor", &[asked(input)]);
                }
            }
            Command::Drop(None, _) => {
                call("say", &["Drop it on the game it is for.".into()]);
            }
            Command::Forget(input) if !self.busy() => drop(call("forget", &[input.into()])),
            Command::Skip(input, parts) => drop(self.skip.insert(input.into(), parts)),
            Command::Convert(id) => {
                if let Some(game) = self.game(id) {
                    self.convert(game, false);
                }
            }
            Command::Update(id) => {
                if let Some(game) = self.game(id) {
                    self.update(game);
                }
            }
            Command::ConvertAnyway => {
                if let Some(p) = self.pending.take() {
                    self.convert(p.game, true);
                }
            }
            Command::DropPending => self.pending = None,
            Command::Cancel => self.cancel(),
            Command::Seen => self.outcome = None,
            Command::Copy(text) => drop(call("copy", &[text.into()])),
            Command::MainGame(id) => crate::save::set_main_game(&id),
            Command::PickPak if !self.busy() => drop(call("pickPak", &[])),
            Command::RemovePak(id) if !self.busy() => drop(call("removePak", &[id.into()])),
            Command::RemoveBuilder(id) if !self.busy() => drop(call("removeBuilder", &[id.into()])),
            other => return Some(other),
        }
        None
    }

    /// The page as it is while the game plays (its pad, its hints).
    pub fn leave(&self) {
        call("active", &[JsValue::FALSE]);
    }
}
