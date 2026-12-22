//! Debug tools: an egui overlay (performance, fighter/camera state, hit log), testing controls (pause,
//! frame step, slow motion, reset, infinite health, P2 dummy modes, input recording/replay, move browser,
//! character/stage reload, free camera) and debug line drawing (hit volumes, attack paths, skeleton,
//! camera samples).
//!
//! The tools are on with `--debug` (F12 screenshot and M mute work without it). Hotkeys:
//! F1 panel, F2 pause, F3 step one frame, F4 hit volumes, F5 reset round, F6 record P1, F7 P2 mode,
//! F8 pause + free camera (left drag orbits, right drag pans, wheel zooms), F9 god mode (P1 / both / off),
//! F11 save the session demo, F12 screenshot, - / = speed; hold R to rewind (tap while paused: one frame back),
//! 1 K.O. P2 (win the round), 2 K.O. P1, 3 win the match, [ / ] arcade stage back / forward, 5 save state,
//! 6 load state.

use crate::gpu::LineVertex;
use glam::{Mat4, Vec3};
use kumite_game::tekken;
use kumite_game::tekken::{Game, UNITS};
use kumite_sim::data::Bank;
use kumite_sim::input::Pad;
use kumite_sim::Current;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// What player 2 does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum P2Mode {
    /// Stands still.
    Idle,
    /// Copies P1's pad, mirrored, so it does the same moves.
    Mirror,
    /// Plays the last P1 recording in a loop (practice-mode dummy).
    Replay,
    /// Holds back: standing guard against highs and mids.
    GuardStand,
    /// Holds down-back: crouching guard against lows (highs whiff over it).
    GuardCrouch,
}

impl P2Mode {
    fn next(self) -> Self {
        match self {
            P2Mode::Idle => P2Mode::Mirror,
            P2Mode::Mirror => P2Mode::Replay,
            P2Mode::Replay => P2Mode::GuardStand,
            P2Mode::GuardStand => P2Mode::GuardCrouch,
            P2Mode::GuardCrouch => P2Mode::Idle,
        }
    }
}

/// Orbit camera around the fighters' midpoint (metres, radians).
#[derive(Clone, Copy, Debug)]
pub struct FreeCam {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    /// Pan of the orbit centre from the fighters' midpoint (metres).
    pub pan: Vec3,
}

/// What the debug hotkeys and panel do to a match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cheat {
    /// K.O. this player (the other wins the round).
    Ko(usize),
    /// P1 wins the match: its wins are set one short of the target, then P2 is K.O.'d.
    WinMatch,
    /// Arcade from this ladder stage (0..9).
    ArcadeStage(usize),
    /// Health cheat: 0 off, 1 god mode (P1), 2 both fighters.
    Health(u8),
}

/// Something the panel asked for; the app applies it after the UI pass.
#[derive(Clone, Debug)]
pub enum Action {
    ResetRound,
    StepFrames(u32),
    PlayMove {
        player: usize,
        to: Current,
    },
    /// Human (neutral guard) or CPU-style guard for a player (+0xCA).
    SetGuardInput {
        player: usize,
        on: bool,
    },
    Reload {
        models: [usize; 2],
        stage: usize,
    },
    SaveRecording,
    Cheat(Cheat),
    SaveState,
    LoadState,
}

