//! Instant Play (from the Playnite overlay's `SteamInstantPlay`): start a Steam game's own program
//! directly instead of asking Steam to launch it. That skips Steam's launch step, including the cloud
//! sync that runs before the game starts. Steam itself still has to be running, because the game talks
//! to it (achievements, friends, DRM).
//!
//! A native Linux game is started as it is, with `SteamAppId` / `SteamGameId` set. A Windows game
//! goes through Proton in its own prefix (`compatdata/<appid>`), the one Steam made for it.

use crate::exefind::{self, Kind};
use crate::library::expand_tilde;
use crate::runner::{self, Wrapped};
use crate::steam::SteamGame;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The program and its arguments (without Morpheus's launch options).
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    /// The game's own program.
    pub exe: PathBuf,
    pub kind: Kind,
    /// What runs it: empty for a native game, else "Proton 9.0", ...
    pub via: String,
}

/// Has the game ever been run, by Steam or by Morpheus? Steam's own LastPlayed, the playtime Steam recorded for the
/// account, and what Morpheus saw all count.
pub fn ran_before(key: &str, steam_last_played: u64) -> bool {
    ran_before_with(steam_last_played, crate::playtime::last_played(key), crate::playtime::total(key).as_secs())
}

fn ran_before_with(steam_last_played: u64, morpheus_last_seen: u64, recorded_secs: u64) -> bool {
    steam_last_played > 0 || morpheus_last_seen > 0 || recorded_secs > 0
}

/// The program Instant Play starts for a game: the one picked by hand, else the best one in its folder.
pub fn find_exe(g: &SteamGame, exe_override: Option<&str>) -> Result<(PathBuf, Kind), String> {
    if !g.install_dir.is_dir() {
        return Err(format!("{} isn't where Steam says it is ({})", g.name, g.install_dir.display()));
    }
    if let Some(p) = exe_override.map(str::trim).filter(|p| !p.is_empty()) {
        let mut path = expand_tilde(p);
        if path.is_relative() {
            path = g.install_dir.join(path);
        }
        let kind = exefind::kind_of(&path).ok_or_else(|| format!("{} isn't a program Morpheus can start", path.display()))?;
        return Ok((path, kind));
    }
    let f = exefind::best_in(&g.install_dir, &[g.name.as_str()]).ok_or("Couldn't find the game's program in its folder. Pick it by hand in the game's panel.")?;
    Ok((f.exe, f.kind))
}

/// The plan, with the Windows part supplied by `windows` (so it can be tested without Steam).
pub fn plan_with(g: &SteamGame, exe_override: Option<&str>, windows: impl Fn(&Path) -> Result<Wrapped, String>) -> Result<Plan, String> {
    let (exe, kind) = find_exe(g, exe_override)?;
    let cwd = exe.parent().map(Path::to_path_buf).unwrap_or_else(|| g.install_dir.clone());
    let (argv, env, via) = match kind {
        Kind::Native => (
            vec![exe.to_string_lossy().into_owned()],
            vec![("SteamAppId".to_string(), g.appid.to_string()), ("SteamGameId".to_string(), g.appid.to_string())],
            String::new(),
        ),
        Kind::Windows => {
            let w = windows(&exe)?;
            (w.argv, w.env, w.via)
        }
    };
    Ok(Plan { argv, env, cwd, exe, kind, via })
}

