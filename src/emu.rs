//! Emulator support: scans a ROM folder (`<root>/<system>/...`) and turns every ROM into a local game
//! that starts in the matching installed emulator (program on the PATH, Flatpak or AppImage).

use crate::library::LocalGame;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const ID_PREFIX: &str = "emu-";

struct System {
    platform: &'static str,
    folders: &'static [&'static str],
    exts: &'static [&'static str],
    /// Extensions that mean this system even outside a system folder.
    own: &'static [&'static str],
    bins: &'static [&'static str],
    flatpak: &'static str,
    /// Words between the emulator and the ROM.
    args: &'static [&'static str],
    /// The emulator's id on the Emulators page (empty = none): its picked build starts the games.
    emu: &'static str,
    /// The ROM is a file of this exact name inside the game's folder (a PS4 game is its `eboot.bin`).
    file_name: &'static str,
}

const DOLPHIN: &[&str] = &["dolphin-emu"];
const SYSTEMS: &[System] = &[
    System { platform: "Sony PlayStation", folders: &["psx", "ps1", "playstation"], exts: &["cue", "chd", "pbp", "iso", "m3u"], own: &[], bins: &["duckstation-qt", "duckstation"], flatpak: "org.duckstation.DuckStation", args: &["-batch", "--"], emu: "", file_name: "" },
    System { platform: "Sony PlayStation 2", folders: &["ps2", "playstation2"], exts: &["iso", "chd", "cso", "zso"], own: &[], bins: &["pcsx2-qt", "pcsx2"], flatpak: "net.pcsx2.PCSX2", args: &["-batch", "--"], emu: "", file_name: "" },
    System { platform: "Sony PSP", folders: &["psp"], exts: &["iso", "cso", "chd", "pbp"], own: &[], bins: &["PPSSPPSDL", "PPSSPPQt", "ppsspp"], flatpak: "org.ppsspp.PPSSPP", args: &[], emu: "", file_name: "" },
    System { platform: "Nintendo GameCube", folders: &["gc", "gamecube", "ngc"], exts: &["iso", "rvz", "gcz", "ciso", "gcm", "m3u"], own: &["gcm"], bins: DOLPHIN, flatpak: "org.DolphinEmu.dolphin-emu", args: &["-b", "-e"], emu: "", file_name: "" },
    System { platform: "Nintendo Wii", folders: &["wii"], exts: &["iso", "rvz", "wbfs", "gcz", "wad"], own: &["wbfs"], bins: DOLPHIN, flatpak: "org.DolphinEmu.dolphin-emu", args: &["-b", "-e"], emu: "", file_name: "" },
    System { platform: "Nintendo 64", folders: &["n64"], exts: &["z64", "n64", "v64"], own: &["z64", "n64", "v64"], bins: &["RMG"], flatpak: "com.github.Rosalie241.RMG", args: &[], emu: "", file_name: "" },
    System { platform: "Super Nintendo", folders: &["snes", "sfc"], exts: &["sfc", "smc", "zip"], own: &["sfc", "smc"], bins: &["superzsnes", "SuperZSNES", "zsnes"], flatpak: "", args: &[], emu: "superzsnes", file_name: "" },
    System { platform: "Sony PlayStation 3", folders: &["ps3", "playstation3"], exts: &["iso"], own: &[], bins: &["rpcs3"], flatpak: "net.rpcs3.RPCS3", args: &["--no-gui"], emu: "rpcs3", file_name: "" },
    System { platform: "Sony PlayStation 4", folders: &["ps4", "playstation4"], exts: &["bin"], own: &[], bins: &["shadps4", "shadPS4"], flatpak: "net.shadps4.shadPS4", args: &["-g"], emu: "shadps4", file_name: "eboot.bin" },
    System { platform: "Nintendo Entertainment System", folders: &["nes", "famicom"], exts: &["nes", "zip"], own: &["nes"], bins: &["fceux", "nestopia"], flatpak: "ca._0ldsk00l.Nestopia", args: &[], emu: "", file_name: "" },
    System { platform: "Game Boy", folders: &["gb"], exts: &["gb", "zip"], own: &["gb"], bins: &["mgba-qt", "mgba"], flatpak: "io.mgba.mGBA", args: &[], emu: "", file_name: "" },
    System { platform: "Game Boy Color", folders: &["gbc"], exts: &["gbc", "zip"], own: &["gbc"], bins: &["mgba-qt", "mgba"], flatpak: "io.mgba.mGBA", args: &[], emu: "", file_name: "" },
    System { platform: "Game Boy Advance", folders: &["gba"], exts: &["gba", "zip"], own: &["gba"], bins: &["mgba-qt", "mgba"], flatpak: "io.mgba.mGBA", args: &[], emu: "", file_name: "" },
    System { platform: "Nintendo DS", folders: &["nds", "ds"], exts: &["nds"], own: &["nds"], bins: &["melonDS", "melonds"], flatpak: "net.kuribo64.melonDS", args: &[], emu: "", file_name: "" },
];

