//! RetroArch as the emulator for systems that have no emulator of their own (or whose emulator isn't installed).
//! Like Playnite's RetroArch profiles: each system lists the libretro cores that can run it, Morpheus looks
//! for the cores that are installed and starts the game with `retroarch -L <core> <rom>`.

use std::path::{Path, PathBuf};

pub struct RetroSystem {
    pub platform: &'static str,
    pub folders: &'static [&'static str],
    pub exts: &'static [&'static str],
    /// libretro cores that run it, best first (the file is `<name>_libretro.so`).
    pub cores: &'static [&'static str],
}

pub const SYSTEMS: &[RetroSystem] = &[
    RetroSystem { platform: "Sega Genesis", folders: &["genesis", "megadrive", "md", "segagenesis"], exts: &["md", "gen", "smd", "bin", "zip"], cores: &["genesis_plus_gx", "picodrive"] },
    RetroSystem { platform: "Sega Master System", folders: &["mastersystem", "sms"], exts: &["sms", "zip"], cores: &["genesis_plus_gx", "picodrive"] },
    RetroSystem { platform: "Sega Game Gear", folders: &["gamegear", "gg"], exts: &["gg", "zip"], cores: &["genesis_plus_gx"] },
    RetroSystem { platform: "Sega CD", folders: &["segacd", "megacd"], exts: &["cue", "chd", "iso"], cores: &["genesis_plus_gx", "picodrive"] },
    RetroSystem { platform: "Sega 32X", folders: &["sega32x", "32x"], exts: &["32x", "zip"], cores: &["picodrive"] },
    RetroSystem { platform: "Sega Saturn", folders: &["saturn", "segasaturn"], exts: &["cue", "chd", "iso"], cores: &["mednafen_saturn", "yabasanshiro", "kronos"] },
    RetroSystem { platform: "Sega Dreamcast", folders: &["dreamcast", "dc"], exts: &["cdi", "gdi", "chd", "cue"], cores: &["flycast"] },
    RetroSystem { platform: "NEC PC Engine", folders: &["pcengine", "pce", "tg16", "turbografx"], exts: &["pce", "chd", "cue", "zip"], cores: &["mednafen_pce_fast", "mednafen_pce"] },
    RetroSystem { platform: "Atari 2600", folders: &["atari2600", "a2600"], exts: &["a26", "bin", "zip"], cores: &["stella"] },
    RetroSystem { platform: "Atari 7800", folders: &["atari7800", "a7800"], exts: &["a78", "zip"], cores: &["prosystem"] },
    RetroSystem { platform: "Atari Lynx", folders: &["lynx", "atarilynx"], exts: &["lnx", "zip"], cores: &["handy", "mednafen_lynx"] },
    RetroSystem { platform: "Neo Geo Pocket", folders: &["ngp", "ngpc", "neogeopocket"], exts: &["ngp", "ngc", "zip"], cores: &["mednafen_ngp"] },
    RetroSystem { platform: "WonderSwan", folders: &["wonderswan", "wsc", "ws"], exts: &["ws", "wsc", "zip"], cores: &["mednafen_wswan"] },
    RetroSystem { platform: "Arcade", folders: &["arcade", "mame", "fbneo", "neogeo", "cps1", "cps2", "cps3"], exts: &["zip", "7z"], cores: &["fbneo", "mame2003_plus", "mame"] },
    RetroSystem { platform: "Virtual Boy", folders: &["virtualboy", "vb"], exts: &["vb", "vboy", "zip"], cores: &["mednafen_vb"] },
    // The systems that have an emulator of their own, as the fallback when it isn't installed.
    RetroSystem { platform: "Super Nintendo", folders: &["snes", "sfc"], exts: &["sfc", "smc", "zip"], cores: &["snes9x", "bsnes", "mesen-s"] },
    RetroSystem { platform: "Nintendo Entertainment System", folders: &["nes", "famicom"], exts: &["nes", "zip"], cores: &["fceumm", "nestopia", "mesen"] },
    RetroSystem { platform: "Game Boy", folders: &["gb"], exts: &["gb", "zip"], cores: &["gambatte", "mgba", "sameboy"] },
    RetroSystem { platform: "Game Boy Color", folders: &["gbc"], exts: &["gbc", "zip"], cores: &["gambatte", "mgba", "sameboy"] },
    RetroSystem { platform: "Game Boy Advance", folders: &["gba"], exts: &["gba", "zip"], cores: &["mgba", "vba_next", "gpsp"] },
    RetroSystem { platform: "Nintendo DS", folders: &["nds", "ds"], exts: &["nds"], cores: &["melonds", "desmume"] },
    RetroSystem { platform: "Nintendo 64", folders: &["n64"], exts: &["z64", "n64", "v64"], cores: &["mupen64plus_next", "parallel_n64"] },
    RetroSystem { platform: "Sony PlayStation", folders: &["psx", "ps1", "playstation"], exts: &["cue", "chd", "pbp", "iso", "m3u"], cores: &["swanstation", "mednafen_psx_hw", "pcsx_rearmed"] },
    RetroSystem { platform: "Sony PSP", folders: &["psp"], exts: &["iso", "cso", "chd", "pbp"], cores: &["ppsspp"] },
];

