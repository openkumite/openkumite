//! The Game data screen's host in a browser: the page (web/index.html, `window.okData`) picks the files, keeps them,
//! runs the converter (convert_worker.js: kumite_convert_web, into the site's storage) and keeps its log; this reads
//! its state each frame (`okData.snapshot()`, JSON) and passes the player's commands on. Playing after anything
//! changed starts the page again (it loads the game data the browser keeps as it starts).

use super::progress::Kind;
use super::{Abilities, Command, JobView, Outcome, PakView, PartView, Pending, Status};
use crate::games::pak::open_blob;
use kumite_catalog::{Game, Inventory, PackState, Part};
use serde_json::Value;
use wasm_bindgen::{JsCast, JsValue};

/// Browser support for copying logs, dropping files and importing a converted folder.
const CAN: Abilities = Abilities { quit: false, folders: false, copy: true, drop: true, import: Some("USE A CONVERTED FOLDER") };

pub struct WebHost {
    last: Value,
    inventory: Inventory,
    /// The paks the page keeps, each opened once for its manifest: with its URL.
    paks: Vec<(PakView, String)>,
}

fn bridge() -> Option<js_sys::Object> {
    let w = web_sys::window()?;
    js_sys::Reflect::get(&w, &"okData".into()).ok()?.dyn_into().ok()
}

/// `okData[name](...args)`; what it gives back.
fn call(name: &str, args: &[JsValue]) -> Option<JsValue> {
    let o = bridge()?;
    let f: js_sys::Function = js_sys::Reflect::get(&o, &name.into()).ok()?.dyn_into().ok()?;
    let a = js_sys::Array::new();
    for v in args {
        a.push(v);
    }
    f.apply(&o, &a).map_err(|e| log::error!("okData.{name}: {e:?}")).ok()
}

fn kind_of(v: &Value) -> Kind {
    match v["kind"].as_str().unwrap_or_default() {
        "convert" => Kind::Convert(Part::from_kind(v["part"].as_str().unwrap_or_default()).unwrap_or(Part::T3)),
        "remove" => Kind::Remove,
        _ => Kind::Install,
    }
}

fn lines(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|l| l.as_str().map(str::to_string)).collect()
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

/// Whether the page started without game data (`window.okNoData`): the Game data screen first.
pub fn no_data() -> bool {
    web_sys::window().and_then(|w| js_sys::Reflect::get(&w, &"okNoData".into()).ok()).is_some_and(|v| v.is_truthy())
}

impl Default for WebHost {
    fn default() -> Self {
        Self::new()
    }
}

impl WebHost {
    pub fn new() -> Self {
        call("active", &[JsValue::TRUE]);
        Self { last: Value::Null, inventory: Inventory::default(), paks: Vec::new() }
    }

    /// The page's state, as the screen shows it.
    pub fn status(&mut self) -> Status {
        if let Some(s) = call("snapshot", &[]).and_then(|v| v.as_string())
            && let Ok(v) = serde_json::from_str::<Value>(&s)
        {
            self.last = v;
        }
        let v = &self.last;
        if v.is_null() {
            return Status { loading: true, can: CAN, ..Default::default() };
        }
        // a pak just copied in: kept under its id once it opens
        if let (Some(url), Some(size)) = (v["newPak"]["url"].as_str(), v["newPak"]["size"].as_u64()) {
            match open_blob(url, size) {
                Ok(p) => call("keepPak", &[p.manifest().id.as_str().into()]),
                Err(e) => call("refusePak", &[format!("The pak was not added. {e:#}").into()]),
            };
        }
        let kept = v["paks"].as_array().map(Vec::as_slice).unwrap_or_default();
        if kept.len() != self.paks.len() || kept.iter().zip(&self.paks).any(|(k, p)| k["url"] != p.1.as_str()) {
            self.paks = kept
                .iter()
                .map(|k| {
                    let (id, url, size) = (k["id"].as_str().unwrap_or_default(), k["url"].as_str().unwrap_or_default(), k["size"].as_u64().unwrap_or(0));
                    let m = open_blob(url, size).map(|p| p.manifest().clone());
                    let (name, version) = m.map_or_else(|e| (id.to_owned(), format!("{e:#}")), |m| (m.name, m.version));
                    (PakView { id: id.into(), name, version, size }, url.to_owned())
                })
                .collect();
        }
        self.inventory.installed = v["installed"].as_bool().unwrap_or(false);
        self.inventory.ttt_installed = v["ttt_installed"].as_bool().unwrap_or(false);
        let parts = Part::ALL.map(|p| {
            let x = &v["parts"][p.kind()];
            let state = if x["incomplete"] == true {
                PackState::Incomplete
            } else if x["converted"] == true {
                PackState::Available
            } else {
                PackState::Missing
            };
            self.inventory.set(p, state);
            PartView {
                size: x["size"].as_u64().unwrap_or(0),
                note: super::missing_note(&x["manifest"]),
                outdated: x["outdated"].as_bool().unwrap_or(false),
                skipped: super::skipped(&x["manifest"]),
                skip: x["skip"].as_array().map(|l| l.iter().filter_map(|s| s.as_str().map(str::to_string)).collect()),
            }
        });
        let job = v["job"].as_object().map(|_| {
            let j = &v["job"];
            JobView {
                kind: kind_of(j),
                seconds: j["seconds"].as_f64().unwrap_or(0.0),
                log: lines(&j["log"]),
                cancellable: j["kind"] != "remove",
                cancelling: j["cancelling"].as_bool().unwrap_or(false),
            }
        });
        let outcome = v["outcome"].as_object().map(|_| {
            let o = &v["outcome"];
            Outcome {
                kind: kind_of(o),
                ok: o["ok"].as_bool().unwrap_or(false),
                cancelled: o["cancelled"].as_bool().unwrap_or(false),
                message: o["message"].as_str().unwrap_or_default().to_string(),
                log: lines(&o["log"]),
            }
        });
        let pending = v["pending"].as_object().map(|_| {
            let p = &v["pending"];
            Pending {
                part: Part::from_kind(p["part"].as_str().unwrap_or_default()).unwrap_or(Part::T3),
                image: p["image"].as_str().unwrap_or_default().to_string(),
                needed: p["needed"].as_u64().unwrap_or(0),
                free: p["free"].as_u64().unwrap_or(0),
            }
        });
        Status {
            parts,
            inventory: self.inventory,
            main: Game::saved(v["main"].as_str()).part(),
            loading: v["loading"].as_bool().unwrap_or(false),
            job,
            outcome,
            pending,
            picking: v["picking"].as_str().and_then(Part::from_kind),
            copy: None,
            dropped: v["dropped"].as_bool().unwrap_or(false),
            hovering: v["hovering"].as_bool().unwrap_or(false),
            paks: self.paks.iter().map(|p| p.0.clone()).collect(),
            adding_pak: v["addingPak"].as_bool().unwrap_or(false),
            message: v["message"].as_str().map(str::to_string),
            can: CAN,
        }
    }