/// Debug settings and measurements.
pub struct Debug {
    /// `--debug`: the hotkeys and the panel are on.
    pub enabled: bool,
    pub show_ui: bool,
    pub paused: bool,
    /// Frames still to run while paused (frame step).
    pub step_frames: u32,
    /// Simulation speed (1 = 60 steps per second).
    pub speed: f32,
    pub infinite_health: bool,
    /// P1 cannot lose health.
    pub god_mode: bool,
    /// R is held: the fight runs backwards through the rewind buffer.
    pub rewinding: bool,
    /// Shown in the panel: rewind frames kept, the demo state, the arcade stage to jump to (1..10).
    pub history_len: usize,
    pick_level: usize,
    pub draw_hurt: bool,
    pub draw_push: bool,
    pub draw_attack: bool,
    pub draw_skeleton: bool,
    pub draw_samples: bool,
    /// The fighters' shadows not drawn (`--shot` with `--no-shadows`: the shadow test's reference picture).
    pub no_shadows: bool,
    pub p2_mode: P2Mode,
    pub free_cam: Option<FreeCam>,
    /// P1 pads being recorded.
    pub recording: Option<Vec<Pad>>,
    /// Last finished recording (P2 replays it).
    pub record: Vec<Pad>,
    replay_pos: usize,
    /// Move browser selection per player: (common bank?, index).
    browse: [(bool, usize); 2],
    /// Character/stage picker selection.
    pick_models: [usize; 2],
    pick_stage: usize,
    pub actions: Vec<Action>,
    // ---- measurements
    pub hit_log: VecDeque<(u64, kumite_sim::HitEvent)>,
    /// The status message and when it was first drawn (its seconds count from there, not from a slow start).
    pub message: Option<(String, std::cell::Cell<Option<Instant>>)>,
}

impl Debug {
    pub fn new(enabled: bool, models: [usize; 2], stage: usize) -> Self {
        Self {
            enabled,
            show_ui: enabled,
            paused: false,
            step_frames: 0,
            speed: 1.0,
            infinite_health: false,
            god_mode: false,
            rewinding: false,
            history_len: 0,
            pick_level: 1,
            draw_hurt: false,
            draw_push: false,
            draw_attack: false,
            draw_skeleton: false,
            draw_samples: false,
            no_shadows: false,
            p2_mode: P2Mode::Idle,
            free_cam: None,
            recording: None,
            record: Vec::new(),
            replay_pos: 0,
            browse: [(false, 0); 2],
            pick_models: models,
            pick_stage: stage,
            actions: Vec::new(),
            hit_log: VecDeque::new(),
            message: None,
        }
    }

    pub fn say(&mut self, text: impl Into<String>) {
        let text = text.into();
        log::info!("{text}");
        self.message = Some((text, Default::default()));
    }

    /// Simulation steps to run for `elapsed` wall time, given pause/step/speed (returns the steps; keeps the
    /// fractional remainder in `lag`).
    pub fn steps_for(&mut self, lag: &mut Duration, elapsed: Duration, step: Duration) -> u32 {
        if self.paused {
            *lag = Duration::ZERO;
            let n = self.step_frames;
            self.step_frames = 0;
            return n;
        }
        *lag = (*lag + elapsed.mul_f32(self.speed)).min(step * 10); // don't spiral after a stall
        let mut n = 0;
        while *lag >= step {
            *lag -= step;
            n += 1;
        }
        n
    }

    /// Both pads for this step: P1 from the keyboard/script, P2 from the dummy mode; records P1.
    pub fn pads(&mut self, p1: Pad, p2_script: Option<Pad>) -> [Pad; 2] {
        if let Some(rec) = &mut self.recording {
            rec.push(p1);
        }
        let mirrored = |p: Pad| Pad { left: p.right, right: p.left, ..p };
        let p2 = match (p2_script, self.p2_mode) {
            (Some(p), _) => p,
            (None, P2Mode::Idle) => Pad::default(),
            (None, P2Mode::Mirror) => mirrored(p1),
            (None, P2Mode::Replay) if self.record.is_empty() => Pad::default(),
            (None, P2Mode::Replay) => {
                let p = self.record[self.replay_pos % self.record.len()];
                self.replay_pos = (self.replay_pos + 1) % self.record.len();
                mirrored(p)
            }
            // P2 starts on the right: back is right on the pad
            (None, P2Mode::GuardStand) => Pad { right: true, ..Pad::default() },
            (None, P2Mode::GuardCrouch) => Pad { right: true, down: true, ..Pad::default() },
        };
        [p1, p2]
    }

    /// After a step: infinite health, hit log.
    pub fn after_step(&mut self, game: &mut Game) {
        let f = &mut game.fight;
        for h in &f.hits {
            self.hit_log.push_front((f.frame, h.clone()));
        }
        self.hit_log.truncate(14);
        for (i, fighter) in f.fighters.iter_mut().enumerate() {
            if self.infinite_health || (i == 0 && self.god_mode) {
                fighter.health = fighter.max_health;
            }
        }
    }

