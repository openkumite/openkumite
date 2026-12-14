//! Dead or Alive 2's closed, single-floor Stage 36.
use super::{doa2front, Camera, Match, Renderer, Vec3};
use anyhow::{ensure, Context, Result};
use kumite_assets::Stage;
use kumite_doa2::{commands::Fight, ground::Ground, light, stage, vmath};
use kumite_render::{Shadow, StaticMesh};
use std::path::Path;

pub(super) struct Arena {
    scenery: doa2front::Scenery,
    lights: light::Tables,
    floor: f32,
}

/// Keep the fighters inside the viewport on narrow screens and at opposite
/// walls. During a lift the throw partner's actual pose can be metres above
/// the root used by the source game's camera.
pub(super) fn frame_duel(cam: &mut Camera, aspect: f32, pair: [Vec3; 2], height: f32, partner: Option<&[glam::Mat4]>) {
    let view = cam.view();
    let mut half = (cam.fov_y * 0.5).tan();
    for p in pair {
        let v = view.transform_point3(p);
        half = half.max((v.x.abs() + 0.7) / (-v.z * aspect * 0.92).max(0.1));
    }
    cam.fov_y = 2.0 * half.atan();
    let (mut top, mut bottom) = (0.0f32, 0.0f32);
    if let Some(pose) = partner {
        for m in pose {
            let v = view.transform_point3(m.w_axis.truncate());
            top = top.max(v.y + 0.18 + 0.60 * v.z * half);
            bottom = bottom.max(-v.y + 0.18 + 0.85 * v.z * half);
        }
    } else if height > 0.0 {
        let v = view.transform_point3(pair[1] + Vec3::Y * height);
        top = (v.y + 0.6 * v.z * half).max(0.0);
    }
    if top > 0.0 || bottom > 0.0 {
        // Split the extra room between moving the view vertically and
        // pulling back. Leave space above the lift for the HUD and below
        // the landing for the partner's feet.
        let up = view.row(1).truncate();
        let back = view.row(2).truncate();
        let offset = up * ((top - bottom) * 0.5) + back * ((top / 0.60 + bottom / 0.85) * 0.5 / half);
        cam.eye += offset;
        cam.target += offset;
    }
}

/// The Tag root stays close to the ground through some somersaults.
/// Use the actual joints, also during replay, and allow extra space at
/// the bottom for the winner banner when the fighter kneels.
pub(super) fn frame_tekken(cam: &mut Camera, joints: impl Iterator<Item = Vec3>, winner: bool) {
    let view = cam.view();
    let half = (cam.fov_y * 0.5).tan();
    let (upper, lower) = if winner { (0.88, 0.51) } else { (0.66, 0.88) };
    let (mut top, mut bottom) = (0f32, 0f32);
    for p in joints {
        let v = view.transform_point3(p);
        top = top.max(v.y + 0.14 + upper * v.z * half);
        bottom = bottom.max(-v.y + 0.09 + lower * v.z * half);
    }
    // At the new depth both projected limits must be satisfied at once.
    let extra = (top + bottom) / (upper + lower);
    let offset = view.row(1).truncate() * (top - upper * extra) + view.row(2).truncate() * (extra / half);
    cam.eye += offset;
    cam.target += offset;
}

impl Arena {
    pub(super) fn load(r: &Renderer, root: &Path, game: &mut Match) -> Result<Self> {
        let index: serde_json::Value =
            serde_json::from_slice(&kumite_fs::read(&root.join("stage_data/index.json")).context("Stage 36 requires a converted Dead or Alive 2 Hardcore pack in Game data")?)?;
        let st = &index["stage36"];
        let bytes = kumite_fs::read(&root.join("stage_data/s36_dat.bin"))?;
        let ground = Ground::new(&st["ground"][0], &bytes).context("missing Stage 36 ground")?;
        game.doa2_cage = Some(ground.cage(0.45).context("incomplete Stage 36 cage")?);
        let floor = ground.height(0., 0.);
        ensure!(floor.is_finite(), "invalid Stage 36 floor");
        for p in &mut game.spawn {
            p.y = floor;
        }
        let model = Stage::load(&root.join("models/stage/stage36.glb"))?;
        let scenery = doa2front::stage(r, &model, &stage::walls(&st["walls"]), 36);
        let common: serde_json::Value = serde_json::from_slice(&kumite_fs::read(&root.join("gameplay/common.json"))?)?;
        let lights = light::Tables::from_json(&common["light"]).context("missing Stage 36 lights")?;
        Ok(Self { scenery, lights, floor })
    }

