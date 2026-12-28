//! DittoSR (<https://github.com/Vancete/DittoSR>) as an OptiScaler v10 custom upscaler.
//!
//! DittoSR is a light temporal upscaler (based on Snapdragon GSR 2) for handhelds and low-end PCs. From 0.3.0 its
//! loader installs it as an OptiScaler v10 *custom upscaler*: one DLL, `amd_fidelityfx_dx12.dll`, in
//!
//! ```text
//! <OptiScaler folder>/custom/DittoSR/ffx/amd_fidelityfx_dx12.dll
//! ```
//!
//! (the `OptiScaler` folder next to `OptiScaler.ini` when there is one, else the folder holding the ini). The
//! folder's name is what OptiScaler lists, and what `Dx11Upscaler` / `Dx12Upscaler` / `VulkanUpscaler` take as
//! their value to select it. OptiScaler's sharpness slider and FSR presets then drive DittoSR; an optional
//! `dittosr.ini` next to the DLL holds the rest.
//!
//! Like HLX FSR 4 (`hlx.rs`) this is done in two halves:
//!
//! * the ini half lives in `optiini.rs` (the three upscaler keys are set to `DittoSR`);
//! * the file half is done by the `morpheus-gov` wrapper right after GOverlay's bgmod has deployed OptiScaler (bgmod
//!   may wipe the folder), and undone here (`restore`) when the option is switched off.
//!
//! The DLL Morpheus copies is DittoSR 0.3.1's, built into Morpheus (MIT, see `assets/dittosr/`). A newer DittoSR can be
//! dropped into `~/.local/share/morpheus/dittosr` (the extracted `DittoSR` folder, or just the DLL) or into a folder
//! named by `MORPHEUS_DITTO_DIR`; that one wins over the built-in copy.

use std::path::{Path, PathBuf};

/// The value of the add-on option (shares the option with HLX FSR 4 / Helix DLSS: they are alternatives).
pub const MODE: &str = "dittosr";
/// The custom upscaler's folder name under `custom/`: the name OptiScaler shows, and the ini value that selects it.
pub const NAME: &str = "DittoSR";
pub const DLL: &str = "amd_fidelityfx_dx12.dll";
pub const SETTINGS: &str = "dittosr.ini";
/// The DittoSR release built into Morpheus.
pub const BUNDLED_VERSION: &str = "0.3.1";

static BUNDLED_DLL: &[u8] = include_bytes!("assets/dittosr/amd_fidelityfx_dx12.dll");
static BUNDLED_INI: &[u8] = include_bytes!("assets/dittosr/dittosr.ini");

pub fn is_mode(m: &str) -> bool {
    m.trim().eq_ignore_ascii_case(MODE)
}

/// True when the `OptiIni` add-on option asks for DittoSR.
pub fn wants(v: &Option<String>) -> bool {
    crate::hlx::active_mode(v).is_some_and(is_mode)
}

/// Folders that may hold a newer DittoSR than the built-in one.
pub fn roots() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| {
        if p.is_dir() && !v.contains(&p) {
            v.push(p);
        }
    };
    if let Some(d) = std::env::var_os("MORPHEUS_DITTO_DIR") {
        add(PathBuf::from(d));
    }
    if let Some(d) = dirs::data_dir() {
        add(d.join("morpheus/dittosr"));
    }
    v
}

/// DittoSR's own DLL carries its name; AMD's FidelityFX DLL of the same file name does not.
fn is_dittosr(f: &Path) -> bool {
    std::fs::read(f).is_ok_and(|b| b.windows(NAME.len()).any(|w| w == NAME.as_bytes()))
}

