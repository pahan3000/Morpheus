//! Does a game ship an upscaler library that OptiScaler, DLSS Enabler, HelixSR or DLSS-NR can take
//! over? Those injectors replace or hook the game's own DLSS / FSR / XeSS libraries, so a game
//! without any of them has nothing to work with and the upscaler setting would do nothing (or break
//! the launch). The check looks for the libraries by name in the game's folder.

use std::fs;
use std::path::Path;

/// File-name starts of the libraries a game ships when it has an upscaler of its own.
const PREFIXES: [&str; 8] = [
    "nvngx_dlss", // DLSS, DLSS-D, DLSS-G
    "sl.dlss",    // Streamline plugins
    "sl.interposer",
    "libxess", // XeSS
    "amd_fidelityfx", // FSR 3 / FidelityFX SDK
    "ffx_fsr",  // FSR 2 / FSR 3 (older SDK names)
    "ffx_backend",
    "ffx_frameinterpolation",
];

const MAX_DEPTH: u32 = 10; // Unreal keeps DLSS about eight folders down
const MAX_ENTRIES: u32 = 60_000;

fn is_upscaler_lib(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".dll") && PREFIXES.iter().any(|p| n.starts_with(p))
}

/// The game folder holds a DLSS / FSR / XeSS library.
pub fn has_upscaler_lib(dir: &Path) -> bool {
    scan(dir, 0, &mut 0)
}

fn scan(dir: &Path, depth: u32, seen: &mut u32) -> bool {
    let Ok(rd) = fs::read_dir(dir) else { return false };
    let mut subs = Vec::new();
    let entries: Vec<_> = rd.flatten().collect();
    // An injector put here earlier brings FSR / XeSS libraries of its own: those say nothing about the game.
    let injected = entries.iter().any(|e| {
        let n = e.file_name().to_string_lossy().to_ascii_lowercase();
        n == "optiscaler.ini" || n.starts_with("dlss-enabler")
    });
    for e in entries {
        *seen += 1;
        if *seen > MAX_ENTRIES {
            return false;
        }
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            subs.push(e.path()); // symlinked folders are not followed: no loops
        } else if is_upscaler_lib(&e.file_name().to_string_lossy())
            && !(injected && ["libxess", "amd_fidelityfx"].iter().any(|p| e.file_name().to_string_lossy().to_ascii_lowercase().starts_with(p)))
        {
            return true;
        }
    }
    depth < MAX_DEPTH && subs.into_iter().any(|d| scan(&d, depth + 1, seen))
}

static FOUND: std::sync::Mutex<Option<std::collections::BTreeSet<String>>> = std::sync::Mutex::new(None);

/// Looks through the game folders in the background; `take_without` hands over the games with no library.
pub fn scan_games(games: Vec<(String, std::path::PathBuf)>, done: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        let none = games.into_iter().filter(|(_, d)| d.is_dir() && !has_upscaler_lib(d)).map(|(k, _)| k).collect();
        if let Ok(mut f) = FOUND.lock() {
            *f = Some(none);
        }
        done();
    });
}

pub fn take_without() -> Option<std::collections::BTreeSet<String>> {
    FOUND.lock().ok().and_then(|mut f| f.take())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_libraries_a_game_ships() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path();
        fs::create_dir_all(g.join("Engine/Plugins/DLSS/Binaries/ThirdParty/Win64")).unwrap();
        fs::write(g.join("Game.exe"), b"x").unwrap();
        fs::write(g.join("d3dcompiler_47.dll"), b"x").unwrap(); // not an upscaler
        assert!(!has_upscaler_lib(g));
        fs::write(g.join("Engine/Plugins/DLSS/Binaries/ThirdParty/Win64/nvngx_dlss.dll"), b"x").unwrap();
        assert!(has_upscaler_lib(g));
        let u = tempfile::tempdir().unwrap();
        fs::write(u.path().join("Amd_Fidelityfx_Dx12.DLL"), b"x").unwrap();
        assert!(has_upscaler_lib(u.path()));
        let x = tempfile::tempdir().unwrap();
        fs::write(x.path().join("libxess.dll"), b"x").unwrap();
        assert!(has_upscaler_lib(x.path()));
        assert!(!has_upscaler_lib(&g.join("missing")));
    }
}