    pub fn toggle_recording(&mut self) {
        match self.recording.take() {
            Some(rec) => {
                let n = rec.len();
                self.record = rec;
                self.replay_pos = 0;
                self.say(format!("recorded {n} frames: {}", short(&tekken::format_script(&self.record), 120)));
            }
            None => {
                self.recording = Some(Vec::new());
                self.say("recording P1 (F6 to stop)");
            }
        }
    }

    pub fn toggle_hit_volumes(&mut self) {
        let on = !(self.draw_hurt || self.draw_attack);
        self.draw_hurt = on;
        self.draw_push = on;
        self.draw_attack = on;
        self.draw_samples = on;
    }

    pub fn cycle_p2(&mut self) {
        self.p2_mode = self.p2_mode.next();
        self.replay_pos = 0;
        self.say(format!("P2: {:?}", self.p2_mode));
    }

    /// `from`: direction from the fighters towards the current camera, so the orbit starts where the fight
    /// camera is.
    pub fn toggle_free_cam(&mut self, from: Option<Vec3>) {
        self.free_cam = match self.free_cam {
            Some(_) => None,
            None => {
                let yaw = from.map_or(0.0, |d| d.x.atan2(d.z));
                Some(FreeCam { yaw, pitch: 0.25, distance: 6.0, pan: Vec3::ZERO })
            }
        };
        self.say(if self.free_cam.is_some() { "free camera: left drag orbits, right drag pans, wheel zooms (F8 back)" } else { "fight camera" });
    }

    // ------------------------------------------------------------------ debug lines

    /// Lines for the enabled overlays (metres, y up).
    pub fn lines(&self, game: &Game) -> Vec<LineVertex> {
        let mut out = Vec::new();
        let mut line = |a: Vec3, b: Vec3, c: [f32; 4]| {
            out.push(LineVertex { pos: a.to_array(), color: c });
            out.push(LineVertex { pos: b.to_array(), color: c });
        };
        let ring = |line: &mut dyn FnMut(Vec3, Vec3, [f32; 4]), centre: Vec3, r: f32, c: [f32; 4]| {
            const N: usize = 16;
            // a horizontal and a vertical ring: enough to read the volume without hiding the model
            for axis in [0, 2] {
                for k in 0..N {
                    let p = |k: usize| {
                        let t = k as f32 / N as f32 * std::f32::consts::TAU;
                        let (s, co) = (t.sin() * r, t.cos() * r);
                        centre
                            + match axis {
                                0 => Vec3::new(co, s, 0.0),
                                1 => Vec3::new(0.0, co, s),
                                _ => Vec3::new(co, 0.0, s),
                            }
                    };
                    line(p(k), p(k + 1), c);
                }
            }
        };
        let volumes = game.spheres();
        for (i, v) in volumes.iter().enumerate() {
            let flash = game.fight.fighters[i].hit_flash > 0;
            let guarding = game.fight.fighters[i].posture(&game.fight.data) & kumite_sim::posture::GUARDS != 0;
            if self.draw_hurt {
                // white: just hit; green: guarding; red: open
                let c = if flash {
                    [1.0, 1.0, 1.0, 1.0]
                } else if guarding {
                    [0.3, 1.0, 0.4, 0.9]
                } else {
                    [1.0, 0.25, 0.25, 0.9]
                };
                for s in &v.hurt {
                    ring(&mut line, s.centre / UNITS, s.radius / UNITS, c);
                }
            }
            if self.draw_push {
                for s in &v.push {
                    ring(&mut line, s.centre / UNITS, s.radius / UNITS, [0.3, 0.6, 1.0, 0.8]);
                }
            }
        }
        let gd = game.fight.data.clone();
        for (i, f) in game.fight.fighters.iter().enumerate() {
            if self.draw_attack {
                for (a, b) in f.attack_segments(&gd) {
                    let (a, b) = (a / UNITS, b / UNITS);
                    line(a, b, [1.0, 0.9, 0.1, 1.0]);
                    // thicken a little
                    for d in [Vec3::X, Vec3::Y, Vec3::Z] {
                        line(a + d * 0.01, b + d * 0.01, [1.0, 0.9, 0.1, 1.0]);
                    }
                }
            }
            if self.draw_samples || self.draw_attack {
                // logical position, facing arrow
                let p = f.position / UNITS;
                let dir = Vec3::new(f.yaw.sin(), 0.0, f.yaw.cos());
                let c = if i == 0 { [0.2, 1.0, 1.0, 1.0] } else { [1.0, 0.4, 1.0, 1.0] };
                line(p + Vec3::Y * 0.01, p + dir * 0.5 + Vec3::Y * 0.01, c);
                line(p - Vec3::X * 0.1, p + Vec3::X * 0.1, c);
                line(p - Vec3::Z * 0.1, p + Vec3::Z * 0.1, c);
            }
            if self.draw_skeleton {
                let (pose, place) = game.pose(i);
                let nodes = &game.bodies[i].character.nodes;
                let at = |m: &Mat4| place.transform_point3(m.w_axis.truncate());
                for (n, node) in nodes.iter().enumerate() {
                    if let Some(p) = node.parent {
                        line(at(&pose[p]), at(&pose[n]), [1.0, 1.0, 1.0, 1.0]);
                    }
                }
            }
        }
        if self.draw_samples {
            for s in game.camera_samples() {
                // game space (y down, z away) -> metres
                let p = Vec3::new(s.x as f32, -s.y as f32, -s.z as f32) / UNITS;
                for d in [Vec3::X, Vec3::Y, Vec3::Z] {
                    line(p - d * 0.12, p + d * 0.12, [0.2, 1.0, 0.3, 1.0]);
                }
            }
        }
        out
    }

