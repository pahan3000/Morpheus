//! Importing the games installed in RecompLauncher (recomplauncher.com).
//!
//! RecompLauncher keeps what is installed in `library.json` inside its data folder
//! (`~/.local/share/com.recomplauncher.app`, or `~/.var/app/com.recomplauncher.RecompLauncher/data/
//! com.recomplauncher.app` for the Flatpak). The `installed` section maps a game id (for example
//! `2ship2harkinian`) to a record with the install `path`. Names come from RecompLauncher's own copy of the
//! catalog (`cache/pc-catalog.json` beside it, `apps` section), when it is there.
//!
//! * Every installed game becomes a local game with the id `recomp-<game id>`. It is started through
//!   RecompLauncher (`--play <id>`), the way RecompLauncher's own Play button does, so its setup (disc image,
//!   settings, Proton for Windows-only recomps) is respected.
//! * Apps with several games (COGBox, ...) are expanded: one Morpheus game per sub-game (`cogbox--gow1`).
//! * A game imported once and later removed from Morpheus is not brought back by the automatic import
//!   (`~/.local/share/morpheus/recomp_seen.txt`); "Import now" in Settings → Library always adds what is missing.

use crate::library::LocalGame;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const ID_PREFIX: &str = "recomp-";
const FLATPAK_ID: &str = "com.recomplauncher.RecompLauncher";

/// One entry of RecompLauncher's `installed` section.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub struct Installed {
    pub id: String,
    pub path: String,
}

/// What the catalog says about an app.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CatApp {
    pub name: String,
    /// Sub-games (id, name) of apps like COGBox.
    pub subs: Vec<(String, String)>,
    /// The console the original game was made for, as a Morpheus platform name ("" = unknown).
    pub platform: String,
}

/// How RecompLauncher is started: the program and the words that come before `--play <id>`.
#[derive(Debug, Clone, PartialEq)]
pub struct Launcher {
    pub program: String,
    pub prefix: Vec<String>,
}

/// The result of a scan.
#[allow(dead_code)]
#[derive(Debug, Default)]
pub struct Found {
    /// Games to add now.
    pub games: Vec<LocalGame>,
    /// Every game RecompLauncher has installed (full ids), added now or before.
    pub all_ids: Vec<String>,
    /// The app part (before `--`) of every installed id, as Morpheus ids (see `stale`).
    pub apps: HashSet<String>,
    /// (Morpheus id, platform) for games already in Morpheus that have none yet.
    pub platforms: Vec<(String, String)>,
    pub library: PathBuf,
}

/// Imported games whose app is no longer installed in RecompLauncher (ids of Morpheus's local games).
/// Nothing is stale when RecompLauncher lists no games at all (an unreadable or empty file must never
/// wipe the library).
pub fn stale(existing: &[LocalGame], found: &Found) -> Vec<String> {
    if found.apps.is_empty() {
        return Vec::new();
    }
    existing
        .iter()
        .filter(|g| g.id.starts_with(ID_PREFIX))
        .filter(|g| {
            let rest = &g.id[ID_PREFIX.len()..];
            let app = rest.split_once("--").map(|(a, _)| a).unwrap_or(rest);
            !found.apps.contains(app)
        })
        .map(|g| g.id.clone())
        .collect()
}

// ---- where things are

/// Folders RecompLauncher may keep its data in, most likely first.
pub fn data_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    if let Some(d) = dirs::data_dir() {
        v.push(d.join("com.recomplauncher.app"));
    }
    if let Some(h) = dirs::home_dir() {
        v.push(h.join(".local/share/com.recomplauncher.app"));
        v.push(h.join(".var/app").join(FLATPAK_ID).join("data/com.recomplauncher.app"));
    }
    let mut seen = HashSet::new();
    v.retain(|p| seen.insert(p.clone()));
    v
}

