//! Imports the Epic and GOG games installed with the Heroic Games Launcher (native or Flatpak) as local games.
//!
//! Each runs like any other local game (Morpheus's Proton, upscaler, ReShade). Ids are `heroic-epic-<app>` /
//! `heroic-gog-<id>`. A game removed from Morpheus stays removed (`heroic_seen.txt`); one uninstalled in Heroic goes.

use crate::library::LocalGame;
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const ID_PREFIX: &str = "heroic-";
const STORES: [&str; 2] = ["heroic-epic-", "heroic-gog-"];
/// Platforms 0.13.293 and older gave Heroic games: a store is a library, not a platform.
pub const OLD_PLATFORMS: [&str; 2] = ["Epic Games", "GOG"];

/// "Epic" / "GOG" for a game imported from Heroic.
pub fn store_name(id: &str) -> Option<&'static str> {
    [("heroic-epic-", "Epic"), ("heroic-gog-", "GOG")].into_iter().find(|(p, _)| id.starts_with(p)).map(|(_, n)| n)
}

fn roots() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(c) = dirs::config_dir() {
        v.push(c.join("heroic"));
    }
    if let Some(h) = dirs::home_dir() {
        v.push(h.join(".var/app/com.heroicgameslauncher.hgl/config/heroic"));
    }
    v.retain(|p| p.is_dir());
    v
}

fn json(p: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

fn seen_path() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/heroic_seen.txt")
}

pub fn load_seen() -> HashSet<String> {
    std::fs::read_to_string(seen_path()).unwrap_or_default().lines().map(str::to_string).collect()
}

pub fn save_seen(ids: &HashSet<String>) {
    let p = seen_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, ids.iter().map(String::as_str).collect::<Vec<_>>().join("\n"));
}

/// An installed game and its artwork's address.
pub struct Game {
    pub game: LocalGame,
    pub art: String,
}

#[derive(Default)]
pub struct Found {
    pub games: Vec<Game>,
    /// Id prefixes of the stores whose install list was read: only their games may be dropped.
    pub read: Vec<&'static str>,
}

/// The title and art of `app` in a store's library cache.
fn library_entry(root: &Path, file: &str, list: &str, app: &str) -> (String, String) {
    let lib = json(&root.join("store_cache").join(file)).unwrap_or_default();
    let e = lib[list].as_array().and_then(|a| a.iter().find(|g| text(g, "app_name") == app)).cloned().unwrap_or_default();
    let art = if text(&e, "art_square").is_empty() { text(&e, "art_cover") } else { text(&e, "art_square") };
    (text(&e, "title").to_string(), art.to_string())
}

fn local(prefix: &str, app: &str, name: String, exe: PathBuf, dir: &Path, args: &str) -> LocalGame {
    LocalGame {
        id: format!("{prefix}{app}"),
        name,
        command: exe.to_string_lossy().into_owned(),
        args: args.to_string(),
        workdir: dir.to_string_lossy().into_owned(),
        ..Default::default()
    }
}

pub fn scan() -> Found {
    scan_in(&roots())
}

