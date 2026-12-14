//! End-to-end check with original-disc exports and a GPU. Run with OPENKUMITE_ASSETS set to the pack root.
use anyhow::{ensure, Result};
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

fn capture(name: &str, opponent: &str, args: &[&str]) -> Result<Value> {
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
    fs::remove_file(shot)?;
    fs::remove_file(report)?;
    fs::remove_dir_all(work)?;
    Ok(result)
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