/// The `library.json` to read: the one named in Settings (the file, its folder, or a portable
/// RecompLauncher's folder with a `data/library.json`), else the first default one that exists.
pub fn find_library(custom: &str) -> Option<PathBuf> {
    let c = custom.trim();
    if !c.is_empty() {
        let p = crate::library::expand_tilde(c);
        for cand in [p.clone(), p.join("library.json"), p.join("data/library.json")] {
            if cand.is_file() {
                return Some(cand);
            }
        }
        return None;
    }
    data_dirs().into_iter().map(|d| d.join("library.json")).find(|p| p.is_file())
}

fn catalog_candidates(library: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(d) = library.parent() {
        v.push(d.join("cache/pc-catalog.json"));
    }
    for d in data_dirs() {
        v.push(d.join("cache/pc-catalog.json"));
    }
    v
}

fn seen_path() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/recomp_seen.txt")
}

pub fn load_seen() -> HashSet<String> {
    std::fs::read_to_string(seen_path()).map(|t| t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()).unwrap_or_default()
}

pub fn append_seen(ids: &[String]) {
    if ids.is_empty() {
        return;
    }
    let path = seen_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut all = load_seen();
    all.extend(ids.iter().cloned());
    let mut v: Vec<String> = all.into_iter().collect();
    v.sort();
    let _ = std::fs::write(path, v.join("\n") + "\n");
}

pub fn clear_seen() {
    let _ = std::fs::remove_file(seen_path());
}

// ---- parsing

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// The `installed` section of `library.json` (an object keyed by id, or a list of records).
pub fn parse_library(text: &str) -> Result<Vec<Installed>, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("library.json is not readable: {e}"))?;
    let mut out = Vec::new();
    match root.get("installed") {
        Some(Value::Object(map)) => {
            for (id, rec) in map {
                let path = rec.as_str().or_else(|| str_of(rec, "path")).unwrap_or("");
                if !id.trim().is_empty() {
                    out.push(Installed { id: id.trim().to_string(), path: path.to_string() });
                }
            }
        }
        Some(Value::Array(list)) => {
            for rec in list {
                if let Some(id) = rec.as_str() {
                    out.push(Installed { id: id.trim().to_string(), path: String::new() });
                } else if let Some(id) = str_of(rec, "id") {
                    out.push(Installed { id: id.to_string(), path: str_of(rec, "path").unwrap_or("").to_string() });
                }
            }
        }
        _ => {}
    }
    Ok(out)
}

/// The `apps` section of RecompLauncher's catalog copy: names and sub-games.
pub fn parse_catalog(text: &str) -> HashMap<String, CatApp> {
    let mut out = HashMap::new();
    let Ok(root) = serde_json::from_str::<Value>(text) else { return out };
    let apps = root.get("apps").unwrap_or(&root);
    let items: Vec<(String, &Value)> = match apps {
        Value::Object(map) => map.iter().map(|(k, v)| (k.clone(), v)).collect(),
        Value::Array(list) => list.iter().filter_map(|v| str_of(v, "id").map(|id| (id.to_string(), v))).collect(),
        _ => Vec::new(),
    };
    for (id, v) in items {
        let name = str_of(v, "game").or_else(|| str_of(v, "name")).unwrap_or("").to_string();
        let mut subs = Vec::new();
        if let Some(list) = v.get("games").and_then(Value::as_array) {
            for s in list {
                if let Some(sid) = s.as_str() {
                    subs.push((sid.to_string(), pretty(sid)));
                } else if let Some(sid) = str_of(s, "id") {
                    let sname = str_of(s, "game").or_else(|| str_of(s, "name")).map(str::to_string).unwrap_or_else(|| pretty(sid));
                    subs.push((sid.to_string(), sname));
                }
            }
        }
        // "origin" wins over the developer's "console", as in RecompLauncher itself.
        let code = str_of(v, "origin").or_else(|| str_of(v, "console")).unwrap_or("");
        let platform = platform_name(code, root.get("origins"));
        out.insert(id, CatApp { name, subs, platform });
    }
    out
}

