//! Starting Windows programs on Linux, for dropped `.exe` files and for Steam Instant Play.
//!
//! Three ways, tried in this order for a local game:
//!   1. **Proton** through the Steam Linux Runtime, exactly how Steam (and `morpheus-proton.sh`) starts it.
//!      Used first when you picked a Proton in Settings, and for every Steam game.
//!   2. **umu-run** (umu-launcher): Proton without Steam, it downloads what it needs.
//!   3. **Wine**.
//!
//! Nothing here starts a process; it only works out the command and the environment.

use crate::compat;
use crate::launch::find_in_path;
use crate::steam;
use crate::vdf;
use std::path::{Path, PathBuf};

/// A program's command line (program first) and the environment it needs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Wrapped {
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
    /// A short description for the status bar ("Proton-GE", "umu-run", "Wine").
    pub via: String,
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Where a local game's Wine prefix lives.
pub fn prefix_dir(game_id: &str) -> PathBuf {
    if let Some(p) = crate::heroic::prefix_of(game_id) {
        return p;
    }
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/prefixes").join(game_id)
}

/// The Proton picked in Settings, if it is a real Proton folder.
pub fn explicit_proton(configured: &str) -> Option<PathBuf> {
    let c = configured.trim();
    if c.is_empty() {
        return None;
    }
    let p = crate::library::expand_tilde(c);
    compat::is_proton(&p).then_some(p)
}

/// Proton for a game without a preference of its own: the one picked in Settings, else the one the
/// compatibility tool runs underneath, else the newest found (GE / CachyOS builds first).
pub fn pick_proton(configured: &str) -> Option<PathBuf> {
    if let Some(p) = explicit_proton(configured) {
        return Some(p);
    }
    if let Ok(text) = std::fs::read_to_string(compat::data_dir().join("real_proton")) {
        let p = PathBuf::from(text.lines().next().unwrap_or("").trim());
        if compat::is_proton(&p) {
            return Some(p);
        }
    }
    compat::find_protons().into_iter().next()
}

/// The tool name Steam has for a game in `config.vdf` (`CompatToolMapping`): the game's own entry,
/// else the global default (entry "0"). Empty names mean "no tool chosen".
pub fn mapping_name(config_vdf: &str, appid: u32) -> Option<String> {
    let doc = vdf::parse(config_vdf).ok()?;
    let map = doc.get("InstallConfigStore")?.get("Software")?.get("Valve")?.get("Steam")?.get("CompatToolMapping")?;
    for key in [appid.to_string(), "0".to_string()] {
        if let Some(name) = map.get(&key).and_then(|e| e.str("name")) {
            if !name.trim().is_empty() {
                return Some(name.trim().to_string());
            }
        }
    }
    None
}