    pub fn open_pak(&self, id: &str) -> anyhow::Result<crate::games::pak::File> {
        let (view, url) = self.paks.iter().find(|p| p.0.id == id).ok_or_else(|| anyhow::anyhow!("That pak is gone"))?;
        open_blob(url, view.size)
    }

    pub fn busy(&self) -> bool {
        self.last["job"].is_object() || self.last["loading"] == true
    }

    pub fn playable(&self) -> bool {
        !self.last.is_null() && self.inventory.resolve(Game::saved(self.last["main"].as_str())).playable()
    }

    /// Play starts the page again (the game data changed here, or there was none as it started).
    pub fn play_reloads(&self) -> bool {
        no_data() || self.last["changed"].as_bool().unwrap_or(false)
    }

    pub fn cancel(&mut self) {
        call("cancel", &[]);
    }

    /// Does the screen's command; Play and Quit back (the screen's host's).
    pub fn command(&mut self, c: Command) -> Option<Command> {
        let part = |p: Part| JsValue::from_str(p.kind());
        match c {
            Command::Pick(p) => drop(call("pick", &[part(p)])),
            Command::Drop(p, _) => drop(call("dropFor", &[part(p)])),
            Command::ConvertAnyway => drop(call("convertAnyway", &[])),
            Command::DropPending => drop(call("dropPending", &[])),
            Command::Remove(p) => drop(call("remove", &[part(p)])),
            Command::Skip(p, skip) => drop(call("skip", &[part(p), JsValue::from_str(&serde_json::to_string(&skip).unwrap_or_default())])),
            Command::Strip(p, what) => drop(call("strip", &[part(p), JsValue::from_str(&what)])),
            Command::Cancel => self.cancel(),
            Command::Seen => drop(call("seen", &[])),
            Command::Import => drop(call("importFolder", &[])),
            Command::Copy(text) => drop(call("copy", &[JsValue::from_str(&text)])),
            // (the page starts again on the other game's data: index.html's `stored`)
            Command::MainGame(p) if !self.busy() => {
                crate::save::set_main_game(p.kind());
                // Stay on the requested disc's setup page. Play reloads with the new mounts after conversion.
                if Game::from_part(p).is_some_and(|game| self.inventory.resolve(game).playable()) {
                    Self::reload();
                }
            }
            Command::PickPak => drop(call("pickPak", &[])),
            Command::RemovePak(id) => drop(call("removePak", &[id.as_str().into()])),
            other => return Some(other),
        }
        None
    }

    /// The page as it is while the game plays (its pad, its hints).
    pub fn leave(&self) {
        call("active", &[JsValue::FALSE]);
    }

    /// The page started again on the game data it keeps.
    pub fn reload() {
        if let Some(w) = web_sys::window() {
            let _ = w.location().reload();
        }
    }
}