/// RecompLauncher's console code as a platform name. The names match the emulator import, so both land in
/// one group; a code not listed here takes the catalog's own name for it.
fn platform_name(code: &str, origins: Option<&Value>) -> String {
    let known = match code {
        "" | "other" => return String::new(),
        "nes" => "Nintendo Entertainment System",
        "snes" => "Super Nintendo",
        "n64" => "Nintendo 64",
        "gc" => "Nintendo GameCube",
        "wii" => "Nintendo Wii",
        "wiiu" => "Nintendo Wii U",
        "switch" => "Nintendo Switch",
        "switch2" => "Nintendo Switch 2",
        "gb" => "Nintendo Game Boy",
        "gbc" => "Nintendo Game Boy Color",
        "gba" => "Nintendo Game Boy Advance",
        "ds" => "Nintendo DS",
        "3ds" => "Nintendo 3DS",
        "ps1" => "Sony PlayStation",
        "ps2" => "Sony PlayStation 2",
        "ps3" => "Sony PlayStation 3",
        "ps4" => "Sony PlayStation 4",
        "ps5" => "Sony PlayStation 5",
        "psp" => "Sony PSP",
        "vita" => "Sony PlayStation Vita",
        "xbox" => "Microsoft Xbox",
        "x360" => "Microsoft Xbox 360",
        "xone" => "Microsoft Xbox One",
        "xseries" => "Microsoft Xbox Series X|S",
        "dc" => "Sega Dreamcast",
        "saturn" => "Sega Saturn",
        "genesis" => "Sega Genesis",
        _ => {
            return origins
                .and_then(Value::as_array)
                .and_then(|l| l.iter().find(|o| str_of(o, "id") == Some(code)))
                .and_then(|o| str_of(o, "name"))
                .unwrap_or(code)
                .to_string()
        }
    };
    known.to_string()
}

/// `2ship2harkinian` -> `2ship2harkinian`, `cool-game_x` -> `Cool Game X` (only used without a catalog).
pub fn pretty(id: &str) -> String {
    id.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Installed ids -> the games to show: (full id, name). Apps with sub-games become one game per sub-game.
pub fn expand(installed: &[Installed], cat: &HashMap<String, CatApp>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |id: String, name: String| {
        if seen.insert(id.clone()) {
            out.push((id, name));
        }
    };
    for inst in installed {
        let (app, sub) = match inst.id.split_once("--") {
            Some((a, s)) => (a.to_string(), Some(s.to_string())),
            None => (inst.id.clone(), None),
        };
        let entry = cat.get(&app);
        let app_name = entry.map(|c| c.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| pretty(&app));
        match sub {
            Some(s) => {
                let name = entry
                    .and_then(|c| c.subs.iter().find(|(id, _)| *id == s).map(|(_, n)| n.clone()))
                    .unwrap_or_else(|| format!("{app_name}: {}", pretty(&s)));
                push(inst.id.clone(), name);
            }
            None => match entry {
                Some(c) if !c.subs.is_empty() => {
                    for (sid, sname) in &c.subs {
                        push(format!("{app}--{sid}"), sname.clone());
                    }
                }
                _ => push(app, app_name),
            },
        }
    }
    out
}

// ---- starting a game

fn quote(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+=:@%,".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

fn flatpak_installed() -> bool {
    let Some(h) = dirs::home_dir() else { return false };
    [
        h.join(".var/app").join(FLATPAK_ID),
        h.join(".local/share/flatpak/app").join(FLATPAK_ID),
        PathBuf::from("/var/lib/flatpak/app").join(FLATPAK_ID),
    ]
    .iter()
    .any(|p| p.is_dir())
}

fn find_appimage() -> Option<PathBuf> {
    let h = dirs::home_dir()?;
    for sub in ["Applications", "AppImages", ".local/bin", "Downloads", "Games", "Desktop", "bin", "opt"] {
        let Ok(rd) = std::fs::read_dir(h.join(sub)) else { continue };
        let mut hits: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
                n.contains("recomp") && n.contains("launcher") && n.ends_with(".appimage") && p.is_file()
            })
            .collect();
        hits.sort();
        if let Some(p) = hits.pop() {
            return Some(p);
        }
    }
    None
}

