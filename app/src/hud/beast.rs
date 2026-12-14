//! Player two's BR3 energy gauge. Use the disc's GAGE.TI frame and clipped
//! strip (0x146e5c / 0x14715c) with crossover's single charge.
use anyhow::{ensure, Context, Result};
use egui::{pos2, vec2, Color32, Painter, Rect, TextureHandle};
use kumite_game::crossover::br3::Fighter;
use std::path::Path;

pub struct Gauge(TextureHandle);

impl Gauge {
    pub fn load(ctx: &egui::Context, root: &Path) -> Result<Self> {
        let bytes = std::fs::read(root.join("game/image00/ISSHIKI/GAGE.TI")).context("missing BR3 gauge artwork")?;
        let im = kumite_beast::formats::br3_ti::decode(&bytes, 0).context("invalid BR3 gauge artwork")?;
        ensure!((im.width, im.height) == (256, 256), "unexpected BR3 gauge sheet size");
        let image = egui::ColorImage::from_rgba_unmultiplied([256, 256], &im.rgba);
        Ok(Self(ctx.load_texture("br3_gauge", image, egui::TextureOptions::LINEAR)))
    }

    pub fn draw(&self, painter: &Painter, fighter: &Fighter, frame: u32) {
        let area = painter.clip_rect();
        // Keep the original proportions on both 4:3 and wide screens.
        let scale = (area.width() / 640.).min(area.height() / 360.);
        let origin = area.right_bottom() - vec2(176., 38.) * scale;
        let sprite = |x, y, [u, v, w, h]: [f32; 4], flip, color| {
            let dst = Rect::from_min_size(origin + vec2(x, y) * scale, vec2(w, h) * scale);
            let (left, right) = if flip { (u + w, u) } else { (u, u + w) };
            let uv = Rect::from_min_max(pos2(left / 256., v / 256.), pos2(right / 256., (v + h) / 256.));
            painter.image(self.0.id(), dst, uv, color);
        };
        let energy = fighter.meter();
        let ready = !fighter.beast() && energy >= 1.;
        // A slow pulse replaces the PS2's two-frame flash. The HUD clock
        // stops on pause, and the fill always follows the simulation.
        let pulse = (frame % 60).abs_diff(30) as u8;
        let tint = if fighter.beast() {
            Color32::from_rgb(255, 96 + pulse * 2, 22)
        } else if ready {
            Color32::from_rgb(255, 225 + pulse, 34 + pulse * 4)
        } else {
            Color32::from_rgb(0, 160, 255)
        };
        sprite(0., 0., [0., 32., 156., 24.], true, Color32::WHITE);
        // Both frame and fill are mirrored on P2. Crop the fill from
        // the atlas rather than stretching its bevel as energy drains.
        let width = (128. * energy).round();
        if width > 0. {
            sprite(12., 4., [144. - width, 60., width, 16.], true, tint);
        }
        let label = if ready { [128., 152., 128., 16.] } else { [128., 168., 52., 16.] };
        let x = 142. - label[2];
        sprite(x + 1., -16., label, false, Color32::BLACK);
        sprite(x, -17., label, false, Color32::WHITE);
    }
}
