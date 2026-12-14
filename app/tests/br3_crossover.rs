//! End-to-end check with original-disc exports and a GPU. Run with OPENKUMITE_ASSETS set to the pack root.
use anyhow::{ensure, Result};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn capture(name: &str, opponent: &str, args: &[&str]) -> Result<Value> {
    capture_checked(name, opponent, args, |_| Ok(()))
}

fn capture_checked(name: &str, opponent: &str, args: &[&str], check: impl FnOnce(&Path) -> Result<()>) -> Result<Value> {
    let root = PathBuf::from(std::env::var("OPENKUMITE_ASSETS")?);
    let work = std::env::temp_dir().join(format!("openkumite_br3_cross_{}_{name}", std::process::id()));
    fs::create_dir_all(&work)?;

    let report = work.join("result.json");
    let shot = work.join("frame.png");
    let output = Command::new(env!("CARGO_BIN_EXE_openkumite"))
        .env("OPENKUMITE_SAVE_DIR", &work)
        .arg("--assets")
        .arg(&root)
        .args(["--mode", "crossover", "--player", "ttt:yoshimitsu", "--opponent", opponent, "--mute"])
        .args(args)
        .arg("--shot")
        .arg(&shot)
        .arg("--report")
        .arg(&report)
        .output()?;
    ensure!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let result = serde_json::from_slice(&fs::read(&report)?)?;
    assert!(fs::metadata(&shot)?.len() > 0);
    check(&shot)?;
    fs::remove_file(shot)?;
    fs::remove_file(report)?;
    fs::remove_dir_all(work)?;
    Ok(result)
}

#[test]
#[ignore = "needs DOA2 Hardcore, TTT, VF4, T3 HUD and BR3 exports plus a GPU"]
fn beast_gauge_drains_and_recharges_at_360p() -> Result<()> {
    // Count the visible gold, amber and blue pixels across the lower bevel.
    // Allow for filtering and the clipped ends of the strip.
    let measure = |frame: &str, input: &str| -> Result<[i32; 3]> {
        let mut widths = [0; 3];
        let args = ["--stage", "doa2:stage36", "--size", "640x360", "--no-intros", "--frames", frame, "--p2", input];
        capture_checked("gauge", "br3:bakuryu", &args, |shot| {
            let mut reader = png::Decoder::new(std::io::BufReader::new(fs::File::open(shot)?)).read_info()?;
            let mut buf = vec![0; reader.output_buffer_size().ok_or_else(|| anyhow::anyhow!("invalid screenshot size"))?];
            let info = reader.next_frame(&mut buf)?;
            let channels = info.color_type.samples();
            ensure!(info.width == 640 && info.height == 360 && channels >= 3);
            let row = &buf[338 * info.line_size..339 * info.line_size];
            for p in row.chunks_exact(channels).skip(476).take(128) {
                let (r, g, b) = (p[0], p[1], p[2]);
                if r > 95 && b < r / 2 {
                    widths[usize::from(g < r - r / 4)] += 1;
                } else if b > 90 && r < 8 && g < b - b / 4 {
                    widths[2] += 1;
                }
            }
            Ok(())
        })?;
        Ok(widths)
    };
    // 100 ready ticks, 49 transformation ticks, then 600 each way.
    for (frame, input, expected) in [("142", "n", [122, 0, 0]), ("449", "p+k,n", [0, 62, 0]), ("749", "p+k,n", [0, 0, 0]), ("1049", "p+k,n", [0, 0, 62]), ("1349", "p+k,n", [122, 0, 0])] {
        let actual = measure(frame, input)?;
        assert!(actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 5), "frame {frame}: expected {expected:?}, got {actual:?}");
    }
    Ok(())
}

#[test]
#[ignore = "needs TTT, VF4, T3 HUD and BR3 exports plus a GPU"]
fn yoshimitsu_vs_bakuryu() -> Result<()> {
    let run = |opponent, args: &[&str]| capture("tag", opponent, &[&["--stage", "ttt:yoshimitsu-a"], args].concat());
    let duel = run("br3:bakuryu", &["--ai", "1,2", "--rounds", "1", "--frames", "5350"])?;
    assert_eq!(duel["fighters"], serde_json::json!(["YOSHIMITSU", "BAKURYU"]));
    assert_eq!(duel["phase"], "Over");
    for i in 0..2 {
        assert!(duel["hits"][i].as_u64().is_some_and(|n| n > 0));
    }
    let changing = run("br3:BAK:2", &["--no-intros", "--frames", "122", "--p2", "p+k,n*50"])?;
    assert_eq!(changing["motions"][1], "br3_beast_026");
    assert_eq!(changing["effect_frames"], 22);
    let transformed = run("br3:BAK:2", &["--no-intros", "--frames", "170", "--p2", "p+k,n*50"])?;
    assert_eq!(transformed["motions"][1], "br3_beast_000");
    let grab = run("br3:BAK", &["--no-intros", "--positions", "-0.42,0,0.42,0", "--frames", "143", "--p1", "n*3,1+3*3,n*220"])?;
    assert_eq!(grab["throws"][0], 1);
    Ok(())
}