    // ------------------------------------------------------------------ the panel

    /// No message shown (a video's frames).
    pub fn hush(&mut self) {
        self.message = None;
    }

    pub fn toasts(&self, ctx: &egui::Context) {
        if let Some((text, shown)) = &self.message {
            let at = shown.get().unwrap_or_else(Instant::now);
            shown.set(Some(at));
            if at.elapsed() < Duration::from_secs(4) {
                egui::Area::new(egui::Id::unique("message")).anchor(egui::Align2::CENTER_BOTTOM, [0.0, -12.0]).show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| ui.add(egui::Label::new(text.as_str()).wrap_mode(egui::TextWrapMode::Extend)));
                });
            }
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context, game: &Game, catalog: &Catalog) {
        if !self.show_ui {
            return;
        }
        let height = (ctx.content_rect().height() - 40.0).max(200.0);
        // see-through, so the fighters stay visible behind the panel
        let frame = egui::Frame::window(&ctx.global_style()).fill(egui::Color32::from_rgba_unmultiplied(16, 16, 20, 170));
        egui::Window::new("Debug (F1)").default_pos([8.0, 8.0]).default_size([300.0, height]).resizable(true).frame(frame).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.monospace(format!("sim frame {}", game.fight.frame));
                egui::CollapsingHeader::new("Controls").default_open(true).show(ui, |ui| self.controls_ui(ui));
                egui::CollapsingHeader::new("Jumps, states, demo").default_open(true).show(ui, |ui| self.tools_ui(ui));
                egui::CollapsingHeader::new("Draw").default_open(true).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.draw_hurt, "hurt spheres");
                        ui.checkbox(&mut self.draw_push, "push spheres");
                        ui.checkbox(&mut self.draw_attack, "attacks");
                        ui.checkbox(&mut self.draw_skeleton, "skeleton");
                        ui.checkbox(&mut self.draw_samples, "camera samples");
                    });
                });
                egui::CollapsingHeader::new("Hits").default_open(true).show(ui, |ui| {
                    if self.hit_log.is_empty() {
                        ui.weak("no hits yet");
                    }
                    for (frame, h) in &self.hit_log {
                        let text = format!("{frame:5} P{} {} zone {:2} -{:<3} -> {}", h.attacker + 1, h.anim, h.zone, h.damage, h.health);
                        if h.counter {
                            ui.colored_label(egui::Color32::from_rgb(255, 160, 60), egui::RichText::new(text + "  COUNTER").monospace());
                        } else if h.blocked {
                            ui.colored_label(egui::Color32::LIGHT_GREEN, egui::RichText::new(text + "  BLOCKED").monospace());
                        } else {
                            ui.monospace(text);
                        }
                    }
                });
                for i in 0..2 {
                    egui::CollapsingHeader::new(format!("P{} {}", i + 1, game.bodies[i].character.name)).default_open(i == 0).show(ui, |ui| self.fighter_ui(ui, game, i));
                }
                egui::CollapsingHeader::new("Camera").show(ui, |ui| camera_ui(ui, game));
                egui::CollapsingHeader::new("Fight setup").show(ui, |ui| self.setup_ui(ui, catalog));
            });
        });
    }

    fn controls_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button(if self.paused { "▶ Resume (F2)" } else { "⏸ Pause (F2)" }).clicked() {
                self.paused = !self.paused;
            }
            ui.add_enabled_ui(self.paused, |ui| {
                if ui.button("Step (F3)").clicked() {
                    self.actions.push(Action::StepFrames(1));
                }
                if ui.button("+10").clicked() {
                    self.actions.push(Action::StepFrames(10));
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label("speed");
            ui.add(egui::Slider::new(&mut self.speed, 0.05..=4.0).logarithmic(true).suffix("x"));
        });
        ui.horizontal(|ui| {
            if ui.button("Reset round (F5)").clicked() {
                self.actions.push(Action::ResetRound);
            }
            ui.checkbox(&mut self.god_mode, "god mode P1 (F9)");
            ui.checkbox(&mut self.infinite_health, "both");
        });
        ui.horizontal(|ui| {
            ui.label("P2 (F7)");
            for m in [P2Mode::Idle, P2Mode::Mirror, P2Mode::Replay] {
                ui.selectable_value(&mut self.p2_mode, m, format!("{m:?}"));
            }
        });
        ui.horizontal(|ui| {
            ui.label("    guard");
            ui.selectable_value(&mut self.p2_mode, P2Mode::GuardStand, "hold back");
            ui.selectable_value(&mut self.p2_mode, P2Mode::GuardCrouch, "hold down-back");
        });
        ui.horizontal(|ui| {
            let rec = self.recording.is_some();
            if ui.button(if rec { "⏹ Stop recording (F6)" } else { "⏺ Record P1 (F6)" }).clicked() {
                self.toggle_recording();
            }
            if rec {
                ui.colored_label(egui::Color32::RED, format!("{} frames", self.recording.as_ref().map_or(0, Vec::len)));
            } else {
                ui.label(format!("{} frames recorded", self.record.len()));
            }
        });
        ui.add_enabled_ui(!self.record.is_empty(), |ui| {
            ui.horizontal(|ui| {
                if ui.button("Copy script").clicked() {
                    ui.ctx().copy_text(tekken::format_script(&self.record));
                    self.say("recording copied as a --p1 script");
                }
                if ui.button("Save").clicked() {
                    self.actions.push(Action::SaveRecording);
                }
            });
        });
        ui.horizontal(|ui| {
            let mut free = self.free_cam.is_some();
            if ui.checkbox(&mut free, "free camera (F8)").changed() {
                self.toggle_free_cam(None);
            }
        });
    }

    fn tools_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("K.O. P2 (1)").clicked() {
                self.actions.push(Action::Cheat(Cheat::Ko(1)));
            }
            if ui.button("K.O. P1 (2)").clicked() {
                self.actions.push(Action::Cheat(Cheat::Ko(0)));
            }
            if ui.button("Win match (3)").clicked() {
                self.actions.push(Action::Cheat(Cheat::WinMatch));
            }
        });
        ui.horizontal(|ui| {
            ui.label("arcade stage");
            ui.add(egui::DragValue::new(&mut self.pick_level).range(1..=99)); // (the app keeps it within the ladder)
            if ui.button("Go ([ / ])").clicked() {
                self.actions.push(Action::Cheat(Cheat::ArcadeStage(self.pick_level - 1)));
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Save state (5)").clicked() {
                self.actions.push(Action::SaveState);
            }
            if ui.button("Load state (6)").clicked() {
                self.actions.push(Action::LoadState);
            }
            ui.label(format!("rewind: {} frames (hold R)", self.history_len));
        });
    }

    fn fighter_ui(&mut self, ui: &mut egui::Ui, game: &Game, i: usize) {
        let gd = &game.fight.data;
        let f = &game.fight.fighters[i];
        let mv = f.current_move(gd);
        let bank = match f.current.bank {
            Bank::Common => "common",
            Bank::Partner => "opponent's",
            _ => "own",
        };
        egui::Grid::new(("fighter", i)).num_columns(2).show(ui, |ui| {
            ui.label("health");
            ui.add(egui::ProgressBar::new(f.health as f32 / (gd.max_health * kumite_sim::ONE) as f32).text(format!("{}", f.health / kumite_sim::ONE)));
            ui.end_row();
            ui.label("move");
            ui.monospace(format!("{bank} #{} {}  {}/{}", f.current.index, mv.anim, f.frame, mv.frames));
            ui.end_row();
            ui.label("attack");
            if mv.active == [0, 0] {
                ui.monospace("-");
            } else {
                ui.monospace(format!("{} {} dmg, active {}-{}", mv.attack_mask.level_name, mv.damage, mv.active[0], mv.active[1]));
            }
            ui.end_row();
            ui.label("posture");
            let p = f.posture(gd);
            let guard = match (p & kumite_sim::posture::STAND_GUARD != 0, p & kumite_sim::posture::CROUCH_GUARD != 0) {
                (true, true) => "guard high+low",
                (true, false) => "guard high/mid",
                (false, true) => "guard low",
                _ => "open",
            };
            ui.monospace(format!("{p:#06x} {guard}"));
            ui.end_row();
            ui.label("player");
            let mut cpu = !f.guard_input;
            if ui.checkbox(&mut cpu, "CPU (no neutral guard)").changed() {
                self.actions.push(Action::SetGuardInput { player: i, on: !cpu });
            }
            ui.end_row();
            ui.label("queued");
            match f.queued() {
                Some((to, exec)) => ui.monospace(format!("{:?} #{} at {}", to.bank, to.index, if exec == 255 { "end".into() } else { exec.to_string() })),
                None => ui.monospace("-"),
            };
            ui.end_row();
            ui.label("position");
            ui.monospace(format!("({:.0}, {:.0}) root ({:.0}, {:.0}) yaw {:.1}°", f.position.x, f.position.z, f.root().x, f.root().z, f.yaw.to_degrees()));
            ui.end_row();
            ui.label("input");
            ui.monospace(input_history(&f.input, 40));
            ui.end_row();
        });
        // move browser
        let (common, index) = &mut self.browse[i];
        let set = if *common { &gd.common } else { &*f.moveset };
        ui.horizontal(|ui| {
            ui.label("play move");
            ui.selectable_value(common, false, "own");
            ui.selectable_value(common, true, "common");
            ui.add(egui::DragValue::new(index).range(0..=set.moves.len().saturating_sub(1)));
        });
        if let Some(m) = set.moves.get(*index) {
            ui.horizontal(|ui| {
                ui.monospace(format!("{} {}f dmg {} {}", m.anim, m.frames, m.damage, m.attack_mask.level_name));
                if ui.button("Play").clicked() {
                    let to = Current { bank: if *common { Bank::Common } else { Bank::Own }, index: *index };
                    self.actions.push(Action::PlayMove { player: i, to });
                }
            });
        }
    }

    fn setup_ui(&mut self, ui: &mut egui::Ui, catalog: &Catalog) {
        for (p, pick) in self.pick_models.iter_mut().enumerate() {
            let label = catalog.characters.iter().find(|c| c.0 == *pick).map_or("?".to_string(), |c| c.1.clone());
            egui::ComboBox::from_label(format!("P{}", p + 1)).selected_text(label).height(400.0).show_ui(ui, |ui| {
                for (record, name) in &catalog.characters {
                    ui.selectable_value(pick, *record, name);
                }
            });
        }
        let stage = catalog.stages.get(self.pick_stage).cloned().unwrap_or_default();
        egui::ComboBox::from_label("stage").selected_text(stage).height(400.0).show_ui(ui, |ui| {
            for (k, name) in catalog.stages.iter().enumerate() {
                ui.selectable_value(&mut self.pick_stage, k, name);
            }
        });
        if ui.button("Load fight").clicked() {
            self.actions.push(Action::Reload { models: self.pick_models, stage: self.pick_stage });
        }
    }
}

