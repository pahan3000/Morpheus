//! Mod loaders that sit in the game folder as a proxy DLL (`winmm.dll`, `version.dll`, `dinput8.dll` ...).
//!
//! Wine / Proton load their built-in copy of such a DLL unless `WINEDLLOVERRIDES` asks for the native
//! one first, so a mod's DLL in the game folder does nothing by itself. At launch Morpheus looks for
//! these DLLs next to the game's exes and adds `name=n,b` for each, merged into the variable like
//! ReShade's own entries (anything you wrote yourself for the same DLL wins).
//!
//! Fix files (OnlineFix and the like) come with DLL names no scan can guess, so a game can also list its
//! own names by hand (`mod_dlls_extra`): `OnlineFix64, winmm`, or the whole `WINEDLLOVERRIDES="…" %command%`
//! line from a fix's install guide pasted as it is. Those are added whether or not the scan is on.
//!
//! OnlineFix is recognised by its own files (`OnlineFix64.dll`, `OnlineFix.ini`) and needs no switch.
//!
//! Left alone: symlinks (Morpheus's own ReShade links), DLLs of an upscaler (bgmod / OptiScaler handle
//! theirs), and the names Morpheus itself uses for ReShade's hook or OptiScaler's proxy.

use crate::options::Resolved;
use crate::settings::{GameToggles, Upscaler};
use std::fs;
use std::path::{Path, PathBuf};

/// Proxy-style DLL names mods commonly use. Each one is loaded native-first when it sits in the game folder.
pub const CANDIDATES: [&str; 24] = [
    "winmm", "version", "dinput8", "dinput", "dsound", "xinput1_1", "xinput1_2", "xinput1_3", "xinput1_4", "xinput9_1_0", "wsock32",
    "msimg32", "dwmapi", "winhttp", "iphlpapi", "d3d8", "ddraw", "d3d9", "d3d10", "d3d11", "dxgi", "opengl32",
    "onlinefix", "onlinefix64",
];

const SKIP_DIRS: [&str; 8] = ["_commonredist", "redist", "redistributables", "directx", "easyanticheat", "battleye", "__installer", "crashreporter"];

/// Folders worth looking in: the game folder and every folder below it (a few levels) that holds an .exe.
fn exe_dirs(root: &Path) -> Vec<PathBuf> {
    fn go(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        let mut has_exe = false;
        let mut subs = Vec::new();
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if depth > 0 && !name.starts_with('.') && !SKIP_DIRS.contains(&name.as_str()) {
                    subs.push(e.path());
                }
            } else if name.ends_with(".exe") {
                has_exe = true;
            }
        }
        if has_exe {
            out.push(dir.to_path_buf());
        }
        for s in subs {
            go(&s, depth - 1, out);
        }
    }
    let mut out = vec![root.to_path_buf()];
    go(root, 4, &mut out);
    out.sort();
    out.dedup();
    out
}

/// Files only OnlineFix puts in a game folder (its DLL and its ini).
const FIX_MARKERS: [&str; 3] = ["onlinefix.dll", "onlinefix64.dll", "onlinefix.ini"];

/// Folders (a few levels down, with or without an .exe in them) that hold OnlineFix's files. Its proxy DLL
/// (`winmm.dll` ...) sits in the same folder.
fn fix_dirs(root: &Path) -> Vec<PathBuf> {
    fn go(dir: &Path, depth: u32, budget: &mut u32, out: &mut Vec<PathBuf>) {
        let mut subs = Vec::new();
        let mut hit = false;
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            if *budget == 0 {
                return;
            }
            *budget -= 1;
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if depth > 0 && !name.starts_with('.') && !SKIP_DIRS.contains(&name.as_str()) {
                    subs.push(e.path());
                }
            } else if FIX_MARKERS.contains(&name.as_str()) {
                hit = true;
            }
        }
        if hit {
            out.push(dir.to_path_buf());
        }
        for s in subs {
            go(&s, depth - 1, budget, out);
        }
    }
    let mut out = Vec::new();
    go(root, 6, &mut 20_000, &mut out);
    out.sort();
    out.dedup();
    out
}

