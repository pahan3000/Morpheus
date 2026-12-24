//! Adding local games without typing: programs and folders dropped on the window, and folders
//! Morpheus scans (Settings → Library). Port of the overlay's "Local Games Store" scanner.
//!
//! * A game Morpheus already has is never added twice (same program, or a game already installed in that folder).
//! * A game found by a scan and later removed by you is not brought back: the scan keeps a history of
//!   what it added (`~/.local/share/morpheus/scan_history.txt`). Dropping a game on the window always works.

use crate::exefind::{self, Candidate};
use crate::library::{self, LocalGame};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn canon(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// The programs and folders of the games Morpheus already has.
#[derive(Debug, Default)]
pub struct Known {
    exes: HashSet<PathBuf>,
    dirs: Vec<PathBuf>,
}

impl Known {
    pub fn from_games(games: &[LocalGame]) -> Self {
        let mut k = Known::default();
        for g in games {
            let p = library::expand_tilde(g.command.trim());
            if p.is_file() {
                let c = canon(&p);
                if let Some(d) = c.parent() {
                    k.dirs.push(d.to_path_buf());
                }
                k.exes.insert(c);
            }
        }
        k
    }

    /// Already a game: this very program, or (for a game folder) a game installed inside it.
    pub fn has(&self, c: &Candidate) -> bool {
        if self.exes.contains(&canon(&c.exe)) {
            return true;
        }
        if c.is_root {
            return false;
        }
        let dir = canon(&c.dir);
        self.dirs.iter().any(|d| d.starts_with(&dir))
    }
}

pub fn history_path() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/scan_history.txt")
}

fn key(exe: &Path) -> String {
    canon(exe).to_string_lossy().into_owned()
}

pub fn load_history(path: &Path) -> HashSet<String> {
    std::fs::read_to_string(path).map(|t| t.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()).unwrap_or_default()
}

pub fn append_history(path: &Path, exes: &[PathBuf]) {
    if exes.is_empty() {
        return;
    }
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let mut text = std::fs::read_to_string(path).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    for e in exes {
        text.push_str(&key(e));
        text.push('\n');
    }
    let _ = std::fs::write(path, text);
}

pub fn clear_history(path: &Path) {
    let _ = std::fs::remove_file(path);
}

/// Tools and apps often kept beside games. Matched anywhere in the folder or program name.
const NOT_GAMES: &[&str] = &[
    "steamless", "rcjit", "bylampa", "recomplibrary", "cheatengine", "wemod", "trainer", "optiscaler", "reshade",
    "modorganizer", "modmanager", "specialk", "goldberg", "steamautocrack", "retroarch", "pcsx2", "rpcs3", "duckstation",
];
/// Files the common engines and stores put next to a game.
const GAME_FILES: &[&str] = &["steam_api.dll", "steam_api64.dll", "libsteam_api.so", "unityplayer.dll", "unityplayer.so", "data.win", "microsoftgame.config"];
/// Without any of those, a game has to be at least this big.
const GAME_BYTES: u64 = 150 * 1024 * 1024;

fn has_game_files(dir: &Path, depth: u32, bytes: &mut u64, seen: &mut u32) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    for e in rd.flatten() {
        *seen += 1;
        if *seen > 5000 {
            return false;
        }
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            if depth < 4 && has_game_files(&e.path(), depth + 1, bytes, seen) {
                return true;
            }
        } else {
            *bytes += e.metadata().map_or(0, |m| m.len());
            if *bytes >= GAME_BYTES || GAME_FILES.contains(&name.as_str()) || name.starts_with("goggame-") || name.ends_with(".pck") || name.ends_with("-shipping.exe") {
                return true;
            }
        }
    }
    false
}

/// Whether a scan should take this find. Dropping or picking a program skips this check.
fn is_game(c: &Candidate) -> bool {
    let own = if c.is_root { c.exe.file_stem() } else { c.dir.file_name() };
    let own = crate::names::norm(&own.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    if NOT_GAMES.iter().any(|n| own.contains(n)) {
        return false;
    }
    if c.is_root {
        return std::fs::metadata(&c.exe).is_ok_and(|m| m.len() >= 50 * 1024 * 1024);
    }
    has_game_files(&c.dir, 0, &mut 0, &mut 0)
}

/// Ids of launchers and prefix folders that an earlier scan added as games. Only what the scan added itself:
/// a program you added or dropped by hand stays.
pub fn scanned_launchers(games: &[LocalGame], history: &HashSet<String>) -> Vec<String> {
    games
        .iter()
        .filter(|g| exefind::is_launcher(&g.name) && history.contains(&key(&library::expand_tilde(g.command.trim()))))
        .map(|g| g.id.clone())
        .collect()
}

/// New games in the scan folders: not known yet and not in the history. Folders that don't exist are skipped.
pub fn scan_folders(folders: &[String], known: &Known, history: &HashSet<String>) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    for f in folders.iter().map(|f| f.trim()).filter(|f| !f.is_empty()) {
        let root = library::expand_tilde(f);
        if !root.is_dir() {
            continue;
        }
        for c in exefind::scan_library(&root) {
            if !is_game(&c) || known.has(&c) || history.contains(&key(&c.exe)) || !seen.insert(canon(&c.exe)) {
                continue;
            }
            out.push(c);
        }
    }
    out
}