/// How to start RecompLauncher: the Flatpak when its library was found there, else a program on the PATH, an
/// AppImage in the usual places, the Flatpak, or (nothing found) plain `recomplauncher`.
pub fn find_launcher(library: &Path) -> Launcher {
    let flatpak = Launcher { program: "flatpak".into(), prefix: vec!["run".into(), FLATPAK_ID.into()] };
    if library.to_string_lossy().contains(FLATPAK_ID) {
        return flatpak;
    }
    for name in ["recomplauncher", "RecompLauncher", "recomp-launcher", "recomp_launcher"] {
        if let Some(p) = crate::launch::find_in_path(name) {
            return Launcher { program: p.to_string_lossy().into_owned(), prefix: Vec::new() };
        }
    }
    if let Some(p) = find_appimage() {
        return Launcher { program: p.to_string_lossy().into_owned(), prefix: Vec::new() };
    }
    if flatpak_installed() {
        return flatpak;
    }
    Launcher { program: "recomplauncher".into(), prefix: Vec::new() }
}

/// Opens RecompLauncher's own window (the sidebar button). `custom` is the library path from Settings, which
/// also tells a Flatpak or portable install apart.
pub fn open_launcher(custom: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let library = find_library(custom).unwrap_or_default();
    let l = find_launcher(&library);
    let mut child = Command::new(&l.program)
        .args(&l.prefix)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("could not start RecompLauncher ({}): {e}", l.program))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn safe_id(full: &str) -> String {
    full.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' }).collect()
}

/// The Morpheus id of a RecompLauncher game.
pub fn morpheus_id(full: &str) -> String {
    format!("{ID_PREFIX}{}", safe_id(full))
}

/// The local game for one RecompLauncher game.
pub fn build_game(full_id: &str, name: &str, launcher: &Launcher) -> LocalGame {
    let mut args: Vec<String> = launcher.prefix.iter().map(|w| quote(w)).collect();
    args.push("--play".into());
    args.push(quote(full_id));
    LocalGame { id: morpheus_id(full_id), name: name.to_string(), command: quote(&launcher.program), args: args.join(" "), ..Default::default() }
}

/// Reads RecompLauncher's library and returns the games Morpheus doesn't have yet (and isn't told to skip).
pub fn scan_with(library: &Path, existing: &[LocalGame], skip: &HashSet<String>) -> Result<Found, String> {
    let text = std::fs::read_to_string(library).map_err(|e| format!("could not read {}: {e}", library.display()))?;
    let installed = parse_library(&text)?;
    let mut found = Found { library: library.to_path_buf(), ..Default::default() };
    found.apps = installed.iter().map(|i| safe_id(i.id.split_once("--").map(|(a, _)| a).unwrap_or(&i.id))).collect();
    if installed.is_empty() {
        return Ok(found);
    }
    let have: HashSet<&str> = existing.iter().map(|g| g.id.as_str()).collect();
    // Only read the (large) catalog when something might be new.
    let unset: HashSet<&str> = existing.iter().filter(|g| g.id.starts_with(ID_PREFIX) && g.platform.trim().is_empty()).map(|g| g.id.as_str()).collect();
    let needs_catalog = !unset.is_empty() || installed.iter().any(|i| !have.contains(morpheus_id(&i.id).as_str()) && !skip.contains(&i.id));
    let cat: HashMap<String, CatApp> = if needs_catalog {
        catalog_candidates(library).into_iter().find_map(|p| std::fs::read_to_string(p).ok()).map(|t| parse_catalog(&t)).unwrap_or_default()
    } else {
        HashMap::new()
    };
    let games_all = expand(&installed, &cat);
    let launcher = find_launcher(library);
    for (full, name) in games_all {
        found.all_ids.push(full.clone());
        let id = morpheus_id(&full);
        let platform = cat.get(full.split("--").next().unwrap_or(&full)).map(|c| c.platform.clone()).unwrap_or_default();
        if unset.contains(id.as_str()) && !platform.is_empty() {
            found.platforms.push((id.clone(), platform.clone()));
        }
        if have.contains(id.as_str()) || skip.contains(&full) {
            continue;
        }
        found.games.push(LocalGame { platform, ..build_game(&full, &name, &launcher) });
    }
    Ok(found)
}

