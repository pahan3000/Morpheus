//! HLX FSR 4 / HLX FSR 4 Full / Helix DLSS on top of OptiScaler (Stable or Nightly), ported from the Playnite
//! OptiScalerInjector extension (`HlxFsr4Toggler`, `HelixSrToggler`).
//!
//! HelixSR ships its own FSR 4 as a drop-in `amd_fidelityfx_upscaler_dx12.dll`:
//! * standard (HelixSR 3.2.0+):   `HLX-FSR4/amd_fidelityfx_upscaler_dx12.dll`
//! * Full (3.2.1+, 3.4.0 = one standalone file for every RDNA card, comes with `hlx_fsr4.ini`):
//!   `OptiScaler/custom/HLX FSR 4 Full/ffx/amd_fidelityfx_upscaler_dx12.dll`
//!
//! The extension copies that DLL over the game's own one (the stock DLL is kept as
//! `amd_fidelityfx_upscaler_dx12.amd.dll`) and routes OptiScaler's upscaler through FSR 4 INT8. Morpheus does
//! the same, in two halves:
//!
//! * the ini half lives in `optiini.rs` (`OptiIni::hlx_fsr4`);
//! * the file half is done by the `morpheus-gov` wrapper right after GOverlay's bgmod has deployed
//!   OptiScaler (bgmod would otherwise put the stock DLL back), and undone here (`restore`) when the
//!   option is switched off.
//!
//! Helix DLSS is the extension's "HelixSR DLSS" add-on: HelixSR's `helixsr.dll` (it exports NVIDIA's NGX API, with
//! the network built in) is copied to `HelixSR/helixsr.dll` next to the game's `OptiScaler.ini`, and OptiScaler's
//! DLSS library hook (`[Libraries] NvngxDlssPath`) is pointed at it, with the DLSS upscaler selected. Both the
//! Stable and the Nightly (GOverlay "bleeding edge") OptiScaler can host it, so the options work on either build.
//!
//! The HelixSR files come from the tree GOverlay compiled (`optiscaler-helixsr`), or from a folder the
//! user points `MORPHEUS_HLX_DIR` at, or `~/.local/share/morpheus/helixsr`.

use std::path::{Path, PathBuf};

pub const STANDARD: &str = "standard";
pub const FULL: &str = "full";
/// Helix DLSS (the extension's "HelixSR DLSS" mode). Shares the option with the two FSR 4 builds because
/// they are alternatives: one picks the upscaler through `OptiScaler.ini`, the other swaps the FSR DLL.
pub const DLSS: &str = "dlss";

pub const DLSS_DLL: &str = "helixsr.dll";
pub const DLSS_DIR: &str = "HelixSR";

pub const UPSCALER: &str = "amd_fidelityfx_upscaler_dx12.dll";
pub const ORIGINAL: &str = "amd_fidelityfx_upscaler_dx12.amd.dll";
pub const SETTINGS: &str = "hlx_fsr4.ini";

pub fn is_full(mode: &str) -> bool {
    mode.trim().eq_ignore_ascii_case(FULL)
}

pub fn is_dlss(mode: &str) -> bool {
    mode.trim().eq_ignore_ascii_case(DLSS)
}

/// The mode an `OptiIni` asks for: `None` for unset / empty.
pub fn active_mode(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("none"))
}

/// The HLX FSR 4 build an `OptiIni` asks for (`standard` / `full`): `None` for unset, empty, Helix DLSS or
/// DittoSR (the other two add-ons that share the option).
pub fn fsr_mode(v: &Option<String>) -> Option<&str> {
    active_mode(v).filter(|m| !is_dlss(m) && !crate::dittosr::is_mode(m))
}

/// True when the `OptiIni` asks for Helix DLSS.
pub fn wants_dlss(v: &Option<String>) -> bool {
    active_mode(v).is_some_and(is_dlss)
}

/// Folders that may hold a HelixSR tree.
pub fn roots(goverlay_base: Option<&Path>) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| {
        if p.is_dir() && !v.contains(&p) {
            v.push(p);
        }
    };
    if let Some(d) = std::env::var_os("MORPHEUS_HLX_DIR") {
        add(PathBuf::from(d));
    }
    if let Some(b) = goverlay_base {
        add(b.join("optiscaler-helixsr"));
        add(b.join("helixsr-scaler"));
        add(b.join("Builds/helixsr-scaler"));
    }
    if let Some(d) = dirs::data_dir() {
        add(d.join("morpheus/helixsr"));
    }
    v
}

/// Lower-case letters and digits only: "HLX FSR 4 Full", "HLX-FSR4_Full", "hlxfsr4full" all compare equal.
fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect()
}