fn lower_ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// The RetroArch system a ROM belongs to by the nearest folder that names one (below `root`, or the root itself).
pub fn system_of(rom: &Path, root: &Path) -> Option<&'static RetroSystem> {
    let ext = lower_ext(rom);
    for dir in rom.ancestors().skip(1) {
        let name = dir.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if let Some(s) = SYSTEMS.iter().find(|s| s.folders.contains(&name.as_str())) {
            return s.exts.contains(&ext.as_str()).then_some(s);
        }
        if dir == root {
            break;
        }
    }
    None
}

/// The system for a platform name (the fallback for a system whose own emulator is missing).
pub fn system_for_platform(platform: &str) -> Option<&'static RetroSystem> {
    SYSTEMS.iter().find(|s| s.platform == platform)
}

/// Where cores are, as (the folder on this machine, the same folder as the program sees it: a Flatpak's own
/// cores live in its sandbox under /app).
pub type CoreDirs = Vec<(PathBuf, PathBuf)>;

/// `<core>_libretro.so` in the first folder that has one of the system's cores, best core first; the path is the
/// one to give the program.
pub fn find_core(sys: &RetroSystem, dirs: &CoreDirs) -> Option<(String, PathBuf)> {
    for core in sys.cores {
        let file = format!("{core}_libretro.so");
        if let Some((_, seen)) = dirs.iter().find(|(host, _)| host.join(&file).is_file()) {
            return Some((core.to_string(), seen.join(file)));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems_and_cores() {
        let root = Path::new("/r");
        assert_eq!(system_of(Path::new("/r/genesis/a.md"), root).unwrap().platform, "Sega Genesis");
        assert_eq!(system_of(Path::new("/r/dreamcast/a.gdi"), root).unwrap().platform, "Sega Dreamcast");
        assert!(system_of(Path::new("/r/genesis/a.txt"), root).is_none());
        assert!(system_of(Path::new("/r/unknown/a.md"), root).is_none());
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("picodrive_libretro.so"), b"x").unwrap();
        let sys = system_for_platform("Sega Genesis").unwrap();
        let (name, path) = find_core(sys, &vec![(d.path().to_path_buf(), PathBuf::from("/app/lib/libretro"))]).unwrap();
        assert_eq!(name, "picodrive");
        assert_eq!(path, PathBuf::from("/app/lib/libretro/picodrive_libretro.so"));
        assert!(find_core(system_for_platform("Sega Dreamcast").unwrap(), &vec![(d.path().to_path_buf(), d.path().to_path_buf())]).is_none());
    }
}