/// The install folder of an imported game (by its Morpheus id), as `library.json` lists it.
pub fn install_dir(custom: &str, morpheus: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string(find_library(custom)?).ok()?;
    let installed = parse_library(&text).ok()?;
    // A sub-game ("app--sub") may only be listed as its app.
    let found = installed.iter().find(|i| morpheus_id(&i.id) == morpheus).or_else(|| {
        installed.iter().find(|i| {
            let app = morpheus_id(i.id.split("--").next().unwrap_or(&i.id));
            morpheus == app || morpheus.starts_with(&format!("{app}--"))
        })
    })?;
    (!found.path.trim().is_empty()).then(|| PathBuf::from(found.path.trim()))
}

/// Finds RecompLauncher's library and scans it.
pub fn scan(custom: &str, existing: &[LocalGame], skip: &HashSet<String>) -> Result<Found, String> {
    match find_library(custom) {
        Some(p) => scan_with(&p, existing, skip),
        None if !custom.trim().is_empty() => Err(format!("No library.json found at {} (pick RecompLauncher's data folder)", custom.trim())),
        None => Err(format!(
            "RecompLauncher's library.json wasn't found (looked in {}). Set its folder in Settings → Library",
            data_dirs().iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIB: &str = r#"{
        "installed": {
            "2ship2harkinian": {"path": "/home/u/Games/Recomp Library/2ship2harkinian", "version": "1.0"},
            "cogbox": {"path": "/home/u/Games/Recomp Library/cogbox"},
            "some-new_game": {"path": ""}
        },
        "settings": {"ui": {"saved": ["2ship2harkinian"]}}
    }"#;

    const CAT: &str = r#"{"apps": {
        "2ship2harkinian": {"game": "The Legend of Zelda: Majora's Mask", "name": "2 Ship 2 Harkinian"},
        "cogbox": {"game": "Gears of War collection", "games": [{"id": "gow1", "game": "Gears of War"}, {"id": "gowj", "name": "Gears of War: Judgment"}]}
    }}"#;

    #[test]
    fn library_installed_object_and_list() {
        let v = parse_library(LIB).unwrap();
        assert_eq!(v.len(), 3);
        assert!(v.iter().any(|i| i.id == "2ship2harkinian" && i.path.ends_with("2ship2harkinian")));
        let l = parse_library(r#"{"installed":[{"id":"a","path":"/x"},"b"]}"#).unwrap();
        assert_eq!(l, vec![Installed { id: "a".into(), path: "/x".into() }, Installed { id: "b".into(), path: String::new() }]);
        assert!(parse_library(r#"{"settings":{}}"#).unwrap().is_empty());
        assert!(parse_library("nope").is_err());
    }

    #[test]
    fn catalog_names_and_sub_games_expand() {
        let cat = parse_catalog(CAT);
        assert_eq!(cat["2ship2harkinian"].name, "The Legend of Zelda: Majora's Mask");
        let g = expand(&parse_library(LIB).unwrap(), &cat);
        let ids: Vec<&str> = g.iter().map(|(i, _)| i.as_str()).collect();
        assert_eq!(ids, ["2ship2harkinian", "cogbox--gow1", "cogbox--gowj", "some-new_game"]);
        assert_eq!(g[2].1, "Gears of War: Judgment");
        assert_eq!(g[3].1, "Some New Game");
    }

    #[test]
    fn sub_game_ids_in_installed_are_kept() {
        let inst = vec![Installed { id: "cogbox--gow1".into(), path: String::new() }, Installed { id: "cogbox--zzz".into(), path: String::new() }];
        let g = expand(&inst, &parse_catalog(CAT));
        assert_eq!(g[0], ("cogbox--gow1".to_string(), "Gears of War".to_string()));
        assert_eq!(g[1].1, "Gears of War collection: Zzz");
    }

    #[test]
    fn game_is_started_through_the_launcher() {
        let l = Launcher { program: "/home/u/Apps/Recomp Launcher.AppImage".into(), prefix: Vec::new() };
        let g = build_game("2ship2harkinian", "2Ship", &l);
        assert_eq!(g.id, "recomp-2ship2harkinian");
        assert_eq!(g.command, "'/home/u/Apps/Recomp Launcher.AppImage'");
        assert_eq!(g.args, "--play 2ship2harkinian");
        let f = Launcher { program: "flatpak".into(), prefix: vec!["run".into(), FLATPAK_ID.into()] };
        let g = build_game("cogbox--gow1", "GoW", &f);
        assert_eq!(g.command, "flatpak");
        assert_eq!(g.args, format!("run {FLATPAK_ID} --play cogbox--gow1"));
        assert_eq!(quote("it's"), r"'it'\''s'");
    }

    #[test]
    fn scan_skips_known_and_seen_games() {
        let tmp = tempfile::tempdir().unwrap();
        let lib = tmp.path().join("library.json");
        std::fs::write(&lib, LIB).unwrap();
        std::fs::create_dir_all(tmp.path().join("cache")).unwrap();
        std::fs::write(tmp.path().join("cache/pc-catalog.json"), CAT).unwrap();
        let f = scan_with(&lib, &[], &HashSet::new()).unwrap();
        assert_eq!(f.games.len(), 4);
        assert_eq!(f.all_ids.len(), 4);
        assert_eq!(f.games[0].name, "The Legend of Zelda: Majora's Mask");
        let existing = vec![f.games[0].clone()];
        let skip: HashSet<String> = ["cogbox--gowj".to_string()].into_iter().collect();
        let f2 = scan_with(&lib, &existing, &skip).unwrap();
        let ids: Vec<&str> = f2.games.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(ids, ["recomp-cogbox--gow1", "recomp-some-new_game"]);
        assert_eq!(f2.all_ids.len(), 4);
        assert!(scan_with(&tmp.path().join("missing.json"), &[], &HashSet::new()).is_err());
    }

    #[test]
    fn uninstalled_games_are_stale_but_an_empty_library_never_wipes() {
        let tmp = tempfile::tempdir().unwrap();
        let lib = tmp.path().join("library.json");
        std::fs::write(&lib, r#"{"installed":{"cogbox":{"path":"/x"}}}"#).unwrap();
        let g = |id: &str| LocalGame { id: id.into(), name: id.into(), ..Default::default() };
        let existing = vec![g("recomp-cogbox--gow1"), g("recomp-gone"), g("local-1")];
        let f = scan_with(&lib, &existing, &HashSet::new()).unwrap();
        assert_eq!(stale(&existing, &f), vec!["recomp-gone".to_string()]);
        std::fs::write(&lib, r#"{"installed":{}}"#).unwrap();
        let f = scan_with(&lib, &existing, &HashSet::new()).unwrap();
        assert!(stale(&existing, &f).is_empty());
    }

    #[test]
    fn custom_path_can_be_the_file_a_folder_or_a_portable_install() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("data")).unwrap();
        let lib = tmp.path().join("data/library.json");
        std::fs::write(&lib, "{}").unwrap();
        assert_eq!(find_library(&lib.to_string_lossy()), Some(lib.clone()));
        assert_eq!(find_library(&tmp.path().join("data").to_string_lossy()), Some(lib.clone()));
        assert_eq!(find_library(&tmp.path().to_string_lossy()), Some(lib));
        assert_eq!(find_library("/definitely/not/here"), None);
    }

    #[test]
    fn the_platform_is_the_original_console() {
        let cat = parse_catalog(r#"{"apps": {"a": {"name": "A", "console": "ps4"}, "b": {"name": "B", "console": "ps4", "origin": "switch"}, "c": {"name": "C"}}}"#);
        assert_eq!(cat["a"].platform, "Sony PlayStation 4");
        assert_eq!(cat["b"].platform, "Nintendo Switch");
        assert_eq!(cat["c"].platform, "");
    }
}
