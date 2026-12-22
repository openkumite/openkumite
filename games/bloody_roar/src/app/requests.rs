//! Serving a step's requests: match loads, music, fetched files, preferences, the card store.
//!
//! What a step asks the app for (`request`): the match load (`start_load`), music (`load_music`), fetched files,
//! the preferences (`apply_prefs`), EXIT GAME, the replay list, the NETWORK menu; the card store
//! (`store_card`).

use super::{App, UserEvent};
use crate::assets::roster;
use crate::fight::fight_data;
use crate::formats;
use crate::frontend::{options, LoadSpec};
use crate::present::fight_scene;
use crate::session::{FrameInput, Request};
use std::sync::Arc;

impl App {
    /// A step's request.
    pub(super) fn request(&mut self, r: Request) {
        match r {
            Request::Load(spec) => {
                self.load_req = Some(LoadSpec::Match(spec));
                self.load_wait = 0;
                self.load_seq = self.load_seq.wrapping_add(1);
                self.store.fight = None;
            }
            // the team battle (engine addition): loaded as a match is, after its loading screen has been drawn
            Request::LoadTeam(spec) => {
                self.load_req = Some(LoadSpec::Team(spec));
                self.load_wait = 0;
                self.load_seq = self.load_seq.wrapping_add(1);
                self.store.fight = None;
            }
            Request::Fight => {
                if let (Some(data), true) = (&self.store.fight, self.state.fight.is_some() || self.state.team.is_some()) {
                    self.view = Some(fight_scene::FightView::new(&mut self.renderer, data, &mut self.audio));
                }
            }
            Request::TeamOver { .. } => {
                self.view = None;
                self.store.fight = None;
            }
            Request::FightOver { backdrop, .. } => {
                let (view, data) = (self.view.take(), self.store.fight.take());
                if backdrop {
                    self.backdrop_view = view;
                    self.store.backdrop = data;
                }
            }
            Request::Music(None) => {}
            Request::Music(Some(_)) if self.replay_silent() => {}
            Request::Music(Some((track, looped))) => self.load_music(track, looped, 0.0),
            Request::Fetch(names) => {
                let assets = self.assets.clone();
                for n in &names {
                    self.store.files.remove(n);
                }
                self.fetch_seq = self.fetch_seq.wrapping_add(1);
                let (events, epoch, seq) = (self.events.clone(), self.restore_gen, self.fetch_seq);
                let fut = async move {
                    let mut files = Vec::new();
                    for n in names {
                        // a movie's music: its `.xa` first; an imported ending's from that install (`Assets::route`)
                        let Some((a, rel)) = assets.route(&n) else {
                            log::warn!("fetch {n}: no data of the imported game");
                            continue;
                        };
                        match a.load_music(rel).await {
                            Ok(b) => files.push((n, b)),
                            Err(e) => log::warn!("fetch {n}: {e}"),
                        }
                    }
                    events.send(UserEvent::Fetched(files, epoch, seq));
                };
                pollster::block_on(fut);
            }
            // a playback's preferences are the file's (the logic's) and the player's own (the window's); netplay's
            // the session's (both sides), the window keeps this player's
            Request::Prefs(_) if self.player.is_some() => {}
            Request::Prefs(p) if self.net.is_some() => {
                if let Some(n) = &mut self.net {
                    n.set_prefs(p);
                }
            }
            Request::Prefs(p) => self.apply_prefs(p),
            // a playback's EXIT GAME does not quit, nor its REPLAY open the list (the file's inputs go on)
            Request::Exit | Request::Replays | Request::Network if self.player.is_some() => {}
            Request::Exit => self.exit_req = true,
            // netplay: the list is this side's alone (the session would wait for it on one side only)
            Request::Replays if self.net.is_some() => self.toast = Some(("the replay list is off in netplay".into(), 180)),
            Request::Replays => {
                let held = [self.keys, self.keys2];
                self.open_list(held);
            }
            // a netplay session of the NETWORK menu ends (both sides step the same press)
            Request::Network if self.net.is_some() => self.net_leave_request(),
            Request::Network => {
                let held = [self.keys, self.keys2];
                self.open_net_menu(held);
            }
            // CHANGE GAME DATA (v9): not in a playback (the file's inputs go on) nor in netplay (the other side's
            // session would wait)
            Request::ChangeData if self.player.is_some() => {}
            Request::ChangeData if self.net.is_some() => self.toast = Some(("CHANGE GAME DATA is off in netplay".into(), 180)),
            // the engine's Game data screen is where a pak leaves to
            Request::ChangeData => self.exit_req = true,
        }
    }

