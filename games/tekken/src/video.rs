//! A replay made a video from inside the game: the options asked (size, HUD, camera); the engine makes it.
use crate::debug::FreeCam;
use crate::replay::Entry;
use egui::{Align2, Color32, RichText};

const SIZES: [(&str, u32, u32); 4] = [("720p", 1280, 720), ("1080p", 1920, 1080), ("1440p", 2560, 1440), ("4K", 3840, 2160)];

/// The options, asked before.
pub struct Dialog {
    pub entry: Box<Entry>,
    pub size: usize,
    pub hud: bool,
    /// The viewer's free camera when the video was asked for there (None: the game's camera only).
    pub free_cam: Option<FreeCam>,
    pub use_free_cam: bool,
}

pub enum DialogAction {
    Export,
    Cancel,
}

impl Dialog {
    pub fn new(entry: Entry, hud: bool, free_cam: Option<FreeCam>) -> Self {
        Self { entry: Box::new(entry), size: 1, hud, use_free_cam: free_cam.is_some(), free_cam }
    }

    pub fn ui(&mut self, ctx: &egui::Context) -> Option<DialogAction> {
        let mut action = None;
        egui::Area::new(egui::Id::unique("video_dialog")).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::new().fill(Color32::from_rgba_unmultiplied(16, 16, 22, 245)).corner_radius(14).inner_margin(18).stroke(egui::Stroke::new(1.0, Color32::from_white_alpha(35))).show(ui, |ui| {
                ui.set_width(420.0);
                ui.label(RichText::new("Make a video").size(22.0).strong().color(Color32::WHITE));
                ui.label(RichText::new(&self.entry.file.title).color(Color32::GRAY));
                ui.add_space(10.0);
                ui.label(RichText::new("Size").strong().color(Color32::WHITE));
                ui.horizontal(|ui| {
                    for (k, (name, _, _)) in SIZES.iter().enumerate() {
                        ui.radio_value(&mut self.size, k, *name);
                    }
                });
                ui.label(RichText::new("Larger sizes take longer: 4K several times as long as 1080p.").small().color(Color32::GRAY));
                ui.add_space(8.0);
                ui.checkbox(&mut self.hud, "Show the HUD (health, timer, names)");
                ui.add_space(4.0);
                ui.label(RichText::new("Camera").strong().color(Color32::WHITE));
                ui.radio_value(&mut self.use_free_cam, false, "The game's camera");
                ui.add_enabled_ui(self.free_cam.is_some(), |ui| {
                    ui.radio_value(&mut self.use_free_cam, true, "The free camera, where it is now").on_disabled_hover_text("Turn on the free camera in the replay first");
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.button(RichText::new("Save video…").strong()).clicked() {
                        action = Some(DialogAction::Export);
                    }
                    if ui.button("Cancel").clicked() {
                        action = Some(DialogAction::Cancel);
                    }
                });
            });
        });
        action
    }

    /// Have the engine make it, beside the game. False: one is being made.
    pub fn make(&self) -> bool {
        let (_, w, h) = SIZES[self.size.min(SIZES.len() - 1)];
        let camera = self.free_cam.filter(|_| self.use_free_cam).map(|c| format!("{},{},{},{},{},{}", c.yaw, c.pitch, c.distance, c.pan.x, c.pan.y, c.pan.z));
        let mut args = vec!["--export-video", self.entry.id.as_str()];
        if !self.hud {
            args.push("--no-hud");
        }
        if let Some(c) = &camera {
            args.extend(["--free-cam", c]);
        }
        // (a second more: the match's end held)
        kumite_sdk::film(&self.entry.file.title, [w, h], self.entry.file.steps + 60, args)
    }
}