fn camera_ui(ui: &mut egui::Ui, game: &Game) {
    let v = game.camera.view;
    egui::Grid::new("camera").num_columns(2).show(ui, |ui| {
        ui.label("eye");
        ui.monospace(format!("{:?}", v.eye));
        ui.end_row();
        ui.label("pitch / yaw");
        ui.monospace(format!("{} / {}  ({:.1}° / {:.1}°)", v.pitch, v.yaw, v.pitch as f32 * 360.0 / 4096.0, v.yaw as f32 * 360.0 / 4096.0));
        ui.end_row();
        ui.label("H");
        ui.monospace(v.h.to_string());
        ui.end_row();
        ui.label("intro");
        ui.monospace(game.camera.in_intro().to_string());
        ui.end_row();
        for (i, s) in game.camera_samples().iter().enumerate() {
            ui.label(format!("sample P{}", i + 1));
            ui.monospace(format!("({}, {}, {}) side {}", s.x, s.y, s.z, s.side));
            ui.end_row();
        }
    });
}

/// Recent input as numpad notation, newest last, runs merged: "5x12 6x3 6+1".
pub fn input_history(input: &kumite_sim::input::InputState, frames: usize) -> String {
    let mut runs: Vec<(String, usize)> = Vec::new();
    for ago in (0..frames).rev() {
        let (new, dir) = input.past(ago);
        let mut t = dir.to_string();
        for b in 0..4 {
            if new & (1 << b) != 0 {
                t.push('+');
                t.push_str(&(b + 1).to_string());
            }
        }
        match runs.last_mut() {
            Some((last, n)) if *last == t => *n += 1,
            _ => runs.push((t, 1)),
        }
    }
    runs.iter().map(|(t, n)| if *n > 1 { format!("{t}x{n}") } else { t.clone() }).collect::<Vec<_>>().join(" ")
}

