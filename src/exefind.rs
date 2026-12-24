//! Finds the executable of a game inside its folder, and the games inside a folder of games.
//! The scoring is the Playnite overlay's (folder name match, shallow beats deep, bigger wins), with
//! Linux additions: native executables (ELF files, AppImages, start scripts) count next to Windows
//! `.exe` files, and a native build wins a tie with the Windows one.
//!
//! Search depth, the skipped tools, Unreal's shipping programs, the programs a game declares and
//! the folders that group several games follow DroidDeck's `GameExePicker` / `AddedGames`.

use crate::names;
use regex::{RegexSet, RegexSetBuilder};
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// How deep below the game folder an executable is looked for (0 = directly inside it).
const MAX_DEPTH: u32 = 5;
/// A folder with more entries than this is not walked further (a runaway symlink, a whole disk).
const MAX_ENTRIES: u32 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Runs as it is: an ELF binary, an AppImage or a start script.
    Native,
    /// A Windows `.exe`: needs Proton / Wine.
    Windows,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub exe: PathBuf,
    pub kind: Kind,
}

/// A game found in a folder, ready to become a local game.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub name: String,
    pub exe: PathBuf,
    /// The game's folder.
    pub dir: PathBuf,
    pub kind: Kind,
    /// The executable sits directly in the scanned folder (which is then not a game folder itself).
    pub is_root: bool,
}

static EXCLUDED_EXE: LazyLock<RegexSet> = LazyLock::new(|| {
    RegexSetBuilder::new([
        r"^unins\w*",
        r"^uninst\w*",
        r"uninstall",
        r"^setup",
        r"^install",
        r"^vc_?redist",
        r"^vcredist",
        r"^dxsetup",
        r"^dxwebsetup",
        r"^dotnet",
        r"^ndp\d",
        r"^oalinst",
        r"crash\s?(handler|report|pad)",
        r"^unitycrashhandler",
        r"^ue\d?prereq",
        r"^notification_helper",
        r"^updater?\b",
        r"^cefprocess",
        r"^qtwebengineprocess",
        r"^easyanticheat",
        r"^eac",
        r"^beservice",
        r"^battleye",
        r"^webview2",
        r"^microsoftedgewebview2",
        r"^7z",
        r"^helper\b",
        r"^redist",
        r"^physx",
        r"^xnafx",
        r"^gamingrepair",
        // Linux
        r"^chrome-sandbox",
        r"crashpad",
        r"^createdump",
        r"^xdg-",
        r"^winetricks",
    ])
    .case_insensitive(true)
    .build()
    .unwrap()
});

static EXCLUDED_DIR: LazyLock<RegexSet> = LazyLock::new(|| {
    RegexSetBuilder::new([
        r"^_?commonredist$",
        r"^_?redist",
        r"^directx$",
        r"^vcredist",
        r"^__installer",
        r"^support$",
        r"^(extras|docs|documentation|manual|soundtrack|ost|artbook|bonus|dlc|mods|saves|savegames)$",
        r"^(prereq|prerequisites|redistributables?|installers?)$",
        r"^(easyanticheat|battleye|punkbuster|crashreportclient|steamworks shared)$",
        r"^crashpad",
        r"^mono$",
        r"^monobleedingedge$",
        r"_data$",
        r"^node_modules$",
        r"^\$recycle\.bin$",
        r"^system volume information$",
        r"^dotnet",
        r"^_?installer",
        // Linux: hidden folders, Wine / Proton prefixes
        r"^\.",
        r"^drive_c$",
        r"^pfx$",
        r"^compatdata$",
    ])
    .case_insensitive(true)
    .build()
    .unwrap()
});

/// Words that mark a tool shipped next to a game (`GameEditor.exe`, `DedicatedServer.exe`).
const TOOL_WORDS: &[&str] = &[
    "editor", "server", "benchmark", "helper", "updater", "update", "config", "configure", "configurator",
    "configuration", "settings", "report", "reporter", "cleanup", "touchup", "activation", "register", "readme",
];