pub(crate) fn collect(dir: &Path, depth: u32, name: &str, out: &mut Vec<PathBuf>) {
    if depth > 9 || out.len() > 400 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        // `metadata` follows symlinks: GOverlay's tree may be linked in.
        let Ok(md) = std::fs::metadata(&p) else { continue };
        if md.is_dir() {
            collect(&p, depth + 1, name, out);
        } else if e.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
            out.push(p);
        }
    }
}

/// Which HLX build a DLL belongs to, judged by the folders between `root` and the file.
fn kind_of(root: &Path, file: &Path) -> Option<bool> {
    let rel = file.strip_prefix(root).unwrap_or(file);
    let mut std_hit = false;
    for c in rel.parent()?.components() {
        let n = norm(&c.as_os_str().to_string_lossy());
        match n.as_str() {
            "hlxfsr4full" => return Some(true),
            "hlxfsr4" => std_hit = true,
            _ => {}
        }
    }
    std_hit.then_some(false)
}

/// The HLX FSR 4 (`full` = Full) DLL inside the given HelixSR trees.
pub fn find_source(roots: &[PathBuf], full: bool) -> Option<PathBuf> {
    for r in roots {
        let mut files = Vec::new();
        collect(r, 0, UPSCALER, &mut files);
        files.sort(); // a stable pick when several versions sit side by side
        let hits: Vec<&PathBuf> = files.iter().filter(|f| kind_of(r, f) == Some(full)).collect();
        // Full lives under ".../ffx/"; prefer that one over a stray copy.
        let best = hits.iter().find(|f| f.parent().and_then(|p| p.file_name()).is_some_and(|n| n.eq_ignore_ascii_case("ffx"))).or(hits.first());
        if let Some(f) = best {
            return Some((*f).clone());
        }
    }
    None
}

/// HelixSR's DLSS runtime (`helixsr.dll`, network built in) inside the given HelixSR trees. Preset K builds
/// (`.../k/helixsr.dll`) and installer backups are skipped; a copy inside a `HelixSR` folder wins over a stray one.
pub fn find_dlss_source(roots: &[PathBuf]) -> Option<PathBuf> {
    for r in roots {
        let mut files = Vec::new();
        collect(r, 0, DLSS_DLL, &mut files);
        files.sort();
        let usable: Vec<&PathBuf> = files
            .iter()
            .filter(|f| {
                let rel = f.strip_prefix(r).unwrap_or(f);
                rel.parent().is_some_and(|d| {
                    !d.components().any(|c| {
                        let n = norm(&c.as_os_str().to_string_lossy());
                        n == "k" || n == "backup"
                    })
                })
            })
            .collect();
        let best = usable.iter().find(|f| f.parent().and_then(|p| p.file_name()).is_some_and(|n| n.eq_ignore_ascii_case(DLSS_DIR))).or(usable.first());
        if let Some(f) = best {
            return Some((*f).clone());
        }
    }
    None
}

/// HelixSR's Preset K DLSS runtime: a `helixsr.dll` inside a `k` folder (installer backups are skipped).
pub fn find_dlss_source_k(roots: &[PathBuf]) -> Option<PathBuf> {
    for r in roots {
        let mut files = Vec::new();
        collect(r, 0, DLSS_DLL, &mut files);
        files.sort();
        let hit = files.into_iter().find(|f| {
            let rel = f.strip_prefix(r).unwrap_or(f);
            rel.parent().is_some_and(|d| {
                let names: Vec<String> = d.components().map(|c| norm(&c.as_os_str().to_string_lossy())).collect();
                names.iter().any(|n| n == "k") && !names.iter().any(|n| n == "backup")
            })
        });
        if hit.is_some() {
            return hit;
        }
    }
    None
}

/// The "Helix DLSS: use Preset K" setting, read from settings.json each time (like the hotkeys do).
pub fn preset_k() -> bool {
    let Some(p) = dirs::config_dir().map(|d| d.join("morpheus/settings.json")) else { return false };
    std::fs::read_to_string(p)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["hlx_preset_k"].as_bool())
        .unwrap_or(false)
}

// ---- remembering which games had the swap applied (so "off" can put the stock DLL back) ----

fn marker_path() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("morpheus/hlx-deployed.txt"))
}

pub fn is_marked(id: &str) -> bool {
    marker_path().and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|t| t.lines().any(|l| l == id))
}

