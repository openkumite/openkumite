//! GPU regression: the fence must fade over a fighter, respect its depth,
//! and leave ordinary stage materials opaque. No game assets required.
#![allow(clippy::unwrap_used)]
use glam::{Mat4, Vec3};
use kumite_render::{Camera, Renderer, Shadow, SkinVertex, StaticVertex};

#[test]
fn fence_alpha_blends_after_fighters_and_respects_depth() {
    let Ok(mut r) = Renderer::headless(64, 64).map_err(|e| eprintln!("no GPU: {e:#}")) else { return };
    let indices = [0, 1, 2, 0, 2, 3];
    let corners = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]];
    let vertices = corners.map(|[x, y]| SkinVertex { pos: [x * 10.0, y * 10.0, -5.0], uv: [0.0; 2], normal: [0.0, 0.0, 1.0], joints: [0; 4], weights: [1.0, 0.0, 0.0, 0.0], look: [0.0; 4] });
    let fighter = r.skinned(&vertices, &indices, 6, [6, 6], r.texture(1, 1, &[255, 0, 0, 255]));
    r.update_bones(&fighter, &[Mat4::IDENTITY]);
    let mut cam = Camera::new(Vec3::ZERO, -Vec3::Z, 45f32.to_radians());
    cam.gamma = true;
    for (depth, fade, expected_green) in [(1.0, true, 33), (3.0, true, 124), (6.0, true, 0), (1.0, false, 255)] {
        // All four corners have the same distance, so interpolation does not
        // affect the centre pixel. The original attenuation is (1, 0, 0.1).
        let verts = corners.map(|[x, y]| StaticVertex { pos: [x, y, -depth], uv: [0.0; 2], color: [1.0; 4], cell: [0.0; 4], normal: [0.0, 0.0, 0.0, if fade { 48.0 } else { 16.0 }] });
        let fence = r.static_mesh(&verts, &indices, r.texture(1, 1, &[255; 4])).blended(if fade { 14 } else { 0 });
        r.render_with(&cam, &[], &[&fence], &[&fighter], None, &[], None).unwrap();
        let img = r.capture().unwrap();
        let green = i32::from(img.rgba[(32 * 64 + 32) * 4 + 1]);
        assert!((green - expected_green).abs() <= 2, "depth {depth}, fade {fade}: green {green}, expected {expected_green}");
    }
}

#[test]
fn a_wall_cut_out_of_the_view_takes_no_shadow() {
    let Ok(mut r) = Renderer::headless(64, 64).map_err(|e| eprintln!("no GPU: {e:#}")) else { return };
    let indices = [0, 1, 2, 0, 2, 3];
    let corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
    let skin = |pos: [f32; 3]| SkinVertex { pos, uv: [0.0; 2], normal: [0.0, 0.0, 1.0], joints: [0; 4], weights: [1.0, 0.0, 0.0, 0.0], look: [0.0; 4] };
    let mut fighter = r.skinned(&corners.map(|[x, y]| skin([x * 10.0, y * 10.0, -5.0])), &indices, 6, [6, 6], r.texture(1, 1, &[255, 0, 0, 255]));
    r.update_bones(&fighter, &[Mat4::IDENTITY]);
    // (its shadow falls straight down over the wall's foot)
    r.set_shadow(&mut fighter, &corners.map(|[x, z]| skin([x * 3.0, 2.0, z * 3.0 - 2.0])), &indices);
    let wall =
        r.static_mesh(&corners.map(|[x, y]| StaticVertex { pos: [x, y * 0.5 + 0.5, -2.0], uv: [0.0; 2], color: [1.0; 4], cell: [0.0; 4], normal: [0.0; 4] }), &indices, r.texture(1, 1, &[255; 4]));
    let eye = Vec3::Y * 0.3;
    let mut cam = Camera::new(eye, eye - Vec3::Z, 45f32.to_radians());
    cam.gamma = true;
    let feet = [Vec3::NEG_Z * 5.0; 2];
    cam.shadow = Some(Shadow { toward: Vec3::Y, floor: 0.0, colour: Vec3::ZERO, alpha: Some(0.9), around: Some([Vec3::NEG_Z * 2.0; 2]) });
    for (cutaway, expected) in [(None, [26, 26]), (Some((feet, 0.35)), [216, 0])] {
        cam.cutaway = cutaway;
        r.render_with(&cam, &[], &[&wall], &[&fighter], None, &[], None).unwrap();
        let at = (32 * 64 + 32) * 4;
        let seen: Vec<_> = r.capture().unwrap().rgba[at..at + 2].iter().map(|&c| i32::from(c)).collect();
        assert!(seen.iter().zip(expected).all(|(a, b)| (a - b).abs() <= 2), "cut {}: {seen:?}, expected {expected:?}", cutaway.is_some());
    }
}