/// Folder names that are a part of one game, never a game of their own.
const GAME_PARTS: &[&str] = &[
    "bin", "bin32", "bin64", "binaries", "x64", "x86", "win64", "win32", "windows", "launcher", "game",
    "engine", "system", "data", "app", "content", "lib", "lib64",
];

/// `DedicatedServer_x64` -> dedicated, server, x, 64.
fn words(stem: &str) -> Vec<String> {
    let c: Vec<char> = stem.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for (i, &ch) in c.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| c[j]);
        let split = prev.is_some_and(|p| {
            (p.is_lowercase() && ch.is_uppercase())
                || p.is_ascii_digit() != ch.is_ascii_digit()
                || (p.is_uppercase() && ch.is_uppercase() && c.get(i + 1).is_some_and(|n| n.is_lowercase()))
        });
        if (split || !ch.is_alphanumeric()) && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if ch.is_alphanumeric() {
            cur.extend(ch.to_lowercase());
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// A tool by its name, unless the name is also the game's ("Server Tycoon/ServerTycoon.exe").
fn is_tool(path: &Path, hints: &[String]) -> bool {
    let stem = names::exe_stem(path);
    !hints.contains(&names::norm(&stem)) && words(&stem).iter().any(|w| TOOL_WORDS.contains(&w.as_str()))
}

/// The programs the game itself names: Xbox / MS Store manifests and GOG's `goggame-*.info`.
fn declared(dir: &Path) -> Vec<PathBuf> {
    static XML: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?i)<(?:Executable\b[^>]*?\bName|Application\b[^>]*?\bExecutable)\s*=\s*"([^"]+)""#).unwrap()
    });
    let mut named: Vec<String> = Vec::new();
    for file in ["MicrosoftGame.config", "appxmanifest.xml"] {
        if let Ok(text) = fs::read_to_string(dir.join(file)) {
            named.extend(XML.captures_iter(&text).map(|c| c[1].to_string()));
        }
    }
    for p in sorted_entries(dir) {
        let n = dir_name(&p).to_ascii_lowercase();
        if !(n.starts_with("goggame-") && n.ends_with(".info")) {
            continue;
        }
        let Ok(text) = fs::read_to_string(&p) else { continue };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}')) else { continue };
        for t in json["playTasks"].as_array().into_iter().flatten() {
            if t["isPrimary"].as_bool() == Some(true) {
                named.extend(t["path"].as_str().map(String::from));
            }
        }
    }
    named
        .iter()
        .map(|n| n.trim().replace('\\', "/"))
        .filter(|n| !n.split('/').any(|part| part == ".."))
        .map(|n| dir.join(n.trim_start_matches('/')))
        .filter(|p| p.is_file() && !is_excluded_exe(p) && kind_of(p) == Some(Kind::Windows))
        .collect()
}

/// Start scripts are only taken for games when their name says so (or matches the folder).
const SCRIPT_NAMES: &[&str] = &["start", "run", "launch", "play", "startgame", "rungame", "launcher"];

pub fn is_excluded_exe(path: &Path) -> bool {
    EXCLUDED_EXE.is_match(&names::exe_stem(path))
}

pub fn is_excluded_dir(name: &str) -> bool {
    name.is_empty() || EXCLUDED_DIR.is_match(name)
}

fn is_elf(path: &Path) -> bool {
    let mut magic = [0u8; 4];
    fs::File::open(path).and_then(|mut f| f.read_exact(&mut magic)).is_ok() && magic == [0x7f, b'E', b'L', b'F']
}