pub fn mark(id: &str, on: bool) {
    let Some(p) = marker_path() else { return };
    let mut set: Vec<String> = std::fs::read_to_string(&p).map(|t| t.lines().map(String::from).collect()).unwrap_or_default();
    let has = set.iter().any(|l| l == id);
    if has == on {
        return;
    }
    if on {
        set.push(id.to_string());
    } else {
        set.retain(|l| l != id);
    }
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(&p, set.join("\n") + "\n");
}

/// Puts the game's own `amd_fidelityfx_upscaler_dx12.dll` back (from the `.amd.dll` copy the swap made) and
/// removes a `hlx_fsr4.ini` that is still identical to the one HelixSR ships (a file you edited stays).
/// Returns what was restored, relative to `game_dir`.
pub fn restore(game_dir: &Path, roots: &[PathBuf]) -> Vec<String> {
    let mut originals = Vec::new();
    crate::keys::find_named(game_dir, ORIGINAL, 4, &mut originals);
    let shipped: Vec<PathBuf> = [find_source(roots, true), find_source(roots, false)]
        .into_iter()
        .flatten()
        .filter_map(|f| f.parent().map(|d| d.join(SETTINGS)))
        .filter(|p| p.is_file())
        .collect();
    let mut done = Vec::new();
    for orig in originals {
        let Some(dir) = orig.parent() else { continue };
        let dst = dir.join(UPSCALER);
        if std::fs::rename(&orig, &dst).is_err() {
            continue;
        }
        done.push(dst.strip_prefix(game_dir).unwrap_or(&dst).to_string_lossy().into_owned());
        // DittoSR's settings, when its DLL was the one swapped in (an edited file stays)
        let ditto = dir.join(crate::dittosr::SETTINGS);
        if std::fs::read(&ditto).is_ok_and(|b| crate::dittosr::is_shipped_ini(&b, &crate::dittosr::roots())) {
            let _ = std::fs::remove_file(&ditto);
        }
        let ini = dir.join(SETTINGS);
        if let Ok(mine) = std::fs::read(&ini) {
            if shipped.iter().any(|s| std::fs::read(s).is_ok_and(|b| b == mine)) {
                let _ = std::fs::remove_file(&ini);
            }
        }
    }
    done.sort();
    done
}

