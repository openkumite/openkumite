//! Each original infinite-light slot must contribute to a VF4 fighter.
#![allow(clippy::unwrap_used)]
use glam::{Mat4, Vec3};
use kumite_render::{Camera, Renderer, SkinVertex, StageLight};

#[test]
fn vf4_fighters_receive_all_three_infinite_lights() {
    let Ok(mut r) = Renderer::headless(64, 64).map_err(|e| eprintln!("no GPU: {e:#}")) else { return };
    let vertices = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|[x, y]| SkinVertex {
        pos: [x, y, -2.0],
        uv: [0.0; 2],
        normal: [0.0, 0.0, 1.0],
        joints: [0; 4],
        weights: [1.0, 0.0, 0.0, 0.0],
        look: [0.0, 5.0, 1.0, 128.0 / 255.0],
    });
    let fighter = r.skinned(&vertices, &[0, 1, 2, 0, 2, 3], 6, [6, 6], r.texture(1, 1, &[255; 4]));
    r.update_bones(&fighter, &[Mat4::IDENTITY]);
    let mut camera = Camera::new(Vec3::ZERO, -Vec3::Z, 45f32.to_radians());
    camera.gamma = true;
    camera.light = Some(StageLight {
        ambient: Vec3::ZERO,
        key: Vec3::new(0.2, 0.0, 0.0),
        toward: Vec3::Z,
        material: Vec3::ONE,
        fill: Vec3::ZERO,
        pulse: None,
        more: Some([(Vec3::new(0.0, 0.3, 0.0), Vec3::Z), (Vec3::new(0.0, 0.0, 0.4), Vec3::Z)]),
    });
    r.render_with(&camera, &[], &[], &[&fighter], None, &[], None).unwrap();
    let image = r.capture().unwrap();
    let pixel = &image.rgba[(32 * 64 + 32) * 4..][..3];
    for (&actual, expected) in pixel.iter().zip([51, 77, 102]) {
        assert!((i32::from(actual) - expected).abs() <= 2, "RGB {pixel:?}");
    }
}