/// What running this file would be: a Windows program, a native one, or not a program at all.
/// Native programs must carry the executable bit (and, without a telling extension, be ELF files).
pub fn kind_of(path: &Path) -> Option<Kind> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    match ext.as_deref() {
        Some("exe") => path.is_file().then_some(Kind::Windows),
        Some("appimage") => path.is_file().then_some(Kind::Native),
        Some("sh") | Some("x86_64") | Some("x86") | Some("bin") | Some("run") | None => {
            let meta = fs::metadata(path).ok()?;
            if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
                return None;
            }
            if ext.as_deref() == Some("sh") || is_elf(path) {
                Some(Kind::Native)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// A `.sh` file is a game's launcher only when its name says so or matches the game's folder.
fn script_is_launcher(path: &Path, folder_norm: &str) -> bool {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sh")) {
        return true;
    }
    let stem = names::norm(&names::exe_stem(path));
    SCRIPT_NAMES.contains(&stem.as_str()) || (stem.len() >= 3 && !folder_norm.is_empty() && (stem == folder_norm || folder_norm.contains(&stem)))
}

fn sorted_entries(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    v.sort();
    v
}

fn dir_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn collect(dir: &Path, depth: u32, folder_norm: &str, seen: &mut u32, out: &mut Vec<(PathBuf, u32, Kind)>) {
    for p in sorted_entries(dir) {
        *seen += 1;
        if *seen > MAX_ENTRIES {
            return;
        }
        if p.is_dir() {
            let name = dir_name(&p);
            // Unreal's own extras and third-party tools are never the game.
            let unreal_tools = dir_name(dir).eq_ignore_ascii_case("engine") && name.eq_ignore_ascii_case("extras")
                || name.eq_ignore_ascii_case("thirdparty") && p.to_string_lossy().to_ascii_lowercase().contains("/engine/binaries/");
            if depth < MAX_DEPTH && !is_excluded_dir(&name) && !unreal_tools {
                collect(&p, depth + 1, folder_norm, seen, out);
            }
        } else if let Some(kind) = kind_of(&p) {
            if !is_excluded_exe(&p) && script_is_launcher(&p, folder_norm) {
                out.push((p, depth, kind));
            }
        }
    }
}

fn score(exe: &Path, depth: u32, kind: Kind, hints: &[String]) -> f64 {
    let stem = names::norm(&names::exe_stem(exe));
    let mut matched = false;
    let mut score = 0.0;
    if !stem.is_empty() {
        for h in hints.iter().filter(|h| !h.is_empty()) {
            if &stem == h {
                score = 1000.0;
                matched = true;
                break;
            }
            let (short, long) = if stem.len() <= h.len() { (&stem, h) } else { (h, &stem) };
            if short.len() >= 3 && long.contains(short.as_str()) {
                score = 500.0;
                matched = true;
            }
        }
    }
    if matched && kind == Kind::Native {
        score += 400.0; // the same game built for Linux and for Windows: the native one
    }
    score -= f64::from(depth) * 150.0;
    let raw = names::exe_stem(exe).to_ascii_lowercase();
    if raw.ends_with("-win64-shipping") || raw.ends_with("-win32-shipping") {
        score += 400.0;
    }
    let path = exe.to_string_lossy().to_ascii_lowercase();
    if path.contains("/binaries/win64/") || path.contains("/binaries/win32/") {
        score += 150.0;
    }
    if path.contains("/engine/binaries/") {
        score -= 300.0;
    }
    if !matched && words(&names::exe_stem(exe)).iter().any(|w| w == "launcher") {
        score -= 200.0;
    }
    if let Ok(m) = fs::metadata(exe) {
        score += (m.len() as f64 / (1024.0 * 1024.0)).min(300.0);
    }
    score
}

/// The most likely executable of the game in `dir`. `hints` are names of the game (its title); the
/// folder's own name is always one.
pub fn best_in(dir: &Path, hints: &[&str]) -> Option<Found> {
    if !dir.is_dir() {
        return None;
    }
    let folder = dir_name(dir);
    let mut norms: Vec<String> = vec![names::norm(&folder), names::norm(&names::strip_junk(&folder))];
    norms.extend(hints.iter().map(|h| names::norm(h)));
    if let Some(exe) = declared(dir).into_iter().next() {
        return Some(Found { exe, kind: Kind::Windows });
    }
    let mut found = Vec::new();
    collect(dir, 0, &norms[0], &mut 0, &mut found);
    let mut best: Option<(f64, PathBuf, Kind)> = None;
    for (p, depth, kind) in found {
        if is_tool(&p, &norms) {
            continue;
        }
        let s = score(&p, depth, kind, &norms);
        if best.as_ref().is_none_or(|(b, _, _)| s > *b) {
            best = Some((s, p, kind));
        }
    }
    best.map(|(_, exe, kind)| Found { exe, kind })
}

/// Every program in `dir`, the most likely one first (for the executable drop-down).
pub fn list(dir: &Path, name: &str) -> Vec<PathBuf> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let norms = vec![names::norm(&dir_name(dir)), names::norm(name)];
    let mut found = Vec::new();
    collect(dir, 0, &norms[0], &mut 0, &mut found);
    let mut v: Vec<(f64, PathBuf)> = found.into_iter().map(|(p, depth, kind)| (score(&p, depth, kind, &norms) - if is_tool(&p, &norms) { 2000.0 } else { 0.0 }, p)).collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    v.into_iter().map(|(_, p)| p).collect()
}

