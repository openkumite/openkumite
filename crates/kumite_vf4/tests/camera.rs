//! Authored winner cameras checked against live original camera work values.
#![allow(clippy::unwrap_used, clippy::panic)]
use glam::{Mat4, Vec3};
#[test]
fn throw_camera_matches_live_ps2() {
    let Some(root) = std::env::var_os("OK_VF4_ASSETS") else { return };
    let data = kumite_vf4::camera::Cameras::load(std::path::Path::new(&root)).unwrap();
    let fixture: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_throw_camera.json")).unwrap();
    for row in fixture["rows"].as_array().unwrap() {
        let matrix: [f32; 16] = serde_json::from_value(row["matrix"].clone()).unwrap();
        let eye: [f32; 3] = serde_json::from_value(row["eye"].clone()).unwrap();
        let target: [f32; 3] = serde_json::from_value(row["target"].clone()).unwrap();
        let frame = row["time"].as_f64().unwrap() as f32 * 60.0 - 1.0;
        let (e, t, roll, fov) = data.grapple(row["index"].as_u64().unwrap() as usize, frame, Mat4::from_cols_array(&matrix), row["mirror"].as_bool().unwrap(), 4.0).unwrap();
        assert!((e - Vec3::from(eye)).length() < 0.0001, "frame {frame} eye {e:?} expected {eye:?}");
        assert!((t - Vec3::from(target)).length() < 0.0001, "frame {frame} target {t:?} expected {target:?}");
        assert!((roll - row["roll"].as_f64().unwrap() as f32).abs() < 0.00001);
        assert!((fov - row["fov"].as_f64().unwrap() as f32).abs() < 0.00001);
    }
}
#[test]
fn winner_camera_matches_live_ps2() {
    let Some(root) = std::env::var_os("OK_VF4_ASSETS") else { return };
    let data = kumite_vf4::camera::Cameras::load(std::path::Path::new(&root)).unwrap();
    let fixture: serde_json::Value = serde_json::from_str(include_str!("evo_ps2_winner_camera.json")).unwrap();
    for row in fixture["rows"].as_array().unwrap() {
        let matrix: [f32; 16] = serde_json::from_value(row["matrix"].clone()).unwrap();
        let eye: [f32; 3] = serde_json::from_value(row["eye"].clone()).unwrap();
        let target: [f32; 3] = serde_json::from_value(row["target"].clone()).unwrap();
        let frame = row["time"].as_f64().unwrap() as f32 * 60.0 - 1.0;
        let (e, t, roll, fov) = data.winner(0, 1043, frame, Mat4::from_cols_array(&matrix), false).unwrap();
        assert!((e - Vec3::from(eye)).length() < 0.00001, "frame {frame} eye {e:?}");
        assert!((t - Vec3::from(target)).length() < 0.00001, "frame {frame} target {t:?}");
        assert_eq!(roll, 0.0);
        assert_eq!(fov, row["fov"][0].as_f64().unwrap() as f32);
    }
}
#[test]
fn every_exported_winner_camera_is_finite_and_mirrors() {
    let Some(root) = std::env::var_os("OK_VF4_ASSETS") else { return };
    let data = kumite_vf4::camera::Cameras::load(std::path::Path::new(&root)).unwrap();
    assert_eq!(data.winners.len(), 17);
    for (character, poses) in data.winners.iter().enumerate() {
        for pose in poses {
            for frame in (0..=360).step_by(10) {
                let Some((e, t, roll, fov)) = data.winner(character, pose.motion, frame as f32, Mat4::IDENTITY, false) else { continue };
                let (em, tm, _, _) = data.winner(character, pose.motion, frame as f32, Mat4::IDENTITY, true).unwrap();
                assert!(e.is_finite() && t.is_finite() && roll.is_finite());
                assert!((1.0..170.0).contains(&fov));
                assert!((e - t).length() > 0.01);
                assert_eq!(em, e * Vec3::new(-1.0, 1.0, 1.0));
                assert_eq!(tm, t * Vec3::new(-1.0, 1.0, 1.0));
            }
        }
    }
}
