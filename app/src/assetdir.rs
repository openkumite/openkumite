//! Where the native game keeps its paks: `--assets DIR`, else `OPENKUMITE_ASSETS` (either taken as given, with a leading
//! `~` for the home folder), else the first of [`places`] with a pak, else the per-user one.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The folder of the paks, from the command line, the environment (`env`), the executable's path and the OS
/// (`std::env::consts::OS`).
pub fn find(args: &[String], env: &dyn Fn(&str) -> Option<OsString>, exe: Option<&Path>, os: &str) -> anyhow::Result<PathBuf> {
    if let Some(i) = args.iter().position(|a| a == "--assets") {
        let dir = args.get(i + 1).ok_or_else(|| anyhow::anyhow!("--assets DIR: the folder the paks are kept in"))?;
        return given("--assets", dir.as_ref(), env);
    }
    if let Some(dir) = env("OPENKUMITE_ASSETS").filter(|v| !v.is_empty()) {
        return given("OPENKUMITE_ASSETS", &dir, env);
    }
    if let Some(dir) = places(env, exe, os).into_iter().find(|d| crate::paks::any(d)) {
        return Ok(dir);
    }
    user_place(env, os).ok_or_else(|| anyhow::anyhow!("there is no folder to keep games in: give one with --assets DIR"))
}