/// True for a path inside Steam's own library: Steam manages those games.
pub fn in_steam_library(path: &Path) -> bool {
    path.components().any(|c| c.as_os_str() == "steamapps")
}

/// Programs sitting directly in `dir` (Windows programs and AppImages only: other loose files in a
/// games folder are not games).
fn loose_programs(dir: &Path) -> Vec<(PathBuf, Kind)> {
    sorted_entries(dir)
        .into_iter()
        .filter(|p| p.is_file() && !is_excluded_exe(p) && !is_tool(p, &[]) && !dir_name(p).to_lowercase().starts_with("heroic-"))
        .filter_map(|p| {
            let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
            match ext.as_deref() {
                Some("exe") | Some("appimage") => kind_of(&p).map(|k| (p, k)),
                _ => None,
            }
        })
        .collect()
}

/// Every game in a folder of games: each program directly in it, and one game per subfolder.
pub fn scan_library(root: &Path) -> Vec<Candidate> {
    let mut out = Vec::new();
    if in_steam_library(root) {
        return out;
    }
    for (exe, kind) in loose_programs(root) {
        out.push(Candidate { name: names::clean(&names::exe_stem(&exe)), exe, dir: root.to_path_buf(), kind, is_root: true });
    }
    let mut dirs = Vec::new();
    for dir in sorted_entries(root) {
        // Heroic's folder holds its games next to its Wine prefixes: look inside it.
        if dir.is_dir() && dir_name(&dir).eq_ignore_ascii_case("heroic") {
            dirs.extend(sorted_entries(&dir));
        } else {
            dirs.push(dir);
        }
    }
    for dir in dirs {
        if !is_game_dir(&dir) {
            continue;
        }
        // A series or collection folder gives each of its games.
        for dir in group(&dir).unwrap_or_else(|| vec![dir.clone()]) {
            if let Some(f) = best_in(&dir, &[]) {
                out.push(Candidate { name: names::clean(&dir_name(&dir)), exe: f.exe, dir, kind: f.kind, is_root: false });
            }
        }
    }
    out
}

/// A game launcher, or a folder of Wine prefixes: never a game.
pub fn is_launcher(name: &str) -> bool {
    const NAMES: &[&str] = &["heroic", "heroicgameslauncher", "prefixes", "lutris", "bottles", "fauguslauncher", "playnite", "goggalaxy", "epicgameslauncher", "ubisoftconnect", "eaapp", "battlenet", "rockstargameslauncher"];
    let n: String = name.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    NAMES.contains(&n.as_str())
}

/// A folder that can hold a game: not a redistributable or tool folder, and not a Steam library.
fn is_game_dir(dir: &Path) -> bool {
    let name = dir_name(dir);
    dir.is_dir() && !is_excluded_dir(&name) && !is_launcher(&name) && !dir.join("drive_c").is_dir() && !dir.join("pfx/drive_c").is_dir() && !name.eq_ignore_ascii_case("steamapps") && !dir.join("steamapps").is_dir()
}