fn folder_lower(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// The folder of a Steam tool name: GE-Proton / CachyOS builds are named like their folder,
/// Valve's are "proton_9", "proton_experimental", "proton_hotfix" for "Proton 9.0", "Proton - Experimental", ...
pub fn tool_folder(name: &str, protons: &[PathBuf]) -> Option<PathBuf> {
    let lname = name.to_ascii_lowercase();
    if let Some(p) = protons.iter().find(|p| folder_lower(p) == lname) {
        return Some(p.clone());
    }
    let rest = lname.strip_prefix("proton_")?;
    if rest == "experimental" || rest == "hotfix" {
        return protons.iter().find(|p| folder_lower(p).starts_with("proton") && folder_lower(p).contains(rest)).cloned();
    }
    if rest.chars().all(|c| c.is_ascii_digit()) && !rest.is_empty() {
        let want = format!("proton {rest}");
        return protons.iter().find(|p| {
            let f = folder_lower(p);
            f == want || f.starts_with(&format!("{want}."))
        }).cloned();
    }
    None
}

/// The Proton Steam itself would use for this game, when it can be found.
pub fn steam_tool(steam_root: &Path, appid: u32) -> Option<PathBuf> {
    let text = std::fs::read_to_string(steam_root.join("config/config.vdf")).ok()?;
    let name = mapping_name(&text, appid)?;
    tool_folder(&name, &compat::find_protons())
}

/// The Steam Linux Runtime a Proton asks for (`require_tool_appid` in its toolmanifest.vdf).
/// `Ok(None)`: this Proton needs none.
pub fn runtime_dir(proton: &Path, libraries: &[PathBuf]) -> Result<Option<PathBuf>, String> {
    let text = std::fs::read_to_string(proton.join("toolmanifest.vdf")).unwrap_or_default();
    let Some(appid) = vdf::parse(&text).ok().and_then(|d| d.get("manifest").and_then(|m| m.str("require_tool_appid")).map(str::to_string)) else {
        return Ok(None);
    };
    for lib in libraries {
        let Ok(manifest) = std::fs::read_to_string(lib.join(format!("appmanifest_{appid}.acf"))) else { continue };
        let Some(dir) = vdf::parse(&manifest).ok().and_then(|d| d.get("AppState").and_then(|a| a.str("installdir")).map(str::to_string)) else { continue };
        let rt = lib.join("common").join(dir);
        if rt.join("_v2-entry-point").is_file() {
            return Ok(Some(rt));
        }
    }
    let name = proton.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Err(format!("The Steam Linux Runtime (app {appid}) that {name} needs isn't installed. Start any Proton game once from Steam, or install it from Steam's Tools."))
}

/// `proton waitforexitandrun <exe>` the way Steam starts it: through the runtime's entry point, with
/// the `STEAM_COMPAT_*` variables Proton reads.
///
/// * `data_path`: the prefix folder (`compatdata/<appid>` for a Steam game).
/// * `install_path`: the game's folder.
/// * `appid`: set for Steam games (it also becomes `SteamAppId` / `SteamGameId`).
pub fn proton_command(proton: &Path, steam_root: &Path, data_path: &Path, install_path: &Path, appid: Option<u32>, exe: &Path) -> Result<Wrapped, String> {
    let libs = steam::library_dirs(steam_root);
    let rt = runtime_dir(proton, &libs)?;
    let _ = std::fs::create_dir_all(data_path); // Proton refuses to start without it

    let mut env: Vec<(String, String)> = vec![
        ("STEAM_COMPAT_DATA_PATH".into(), s(data_path)),
        ("STEAM_COMPAT_CLIENT_INSTALL_PATH".into(), s(steam_root)),
        ("STEAM_COMPAT_INSTALL_PATH".into(), s(install_path)),
        ("STEAM_COMPAT_PROTON".into(), "1".into()),
    ];
    let roots: Vec<String> = libs.iter().filter_map(|l| l.parent()).map(s).collect();
    if !roots.is_empty() {
        env.push(("STEAM_COMPAT_LIBRARY_PATHS".into(), roots.join(":")));
    }
    let mut mounts = vec![s(install_path)];
    let mut tools = vec![s(proton)];
    if let Some(r) = &rt {
        mounts.push(s(r));
        tools.push(s(r));
    }
    env.push(("STEAM_COMPAT_MOUNTS".into(), mounts.join(":")));
    env.push(("STEAM_COMPAT_TOOL_PATHS".into(), tools.join(":")));
    if let Some(id) = appid {
        env.push(("STEAM_COMPAT_APP_ID".into(), id.to_string()));
        env.push(("SteamAppId".into(), id.to_string()));
        env.push(("SteamGameId".into(), id.to_string()));
    }
    env.push(("STEAM_COMPAT_SHADER_PATH".into(), s(&shader_path(data_path, appid))));

    let mut argv: Vec<String> = Vec::new();
    if let Some(r) = &rt {
        argv.push(s(&r.join("_v2-entry-point")));
        argv.push("--verb=waitforexitandrun".into());
        argv.push("--".into());
    }
    argv.push(s(&proton.join("proton")));
    argv.push("waitforexitandrun".into());
    argv.push(s(exe));
    let via = proton.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Proton".into());
    Ok(Wrapped { argv, env, via })
}

/// Where the per-game shader cache goes. proton-cachyos ignores PROTON_LOCAL_SHADER_CACHE when
/// this isn't set. A Steam game uses `shadercache/<appid>` in the library that holds its prefix,
/// as Steam does; any other game keeps the cache inside its own prefix.
fn shader_path(data_path: &Path, appid: Option<u32>) -> PathBuf {
    match (appid, data_path.parent().and_then(Path::parent)) {
        (Some(id), Some(steamapps)) => steamapps.join("shadercache").join(id.to_string()),
        _ => data_path.join("shadercache"),
    }
}

/// The Steam install a game folder belongs to (the one whose libraries hold it), else the first.
pub fn steam_root_for(install_dir: &Path) -> Option<PathBuf> {
    let roots = steam::steam_roots();
    roots
        .iter()
        .find(|r| steam::library_dirs(r).iter().any(|l| install_dir.starts_with(l)))
        .or_else(|| roots.first())
        .cloned()
}

/// A Steam game's Windows executable through Proton, in the game's own prefix (`compatdata/<appid>`).
/// Proton: the one picked in Settings, else the one Steam has for this game, else any found.
pub fn for_steam_game(appid: u32, install_dir: &Path, exe: &Path, configured: &str) -> Result<Wrapped, String> {
    let t0 = std::time::Instant::now();
    let root = steam_root_for(install_dir).ok_or("Steam isn't installed")?;
    let (proton, chosen_by) = if let Some(p) = explicit_proton(configured) {
        (p, "picked in Settings")
    } else if let Some(p) = steam_tool(&root, appid) {
        (p, "the one Steam has for this game")
    } else if let Some(p) = pick_proton(configured) {
        (p, "automatic pick (Steam has none set for this game)")
    } else {
        return Err("No Proton found. Install one from Steam (Tools) or pick one in Settings → Library → Instant Play.".into());
    };
    crate::launchlog::log(&format!("  runner: {} ({chosen_by}), found in {} ms", proton.display(), t0.elapsed().as_millis()));
    // compatdata lives in the library the game is installed in: <library>/steamapps/common/<game>.
    let steamapps = install_dir.parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_else(|| root.join("steamapps"));
    let data = steamapps.join("compatdata").join(appid.to_string());
    crate::launchlog::storage("game folder", install_dir);
    crate::launchlog::storage("prefix folder", &data);
    crate::launchlog::prefix_state(&data, &proton);
    let t1 = std::time::Instant::now();
    let w = proton_command(&proton, &root, &data, install_dir, Some(appid), exe);
    crate::launchlog::log(&format!("  runner: command built in {} ms", t1.elapsed().as_millis()));
    w
}

fn umu_command(prefix: &Path, proton: Option<&Path>, exe: &Path) -> Option<Wrapped> {
    let umu = find_in_path("umu-run")?;
    let mut env = vec![("WINEPREFIX".to_string(), s(prefix)), ("GAMEID".to_string(), "umu-0".to_string())];
    if let Some(p) = proton {
        env.push(("PROTONPATH".into(), s(p)));
    }
    Some(Wrapped { argv: vec![s(&umu), s(exe)], env, via: "umu-run".into() })
}

fn wine_command(prefix: &Path, exe: &Path) -> Option<Wrapped> {
    let wine = find_in_path("wine")?;
    Some(Wrapped { argv: vec![s(&wine), s(exe)], env: vec![("WINEPREFIX".into(), s(prefix))], via: "Wine".into() })
}

/// A local game's `.exe`: its own prefix under `~/.local/share/morpheus/prefixes/<id>`.
pub fn for_local_exe(game_id: &str, exe: &Path, configured: &str) -> Result<Wrapped, String> {
    let prefix = prefix_dir(game_id);
    let dir = exe.parent().unwrap_or(Path::new("/")).to_path_buf();
    let root = steam::steam_roots().into_iter().next();
    let via_proton = |p: &Path| -> Option<Result<Wrapped, String>> { root.as_ref().map(|r| proton_command(p, r, &prefix, &dir, None, exe)) };

    // A Proton you picked beats everything else.
    let explicit = explicit_proton(configured);
    // Heroic games go through umu-run, as Heroic starts them; the direct way below is only the fallback.
    if game_id.starts_with(crate::heroic::ID_PREFIX) {
        let p = explicit.clone().or_else(|| crate::heroic::proton_of(game_id));
        if let Some(w) = umu_command(&prefix, p.as_deref(), exe) {
            return Ok(w);
        }
    }
    if let Some(p) = &explicit {
        if let Some(r) = via_proton(p) {
            return r;
        }
    }
    // A Heroic game keeps the Proton Heroic set for it: its prefix was made with that one.
    if explicit.is_none() {
        if let Some(p) = crate::heroic::proton_of(game_id) {
            crate::launchlog::log(&format!("  runner: Heroic's Proton for this game: {}", p.display()));
            if let Some(w) = umu_command(&prefix, Some(&p), exe) {
                return Ok(w);
            }
            if let Some(r) = via_proton(&p) {
                return r;
            }
        }
    }
    if let Some(w) = umu_command(&prefix, explicit.as_deref(), exe) {
        return Ok(w);
    }
    if let Some(p) = pick_proton(configured) {
        if let Some(r) = via_proton(&p) {
            return r;
        }
    }
    wine_command(&prefix, exe).ok_or_else(|| {
        "Nothing to run a Windows program with. Install umu-launcher (umu-run), or Steam with a Proton, or Wine, or write the command yourself, e.g. `wine game.exe`.".to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(p: &Path, text: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn env<'a>(w: &'a Wrapped, k: &str) -> Option<&'a str> {
        w.env.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str())
    }

    /// A Steam folder with a Proton that needs the sniper runtime, and the runtime itself.
    fn fake_steam(with_runtime: bool) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("Steam");
        let proton = root.join("steamapps/common/Proton 9.0");
        write(&proton.join("proton"), "#!/bin/sh\n");
        write(&proton.join("toolmanifest.vdf"), "\"manifest\"\n{\n\t\"version\" \"2\"\n\t\"commandline\" \"/proton %verb%\"\n\t\"require_tool_appid\" \"1628350\"\n}\n");
        if with_runtime {
            write(&root.join("steamapps/appmanifest_1628350.acf"), "\"AppState\"\n{\n\t\"appid\" \"1628350\"\n\t\"installdir\" \"SteamLinuxRuntime_sniper\"\n}\n");
            write(&root.join("steamapps/common/SteamLinuxRuntime_sniper/_v2-entry-point"), "#!/bin/sh\n");
        }
        (t, root, proton)
    }

    #[test]
    fn proton_runs_through_the_steam_linux_runtime() {
        let (t, root, proton) = fake_steam(true);
        let game = root.join("steamapps/common/Hades");
        let data = root.join("steamapps/compatdata/1145360");
        let exe = game.join("Hades.exe");
        let w = proton_command(&proton, &root, &data, &game, Some(1145360), &exe).unwrap();
        let rt = root.join("steamapps/common/SteamLinuxRuntime_sniper");
        assert_eq!(
            w.argv,
            [
                s(&rt.join("_v2-entry-point")),
                "--verb=waitforexitandrun".to_string(),
                "--".to_string(),
                s(&proton.join("proton")),
                "waitforexitandrun".to_string(),
                s(&exe)
            ]
        );
        assert_eq!(env(&w, "STEAM_COMPAT_DATA_PATH"), Some(s(&data).as_str()));
        assert_eq!(env(&w, "STEAM_COMPAT_CLIENT_INSTALL_PATH"), Some(s(&root).as_str()));
        assert_eq!(env(&w, "STEAM_COMPAT_INSTALL_PATH"), Some(s(&game).as_str()));
        assert_eq!(env(&w, "SteamAppId"), Some("1145360"));
        assert_eq!(env(&w, "SteamGameId"), Some("1145360"));
        assert_eq!(env(&w, "STEAM_COMPAT_APP_ID"), Some("1145360"));
        assert_eq!(env(&w, "STEAM_COMPAT_SHADER_PATH"), Some(s(&root.join("steamapps/shadercache/1145360")).as_str()));
        assert_eq!(env(&w, "STEAM_COMPAT_TOOL_PATHS"), Some(format!("{}:{}", s(&proton), s(&rt)).as_str()));
        assert!(env(&w, "STEAM_COMPAT_MOUNTS").unwrap().contains("SteamLinuxRuntime_sniper"));
        assert_eq!(env(&w, "STEAM_COMPAT_LIBRARY_PATHS"), Some(s(&root).as_str()));
        assert!(data.is_dir(), "Proton needs the prefix folder to exist");
        assert_eq!(w.via, "Proton 9.0");
        drop(t);
    }

    #[test]
    fn a_game_without_an_app_id_gets_no_steam_variables() {
        let (_t, root, proton) = fake_steam(true);
        let exe = root.join("Games/x.exe");
        let w = proton_command(&proton, &root, &root.join("prefix"), &root.join("Games"), None, &exe).unwrap();
        assert_eq!(env(&w, "SteamAppId"), None);
        assert_eq!(env(&w, "STEAM_COMPAT_APP_ID"), None);
        assert!(env(&w, "STEAM_COMPAT_SHADER_PATH").is_some_and(|p| p.ends_with("/shadercache")));
    }

    #[test]
    fn a_proton_without_a_runtime_requirement_runs_plain() {
        let (_t, root, proton) = fake_steam(false);
        write(&proton.join("toolmanifest.vdf"), "\"manifest\"\n{\n\t\"version\" \"2\"\n}\n");
        let exe = root.join("g/x.exe");
        let w = proton_command(&proton, &root, &root.join("p"), &root.join("g"), None, &exe).unwrap();
        assert_eq!(w.argv, [s(&proton.join("proton")), "waitforexitandrun".to_string(), s(&exe)]);
    }

    #[test]
    fn a_missing_runtime_is_explained() {
        let (_t, root, proton) = fake_steam(false);
        let err = proton_command(&proton, &root, &root.join("p"), &root.join("g"), None, &root.join("g/x.exe")).unwrap_err();
        assert!(err.contains("Steam Linux Runtime") && err.contains("1628350") && err.contains("Proton 9.0"), "{err}");
    }

    #[test]
    fn an_explicit_proton_must_be_a_real_proton_folder() {
        let (_t, root, proton) = fake_steam(true);
        assert_eq!(explicit_proton(proton.to_str().unwrap()), Some(proton));
        assert_eq!(explicit_proton(""), None);
        assert_eq!(explicit_proton(root.to_str().unwrap()), None);
        assert_eq!(explicit_proton("/definitely/not/here"), None);
    }

    #[test]
    fn steam_tool_names_map_to_folders() {
        let list: Vec<PathBuf> = ["GE-Proton9-27", "Proton 9.0-4", "Proton 8.0", "Proton - Experimental", "Proton Hotfix"]
            .iter()
            .map(|n| PathBuf::from("/tools").join(n))
            .collect();
        let name = |p: Option<PathBuf>| p.and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
        assert_eq!(name(tool_folder("GE-Proton9-27", &list)).as_deref(), Some("GE-Proton9-27"));
        assert_eq!(name(tool_folder("proton_9", &list)).as_deref(), Some("Proton 9.0-4"));
        assert_eq!(name(tool_folder("proton_8", &list)).as_deref(), Some("Proton 8.0"));
        assert_eq!(name(tool_folder("proton_experimental", &list)).as_deref(), Some("Proton - Experimental"));
        assert_eq!(name(tool_folder("proton_hotfix", &list)).as_deref(), Some("Proton Hotfix"));
        assert_eq!(tool_folder("proton_7", &list), None);
        assert_eq!(tool_folder("something-else", &list), None);
    }

    #[test]
    fn config_vdf_gives_the_game_tool_or_the_default() {
        let cfg = "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"CompatToolMapping\"\n\t\t\t\t{\n\t\t\t\t\t\"0\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"proton_experimental\"\n\t\t\t\t\t}\n\t\t\t\t\t\"1145360\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"GE-Proton9-27\"\n\t\t\t\t\t}\n\t\t\t\t\t\"620\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n";
        assert_eq!(mapping_name(cfg, 1145360).as_deref(), Some("GE-Proton9-27"));
        assert_eq!(mapping_name(cfg, 999).as_deref(), Some("proton_experimental")); // the default
        assert_eq!(mapping_name(cfg, 620).as_deref(), Some("proton_experimental")); // empty name: the default
        assert_eq!(mapping_name("not vdf {", 1), None);
        assert_eq!(mapping_name("\"InstallConfigStore\"\n{\n}\n", 1), None);
    }

    #[test]
    fn local_programs_get_their_own_prefix() {
        assert!(prefix_dir("abc").ends_with("morpheus/prefixes/abc"));
    }
}