fn scan_in(roots: &[PathBuf]) -> Found {
    let mut found = Found::default();
    for root in roots {
        let [epic, gog] = STORES;
        if let Some(Value::Object(list)) = json(&root.join("legendaryConfig/legendary/installed.json")) {
            found.read.push(epic);
            for (app, g) in list {
                let dir = PathBuf::from(text(&g, "install_path"));
                let exe = dir.join(text(&g, "executable").replace('\\', "/").trim_start_matches('/'));
                if g["is_dlc"].as_bool() == Some(true) || text(&g, "platform").eq_ignore_ascii_case("mac") || !exe.is_file() {
                    continue;
                }
                let (_, art) = library_entry(root, "legendary_library.json", "library", &app);
                let name = text(&g, "title").to_string();
                found.games.push(Game { game: local(epic, &app, name, exe, &dir, text(&g, "launch_parameters")), art });
            }
        }
        if let Some(list) = json(&root.join("gog_store/installed.json")).and_then(|v| v["installed"].as_array().cloned()) {
            found.read.push(gog);
            for g in list {
                let (app, dir) = (text(&g, "appName").to_string(), PathBuf::from(text(&g, "install_path")));
                if app.is_empty() || g["is_dlc"].as_bool() == Some(true) || !dir.is_dir() {
                    continue;
                }
                let (mut name, art) = library_entry(root, "gog_library.json", "games", &app);
                if name.is_empty() {
                    name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| app.clone());
                }
                // Linux builds have start.sh; Windows ones name their program in goggame-<id>.info.
                let start = dir.join("start.sh");
                let exe = if start.is_file() { Some(start) } else { crate::exefind::best_in(&dir, &[&name]).map(|f| f.exe) };
                let Some(exe) = exe else { continue };
                found.games.push(Game { game: local(gog, &app, name, exe, &dir, ""), art });
            }
        }
        for (prefix, file, list, runner) in [(epic, "legendary_library.json", "library", "legendary"), (gog, "gog_library.json", "games", "gog")] {
            if !found.read.contains(&prefix) && !root.join("store_cache").join(file).is_file() {
                continue;
            }
            let lib = json(&root.join("store_cache").join(file)).unwrap_or_default();
            for e in lib[list].as_array().into_iter().flatten() {
                let (app, name) = (text(e, "app_name"), text(e, "title"));
                let id = format!("{prefix}{app}");
                if app.is_empty() || name.is_empty() || app == "gog-redist" || e["is_installed"].as_bool() == Some(true) || e["install"]["is_dlc"].as_bool() == Some(true) || found.games.iter().any(|g| g.game.id == id) {
                    continue;
                }
                let art = if text(e, "art_square").is_empty() { text(e, "art_cover") } else { text(e, "art_square") };
                let game = LocalGame { id, name: name.to_string(), command: format!("{LINK}{app}&runner={runner}"), ..Default::default() };
                found.games.push(Game { game, art: art.to_string() });
            }
        }
    }
    found
}

/// The command of a game that isn't installed: Heroic opens it and offers to install it.
pub const LINK: &str = "heroic://launch?appName=";