/// The games in a folder that only groups them: no program of its own, no folder that is part of
/// a game, and at least two subfolders with a game in them.
fn group(dir: &Path) -> Option<Vec<PathBuf>> {
    if !loose_programs(dir).is_empty() || !declared(dir).is_empty() {
        return None;
    }
    let entries = sorted_entries(dir);
    if entries.iter().any(|p| p.is_file() && kind_of(p) == Some(Kind::Native)) {
        return None;
    }
    let subs: Vec<PathBuf> = entries.into_iter().filter(|p| p.is_dir() && !dir_name(p).starts_with('.')).collect();
    if subs.iter().any(|p| GAME_PARTS.contains(&dir_name(p).to_ascii_lowercase().as_str()) || is_excluded_dir(&dir_name(p))) {
        return None;
    }
    let games: Vec<PathBuf> = subs.into_iter().filter(|p| is_game_dir(p) && best_in(p, &[]).is_some()).collect();
    (games.len() >= 2).then_some(games)
}

/// What dropping `path` on the window adds: a program is one game, a game folder is one game,
/// a folder of games is all of them. Empty when nothing launchable is found.
pub fn from_dropped(path: &Path) -> Vec<Candidate> {
    if path.is_file() {
        let Some(kind) = kind_of(path) else { return Vec::new() };
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = names::from_path(path).map(|n| names::split_words(&n)).unwrap_or_else(|| names::clean(&names::exe_stem(path)));
        return vec![Candidate { name, exe: path.to_path_buf(), dir, kind, is_root: false }];
    }
    if !path.is_dir() {
        return Vec::new();
    }
    let direct = loose_programs(path).len();
    let subdirs: Vec<PathBuf> = sorted_entries(path).into_iter().filter(|d| d.is_dir() && !is_excluded_dir(&dir_name(d))).collect();
    let sub_games = subdirs.iter().filter(|d| best_in(d, &[]).is_some()).count();
    // A game folder has its program inside it (and its own data folders); a folder of games has
    // either several loose programs and no folders, or several folders that each hold a game.
    let library = (direct >= 2 && subdirs.is_empty()) || (direct == 0 && sub_games >= 2);
    if library {
        return scan_library(path);
    }
    match best_in(path, &[]) {
        Some(f) => vec![Candidate { name: names::clean(&dir_name(path)), exe: f.exe, dir: path.to_path_buf(), kind: f.kind, is_root: false }],
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(p: &Path, bytes: &[u8]) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }

    fn elf(p: &Path) {
        touch(p, b"\x7fELF\x02\x01\x01\0........");
        fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn exclusions_cover_installers_and_helpers() {
        for n in ["unins000.exe", "UnityCrashHandler64.exe", "vc_redist.x64.exe", "setup.exe", "EasyAntiCheat_Setup.exe", "crashpad_handler", "chrome-sandbox"] {
            assert!(is_excluded_exe(Path::new(n)), "{n}");
        }
        for n in ["Hades.exe", "Celeste", "Game-Win64-Shipping.exe", "ULTRAKILL.x86_64"] {
            assert!(!is_excluded_exe(Path::new(n)), "{n}");
        }
        assert!(is_excluded_dir("Game_Data") && is_excluded_dir("_CommonRedist") && is_excluded_dir(".wine") && is_excluded_dir("Mods"));
        assert!(!is_excluded_dir("Binaries"));
    }

    #[test]
    fn kinds_are_told_apart() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        touch(&d.join("a.exe"), b"MZ");
        elf(&d.join("native"));
        touch(&d.join("data.pak"), b"x");
        touch(&d.join("plain"), b"not a program");
        fs::set_permissions(d.join("plain"), fs::Permissions::from_mode(0o755)).unwrap(); // executable, but not ELF
        touch(&d.join("start.sh"), b"#!/bin/sh\n");
        fs::set_permissions(d.join("start.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(kind_of(&d.join("a.exe")), Some(Kind::Windows));
        assert_eq!(kind_of(&d.join("native")), Some(Kind::Native));
        assert_eq!(kind_of(&d.join("start.sh")), Some(Kind::Native));
        assert_eq!(kind_of(&d.join("data.pak")), None);
        assert_eq!(kind_of(&d.join("plain")), None);
        assert_eq!(kind_of(&d.join("missing.exe")), None);
    }

    #[test]
    fn picks_the_game_not_its_helpers() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path().join("Hollow Knight");
        touch(&g.join("UnityCrashHandler64.exe"), &[0u8; 5000]);
        touch(&g.join("unins000.exe"), &[0u8; 9000]);
        touch(&g.join("hollow_knight.exe"), &[0u8; 100]);
        touch(&g.join("Redist/vcredist.exe"), &[0u8; 100_000]);
        let f = best_in(&g, &[]).unwrap();
        assert_eq!(f.exe, g.join("hollow_knight.exe"));
        assert_eq!(f.kind, Kind::Windows);
    }

    #[test]
    fn shallow_beats_deep_and_depth_is_limited() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path().join("Some Game");
        touch(&g.join("Game.exe"), &[0u8; 10]);
        touch(&g.join("a/b/c/Deep.exe"), &[0u8; 10]);
        touch(&g.join("a/b/c/d/e/f/TooDeep.exe"), &[0u8; 10_000_000]);
        assert_eq!(best_in(&g, &[]).unwrap().exe, g.join("Game.exe"));
        let only_deep = t.path().join("Other");
        touch(&only_deep.join("a/b/c/d/e/f/TooDeep.exe"), &[0u8; 10]);
        assert!(best_in(&only_deep, &[]).is_none());
        assert!(best_in(&t.path().join("nope"), &[]).is_none());
    }

    #[test]
    fn the_title_can_pick_between_two_programs() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path().join("install");
        touch(&g.join("Launcher.exe"), &[0u8; 8000]);
        touch(&g.join("Celeste.exe"), &[0u8; 100]);
        assert_eq!(best_in(&g, &["Celeste"]).unwrap().exe, g.join("Celeste.exe"));
    }

    #[test]
    fn a_native_build_wins_over_the_windows_one() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path().join("Celeste");
        touch(&g.join("Celeste.exe"), &[0u8; 2_000_000]);
        elf(&g.join("Celeste"));
        let f = best_in(&g, &[]).unwrap();
        assert_eq!((f.kind, f.exe), (Kind::Native, g.join("Celeste")));
    }

    #[test]
    fn scripts_count_only_with_a_telling_name() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path().join("Quake");
        for n in ["start.sh", "fix_permissions.sh"] {
            touch(&g.join(n), b"#!/bin/sh\n");
            fs::set_permissions(g.join(n), fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(best_in(&g, &[]).unwrap().exe, g.join("start.sh"));
    }

    #[test]
    fn a_library_folder_gives_one_game_per_subfolder() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("Loose Game.exe"), &[0u8; 10]);
        touch(&r.join("setup.exe"), &[0u8; 10]);
        touch(&r.join("DarksidersGenesis/Binaries/Win64/DarksidersGenesis-Win64-Shipping.exe"), &[0u8; 10]);
        touch(&r.join("Hades/Hades.exe"), &[0u8; 10]);
        touch(&r.join("Empty Folder/readme.txt"), b"x");
        touch(&r.join("_CommonRedist/vcredist.exe"), &[0u8; 10]);
        let games = scan_library(r);
        let mut got: Vec<(&str, bool)> = games.iter().map(|c| (c.name.as_str(), c.is_root)).collect();
        got.sort();
        assert_eq!(got, [("Darksiders Genesis", false), ("Hades", false), ("Loose Game", true)]);
        // Steam's own library is left to Steam.
        assert!(scan_library(&r.join("steamapps/common")).is_empty());
        touch(&r.join("steamapps/common/X/X.exe"), &[0u8; 10]);
        assert!(scan_library(&r.join("steamapps/common")).is_empty());
    }

    #[test]
    fn dropping_a_file_or_a_folder() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("Games/Hades/Hades.exe"), &[0u8; 10]);
        touch(&r.join("Games/Hades/Content/x.dat"), b"x");
        touch(&r.join("Games/Celeste/Celeste.exe"), &[0u8; 10]);
        // a program
        let one = from_dropped(&r.join("Games/Hades/Hades.exe"));
        assert_eq!((one.len(), one[0].name.as_str(), one[0].kind), (1, "Hades", Kind::Windows));
        // a game folder
        let game = from_dropped(&r.join("Games/Hades"));
        assert_eq!((game.len(), game[0].name.as_str()), (1, "Hades"));
        // a folder of games
        assert_eq!(from_dropped(&r.join("Games")).len(), 2);
        // not a game
        touch(&r.join("notes.txt"), b"x");
        assert!(from_dropped(&r.join("notes.txt")).is_empty());
        assert!(from_dropped(&r.join("Games/Hades/Content")).is_empty());
        assert!(from_dropped(&r.join("missing")).is_empty());
    }

    #[test]
    fn a_game_folder_with_two_programs_and_data_folders_is_one_game() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path().join("Big Game");
        touch(&g.join("BigGame.exe"), &[0u8; 100]);
        touch(&g.join("Launcher.exe"), &[0u8; 100]);
        touch(&g.join("Data/level.dat"), b"x");
        let c = from_dropped(&g);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].exe, g.join("BigGame.exe"));
    }

    #[test]
    fn a_folder_of_loose_programs_is_a_library() {
        let t = tempfile::tempdir().unwrap();
        touch(&t.path().join("One.exe"), &[0u8; 10]);
        touch(&t.path().join("Two.AppImage"), &[0u8; 10]);
        assert_eq!(from_dropped(t.path()).len(), 2);
    }

    #[test]
    fn a_collection_folder_gives_each_of_its_games() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("Trilogy/One/One.exe"), b"MZ");
        touch(&r.join("Trilogy/Two/Two.exe"), b"MZ");
        touch(&r.join("Solo/bin/Solo.exe"), b"MZ");
        touch(&r.join("Solo/tools/Extra.exe"), b"MZ");
        let mut got: Vec<String> = scan_library(r).into_iter().map(|c| c.name).collect();
        got.sort();
        assert_eq!(got, ["One", "Solo", "Two"]);
    }

    #[test]
    fn shipping_programs_declared_programs_and_tools() {
        let t = tempfile::tempdir().unwrap();
        let ue = t.path().join("My Project");
        touch(&ue.join("Stub.exe"), b"MZ");
        touch(&ue.join("Proj/Binaries/Win64/Proj-Win64-Shipping.exe"), b"MZ");
        assert_eq!(best_in(&ue, &[]).unwrap().exe, ue.join("Proj/Binaries/Win64/Proj-Win64-Shipping.exe"));
        let gog = t.path().join("Old Game");
        touch(&gog.join("Other.exe"), b"MZ");
        touch(&gog.join("sys/og.exe"), b"MZ");
        touch(&gog.join("goggame-1.info"), br#"{"playTasks":[{"isPrimary":true,"path":"sys\\og.exe"}]}"#);
        assert_eq!(best_in(&gog, &[]).unwrap().exe, gog.join("sys/og.exe"));
        let tools = t.path().join("Tools Only");
        touch(&tools.join("LevelEditor.exe"), b"MZ");
        touch(&tools.join("DedicatedServer.exe"), b"MZ");
        assert!(best_in(&tools, &[]).is_none());
    }

    #[test]
    fn launchers_and_prefixes_are_not_games() {
        let t = tempfile::tempdir().unwrap();
        for f in ["Heroic/Prefixes/default/A/drive_c/a.exe", "Heroic/Black Book/BlackBook.exe", "Prefixes/x/y.exe", "GOG Galaxy/GalaxyClient.exe"] {
            let p = t.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "MZ").unwrap();
        }
        let names: Vec<String> = scan_library(t.path()).into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Black Book"]);
    }
}