#[test]
#[ignore = "needs DOA2 Hardcore, TTT, VF4, T3 HUD and BR3 exports plus a GPU"]
fn bakuryu_in_the_doa2_cage() -> Result<()> {
    let run = |args: &[&str]| capture("cage", "br3:bakuryu", args);
    let hit = run(&["--no-intros", "--frames", "186", "--p1", "f*90", "--p2", "p+k,n*9,l*10,k,n*30"])?;
    assert_eq!(hit["stage"], "DOA2 Stage 36");
    assert_eq!(hit["motions"][1], "br3_beast_160");
    assert_eq!(hit["hits"][1], 1);
    let grab = run(&["--stage", "doa2:stage36", "--no-intros", "--positions", "5.46,0,6.30,0", "--frames", "143", "--p1", "n*3,1+3*3,n*220"])?;
    assert_eq!(grab["throws"][0], 1);
    assert!(grab["walls"][1].as_u64().is_some_and(|n| n > 0));
    assert!(grab["positions"][1][0].as_f64().is_some_and(|x| x <= 6.374));
    let duel = run(&["--ai", "1,2", "--rounds", "1", "--frames", "5350"])?;
    assert_eq!(duel["phase"], "Over");
    assert_eq!(duel["ring_outs"], serde_json::json!([0, 0]));
    for i in 0..2 {
        assert!(duel["hits"][i].as_u64().is_some_and(|n| n > 0));
        assert!(duel["positions"][i][1].as_f64().is_some_and(|y| (y - 1.07).abs() < 0.001));
    }
    Ok(())
}

#[test]
#[ignore = "needs DOA2 Hardcore, TTT, VF4, T3 HUD and BR3 exports plus a GPU"]
fn yoshimitsu_cpu_responds_to_spacing_and_guard() -> Result<()> {
    let run = |args: &[&str]| capture("tactics", "br3:bakuryu", &[&["--stage", "doa2:stage36", "--no-intros", "--ai", "1"], args].concat());
    for positions in ["-1.6,0,1.6,0", "1.6,0,-1.6,0"] {
        let far = run(&["--positions", positions, "--frames", "320"])?;
        assert!(far["attacks_observed"][0].as_array().is_some_and(|a| a.iter().any(|m| m == "motion_2350")));
        assert!(far["hits"][0].as_u64().is_some_and(|n| n > 0));
    }
    let blocking = run(&["--p2", "g", "--frames", "800"])?;
    assert!(blocking["throws"][0].as_u64().is_some_and(|n| n > 0));
    assert_eq!(blocking["cpu_decisions"][1]["attacks"], 0);
    let crouching = run(&["--p2", "d+g", "--frames", "430"])?;
    assert!(crouching["hits"][0].as_u64().is_some_and(|n| n > 0));
    assert_eq!(crouching["cpu_decisions"][0]["throws"], 0);
    Ok(())
}

#[test]
#[ignore = "needs DOA2 Hardcore, TTT, VF4, T3 HUD and BR3 exports plus a GPU"]
fn advancing_punch_waits_for_the_arm_and_respects_distance() -> Result<()> {
    let run = |positions, frames| capture("reach", "br3:ALI", &["--stage", "doa2:stage36", "--no-intros", "--frames", frames, "--positions", positions, "--p2", "n*6,l+p,n*90"]);
    // Alice's advancing punch extends after frame 36. Yoshimitsu stands
    // still and automatically guards the mid when it actually reaches him.
    let close = "-0.42,0,0.42,0";
    let early = run(close, "136")?;
    assert_eq!(early["motions"][1], "br3_146");
    assert_eq!(early["blocks"][1], 0);
    assert_eq!(early["hits"][1], 0);
    let contact = run(close, "152")?;
    assert_eq!(contact["blocks"][1], 1);
    assert_eq!(contact["hits"][1], 0);
    let far = run("-2.25,0,2.25,0", "190")?;
    assert_eq!(far["attacks_observed"][1], serde_json::json!(["br3_146"]));
    assert_eq!(far["blocks"][1], 0);
    assert_eq!(far["hits"][1], 0);
    Ok(())
}
