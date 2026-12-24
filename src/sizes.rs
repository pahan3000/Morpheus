//! Where a local (non-Steam) game's files are and how much space they take, so every platform can
//! show "Install Size". Folders are measured once per run, on a background thread.

use crate::library::{Entry, LocalGame};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};

/// id -> None while being measured, Some(bytes) when done (0 = unknown).
static SIZES: Mutex<Option<HashMap<String, Option<u64>>>> = Mutex::new(None);
static QUEUE: OnceLock<Mutex<Sender<(String, PathBuf)>>> = OnceLock::new();

/// The ROM an emulated game starts: the last argument that is an existing file.
fn rom(g: &LocalGame) -> Option<PathBuf> {
    if !g.id.starts_with(crate::emu::ID_PREFIX) {
        return None;
    }
    let mut words = vec![String::new()];
    let mut quote = None;
    for c in g.args.chars() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, c) if c.is_whitespace() => words.push(String::new()),
            (_, c) => words.last_mut()?.push(c),
        }
    }
    words.into_iter().rev().map(PathBuf::from).find(|p| p.is_absolute() && p.is_file())
}

/// The folder shown as "Installation Folder".
pub fn folder(g: &LocalGame, recomp_data: &str) -> Option<PathBuf> {
    match rom(g) {
        Some(r) => r.parent().map(PathBuf::from),
        None => Entry::local_folder(g, recomp_data),
    }
}

/// What gets measured: the ROM for emulated games, else the game's folder. Shared places such as the
/// home folder are not a game's folder and are never measured.
fn target(g: &LocalGame, recomp_data: &str) -> Option<PathBuf> {
    if g.id.starts_with(crate::emu::ID_PREFIX) {
        return rom(g);
    }
    let f = Entry::local_folder(g, recomp_data)?;
    (!shared(&f)).then(|| game_root(&f))
}

fn shared(f: &Path) -> bool {
    f.components().count() < 3
        || dirs::home_dir().is_some_and(|h| h.starts_with(f) || ["Desktop", "Downloads", "Games", ".local/bin"].iter().any(|d| h.join(d) == f))
        || f.starts_with("/usr")
}

/// The whole game's folder, when the program sits deeper inside it (`Game/Project/Binaries/Win64`).
/// In a Steam library that is the folder under `steamapps/common`. Elsewhere only the usual program
/// folders are stepped out of, and never into a shared place.
pub fn game_root(dir: &Path) -> PathBuf {
    let named = |p: &Path, names: &[&str]| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| names.iter().any(|x| n.eq_ignore_ascii_case(x)));
    if let Some(r) = dir.ancestors().find(|a| a.parent().is_some_and(|c| named(c, &["common"]) && c.parent().is_some_and(|s| named(s, &["steamapps"])))) {
        return r.to_path_buf();
    }
    let mut at = dir;
    let mut unreal = false;
    while named(at, &["win64", "win32", "wingdk", "x64", "x86", "x86_64", "bin", "bin64", "binaries"]) {
        let Some(up) = at.parent().filter(|p| !shared(p)) else { break };
        unreal |= named(at, &["binaries"]);
        at = up;
    }
    // Unreal: `Game/Engine` sits next to `Game/Project`, so the game is one more folder up.
    match at.parent() {
        Some(up) if unreal && !shared(up) && up.join("Engine").is_dir() => up.to_path_buf(),
        _ => at.to_path_buf(),
    }
}

/// The game folder of a local game, None for shared places.
pub fn root(g: &LocalGame) -> Option<PathBuf> {
    Entry::local_folder(g, "").filter(|f| !shared(f)).map(|f| game_root(&f))
}

/// A .cue or .m3u is only a list: the discs next to it are what takes the space.
fn rom_size(p: &Path) -> u64 {
    let len = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ext != "cue" && ext != "m3u" {
        return len(p);
    }
    let dir = p.parent().unwrap_or(Path::new("."));
    let text = std::fs::read_to_string(p).unwrap_or_default();
    let listed: u64 = text
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            if ext == "cue" {
                l.strip_prefix("FILE ").and_then(|r| r.split('"').nth(1)).map(|n| len(&dir.join(n)))
            } else {
                (!l.is_empty() && !l.starts_with('#')).then(|| rom_size(&dir.join(l)))
            }
        })
        .sum();
    len(p) + listed
}

/// Size of a file or folder. Links are not followed.
fn measure(p: &Path) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if m.is_dir() {
        std::fs::read_dir(p).map(|d| d.flatten().map(|e| measure(&e.path())).sum()).unwrap_or(0)
    } else if m.is_file() {
        m.len()
    } else {
        0
    }
}

/// Starts measuring a game that hasn't been measured yet. Cheap to call every frame.
pub fn request(g: &LocalGame, recomp_data: &str) {
    let mut s = SIZES.lock().unwrap_or_else(|e| e.into_inner());
    let map = s.get_or_insert_with(HashMap::new);
    if map.contains_key(&g.id) {
        return;
    }
    let Some(path) = target(g, recomp_data) else {
        map.insert(g.id.clone(), Some(0));
        return;
    };
    map.insert(g.id.clone(), None);
    let tx = QUEUE.get_or_init(|| {
        let (tx, rx) = channel::<(String, PathBuf)>();
        std::thread::spawn(move || {
            for (id, path) in rx {
                let bytes = if id.starts_with(crate::emu::ID_PREFIX) { rom_size(&path) } else { measure(&path) };
                SIZES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(id, Some(bytes));
            }
        });
        Mutex::new(tx)
    });
    let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send((g.id.clone(), path));
}

/// None = still measuring, Some(0) = unknown.
pub fn get(id: &str) -> Option<u64> {
    SIZES.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(id).copied()).unwrap_or(Some(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_game_is_measured_not_its_program_folder() {
        let p = Path::new("/mnt/ssd/steamapps/common/Darksiders/Project/Binaries/Win64");
        assert_eq!(game_root(p), Path::new("/mnt/ssd/steamapps/common/Darksiders"));
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("Game/Project/Binaries/Win64");
        std::fs::create_dir_all(&exe).unwrap();
        std::fs::create_dir_all(t.path().join("Game/Engine")).unwrap();
        assert_eq!(game_root(&exe), t.path().join("Game"));
        assert_eq!(game_root(&t.path().join("Other/bin/x64")), t.path().join("Other"));
        assert_eq!(game_root(&t.path().join("Flat")), t.path().join("Flat"));
    }

    #[test]
    fn a_cue_counts_its_tracks() {
        let d = std::env::temp_dir().join(format!("morpheus-sizes-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a b.bin"), [0u8; 1000]).unwrap();
        let cue = "FILE \"a b.bin\" BINARY\n";
        std::fs::write(d.join("g.cue"), cue).unwrap();
        assert_eq!(rom_size(&d.join("g.cue")), 1000 + cue.len() as u64);
        assert_eq!(measure(&d), 1000 + cue.len() as u64);
        let _ = std::fs::remove_dir_all(&d);
    }
}