fn short(s: &str, n: usize) -> String {
    if s.len() <= n {
        s.to_string()
    } else {
        format!("{}…", &s[..n])
    }
}

/// Character and stage names for the pickers (from the converted roster.json / stages.json).
#[derive(Default)]
pub struct Catalog {
    /// (model record, label)
    pub characters: Vec<(usize, String)>,
    pub stages: Vec<String>,
}

impl Catalog {
    pub fn load(gamedata: &std::path::Path) -> Self {
        let mut c = Catalog::default();
        let read = |name: &str| -> serde_json::Value { kumite_fs::read(&gamedata.join(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() };
        let roster = read("roster.json");
        let index = read("movesets/index.json");
        let playable: Vec<u64> = index["models"].as_array().into_iter().flatten().filter_map(|m| m["model_record"].as_u64()).collect();
        for e in roster["selections"]["entries"].as_array().into_iter().flatten() {
            let (Some(rec), Some(name)) = (e["model_record"].as_u64(), e["name"].as_str()) else { continue };
            if playable.contains(&rec) && !c.characters.iter().any(|x| x.0 == rec as usize) {
                c.characters.push((rec as usize, format!("{name} c{} ({rec})", e["costume"].as_u64().unwrap_or(0))));
            }
        }
        for rec in playable {
            if !c.characters.iter().any(|x| x.0 == rec as usize) {
                c.characters.push((rec as usize, format!("model {rec}")));
            }
        }
        c.stages = read("stages.json")["stages"].as_array().into_iter().flatten().map(|s| s["name"].as_str().unwrap_or("?").to_string()).collect();
        c
    }
}