/// A DittoSR DLL inside the given folders (the zip's `build/` one wins over a stray copy). Installer backups and
/// files that are not DittoSR's (AMD's DLL of the same name, in a game folder) are skipped.
pub fn find_in(roots: &[PathBuf]) -> Option<PathBuf> {
    for r in roots {
        let mut files = Vec::new();
        crate::hlx::collect(r, 0, DLL, &mut files);
        files.sort();
        let usable: Vec<&PathBuf> = files
            .iter()
            .filter(|f| {
                let rel = f.strip_prefix(r).unwrap_or(f);
                !rel.components().any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("dittosr-backup"))
            })
            .filter(|f| is_dittosr(f))
            .collect();
        let best = usable.iter().find(|f| f.parent().and_then(|p| p.file_name()).is_some_and(|n| n.eq_ignore_ascii_case("build"))).or(usable.first());
        if let Some(f) = best {
            return Some((*f).clone());
        }
    }
    None
}

/// Writes the built-in DittoSR (DLL and default ini) to `~/.local/share/morpheus/dittosr-bundled/` (when missing or
/// different) and returns the DLL's path. The wrapper copies from a real file.
pub fn bundled() -> Option<PathBuf> {
    let dir = dirs::data_dir()?.join("morpheus/dittosr-bundled");
    bundled_in(&dir)
}

fn bundled_in(dir: &Path) -> Option<PathBuf> {
    std::fs::create_dir_all(dir).ok()?;
    for (name, bytes) in [(DLL, BUNDLED_DLL), (SETTINGS, BUNDLED_INI)] {
        let p = dir.join(name);
        if std::fs::read(&p).ok().as_deref() != Some(bytes) {
            std::fs::write(&p, bytes).ok()?;
        }
    }
    Some(dir.join(DLL))
}

/// The DittoSR DLL to deploy: a newer one from `roots` if there is one, else the built-in one.
pub fn source(roots: &[PathBuf]) -> Option<PathBuf> {
    find_in(roots).or_else(bundled)
}

/// The `dittosr.ini` that belongs to a DLL: beside it, or (the zip's layout) one folder up.
pub fn settings_for(dll: &Path) -> Option<PathBuf> {
    let d = dll.parent()?;
    [d.join(SETTINGS), d.parent()?.join(SETTINGS)].into_iter().find(|p| p.is_file())
}

/// True when `ini` is a `dittosr.ini` as DittoSR ships it (nobody edited it).
pub fn is_shipped_ini(ini: &[u8], roots: &[PathBuf]) -> bool {
    ini == BUNDLED_INI || find_in(roots).and_then(|d| settings_for(&d)).and_then(|p| std::fs::read(p).ok()).is_some_and(|b| b == ini)
}