/// The DLL names to load native-first. With `all` the whole game folder is searched for mod DLLs (the switch in
/// the game's Tweaks); without it only the folders that hold OnlineFix's files are, since a fix does nothing
/// unless its DLLs are loaded, so it needs no switch.
pub fn detect(root: &Path, all: bool, managed: &[String]) -> (Vec<String>, Vec<String>) {
    let mut dirs = if all { exe_dirs(root) } else { Vec::new() };
    dirs.extend(fix_dirs(root));
    dirs.sort();
    dirs.dedup();
    scan_dirs(&dirs, managed)
}

/// DLL names (without `.dll`) the launch should load native-first, and notes for names that clash with
/// something Morpheus manages. `managed` are those names (lower case).
pub fn scan(root: &Path, managed: &[String]) -> (Vec<String>, Vec<String>) {
    detect(root, true, managed)
}

fn scan_dirs(dirs: &[PathBuf], managed: &[String]) -> (Vec<String>, Vec<String>) {
    let mut found: Vec<String> = Vec::new();
    let mut notes = Vec::new();
    for dir in dirs {
        let dir = dir.clone();
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let file = e.file_name().to_string_lossy().to_ascii_lowercase();
            let Some(stem) = file.strip_suffix(".dll") else { continue };
            if !CANDIDATES.contains(&stem) || found.iter().any(|f| f == stem) {
                continue;
            }
            // symlinks are Morpheus's own links (ReShade, shader compiler); only real files are a mod's
            if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            if crate::goverlay::looks_like_upscaler_proxy(&e.path()) {
                continue; // OptiScaler / fakenvapi / DLL Enabler
            }
            if managed.iter().any(|m| m == stem) {
                notes.push(format!("{stem}.dll in the game folder is a mod's, but Morpheus uses that name for ReShade or the upscaler: change the hook / proxy name so they don't share it"));
                continue;
            }
            found.push(stem.to_string());
        }
    }
    found.sort();
    (found, notes)
}

/// The DLL names Morpheus takes for itself with these settings.
fn managed_names(t: &GameToggles) -> Vec<String> {
    let mut m = Vec::new();
    if t.reshade && !t.rs_plan.vulkan && !t.rs_plan.loader {
        m.push(t.rs_plan.hook.dll().to_string());
    }
    if t.upscaler != Upscaler::Off {
        let proxy = t.opti.proxy_dll.as_deref().filter(|d| t.upscaler.needs_bgmod() && !d.trim().is_empty());
        m.push(proxy.map(|d| d.trim().trim_end_matches(".dll").to_ascii_lowercase()).unwrap_or_else(|| "dxgi".to_string()));
    }
    m
}

