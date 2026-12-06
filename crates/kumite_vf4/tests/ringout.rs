//! Real pack boundary regression: use the disc's polygon states, not a square fence.
#![allow(clippy::unwrap_used)]
use kumite_vf4::fight::{Buttons, Fight, Phase};

#[test]
fn open_edges_and_fence_gaps_end_the_round() {
    let Some(root) = std::env::var_os("OK_VF4_ASSETS") else { return };
    for (stage, x, z, expected_out) in [("NOH", 8.3, 0.0, true), ("NYC", 6.3, 5.2, true), ("CAS", 6.3, 5.2, true), ("NYC", 5.8, 1.0, false), ("ARE", 4.8, 0.0, false)] {
        let s = kumite_vf4::setup(std::path::Path::new(&root), ["AKI", "LAU"], stage).unwrap();
        let mut f = Fight::new(&s);
        f.place(&s, 1.5);
        f.f[0].pos.x = x - 1.5;
        f.f[1].pos.x = x;
        for fighter in &mut f.f {
            fighter.pos.z = z;
        }
        for _ in 0..10 {
            f.step(&s, [Buttons::default(); 2]);
        }
        assert_eq!(f.f[1].out, expected_out, "{stage}: {}", f.log.join("; "));
        if expected_out {
            assert_eq!(f.phase, Phase::Ko);
            assert_eq!(f.winner, Some(0));
            assert_eq!(f.judge(), 4);
            assert_eq!(f.f[0].wins, 1);
            assert!(f.f[1].hp > 0);
            for _ in 0..600 {
                if f.round == 2 {
                    break;
                }
                f.step(&s, [Buttons::default(); 2]);
            }
            assert_eq!(f.round, 2);
            assert!(!f.f[1].out);
        } else {
            assert_eq!(f.phase, Phase::Fight);
        }
    }
}

#[test]
fn knockdown_breaks_a_fence_then_the_gap_allows_ringout() {
    let Some(root) = std::env::var_os("OK_VF4_ASSETS") else { return };
    let s = kumite_vf4::setup(std::path::Path::new(&root), ["JDK", "SAR"], "ROM").unwrap();
    assert!(s.stage.breakable);
    let mut f = Fight::new(&s);
    f.place(&s, 1.0);
    f.f[0].pos.x = 4.3;
    f.f[1].pos.x = 5.3;
    for fighter in &mut f.f {
        fighter.pos.z = 1.0;
    }
    // The retail command 6P+K,P: its follow-up knocks Sarah into the rail.
    for t in 0..130 {
        let p1 = match t {
            0..3 => Buttons { right: true, p: true, k: true, ..Default::default() },
            6..9 => Buttons { p: true, ..Default::default() },
            _ => Buttons::default(),
        };
        f.step(&s, [p1, Buttons::default()]);
    }
    assert!(f.log.iter().any(|s| s.contains("breaks the fence")), "{}", f.log.join("; "));
    assert!(f.fence_broken(glam::Vec3::new(6.0, 0.0, 1.0)));
    assert!(!f.fence_broken(glam::Vec3::new(6.0, 0.0, -1.0)));
    assert_eq!(f.phase, Phase::Fight, "the first break bounces back inside: {}", f.log.join("; "));
    // Once recovered, walk through that same opening using normal input.
    for _ in 0..240 {
        if f.f[1].out {
            break;
        }
        f.step(&s, [Buttons::default(), Buttons { right: true, ..Default::default() }]);
    }
    assert!(f.f[1].out, "{}", f.log.join("; "));
    assert_eq!(f.winner, Some(0));
    for _ in 0..600 {
        if f.round == 2 {
            break;
        }
        f.step(&s, [Buttons::default(); 2]);
    }
    assert_eq!(f.round, 2);
    assert!(!f.fence_broken(glam::Vec3::new(6.0, 0.0, 1.0)));
}