pub fn plan(g: &SteamGame, exe_override: Option<&str>, proton: &str) -> Result<Plan, String> {
    let t0 = std::time::Instant::now();
    let found_at = std::cell::Cell::new(None);
    let runner_ms = std::cell::Cell::new(0u128);
    let r = plan_with(g, exe_override, |exe| {
        // plan_with has just finished the program search when it asks for the runner.
        found_at.set(Some(t0.elapsed()));
        let t = std::time::Instant::now();
        let w = runner::for_steam_game(g.appid, &g.install_dir, exe, proton);
        runner_ms.set(t.elapsed().as_millis());
        w
    });
    match &r {
        Ok(p) => {
            let search = found_at.get().unwrap_or_else(|| t0.elapsed()).as_millis();
            let how = if exe_override.is_some_and(|e| !e.trim().is_empty()) { "picked by hand" } else { "folder walk" };
            crate::launchlog::log(&format!(
                "  instant: program search {search} ms ({how}) -> {} [{:?}]; Proton/runtime lookup {} ms{}; total {} ms",
                p.exe.display(),
                p.kind,
                runner_ms.get(),
                if p.via.is_empty() { String::new() } else { format!(" -> {}", p.via) },
                t0.elapsed().as_millis()
            ));
        }
        Err(e) => crate::launchlog::log(&format!("  instant: no plan after {} ms: {e}", t0.elapsed().as_millis())),
    }
    r
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_game_that_never_ran_is_new() {
        assert!(!super::ran_before_with(0, 0, 0));
        assert!(super::ran_before_with(1_700_000_000, 0, 0));
        assert!(super::ran_before_with(0, 5, 0));
        assert!(super::ran_before_with(0, 0, 60));
    }

    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn game(dir: &Path) -> SteamGame {
        SteamGame { appid: 504230, name: "Celeste".into(), install_dir: dir.to_path_buf(), size_on_disk: 0, last_played: 0, cover: None, installed: true }
    }

    fn fake_windows(exe: &Path) -> Result<Wrapped, String> {
        Ok(Wrapped { argv: vec!["proton".into(), "run".into(), exe.to_string_lossy().into_owned()], env: vec![("X".into(), "1".into())], via: "Proton 9.0".into() })
    }

    #[test]
    fn a_native_game_is_started_as_it_is() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("Celeste");
        fs::create_dir_all(&d).unwrap();
        let exe = d.join("Celeste");
        fs::write(&exe, b"\x7fELF\x02\x01\x01\0....").unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        let p = plan_with(&game(&d), None, |_| Err("must not be asked".into())).unwrap();
        assert_eq!(p.argv, [exe.to_string_lossy().into_owned()]);
        assert_eq!(p.kind, Kind::Native);
        assert_eq!(p.cwd, d);
        assert!(p.env.contains(&("SteamAppId".to_string(), "504230".to_string())));
        assert!(p.env.contains(&("SteamGameId".to_string(), "504230".to_string())));
    }

    #[test]
    fn a_windows_game_goes_through_the_runner() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("Celeste");
        fs::create_dir_all(d.join("bin")).unwrap();
        fs::write(d.join("bin/Celeste.exe"), b"MZ").unwrap();
        let p = plan_with(&game(&d), None, fake_windows).unwrap();
        assert_eq!(p.argv[..2], ["proton".to_string(), "run".to_string()]);
        assert_eq!(p.exe, d.join("bin/Celeste.exe"));
        assert_eq!(p.cwd, d.join("bin"));
        assert_eq!((p.kind, p.via.as_str()), (Kind::Windows, "Proton 9.0"));
    }

    #[test]
    fn a_runner_error_is_passed_on() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("G");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("G.exe"), b"MZ").unwrap();
        let err = plan_with(&game(&d), None, |_| Err("No Proton found".into())).unwrap_err();
        assert_eq!(err, "No Proton found");
    }

    #[test]
    fn the_program_can_be_picked_by_hand() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("G");
        fs::create_dir_all(d.join("sub")).unwrap();
        fs::write(d.join("G.exe"), b"MZ").unwrap();
        fs::write(d.join("sub/Other.exe"), b"MZ").unwrap();
        // relative to the game folder
        assert_eq!(find_exe(&game(&d), Some("sub/Other.exe")).unwrap().0, d.join("sub/Other.exe"));
        // absolute
        let abs = d.join("sub/Other.exe");
        assert_eq!(find_exe(&game(&d), Some(abs.to_str().unwrap())).unwrap().0, abs);
        // not a program
        fs::write(d.join("readme.txt"), b"x").unwrap();
        assert!(find_exe(&game(&d), Some("readme.txt")).is_err());
        // blank means automatic
        assert_eq!(find_exe(&game(&d), Some("  ")).unwrap().0, d.join("G.exe"));
    }

    #[test]
    fn a_missing_folder_or_program_is_explained() {
        let t = tempfile::tempdir().unwrap();
        assert!(find_exe(&game(&t.path().join("gone")), None).unwrap_err().contains("isn't where Steam says"));
        let empty = t.path().join("Empty");
        fs::create_dir_all(&empty).unwrap();
        assert!(find_exe(&game(&empty), None).unwrap_err().contains("Pick it by hand"));
    }
}