/// DLL names from what the user typed. Accepts `OnlineFix64, winmm`, `OnlineFix64.dll winmm.dll`, `a=n,b;b=n,b`,
/// or a whole `WINEDLLOVERRIDES="a=n,b;b=n,b" %command%` line. Names come back lower case (Wine matches them
/// without case), without `.dll`, once each.
pub fn parse_names(text: &str) -> Vec<String> {
    let mut text = text.trim();
    // a pasted launch line: take what is inside WINEDLLOVERRIDES="…"
    if let Some(i) = text.to_ascii_uppercase().find("WINEDLLOVERRIDES=") {
        let rest = text[i + "WINEDLLOVERRIDES=".len()..].trim_start();
        text = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or(""),
            _ => rest.split_whitespace().next().unwrap_or(""),
        };
    }
    let mut out: Vec<String> = Vec::new();
    // "a=n,b;b=n,b" -> the part before each '=' is the name; "a,b=n" lists several names for one mode
    for entry in text.split(|c: char| c == ';' || c.is_whitespace()).filter(|e| !e.is_empty()) {
        let names = entry.split_once('=').map(|(n, _)| n).unwrap_or(entry);
        for n in names.split(',') {
            let n = n.trim().trim_matches(|c| c == '"' || c == '\'').to_ascii_lowercase();
            let n = n.strip_suffix(".dll").unwrap_or(&n).to_string();
            let ok = !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+'));
            if ok && !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

/// Fills `t.mod_dlls` for a launch (never saved): what the scan finds (only when the game has it switched on)
/// plus the names the user typed in for this game.
pub fn resolve(game_dir: Option<&Path>, t: &mut GameToggles, warnings: &mut Vec<String>) {
    t.mod_dlls.clear();
    let managed = managed_names(t);
    let off = parse_names(&t.mod_dlls_off);
    if let Some(dir) = game_dir {
        let (found, notes) = detect(dir, t.mod_dlls_on, &managed);
        t.mod_dlls = found;
        warnings.extend(notes);
    }
    for n in parse_names(&t.mod_dlls_extra) {
        if managed.contains(&n) {
            warnings.push(format!("{n}.dll is one of the added DLLs, but Morpheus uses that name for ReShade or the upscaler: change the hook / proxy name so they don't share it"));
        } else if !t.mod_dlls.contains(&n) {
            t.mod_dlls.push(n);
        }
    }
    t.mod_dlls.retain(|n| !off.contains(n));
}

/// Puts `name=n,b` for each mod DLL into the launch's `WINEDLLOVERRIDES`.
pub fn add_to(resolved: &mut Resolved, names: &[String]) {
    if names.is_empty() {
        return;
    }
    let ours = names.iter().map(|n| format!("{n}=n,b")).collect::<Vec<_>>().join(";");
    match resolved.env.iter_mut().find(|(k, _)| k == crate::reshade::OVERRIDES_VAR) {
        Some(slot) => slot.1 = crate::reshade::merge_overrides(&slot.1, &ours),
        None => resolved.env.push((crate::reshade::OVERRIDES_VAR.to_string(), ours)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"MZ").unwrap();
    }

    #[test]
    fn finds_mod_dlls_next_to_the_exe_only() {
        let tmp = tempfile::tempdir().unwrap();
        let g = tmp.path();
        touch(&g.join("Bin/game.exe"));
        touch(&g.join("Bin/WINMM.dll"));
        touch(&g.join("Bin/dinput8.dll"));
        touch(&g.join("Bin/other.dll"));
        touch(&g.join("Plugins/version.dll")); // no exe in that folder
        let (found, notes) = scan(g, &[]);
        assert_eq!(found, vec!["dinput8".to_string(), "winmm".to_string()]);
        assert!(notes.is_empty());
    }

    #[test]
    fn leaves_links_and_managed_names_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let g = tmp.path();
        touch(&g.join("game.exe"));
        touch(&g.join("real.dll"));
        std::os::unix::fs::symlink(g.join("real.dll"), g.join("d3d9.dll")).unwrap();
        touch(&g.join("dxgi.dll"));
        touch(&g.join("winmm.dll"));
        let (found, notes) = scan(g, &["dxgi".to_string()]);
        assert_eq!(found, vec!["winmm".to_string()]);
        assert_eq!(notes.len(), 1);
    }

    #[test]
    fn merges_into_the_overrides_without_overriding_the_user() {
        let mut r = Resolved::default();
        r.env.push(("WINEDLLOVERRIDES".into(), "winmm=b".into()));
        add_to(&mut r, &["winmm".to_string(), "version".to_string()]);
        let v = &r.env.iter().find(|(k, _)| k == "WINEDLLOVERRIDES").unwrap().1;
        assert_eq!(v, "winmm=b;version=n,b");
    }

    #[test]
    fn switched_off_scans_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        touch(&tmp.path().join("game.exe"));
        touch(&tmp.path().join("winmm.dll"));
        let mut t = GameToggles::default(); // off by default
        resolve(Some(tmp.path()), &mut t, &mut Vec::new());
        assert!(t.mod_dlls.is_empty());
        t.mod_dlls_on = true;
        resolve(Some(tmp.path()), &mut t, &mut Vec::new());
        assert_eq!(t.mod_dlls, vec!["winmm".to_string()]);
    }

    #[test]
    fn crossed_out_dlls_are_not_loaded() {
        let tmp = tempfile::tempdir().unwrap();
        touch(&tmp.path().join("game.exe"));
        touch(&tmp.path().join("winmm.dll"));
        touch(&tmp.path().join("version.dll"));
        let mut t = GameToggles::default();
        t.mod_dlls_on = true;
        t.mod_dlls_off = "winmm".into();
        resolve(Some(tmp.path()), &mut t, &mut Vec::new());
        assert_eq!(t.mod_dlls, vec!["version".to_string()]);
    }

    #[test]
    fn parses_typed_names_and_pasted_launch_lines() {
        let want = vec!["onlinefix64".to_string(), "winmm".to_string()];
        assert_eq!(parse_names("OnlineFix64, winmm"), want);
        assert_eq!(parse_names("OnlineFix64.dll\nwinmm.DLL OnlineFix64"), want);
        assert_eq!(parse_names("OnlineFix64=n,b;winmm=n,b"), want);
        assert_eq!(parse_names(r#"WINEDLLOVERRIDES="OnlineFix64=n,b;winmm=n,b" %command%"#), want);
        assert_eq!(parse_names("WINEDLLOVERRIDES=winmm=n,b %command%"), vec!["winmm".to_string()]);
        assert!(parse_names("  ").is_empty());
        assert!(parse_names("%command% ../x").is_empty());
    }

    #[test]
    fn typed_names_work_without_the_scan() {
        let tmp = tempfile::tempdir().unwrap();
        touch(&tmp.path().join("game.exe"));
        touch(&tmp.path().join("winmm.dll"));
        let mut t = GameToggles::default(); // scan off
        t.mod_dlls_extra = "OnlineFix64.dll, winmm".into();
        resolve(Some(tmp.path()), &mut t, &mut Vec::new());
        assert_eq!(t.mod_dlls, vec!["onlinefix64".to_string(), "winmm".to_string()]);
        // scan on: winmm is found and typed, but listed once
        t.mod_dlls_on = true;
        resolve(Some(tmp.path()), &mut t, &mut Vec::new());
        assert_eq!(t.mod_dlls, vec!["winmm".to_string(), "onlinefix64".to_string()]);
        let mut r = Resolved::default();
        add_to(&mut r, &t.mod_dlls);
        assert_eq!(r.env[0].1, "winmm=n,b;onlinefix64=n,b");
    }

    #[test]
    fn onlinefix_is_found_without_the_switch_and_without_an_exe() {
        let tmp = tempfile::tempdir().unwrap();
        let g = tmp.path();
        touch(&g.join("Game.exe"));
        touch(&g.join("Game/Binaries/Win64/OnlineFix64.dll")); // no exe in that folder
        touch(&g.join("Game/Binaries/Win64/OnlineFix.ini"));
        touch(&g.join("Game/Binaries/Win64/winmm.dll"));
        touch(&g.join("version.dll")); // a mod DLL elsewhere: only the switch looks for those
        let mut t = GameToggles::default(); // scan off
        resolve(Some(g), &mut t, &mut Vec::new());
        assert_eq!(t.mod_dlls, vec!["onlinefix64".to_string(), "winmm".to_string()]);
        t.mod_dlls_on = true;
        resolve(Some(g), &mut t, &mut Vec::new());
        assert_eq!(t.mod_dlls, vec!["onlinefix64".to_string(), "version".to_string(), "winmm".to_string()]);
    }
}