/// The per-user place of [`places`] (macOS `~/Library/Application Support/OpenKumite/assets`, Windows
/// `%APPDATA%\OpenKumite\assets`, elsewhere `$XDG_DATA_HOME/openkumite/assets`).
fn user_place(env: &dyn Fn(&str) -> Option<OsString>, os: &str) -> Option<PathBuf> {
    let var = |k: &str| env(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    match os {
        "macos" => home(env).map(|h| h.join("Library/Application Support/OpenKumite/assets")),
        "windows" => var("APPDATA").map(|a| a.join("OpenKumite").join("assets")),
        _ => var("XDG_DATA_HOME").filter(|d| d.is_absolute()).or_else(|| home(env).map(|h| h.join(".local/share"))).map(|d| d.join("openkumite/assets")),
    }
}

/// A folder given by hand (`what`): without the spaces around it, `~` the home folder; one that is not there is an
/// error.
fn given(what: &str, dir: &std::ffi::OsStr, env: &dyn Fn(&str) -> Option<OsString>) -> anyhow::Result<PathBuf> {
    let text = dir.to_string_lossy();
    let t = text.trim();
    let path = match t.strip_prefix('~').filter(|r| r.is_empty() || r.starts_with(['/', '\\'])) {
        Some(rest) => home(env).ok_or_else(|| anyhow::anyhow!("{what} {t}: no home folder for ~"))?.join(rest.trim_start_matches(['/', '\\'])),
        None if t.len() == text.len() => PathBuf::from(dir),
        None => PathBuf::from(t),
    };
    anyhow::ensure!(path.is_dir(), "{what}: there is no folder {}", path.display());
    Ok(path)
}

/// The home folder: `HOME`, else `USERPROFILE` (Windows).
fn home(env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    ["HOME", "USERPROFILE"].into_iter().find_map(|k| env(k).filter(|v| !v.is_empty())).map(PathBuf::from)
}

/// In order: `assets/` next to the executable (a portable install); macOS: the .app bundle's
/// `Contents/Resources/assets`, then `~/Library/Application Support/OpenKumite/assets`; Windows:
/// `%APPDATA%\OpenKumite\assets`; elsewhere `$XDG_DATA_HOME/openkumite/assets` (`~/.local/share`), then each of
/// `$XDG_DATA_DIRS` (`/usr/local/share:/usr/share`).
fn places(env: &dyn Fn(&str) -> Option<OsString>, exe: Option<&Path>, os: &str) -> Vec<PathBuf> {
    let var = |k: &str| env(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = home(env);
    let dir = exe.and_then(Path::parent);
    let mut out: Vec<PathBuf> = dir.map(|d| d.join("assets")).into_iter().collect();
    match os {
        "macos" => {
            // (a bundle's executable is <bundle>/Contents/MacOS/<name>)
            out.extend(dir.filter(|d| d.ends_with("Contents/MacOS")).and_then(Path::parent).map(|c| c.join("Resources/assets")));
            out.extend(home.map(|h| h.join("Library/Application Support/OpenKumite/assets")));
        }
        "windows" => out.extend(var("APPDATA").map(|a| a.join("OpenKumite").join("assets"))),
        _ => {
            out.extend(var("XDG_DATA_HOME").filter(|d| d.is_absolute()).or_else(|| home.map(|h| h.join(".local/share"))).map(|d| d.join("openkumite/assets")));
            let dirs = env("XDG_DATA_DIRS").filter(|v| !v.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
            out.extend(std::env::split_paths(&dirs).filter(|d| d.is_absolute()).map(|d| d.join("openkumite/assets")));
        }
    }
    out
}

// (its paths are unix ones)
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_first_place_with_a_pak() {
        let root = std::env::temp_dir().join(format!("openkumite_assetdir_test_{}", std::process::id()));
        let home = root.join("home");
        let exe = root.join("Game.app/Contents/MacOS/openkumite");
        let env = |k: &str| (k == "HOME").then(|| home.clone().into_os_string());
        let bundle = root.join("Game.app/Contents/Resources/assets");
        let user = home.join("Library/Application Support/OpenKumite/assets");
        let next = root.join("Game.app/Contents/MacOS/assets");
        assert_eq!(places(&env, Some(&exe), "macos"), [next.clone(), bundle.clone(), user.clone()]);
        // XDG's folders, and their defaults
        let xdg = |k: &str| match k {
            "XDG_DATA_HOME" => Some("/d".into()),
            "XDG_DATA_DIRS" => Some("/a:rel:/b".into()),
            _ => None,
        };
        let p = |s: &str| PathBuf::from(s);
        assert_eq!(places(&xdg, None, "linux"), [p("/d/openkumite/assets"), p("/a/openkumite/assets"), p("/b/openkumite/assets")]);
        let at = |k: &str| (k == "HOME").then(|| OsString::from("/h"));
        assert_eq!(places(&at, None, "freebsd"), [p("/h/.local/share/openkumite/assets"), p("/usr/local/share/openkumite/assets"), p("/usr/share/openkumite/assets")]);
        let win = |k: &str| (k == "APPDATA").then(|| OsString::from("/ad"));
        assert_eq!(places(&win, None, "windows"), [p("/ad/OpenKumite/assets")]);
        assert_eq!(user_place(&xdg, "linux"), Some(p("/d/openkumite/assets")));

        // the first with a pak, else the per-user one; --assets, then OPENKUMITE_ASSETS, taken as given
        let none: [String; 1] = ["openkumite".into()];
        assert_eq!(find(&none, &env, Some(&exe), "macos").unwrap(), user);
        assert!(find(&none, &|_| None, Some(&exe), "macos").is_err());
        std::fs::create_dir_all(bundle.join("paks")).unwrap();
        std::fs::create_dir_all(&user).unwrap();
        assert_eq!(find(&none, &env, Some(&exe), "macos").unwrap(), user, "an empty folder");
        std::fs::write(bundle.join("paks/demo.pak"), "").unwrap();
        assert_eq!(find(&none, &env, Some(&exe), "macos").unwrap(), bundle);
        let with_env = |k: &str| if k == "OPENKUMITE_ASSETS" { Some(bundle.clone().into_os_string()) } else { env(k) };
        let args = ["openkumite".to_string(), "--assets".into(), " ~/Library/Application Support/OpenKumite/assets ".into()];
        assert_eq!(find(&none, &with_env, None, "macos").unwrap(), bundle);
        assert_eq!(find(&args, &with_env, Some(&exe), "macos").unwrap(), user, "spaces trimmed, ~ the home folder");
        assert!(find(&args[..2], &env, Some(&exe), "macos").is_err());
        let gone = ["openkumite".to_string(), "--assets".into(), root.join("gone").display().to_string()];
        assert!(find(&gone, &env, Some(&exe), "macos").unwrap_err().to_string().contains("there is no folder"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