#[derive(Default)]
pub struct Found {
    pub games: Vec<LocalGame>,
    /// Systems that have ROMs but no installed emulator.
    pub missing: Vec<&'static str>,
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

fn lower_ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for p in rd.flatten().map(|e| e.path()) {
        if p.is_dir() {
            if depth > 0 {
                walk(&p, depth - 1, out);
            }
        } else {
            out.push(p);
        }
    }
}

fn system_of(rom: &Path, root: &Path) -> Option<&'static System> {
    let ext = lower_ext(rom);
    // The nearest folder that names a system wins, up to and including the root itself.
    for dir in rom.ancestors().skip(1) {
        let name = dir.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if let Some(s) = SYSTEMS.iter().find(|s| s.folders.contains(&name.as_str())) {
            let fname = rom.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            return (s.exts.contains(&ext.as_str()) && (s.file_name.is_empty() || fname == s.file_name)).then_some(s);
        }
        if dir == root {
            break;
        }
    }
    SYSTEMS.iter().find(|s| s.own.contains(&ext.as_str()))
}

/// The program and the words before the ROM, or None when the emulator isn't installed.
fn find_emulator(sys: &System, rom_dir: &Path) -> Option<(String, Vec<String>)> {
    let mut args: Vec<String> = Vec::new();
    let mut program = None;
    if !sys.emu.is_empty() {
        program = crate::emulators::program_for(sys.emu);
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    for bin in sys.bins.iter().filter(|_| program.is_none()) {
        if let Some(p) = std::env::split_paths(&path).map(|d| d.join(bin)).find(|p| p.is_file()) {
            program = Some(p.to_string_lossy().into_owned());
            break;
        }
    }
    let home = dirs::home_dir().unwrap_or_default();
    if program.is_none() && !sys.flatpak.is_empty() {
        let roots = [PathBuf::from("/var/lib/flatpak/app"), home.join(".local/share/flatpak/app")];
        if roots.iter().any(|r| r.join(sys.flatpak).is_dir()) {
            program = Some("flatpak".into());
            args = vec!["run".into(), format!("--filesystem={}:ro", rom_dir.display()), sys.flatpak.into()];
        }
    }
    if program.is_none() {
        let mut files = Vec::new();
        for d in ["Applications", "AppImages", ".local/bin", "Downloads"] {
            walk(&home.join(d), 0, &mut files);
        }
        program = files
            .into_iter()
            .find(|p| {
                let n = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                n.ends_with(".appimage") && sys.bins.iter().any(|b| n.starts_with(&b.to_ascii_lowercase().replace("-qt", "").replace("sdl", "")))
            })
            .map(|p| p.to_string_lossy().into_owned());
    }
    args.extend(sys.args.iter().map(|a| a.to_string()));
    program.map(|p| (p, args))
}

/// "Game (USA) [!]" -> "Game"
fn clean_name(stem: &str) -> String {
    let mut depth = 0i32;
    let mut out = String::new();
    for c in stem.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '_' if depth <= 0 => out.push(' '),
            _ if depth <= 0 => out.push(c),
            _ => {}
        }
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.is_empty() { stem.to_string() } else { out }
}

/// FNV-1a, so a ROM keeps its id (and playtime, favourites, ...) between imports.
fn rom_id(p: &Path) -> String {
    let h = p.to_string_lossy().bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("{ID_PREFIX}{h:016x}")
}