    pub(super) fn camera(&self, cam: &mut Camera, pair: [Vec3; 2]) {
        let fight = Fight { e2e0: 36, ..Default::default() };
        let l = light::stage(&self.lights, &fight);
        cam.light = Some(doa2front::fighter_light(&l));
        doa2front::set_fog(cam, &self.lights, &fight);
        cam.background = Some([0, 0, 0]);
        cam.gamma = true;
        cam.clip = Some(stage::CLIP);
        cam.strips_depth = true;
        cam.shadow = Some(Shadow { toward: Vec3::new(0.25, 1.0, -0.35).normalize(), floor: self.floor, colour: Vec3::ZERO, alpha: Some(0.28), around: Some(pair.map(|p| p.with_y(self.floor))) });
    }

    pub(super) fn meshes(&mut self, r: &Renderer, cam: &Camera, frame: u64) -> Vec<&StaticMesh> {
        let d = cam.eye - cam.target;
        let tick = frame.saturating_sub(1) as u32;
        let view = stage::ThirtySix {
            eye: cam.eye.to_array(),
            to: cam.target.to_array(),
            yaw: i32::from(vmath::atan2(d.x, d.z)),
            // Use simulation time for the closing gate, including skipped draws and pauses.
            door: (tick as f32 * 0.75).min(90.0),
        };
        self.scenery.place_cage(r, &view);
        self.scenery.flip(|c| stage::flips(36, tick, c));
        self.scenery.shown(r, view.eye)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aerial_attack_and_crouched_winner_clear_the_hud() {
        for winner in [false, true] {
            let mut cam = Camera::new(Vec3::new(0., 1.65, 3.2), Vec3::Y * 1.3, 40f32.to_radians());
            let top = Vec3::Y * if winner { 1.1 } else { 3.4 };
            frame_tekken(&mut cam, [Vec3::ZERO, top].into_iter(), winner);
            let vp = cam.projection(16. / 9.) * cam.view();
            assert!(vp.project_point3(top).y < if winner { 0.88 } else { 0.66 });
            assert!(vp.project_point3(Vec3::ZERO).y > if winner { -0.51 } else { -0.88 });
        }
    }

    #[test]
    fn tall_beast_stays_below_health_bar() {
        let mut cam = Camera::new(Vec3::new(0., 1.55, 4.2), Vec3::Y * 0.9, 40f32.to_radians());
        let pair = [Vec3::NEG_X * 0.8, Vec3::X * 0.8];
        frame_duel(&mut cam, 4. / 3., pair, 3., None);
        let vp = cam.projection(4. / 3.) * cam.view();
        assert!(vp.project_point3(pair[1] + Vec3::Y * 3.).y < 0.601);
        assert!(vp.project_point3(pair[0]).y > -1.);
    }

    #[test]
    fn both_walls_and_lifted_partner_fit_below_the_hud() {
        let pair = [Vec3::NEG_X * 6.37, Vec3::X * 6.37];
        for aspect in [1.0, 4.0 / 3.0, 16.0 / 9.0] {
            let mut cam = Camera::new(Vec3::new(0., 1.55, 12.), Vec3::Y * 0.9, 40f32.to_radians());
            frame_duel(&mut cam, aspect, pair, 0., None);
            let vp = cam.projection(aspect) * cam.view();
            for p in pair {
                assert!(vp.project_point3(p).x.abs() < 0.92);
            }
            let mut cam = Camera::new(Vec3::new(0., 1., 4.), Vec3::Y, 40f32.to_radians());
            let lift = Vec3::Y * 3.4;
            frame_duel(&mut cam, aspect, [Vec3::ZERO, Vec3::X * 0.5], 0., Some(&[glam::Mat4::from_translation(lift)]));
            let vp = cam.projection(aspect) * cam.view();
            assert!(vp.project_point3(lift).y < 0.6);
            assert!(vp.project_point3(Vec3::ZERO).y > -1.0);

            let mut cam = Camera::new(Vec3::new(0., 1., 4.), Vec3::Y * 1.65, 40f32.to_radians());
            let landing = Vec3::Z;
            frame_duel(&mut cam, aspect, [Vec3::ZERO, Vec3::X * 0.5], 0., Some(&[glam::Mat4::from_translation(landing)]));
            let vp = cam.projection(aspect) * cam.view();
            assert!(vp.project_point3(landing).y > -0.85);
        }
    }
}