/// Takes Helix DLSS out of a game folder again: deletes `HelixSR/helixsr.dll` (and the folder when nothing else
/// is in it; a `helixsr.ini` the runtime wrote or you edited keeps it) and points `NvngxDlssPath` back at `auto`
/// where it still points into a HelixSR folder. Returns what was removed, relative to `game_dir`.
pub fn restore_dlss(game_dir: &Path) -> Vec<String> {
    let mut dlls = Vec::new();
    crate::keys::find_named(game_dir, DLSS_DLL, 4, &mut dlls);
    let mut done = Vec::new();
    for f in dlls {
        let Some(dir) = f.parent() else { continue };
        if !dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case(DLSS_DIR)) {
            continue;
        }
        if std::fs::remove_file(&f).is_ok() {
            done.push(f.strip_prefix(game_dir).unwrap_or(&f).to_string_lossy().into_owned());
            let _ = std::fs::remove_dir(dir); // only when empty
        }
    }
    let mut inis = Vec::new();
    crate::keys::find_named(game_dir, "OptiScaler.ini", 3, &mut inis);
    for ini in inis {
        crate::optiini::reset_helix_dlss_path(&ini);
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
    fn finds_standard_and_full_in_a_helixsr_tree() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path().join("optiscaler-helixsr");
        put(&r.join("helixsr-scaler/OptiScaler/custom/HLX FSR 4 Full/ffx").join(UPSCALER), b"full");
        put(&r.join("helixsr-scaler/OptiScaler/custom/HLX FSR 4 Full/ffx_vk/other.dll"), b"vk");
        put(&r.join("HLX-FSR4").join(UPSCALER), b"std");
        put(&r.join("OptiScaler").join(UPSCALER), b"stock"); // not an HLX build
        let roots = vec![r.clone()];
        assert_eq!(std::fs::read(find_source(&roots, true).unwrap()).unwrap(), b"full");
        assert_eq!(std::fs::read(find_source(&roots, false).unwrap()).unwrap(), b"std");
        assert!(find_source(&[t.path().join("nope")], true).is_none());
    }

    #[test]
    fn folder_names_are_compared_loosely() {
        let t = tempfile::tempdir().unwrap();
        put(&t.path().join("HLX_FSR4_Full").join(UPSCALER), b"f");
        put(&t.path().join("hlx fsr 4/ffx").join(UPSCALER), b"s");
        let roots = vec![t.path().to_path_buf()];
        assert_eq!(std::fs::read(find_source(&roots, true).unwrap()).unwrap(), b"f");
        assert_eq!(std::fs::read(find_source(&roots, false).unwrap()).unwrap(), b"s");
    }

    #[test]
    fn restore_puts_the_stock_dll_back() {
        let t = tempfile::tempdir().unwrap();
        let hx = t.path().join("hx");
        put(&hx.join("HLX FSR 4 Full/ffx").join(UPSCALER), b"hlx");
        put(&hx.join("HLX FSR 4 Full/ffx").join(SETTINGS), b"[Settings]\nDeepReuse=1\n");
        let game = t.path().join("game");
        put(&game.join("bin/OptiScaler").join(UPSCALER), b"hlx");
        put(&game.join("bin/OptiScaler").join(ORIGINAL), b"stock");
        put(&game.join("bin/OptiScaler").join(SETTINGS), b"[Settings]\nDeepReuse=1\n");
        let gone = restore(&game, &[hx]);
        assert_eq!(gone, ["bin/OptiScaler/amd_fidelityfx_upscaler_dx12.dll"]);
        assert_eq!(std::fs::read(game.join("bin/OptiScaler").join(UPSCALER)).unwrap(), b"stock");
        assert!(!game.join("bin/OptiScaler").join(ORIGINAL).exists());
        assert!(!game.join("bin/OptiScaler").join(SETTINGS).exists());
    }

    #[test]
    fn an_edited_settings_file_stays() {
        let t = tempfile::tempdir().unwrap();
        let hx = t.path().join("hx");
        put(&hx.join("HLX FSR 4 Full/ffx").join(UPSCALER), b"hlx");
        put(&hx.join("HLX FSR 4 Full/ffx").join(SETTINGS), b"a");
        let game = t.path().join("game");
        put(&game.join(UPSCALER), b"hlx");
        put(&game.join(ORIGINAL), b"stock");
        put(&game.join(SETTINGS), b"edited");
        restore(&game, &[hx]);
        assert!(game.join(SETTINGS).exists());
    }

    #[test]
    fn finds_the_helix_dlss_runtime_but_not_preset_k() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path().join("optiscaler-helixsr");
        put(&r.join("OptiScaler/HelixSR/k").join(DLSS_DLL), b"k");
        put(&r.join("OptiScaler/HelixSR/backup").join(DLSS_DLL), b"old");
        put(&r.join("stray").join(DLSS_DLL), b"stray");
        put(&r.join("OptiScaler/HelixSR").join(DLSS_DLL), b"e");
        let roots = vec![r.clone()];
        assert_eq!(std::fs::read(find_dlss_source(&roots).unwrap()).unwrap(), b"e");
        assert!(find_dlss_source(&[t.path().join("nope")]).is_none());
        // only a Preset K copy around: nothing usable
        let r2 = t.path().join("only-k");
        put(&r2.join("HelixSR/k").join(DLSS_DLL), b"k");
        assert!(find_dlss_source(&[r2]).is_none());
    }

    #[test]
    fn restore_dlss_removes_the_runtime_and_the_hook() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("game");
        put(&game.join("bin/HelixSR").join(DLSS_DLL), b"e");
        put(&game.join("bin/OptiScaler.ini"), b"[Libraries]\nNvngxDlssPath=Z:\\home\\u\\game\\bin\\HelixSR\\helixsr.dll\n");
        put(&game.join("other/HelixSR").join("helixsr.ini"), b"keep");
        put(&game.join("other/HelixSR").join(DLSS_DLL), b"e");
        let gone = restore_dlss(&game);
        assert_eq!(gone, ["bin/HelixSR/helixsr.dll", "other/HelixSR/helixsr.dll"]);
        assert!(!game.join("bin/HelixSR").exists()); // empty folder goes
        assert!(game.join("other/HelixSR/helixsr.ini").exists()); // an ini stays
        let ini = std::fs::read_to_string(game.join("bin/OptiScaler.ini")).unwrap();
        assert!(ini.contains("NvngxDlssPath=auto"));
    }

    #[test]
    fn mode_helpers() {
        assert!(is_dlss(" DLSS "));
        assert_eq!(fsr_mode(&Some("dlss".into())), None);
        assert_eq!(fsr_mode(&Some("full".into())), Some("full"));
        assert!(wants_dlss(&Some("dlss".into())) && !wants_dlss(&Some("full".into())) && !wants_dlss(&None));
        assert!(is_full(" Full "));
        assert!(!is_full(STANDARD));
        assert_eq!(active_mode(&Some("  ".into())), None);
        assert_eq!(active_mode(&Some("full".into())), Some("full"));
    }
}