/// Every ROM under `root` that Morpheus doesn't have yet.
pub fn scan(root: &Path, existing: &[LocalGame]) -> Result<Found, String> {
    if !root.is_dir() {
        return Err(format!("{} isn't a folder", root.display()));
    }
    let mut files = Vec::new();
    walk(root, 3, &mut files);
    files.sort();
    // Discs listed in a playlist are one game: the playlist.
    let mut in_playlist = HashSet::new();
    for list in files.iter().filter(|p| lower_ext(p) == "m3u") {
        let dir = list.parent().unwrap_or(root);
        for line in std::fs::read_to_string(list).unwrap_or_default().lines() {
            in_playlist.insert(dir.join(line.trim()));
        }
    }
    let have: HashSet<&str> = existing.iter().map(|g| g.id.as_str()).collect();
    let mut found = Found::default();
    for rom in &files {
        let id = rom_id(rom);
        let dedicated = system_of(rom, root);
        // A ROM that has no emulator of its own, or whose emulator isn't installed, goes to RetroArch when it
        // has the core for the system (like Playnite's RetroArch profiles).
        let retro_sys = crate::retro::system_of(rom, root).or_else(|| dedicated.and_then(|s| crate::retro::system_for_platform(s.platform)));
        if dedicated.is_none() && retro_sys.is_none() {
            continue;
        }
        if in_playlist.contains(rom) || have.contains(id.as_str()) {
            continue;
        }
        let own = dedicated.and_then(|sys| find_emulator(sys, root).map(|(p, a)| (sys.platform, sys.file_name, p, a)));
        let (platform, file_name, program, mut args) = match own {
            Some(o) => o,
            None => {
                let Some(rs) = retro_sys else {
                    if let Some(sys) = dedicated {
                        if !found.missing.contains(&sys.platform) {
                            found.missing.push(sys.platform);
                        }
                    }
                    continue;
                };
                let Some((program, mut pre, dirs)) = crate::emulators::retroarch_setup(root) else {
                    if !found.missing.contains(&rs.platform) {
                        found.missing.push(rs.platform);
                    }
                    continue;
                };
                let Some((_, core)) = crate::retro::find_core(rs, &dirs) else {
                    if !found.missing.contains(&rs.platform) {
                        found.missing.push(rs.platform);
                    }
                    continue;
                };
                pre.push("-L".into());
                pre.push(core.to_string_lossy().into_owned());
                (rs.platform, "", program, pre)
            }
        };
        args.push(rom.to_string_lossy().into_owned());
        let cover = ["png", "jpg"].iter().map(|e| rom.with_extension(e)).find(|p| p.is_file());
        found.games.push(LocalGame {
            id,
            name: clean_name(&if file_name.is_empty() { rom.file_stem() } else { rom.parent().and_then(|p| p.file_name()) }.unwrap_or_default().to_string_lossy()),
            command: quote(&program),
            args: args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" "),
            cover: cover.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            platform: platform.into(),
            ..Default::default()
        });
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems_and_names() {
        let root = Path::new("/r");
        assert_eq!(system_of(Path::new("/r/ps2/a.iso"), root).unwrap().platform, "Sony PlayStation 2");
        assert_eq!(system_of(Path::new("/r/misc/a.gba"), root).unwrap().platform, "Game Boy Advance");
        assert!(system_of(Path::new("/r/a.iso"), root).is_none());
        assert!(system_of(Path::new("/r/psx/a.bin"), root).is_none());
        assert_eq!(clean_name("Some_Game (USA) [!]"), "Some Game");
        assert_eq!(system_of(Path::new("/r/ps4/CUSA00001/eboot.bin"), root).unwrap().platform, "Sony PlayStation 4");
        assert!(system_of(Path::new("/r/ps4/CUSA00001/sce_sys/param.bin"), root).is_none());
        assert_eq!(system_of(Path::new("/r/ps3/g.iso"), root).unwrap().platform, "Sony PlayStation 3");
        assert_eq!(system_of(Path::new("/r/snes/a.sfc"), root).unwrap().platform, "Super Nintendo");
    }
}