/// Takes DittoSR out of a game folder again: deletes `custom/DittoSR/ffx/amd_fidelityfx_dx12.dll` and a
/// `dittosr.ini` beside it that is still one DittoSR ships (a file you edited stays), then the folders that are
/// left empty. Returns what was removed, relative to `game_dir`.
pub fn restore(game_dir: &Path, roots: &[PathBuf]) -> Vec<String> {
    let mut shipped: Vec<Vec<u8>> = vec![BUNDLED_INI.to_vec()];
    if let Some(ini) = find_in(roots).and_then(|d| settings_for(&d)).and_then(|p| std::fs::read(p).ok()) {
        shipped.push(ini);
    }
    let mut dlls = Vec::new();
    crate::keys::find_named(game_dir, DLL, 6, &mut dlls);
    let mut done = Vec::new();
    for f in dlls {
        let Some(ffx) = f.parent() else { continue };
        let in_custom = ffx.file_name().is_some_and(|n| n.eq_ignore_ascii_case("ffx"))
            && ffx.parent().and_then(|p| p.file_name()).is_some_and(|n| n.eq_ignore_ascii_case(NAME));
        if !in_custom || std::fs::remove_file(&f).is_err() {
            continue;
        }
        done.push(f.strip_prefix(game_dir).unwrap_or(&f).to_string_lossy().into_owned());
        let ini = ffx.join(SETTINGS);
        if std::fs::read(&ini).is_ok_and(|mine| shipped.iter().any(|s| *s == mine)) {
            let _ = std::fs::remove_file(&ini);
        }
        // only what is empty: ffx/, DittoSR/, then custom/ (other custom upscalers keep it)
        let mut d = Some(ffx.to_path_buf());
        for _ in 0..3 {
            let Some(dir) = d else { break };
            if std::fs::remove_dir(&dir).is_err() {
                break;
            }
            d = dir.parent().map(Path::to_path_buf);
        }
    }
    done.sort();
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(p: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    #[test]
    fn the_built_in_dll_is_dittosrs() {
        let t = tempfile::tempdir().unwrap();
        let p = bundled_in(&t.path().join("b")).unwrap();
        assert!(is_dittosr(&p));
        assert_eq!(std::fs::read(t.path().join("b").join(SETTINGS)).unwrap(), BUNDLED_INI);
        assert!(String::from_utf8_lossy(BUNDLED_INI).contains(&format!("version={BUNDLED_VERSION}")));
    }

    #[test]
    fn finds_a_dittosr_dll_and_skips_amds_and_backups() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path().join("DittoSR");
        put(&r.join("build").join(DLL), b"..DittoSR 9.9..");
        put(&r.join("dittosr.ini"), b"[dittosr]\n");
        put(&r.join("stray").join(DLL), b"..DittoSR stray..");
        put(&r.join("game").join(DLL), b"Advanced Micro Devices"); // AMD's, not ours
        put(&r.join("dittosr-backup").join(DLL), b"DittoSR backup");
        let found = find_in(&[r.clone()]).unwrap();
        assert_eq!(found, r.join("build").join(DLL));
        assert_eq!(settings_for(&found).unwrap(), r.join("dittosr.ini"));
        // only AMD's file around: nothing usable
        let g = t.path().join("g");
        put(&g.join(DLL), b"Advanced Micro Devices");
        assert!(find_in(&[g]).is_none());
        assert!(find_in(&[t.path().join("nope")]).is_none());
    }

    #[test]
    fn a_newer_dittosr_in_a_folder_wins_over_the_built_in_one() {
        let t = tempfile::tempdir().unwrap();
        put(&t.path().join("d").join(DLL), b"DittoSR newer");
        let got = source(&[t.path().join("d")]).unwrap();
        assert_eq!(std::fs::read(got).unwrap(), b"DittoSR newer");
    }

    #[test]
    fn restore_removes_the_custom_upscaler_and_its_empty_folders() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("game");
        put(&game.join("OptiScaler/custom/DittoSR/ffx").join(DLL), b"DittoSR");
        put(&game.join("OptiScaler/custom/DittoSR/ffx").join(SETTINGS), BUNDLED_INI);
        put(&game.join("OptiScaler").join("OptiScaler.log"), b"x");
        let gone = restore(&game, &[]);
        assert_eq!(gone, ["OptiScaler/custom/DittoSR/ffx/amd_fidelityfx_dx12.dll"]);
        assert!(!game.join("OptiScaler/custom").exists());
        assert!(game.join("OptiScaler/OptiScaler.log").exists());
    }

    #[test]
    fn restore_keeps_other_custom_upscalers_an_edited_ini_and_the_games_own_dll() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("game");
        put(&game.join("custom/DittoSR/ffx").join(DLL), b"DittoSR");
        put(&game.join("custom/DittoSR/ffx").join(SETTINGS), b"[dittosr]\nsharpness=0.9\n");
        put(&game.join("custom/HLX FSR 4 Full/ffx/amd_fidelityfx_upscaler_dx12.dll"), b"hlx");
        put(&game.join("bin").join(DLL), b"Advanced Micro Devices"); // the game's own FidelityFX DLL
        let gone = restore(&game, &[]);
        assert_eq!(gone, ["custom/DittoSR/ffx/amd_fidelityfx_dx12.dll"]);
        assert!(game.join("custom/DittoSR/ffx").join(SETTINGS).exists());
        assert!(game.join("custom/HLX FSR 4 Full").exists());
        assert!(game.join("bin").join(DLL).exists());
    }
}