pub fn open_link(url: &str) -> std::io::Result<()> {
    let mut child = std::process::Command::new("xdg-open").arg(url).spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// What the last achievement request of a game said when it failed.
static FAILED: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

fn set_failure(id: &str, why: Option<&str>) {
    if let Ok(mut f) = FAILED.lock() {
        f.retain(|(a, _)| a != id);
        f.extend(why.map(|w| (id.to_string(), w.to_string())));
    }
}

/// The line the achievement window shows while it has nothing for a Heroic game.
pub fn achievement_note(id: &str) -> String {
    if let Some(why) = FAILED.lock().ok().and_then(|f| f.iter().find(|(a, _)| a == id).map(|(_, w)| w.clone())) {
        return format!("Couldn't get the achievements: {why}");
    }
    let base = match (id.strip_prefix("heroic-epic-"), id.strip_prefix("heroic-gog-")) {
        (Some(app), _) => achievement_dir(app),
        (_, Some(app)) => gog_achievement_dir(app),
        _ => return String::new(),
    };
    if base.join("schema/achievements.json").is_file() { "No achievements found for this game.".into() } else { "Fetching the achievement list\u{2026}".into() }
}

/// Downloads a cover once; "" when there is none or it failed.
pub fn cover(id: &str, url: &str) -> String {
    if !url.starts_with("http") {
        return String::new();
    }
    let Some(dir) = dirs::data_dir().map(|d| d.join("morpheus/heroic_covers")) else { return String::new() };
    let path = dir.join(format!("{id}.jpg"));
    if !path.is_file() {
        let _ = std::fs::create_dir_all(&dir);
        let part = path.with_extension("part");
        let ok = std::process::Command::new("curl").args(["-sSLf", "--max-time", "15", "-o"]).arg(&part).arg(url).status().is_ok_and(|s| s.success());
        if !ok || std::fs::rename(&part, &path).is_err() {
            return String::new();
        }
    }
    path.to_string_lossy().into_owned()
}

/// Heroic's own Proton prefix for an imported game, so its saves are still there. None for a plain Wine prefix.
pub fn prefix_of(game_id: &str) -> Option<PathBuf> {
    let app = STORES.iter().find_map(|p| game_id.strip_prefix(p))?;
    roots().iter().find_map(|r| {
        let cfg = json(&r.join("GamesConfig").join(format!("{app}.json")))?;
        let prefix = PathBuf::from(text(&cfg[app], "winePrefix"));
        prefix.join("pfx").is_dir().then_some(prefix)
    })
}

/// The Proton Heroic is set to use for this game (its folder). None for Wine, or when it is gone.
pub fn proton_of(game_id: &str) -> Option<PathBuf> {
    proton_in(&roots(), game_id)
}

fn proton_in(roots: &[PathBuf], game_id: &str) -> Option<PathBuf> {
    let app = STORES.iter().find_map(|p| game_id.strip_prefix(p))?;
    roots.iter().find_map(|r| {
        let cfg = json(&r.join("GamesConfig").join(format!("{app}.json")))?;
        let wine = &cfg[app]["wineVersion"];
        if text(wine, "type") != "proton" {
            return None;
        }
        // `bin` is the `proton` script inside the Proton folder.
        let dir = Path::new(text(wine, "bin")).parent()?.to_path_buf();
        crate::compat::is_proton(&dir).then_some(dir)
    })
}

// ---- Epic through `legendary` (the program Heroic itself uses)

/// `legendary` and the settings folder holding Heroic's Epic login.
fn legendary() -> Option<(PathBuf, PathBuf)> {
    let config = roots().into_iter().map(|r| r.join("legendaryConfig/legendary")).find(|c| c.join("user.json").is_file())?;
    Some((tool("legendary")?, config))
}

/// A helper program from `PATH`, or the copy bundled with Heroic (native or Flatpak).
fn tool(name: &str) -> Option<PathBuf> {
    crate::launch::find_in_path(name).or_else(|| bundled(name).into_iter().find(|p| p.is_file()))
}

/// Where Heroic's packages keep their helpers. Current versions use `bin/x64/linux`, older ones `bin/linux`.
fn bundled(name: &str) -> Vec<PathBuf> {
    let mut apps: Vec<PathBuf> = ["/opt/Heroic", "/opt/heroic", "/opt/heroic-games-launcher", "/usr/lib/heroic", "/usr/lib/heroic-games-launcher", "/usr/share/heroic"].map(PathBuf::from).to_vec();
    let flatpak = "com.heroicgameslauncher.hgl/current/active/files/bin/heroic";
    apps.push(Path::new("/var/lib/flatpak/app").join(flatpak));
    apps.extend(dirs::home_dir().map(|h| h.join(".local/share/flatpak/app").join(flatpak)));
    let inner = ["bin/x64/linux", "bin/linux"];
    apps.iter().flat_map(|a| inner.map(|i| a.join("resources/app.asar.unpacked/build").join(i).join(name))).collect()
}

/// Runs a `legendary ... --json` command and reads its answer.
fn ask(args: &[&str]) -> Result<Value, String> {
    let (bin, config) = legendary().ok_or_else(|| {
        if tool("legendary").is_none() { "the legendary program was not found (looked in PATH and Heroic's install folders)" } else { "Heroic's Epic login was not found" }
    })?;
    let out = std::process::Command::new("timeout")
        .arg("30")
        .arg(bin)
        .args(args)
        .env("LEGENDARY_CONFIG_PATH", config)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    serde_json::from_slice(&out.stdout).map_err(|_| String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("legendary gave no answer").to_string())
}

/// The login and game arguments Epic's own launcher would pass (the token is short lived: ask at each launch).
pub fn epic_args(app: &str) -> Result<Vec<String>, String> {
    let v = ask(&["launch", app, "--json", "--skip-version-check"])?;
    Ok(["game_parameters", "user_parameters", "egl_parameters"].iter().flat_map(|k| v[*k].as_array().cloned().unwrap_or_default()).filter_map(|a| a.as_str().map(str::to_string)).collect())
}

/// The command line with Epic's one-time login secrets masked, for the logs.
pub fn redact(line: &str) -> String {
    line.split(' ')
        .map(|w| match w.split_once('=') {
            Some((k, _)) if ["-AUTH_PASSWORD", "-epicovt"].iter().any(|s| k.eq_ignore_ascii_case(s)) => format!("{k}=***"),
            _ => w.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Where an Epic game's achievements are kept for Morpheus's achievement reader.
pub fn achievement_dir(app: &str) -> PathBuf {
    store_dir("epic_achievements", app)
}

pub fn gog_achievement_dir(app: &str) -> PathBuf {
    store_dir("gog_achievements", app)
}

fn store_dir(store: &str, app: &str) -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus").join(store).join(app)
}

/// `legendary`'s answer as the two files the reader knows: the list and what is unlocked.
fn achievement_files(v: &Value) -> (Value, Value) {
    let (mut list, mut done) = (Vec::new(), serde_json::Map::new());
    for group in ["completed", "in_progress", "uninitiated", "hidden"] {
        for a in v[group].as_array().into_iter().flatten() {
            let percent = a["rarity"]["percent"].as_f64().or_else(|| a["rarity"].as_f64());
            list.push(serde_json::json!({"name": a["name"], "displayName": a["display_name"], "description": a["description"],
                "hidden": a["hidden"], "icon": a["icon_link"], "percent": percent}));
            if a["unlocked"].as_bool() == Some(true) {
                done.insert(text(a, "name").to_string(), serde_json::json!({"earned": true}));
            }
        }
    }
    (Value::Array(list), Value::Object(done))
}

/// Fetches an Epic or GOG game's achievements in the background when they are older than `max_age`. One at a time.
/// `game_id` is the Morpheus id (`heroic-epic-<app>` / `heroic-gog-<id>`).
pub fn refresh_achievements(game_id: &str, max_age: std::time::Duration) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static BUSY: AtomicBool = AtomicBool::new(false);
    static ASKED: std::sync::Mutex<Vec<(String, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
    let Ok(mut asked) = ASKED.lock() else { return };
    if asked.iter().any(|(a, t)| a == game_id && t.elapsed() < max_age) || BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    asked.retain(|(a, _)| a != game_id);
    asked.push((game_id.to_string(), std::time::Instant::now()));
    let id = game_id.to_string();
    std::thread::spawn(move || {
        let answer = if let Some(app) = id.strip_prefix("heroic-epic-") {
            ask(&["achievements", app, "--json"]).map(|v| (achievement_dir(app), achievement_files(&v)))
        } else if let Some(app) = id.strip_prefix("heroic-gog-") {
            gog_achievements(app).map(|v| (gog_achievement_dir(app), gog_files(&v)))
        } else {
            Err("not a Heroic game".to_string())
        };
        match answer {
            Ok((base, (list, done))) => {
                set_failure(&id, None);
                for (folder, data) in [("save", done), ("schema", list)] {
                    let dir = base.join(folder);
                    let part = dir.join("part");
                    let _ = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&part, data.to_string())).and_then(|_| std::fs::rename(&part, dir.join("achievements.json")));
                }
            }
            Err(e) => {
                crate::achievements::log(&format!("achievements of {id}: {e}"));
                set_failure(&id, Some(&e));
            }
        }
        BUSY.store(false, Ordering::SeqCst);
    });
}

// ---- GOG: the list from gameplay.gog.com, unlocking through `comet` (both as Heroic does)

/// Heroic's GOG login file.
fn gog_auth() -> Option<PathBuf> {
    roots().into_iter().map(|r| r.join("gog_store/auth.json")).find(|p| p.is_file())
}

/// The account's achievements for a GOG game. `gogdl auth` renews the short lived token first.
fn gog_achievements(app: &str) -> Result<Value, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    if !app.bytes().all(|b| b.is_ascii_digit()) {
        return Err("unexpected GOG id".to_string());
    }
    let auth = gog_auth().ok_or("Heroic's GOG login was not found")?;
    let bin = tool("gogdl").ok_or("gogdl was not found")?;
    let out = Command::new("timeout").arg("30").arg(bin).arg("--auth-config-path").arg(&auth).arg("auth").stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    let login: Value = serde_json::from_slice(&out.stdout).map_err(|_| "gogdl gave no login".to_string())?;
    let (token, user) = (text(&login, "access_token"), text(&login, "user_id"));
    if token.is_empty() || user.is_empty() {
        return Err("not logged in to GOG in Heroic".to_string());
    }
    // the token goes through stdin, not the command line, where other users could read it
    let url = format!("https://gameplay.gog.com/clients/{app}/users/{user}/achievements");
    let mut child = Command::new("curl")
        .args(["-sSLf", "--max-time", "20", "-H", "@-"])
        .arg(url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut input) = child.stdin.take() {
        let _ = writeln!(input, "Authorization: Bearer {token}");
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    if v["items"].is_array() { Ok(v) } else { Err("GOG gave no achievement list".to_string()) }
}

/// GOG's answer as the same two files.
fn gog_files(v: &Value) -> (Value, Value) {
    let (mut list, mut done) = (Vec::new(), serde_json::Map::new());
    for a in v["items"].as_array().into_iter().flatten() {
        list.push(serde_json::json!({"name": a["achievement_key"], "displayName": a["name"], "description": a["description"],
            "hidden": a["visible"].as_bool() == Some(false), "icon": a["image_url_unlocked"], "percent": a["rarity"].as_f64()}));
        if !text(a, "date_unlocked").is_empty() {
            done.insert(text(a, "achievement_key").to_string(), serde_json::json!({"earned": true}));
        }
    }
    (Value::Array(list), Value::Object(done))
}

/// Starts `comet`, which stands in for GOG Galaxy so the game can unlock achievements. It quits by itself
/// after the game disconnects. A second copy can't take the port and just exits.
pub fn start_comet() {
    use std::process::{Command, Stdio};
    let Some(auth) = gog_auth() else { return crate::launchlog::log("  no comet: Heroic's GOG login was not found") };
    let Some(bin) = tool("comet") else { return crate::launchlog::log("  no comet: it was not found") };
    let user = json(&auth.with_file_name("config.json")).unwrap_or_default();
    let name = Some(text(&user["userData"], "username")).filter(|n| !n.is_empty()).unwrap_or("Player").to_string();
    match Command::new(bin).args(["--from-heroic", "--quit", "--username"]).arg(name).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(mut child) => {
            crate::launchlog::log("  comet started for GOG achievements");
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => crate::launchlog::log(&format!("  comet did not start: {e}")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn epic_answer_becomes_reader_files() {
        let v = serde_json::json!({"completed": [{"name": "A", "display_name": "First", "description": "d", "hidden": false, "icon_link": "https://x/i.png", "unlocked": true, "rarity": {"percent": 4.5}}]});
        let (list, done) = super::achievement_files(&v);
        let defs = crate::achievements::parse_schema_json(&list.to_string()).unwrap();
        assert_eq!((defs[0].name.as_str(), defs[0].percent), ("First", Some(4.5)));
        assert!(crate::achievements::parse_progress_json(&done.to_string()).unwrap().contains_key("A"));
    }

    #[test]
    fn gog_answer_becomes_reader_files() {
        let v = serde_json::json!({"items": [{"achievement_key": "A", "name": "First", "description": "d", "visible": true, "image_url_unlocked": "https://x/i.png", "date_unlocked": "2026-01-02T03:04:05+0000", "rarity": 4.5}]});
        let (list, done) = super::gog_files(&v);
        let defs = crate::achievements::parse_schema_json(&list.to_string()).unwrap();
        assert_eq!((defs[0].name.as_str(), defs[0].percent), ("First", Some(4.5)));
        assert!(crate::achievements::parse_progress_json(&done.to_string()).unwrap().contains_key("A"));
    }

    #[test]
    fn reads_both_stores() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path();
        for d in ["legendaryConfig/legendary", "gog_store", "store_cache", "epic/bin", "gog"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("epic/bin/a.exe"), "MZ").unwrap();
        std::fs::write(root.join("gog/start.sh"), "#!/bin/sh").unwrap();
        let p = |d: &str| root.join(d).display().to_string();
        std::fs::write(root.join("legendaryConfig/legendary/installed.json"), format!(r#"{{"Ab":{{"title":"A","install_path":"{}","executable":"bin\\a.exe","platform":"Windows"}}}}"#, p("epic"))).unwrap();
        std::fs::write(root.join("gog_store/installed.json"), format!(r#"{{"installed":[{{"appName":"12","install_path":"{}"}}]}}"#, p("gog"))).unwrap();
        std::fs::write(root.join("store_cache/gog_library.json"), r#"{"games":[{"app_name":"12","title":"B"}]}"#).unwrap();
        let f = super::scan_in(&[root.to_path_buf()]);
        let got: Vec<_> = f.games.iter().map(|g| (g.game.id.as_str(), g.game.name.as_str())).collect();
        assert_eq!(got, [("heroic-epic-Ab", "A"), ("heroic-gog-12", "B")]);
    }

    #[test]
    fn heroics_proton_is_found_and_wine_is_left_alone() {
        use super::proton_in;
        let t = tempfile::tempdir().unwrap();
        let proton = t.path().join("GE-Proton");
        std::fs::create_dir_all(&proton).unwrap();
        std::fs::write(proton.join("proton"), "#!/bin/sh\n").unwrap();
        std::fs::write(proton.join("toolmanifest.vdf"), "").unwrap();
        let cfg = t.path().join("GamesConfig");
        std::fs::create_dir_all(&cfg).unwrap();
        let roots = [t.path().to_path_buf()];
        for (kind, want) in [("proton", Some(proton.clone())), ("wine", None)] {
            let v = serde_json::json!({"Ab": {"wineVersion": {"type": kind, "bin": proton.join("proton")}}});
            std::fs::write(cfg.join("Ab.json"), v.to_string()).unwrap();
            assert_eq!(proton_in(&roots, "heroic-epic-Ab"), want);
        }
    }
}