/// What dropping these paths adds: the new games, and how many were there already.
pub fn from_dropped(paths: &[PathBuf], known: &Known) -> (Vec<Candidate>, usize) {
    let mut out: Vec<Candidate> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut already = 0;
    for p in paths {
        for c in exefind::from_dropped(p) {
            if known.has(&c) || !seen.insert(canon(&c.exe)) {
                already += 1;
            } else {
                out.push(c);
            }
        }
    }
    (out, already)
}

/// Local games for the found programs. Ids are unique among `taken` and each other.
pub fn to_games(cands: &[Candidate], taken: &HashSet<String>) -> Vec<LocalGame> {
    let mut used = taken.clone();
    cands
        .iter()
        .map(|c| {
            let id = loop {
                let id = library::new_id();
                if used.insert(id.clone()) {
                    break id;
                }
            };
            LocalGame { id, name: c.name.clone(), command: c.exe.to_string_lossy().into_owned(), platform: crate::grouping::DEFAULT_PLATFORM.into(), ..Default::default() }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"MZ").unwrap();
        fs::write(p.parent().unwrap().join("steam_api64.dll"), b"x").unwrap();
    }

    fn game(exe: &Path) -> LocalGame {
        LocalGame { id: "x".into(), name: "X".into(), command: exe.to_string_lossy().into_owned(), ..Default::default() }
    }

    #[test]
    fn games_already_in_the_launcher_are_not_added_again() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("Lib/Hades/Hades.exe"));
        touch(&r.join("Lib/Celeste/Celeste.exe"));
        // Hades is known by its program; Celeste by a different program inside its folder.
        touch(&r.join("Lib/Celeste/bin/Other.exe"));
        let known = Known::from_games(&[game(&r.join("Lib/Hades/Hades.exe")), game(&r.join("Lib/Celeste/bin/Other.exe"))]);
        let folders = vec![r.join("Lib").to_string_lossy().into_owned()];
        assert!(scan_folders(&folders, &known, &HashSet::new()).is_empty());
        // a game with a command line (not a file) is simply ignored
        let k2 = Known::from_games(&[LocalGame { command: "wine /nope/x.exe".into(), ..Default::default() }]);
        assert_eq!(scan_folders(&folders, &k2, &HashSet::new()).len(), 2);
    }

    #[test]
    fn a_scan_leaves_apps_and_tools_out() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("Lib/Hades/Hades.exe"));
        touch(&r.join("Lib/Steamless/Steamless.exe"));
        fs::create_dir_all(r.join("Lib/SomeApp")).unwrap();
        fs::write(r.join("Lib/SomeApp/SomeApp.exe"), b"MZ").unwrap();
        fs::write(r.join("Lib/Loose.exe"), b"MZ").unwrap();
        let found = scan_folders(&[r.join("Lib").to_string_lossy().into_owned()], &Known::default(), &HashSet::new());
        assert_eq!(found.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Hades"]);
        assert_eq!(to_games(&found, &HashSet::new())[0].platform, "PC");
    }

    #[test]
    fn the_history_keeps_removed_games_away() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("Lib/Hades/Hades.exe"));
        touch(&r.join("Lib/Celeste/Celeste.exe"));
        let folders = vec![r.join("Lib").to_string_lossy().into_owned(), "/definitely/not/here".into(), "  ".into()];
        let hist = r.join("data/history.txt");
        let first = scan_folders(&folders, &Known::default(), &load_history(&hist));
        assert_eq!(first.len(), 2);
        append_history(&hist, &first.iter().map(|c| c.exe.clone()).collect::<Vec<_>>());
        // the games were removed again: a new scan must not find them
        assert!(scan_folders(&folders, &Known::default(), &load_history(&hist)).is_empty());
        // a new game still shows up
        touch(&r.join("Lib/Doom/Doom.exe"));
        let again = scan_folders(&folders, &Known::default(), &load_history(&hist));
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].name, "Doom");
        clear_history(&hist);
        assert_eq!(scan_folders(&folders, &Known::default(), &load_history(&hist)).len(), 3);
    }

    #[test]
    fn dropping_ignores_the_history_but_not_the_known_games() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("Hades/Hades.exe"));
        touch(&r.join("Celeste/Celeste.exe"));
        let known = Known::from_games(&[game(&r.join("Hades/Hades.exe"))]);
        let drop = vec![r.join("Hades"), r.join("Celeste/Celeste.exe"), r.join("Celeste")];
        let (new, already) = from_dropped(&drop, &known);
        assert_eq!(new.len(), 1);
        assert_eq!(new[0].name, "Celeste");
        assert_eq!(already, 2); // Hades, and Celeste a second time
    }

    #[test]
    fn new_games_get_unique_ids_and_the_program_as_command() {
        let t = tempfile::tempdir().unwrap();
        touch(&t.path().join("A/A.exe"));
        touch(&t.path().join("B/B.exe"));
        let cands = exefind::scan_library(t.path());
        assert_eq!(cands.len(), 2);
        let taken: HashSet<String> = ["old".to_string()].into();
        let games = to_games(&cands, &taken);
        assert_ne!(games[0].id, games[1].id);
        assert_eq!(games[0].command, cands[0].exe.to_string_lossy());
        assert_eq!(games[0].name, "A");
        assert!(games[0].meta.is_default());
    }
}
