//! End-to-end check with original-disc exports and a GPU. Run with OPENKUMITE_ASSETS set to the pack root.
use anyhow::{ensure, Result};
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

#[test]
#[ignore = "needs TTT, VF4, T3 HUD and BR3 exports plus a GPU"]
fn yoshimitsu_vs_bakuryu() -> Result<()> {
    let root = PathBuf::from(std::env::var("OPENKUMITE_ASSETS")?);
    let work = std::env::temp_dir().join(format!("openkumite_br3_cross_{}", std::process::id()));
    fs::create_dir_all(&work)?;
    let run = |opponent: &str, args: &[&str]| -> Result<Value> {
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
        Ok(result)
    };
    let duel = run("br3:bakuryu", &["--ai", "1,2", "--rounds", "1", "--frames", "5350"])?;
    assert_eq!(duel["fighters"], serde_json::json!(["YOSHIMITSU", "BAKURYU"]));
    assert_eq!(duel["phase"], "Over");
    for i in 0..2 {
        assert!(duel["hits"][i].as_u64().is_some_and(|n| n > 0));
    }
    let transformed = run("br3:BAK:2", &["--no-intros", "--frames", "122", "--p2", "p+k,n*50"])?;
    assert_eq!(transformed["motions"][1], "br3_beast_000");
    let grab = run("br3:BAK", &["--no-intros", "--positions", "-0.42,0,0.42,0", "--frames", "143", "--p1", "n*3,1+3*3,n*220"])?;
    assert_eq!(grab["throws"][0], 1);
    fs::remove_dir_all(work)?;
    Ok(())
}