    /// XA track `track` loaded and played from `secs` in (`UserEvent::Music`).
    pub(super) fn load_music(&mut self, track: u8, looped: bool, secs: f64) {
        let assets = self.assets.clone();
        let events = self.events.clone();
        let epoch = self.restore_gen;
        let fut = async move {
            let path = formats::music::track_file(track);
            match assets.load_music(&path).await.ok().and_then(formats::music::decode) {
                Some(m) => {
                    events.send(UserEvent::Music { m: Arc::new(m), looped, secs, epoch });
                }
                None => log::warn!("music track {track:#x} ({path}) not found"),
            }
        };
        pollster::block_on(fut);
    }

    /// New preferences (GRAPHICS, F5, Alt+Enter, the ` key): saved and applied to the window, the renderer, the
    /// performance overlay and the front end's copy (engine addition).
    pub(super) fn apply_prefs(&mut self, p: options::Prefs) {
        let old = std::mem::replace(&mut self.prefs, p);
        if old == p {
            return;
        }
        // never while a replay plays (6a review) nor in netplay: the next change outside them saves them
        if self.saves() {
            super::saves::store_prefs(p.to_stored());
        }
        self.present_prefs();
        // the front end's copy: through the next step (`session::Assets::prefs`)
    }

    /// The preferences as the renderer uses them; the window, its size and its pace are the engine's settings.
    pub(super) fn present_prefs(&mut self) {
        self.renderer.set_fit(self.prefs.aspect.fit());
        self.renderer.render_scale = self.prefs.render_scale();
        self.renderer.hud_scale = self.prefs.hud_scale();
    }

    /// The memory card written by the step: its file to the disk / localStorage; the result goes into the next
    /// step's input (`FrameInput::CARD_STORED` / `CARD_FAILED`).
    pub(super) fn store_card(&mut self) {
        if self.card_held() {
            return;
        }
        let Some(file) = self.state.front.as_ref().and_then(|f| f.save.memory_card.file()) else { return };
        let ok = super::saves::store_card(file);
        self.flags |= FrameInput::CARD_STORED | if ok { 0 } else { FrameInput::CARD_FAILED };
    }

    pub(super) fn start_load(&mut self) {
        let Some(load) = self.load_req.take() else { return };
        let assets = self.assets.clone();
        let arcade_bgm = self.state.front.as_ref().is_some_and(|f| f.arcade_bgm());
        let (events, epoch, seq, sim_version) = (self.events.clone(), self.restore_gen, self.load_seq, self.state.sim_version);
        let fut = async move {
            let loaded = match load {
                LoadSpec::Match(spec) => {
                    let chr = spec.chr.map(roster::code);
                    fight_data::load_match(&assets, chr, spec.costume, fight_data::stage_code(spec.stage), arcade_bgm, sim_version).await
                }
                LoadSpec::Team(spec) => {
                    let chr = spec.chr.map(roster::code);
                    fight_data::load_team(&assets, chr, spec.costume, fight_data::stage_code(spec.stage), sim_version).await
                }
            };
            let ev = match loaded {
                Ok(l) => UserEvent::Loaded(Box::new(l), epoch, seq),
                Err(e) => UserEvent::Failed(e),
            };
            events.send(ev);
        };
        pollster::block_on(fut);
    }
}
