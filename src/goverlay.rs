//! GOverlay / bgmod integration (0.8.5): the launch line runs Morpheus's wrapper (`morpheus-gov`), which writes the
//! game's settings into GOverlay's global config at game start and then runs GOverlay's own `bgmod`.
//!
//! bgmod does NOT read `GOVERLAY_*` environment variables. It reads `bgmod.conf` from a profile
//! folder: `~/.local/share/goverlay/gameconfig/<GameKey>/`. The game is identified at launch
//! (Steam AppID, via `gameconfig/games.index`) when started through the unified launcher
//! `~/.local/share/goverlay/bgmod/bgmod`. So Morpheus writes a profile (the same files GOverlay
//! writes when you edit a game card) and puts that one static launcher in front of the game.
//! bgmod then deploys OptiScaler / ReShade payloads that GOverlay downloaded.

use crate::settings::{GameToggles, Upscaler};
use std::path::{Path, PathBuf};

const MARKER_KEY: &str = "MORPHEUS_MANAGED";

pub struct Game<'a> {
    pub name: &'a str,
    pub steam_appid: Option<u32>,
    pub install_dir: Option<&'a Path>,
}

#[derive(Debug, Default)]
pub struct Prepared {
    /// Put this in front of `%command%`.
    pub launcher: Option<PathBuf>,
    /// Problems the user must fix (missing payloads etc.).
    pub warnings: Vec<String>,
}

pub fn base_dir() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    let mut c = Vec::new();
    if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
        c.push(PathBuf::from(x).join("goverlay"));
    }
    c.push(home.join(".local/share/goverlay"));
    c.push(home.join(".var/app/io.github.benjamimgois.goverlay/data/goverlay"));
    c.into_iter().find(|p| p.join("gameconfig").is_dir() || p.join("bgmod").is_dir())
}

/// The unified launcher. Never `/usr/lib/bgmod`: that is only the template; run from there it
/// has no config folder and does nothing.
pub fn launcher(base: &Path) -> Option<PathBuf> {
    [base.join("bgmod/bgmod"), base.join("gameconfig/global/bgmod")].into_iter().find(|p| p.is_file())
}

pub fn sanitize_key(name: &str) -> String {
    let mut out = String::new();
    let mut last_us = false;
    for ch in name.chars() {
        let ok = ch.is_ascii_alphanumeric() || " _-.+()[]".contains(ch);
        let ch = if ok { ch } else { '_' };
        if ch == '_' {
            if last_us {
                continue;
            }
            last_us = true;
        } else {
            last_us = false;
        }
        out.push(ch);
    }
    let out = out.trim().to_string();
    if out.is_empty() { "game".into() } else { out }
}

pub fn upscaler_type(u: Upscaler) -> Option<i32> {
    match u {
        Upscaler::Optiscaler => Some(0),
        Upscaler::DlssEnabler => Some(1),
        Upscaler::HelixSr => Some(3),
        Upscaler::DlssNr => Some(4),
        _ => None,
    }
}

// ---- tiny INI editing (keeps everything else in the file untouched) ----

pub fn ini_get(text: &str, section: &str, key: &str) -> Option<String> {
    let mut cur = String::new();
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') && t.ends_with(']') {
            cur = t[1..t.len() - 1].trim().to_string();
        } else if cur.eq_ignore_ascii_case(section) {
            if let Some((k, v)) = t.split_once('=') {
                if k.trim().eq_ignore_ascii_case(key) {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

pub fn ini_set(text: &str, section: &str, key: &str, value: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let mut cur = String::new();
    let mut sec_end: Option<usize> = None; // index after last line of the section
    for (i, l) in lines.iter_mut().enumerate() {
        let t = l.trim().to_string();
        if t.starts_with('[') && t.ends_with(']') {
            cur = t[1..t.len() - 1].trim().to_string();
            continue;
        }
        if cur.eq_ignore_ascii_case(section) {
            if !t.is_empty() {
                sec_end = Some(i + 1);
            }
            if let Some((k, _)) = t.split_once('=') {
                if k.trim().eq_ignore_ascii_case(key) {
                    *l = format!("{}={}", k.trim(), value);
                    return lines.join("\n") + "\n";
                }
            }
        }
    }
    let new = format!("{key}={value}");
    match sec_end {
        Some(i) => lines.insert(i, new),
        None => {
            if lines.last().map(|l| !l.trim().is_empty()).unwrap_or(false) {
                lines.push(String::new());
            }
            lines.push(format!("[{section}]"));
            lines.push(new);
        }
    }
    lines.join("\n") + "\n"
}

#[allow(dead_code)]
fn ini_remove(text: &str, section: &str, key: &str) -> String {
    let mut cur = String::new();
    let mut out = Vec::new();
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') && t.ends_with(']') {
            cur = t[1..t.len() - 1].trim().to_string();
        } else if cur.eq_ignore_ascii_case(section) {
            if let Some((k, _)) = t.split_once('=') {
                if k.trim().eq_ignore_ascii_case(key) {
                    continue;
                }
            }
        }
        out.push(l);
    }
    out.join("\n") + "\n"
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("morpheus.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

// ---- games.index (tab separated, 9 fields, header "# goverlay games.index v1") ----

fn upsert_index(base: &Path, key: &str, g: &Game, enabled: bool) -> Result<(), String> {
    let path = base.join("gameconfig/games.index");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let appid = g.steam_appid.map(|a| a.to_string()).unwrap_or_default();
    let install = g.install_dir.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let real = g.install_dir.and_then(|p| std::fs::canonicalize(p).ok()).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    let mut lines: Vec<String> = Vec::new();
    let mut found = false;
    for l in old.lines() {
        let f: Vec<&str> = l.split('\t').collect();
        let same = f.len() >= 9 && !l.starts_with('#')
            && ((f[2] == "steam" && !appid.is_empty() && f[3] == appid) || f[0] == key);
        if same {
            found = true;
            let mut f: Vec<String> = f.iter().map(|s| s.to_string()).collect();
            f[8] = if enabled { "1" } else { "0" }.into();
            lines.push(f.join("\t"));
        } else {
            lines.push(l.to_string());
        }
    }
    if !found {
        if lines.is_empty() {
            lines.push("# goverlay games.index v1".into());
        }
        let source = if g.steam_appid.is_some() { "steam" } else { "local" };
        lines.push(
            [key, &clean(g.name), source, &appid, "", &clean(&install), &clean(&real), "0", if enabled { "1" } else { "0" }].join("\t"),
        );
    }
    write_atomic(&path, &(lines.join("\n") + "\n"))
}

/// The key GOverlay already uses for this game (from games.index), or the one it would derive.
fn key_for(base: &Path, g: &Game) -> String {
    if let (Some(id), Ok(t)) = (g.steam_appid, std::fs::read_to_string(base.join("gameconfig/games.index"))) {
        let id = id.to_string();
        for l in t.lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() >= 9 && f[2] == "steam" && f[3] == id {
                return f[0].to_string();
            }
        }
    }
    sanitize_key(g.name)
}

fn write_identity(dir: &Path, g: &Game, enabled: bool) -> Result<(), String> {
    let p = dir.join("goverlay-profile.conf");
    let mut t = std::fs::read_to_string(&p).unwrap_or_default();
    t = ini_set(&t, "Profile", "NAME", g.name);
    if let Some(d) = g.install_dir {
        t = ini_set(&t, "Profile", "GAME_PATH", &format!("{}/", d.to_string_lossy().trim_end_matches('/')));
    }
    if let Some(a) = g.steam_appid {
        t = ini_set(&t, "Profile", "LAUNCHER_ID", &a.to_string());
    }
    t = ini_set(&t, "Profile", "ENABLED", if enabled { "1" } else { "0" });
    t = ini_set(&t, "Profile", MARKER_KEY, "1");
    write_atomic(&p, &t)
}

fn managed(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("goverlay-profile.conf"))
        .ok()
        .and_then(|t| ini_get(&t, "Profile", MARKER_KEY))
        .as_deref()
        == Some("1")
}

fn channel_folder(conf: &str) -> &'static str {
    let ty: i32 = ini_get(conf, "Config", "UPSCALER_TYPE").and_then(|v| v.parse().ok()).unwrap_or(0);
    let ch: i32 = ini_get(conf, "Config", "OPT_CHANNEL").and_then(|v| v.parse().ok()).unwrap_or(0);
    match (ty, ch) {
        (1, 1) => "dlssenabler-edge",
        (1, _) => "dlssenabler-stable",
        (3, _) => "optiscaler-helixsr",
        (4, _) => "dlss-nr-rdna3",
        (_, 2) => "optiscaler-custom",
        (_, 1) => "optiscaler-edge",
        _ => "optiscaler-stable",
    }
}

/// `bgmod.conf` text as it will read for this game: the game's upscaler type, and for OptiScaler the game's
/// build (Stable / Nightly) when it picked one. The global file still holds the previous game's values until
/// the wrapper runs, so everything that looks at the payload folder goes through this.
fn conf_for_game(conf: &str, t: &GameToggles, ty: i32) -> String {
    let mut c = ini_set(conf, "Config", "UPSCALER_TYPE", &ty.to_string());
    if t.upscaler == Upscaler::Optiscaler {
        if let Some(n) = crate::optiini::channel_number(&t.opti.opti_channel) {
            c = ini_set(&c, "Config", "OPT_CHANNEL", &n.to_string());
        }
    }
    c
}

/// ReShade never goes through GOverlay any more: Morpheus's own ReShade (native layer, or its DLL as a fallback) does
/// it all, with the shaders and presets of Morpheus's library. Kept as one switch that is always off so the launch
/// code has a single place to ask.
pub fn reshade_via_goverlay() -> bool {
    false
}

fn has_enabler_dll(dir: &Path, depth: u32) -> bool {
    std::fs::read_dir(dir).into_iter().flatten().flatten().any(|e| {
        let p = e.path();
        let n = e.file_name().to_string_lossy().to_ascii_lowercase();
        if p.is_dir() { depth > 0 && has_enabler_dll(&p, depth - 1) } else { n.starts_with("dlss-enabler") && n.ends_with(".dll") }
    })
}

/// Is this upscaler's payload on disk (GOverlay's folders)? Off and Proton's FSR need nothing. Cached for a few
/// seconds: the Settings pages ask on every frame.
pub fn upscaler_installed(u: Upscaler) -> bool {
    static CACHE: std::sync::Mutex<Option<(std::time::Instant, [bool; 6])>> = std::sync::Mutex::new(None);
    let all = Upscaler::ALL;
    let compute = || {
        let base = base_dir();
        let has = |names: &[&str]| {
            base.as_ref().is_some_and(|b| names.iter().any(|n| std::fs::read_dir(b.join(n)).is_ok_and(|mut d| d.next().is_some())))
        };
        let mut out = [true; 6];
        for (i, up) in all.iter().enumerate() {
            out[i] = match up {
                Upscaler::Off => true,
                Upscaler::Optiscaler => has(&["optiscaler-stable", "optiscaler-edge", "optiscaler-custom"]),
                // the folder alone says nothing: DLSS Enabler itself has to be in it
                Upscaler::DlssEnabler => base.as_ref().is_some_and(|b| ["dlssenabler-stable", "dlssenabler-edge"].iter().any(|n| has_enabler_dll(&b.join(n), 3))),
                Upscaler::HelixSr => has(&["optiscaler-helixsr"]),
                Upscaler::DlssNr => has(&["dlss-nr-rdna3"]),
            };
        }
        out
    };
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if c.as_ref().is_none_or(|(t, _)| t.elapsed() > std::time::Duration::from_secs(5)) {
        *c = Some((std::time::Instant::now(), compute()));
    }
    let flags = c.as_ref().map(|(_, f)| *f).unwrap_or([true; 6]);
    all.iter().position(|x| *x == u).map(|i| flags[i]).unwrap_or(true)
}


/// Switches off a per-game profile made by an earlier Morpheus version, so bgmod falls back to the global config.
fn disable_old_profile(base: &Path, g: &Game) {
    let key = key_for(base, g);
    let dir = base.join("gameconfig").join(&key);
    if managed(&dir) {
        let _ = write_identity(&dir, g, false);
        let _ = upsert_index(base, &key, g, false);
    }
}

fn global_dir(base: &Path) -> PathBuf {
    base.join("gameconfig/global")
}

/// The global `MangoHud.conf` bgmod hands to MangoHud, for a game that goes through bgmod.
/// Live FPS changes are written here; MangoHud reloads the file by itself.
pub fn live_mangohud_conf(_t: &GameToggles) -> Option<PathBuf> {
    // Always patched (also when the limit is removed), so Morpheus's block never lingers in the global file.
    let p = global_dir(&base_dir()?).join("MangoHud.conf");
    p.is_file().then_some(p)
}

// ---- taking the upscaler DLLs back out of the game folder ----
//
// bgmod copies OptiScaler (renamed to dxgi.dll / winmm.dll / version.dll ...), fakenvapi and friends
// next to the game. With the upscaler off bgmod no longer runs, so nothing removed them. Morpheus
// deletes only what it can positively identify: a byte-identical copy of a file in one of GOverlay's
// upscaler payload folders, a known DLSS Enabler name, or a proxy-named DLL that carries the
// OptiScaler / fakenvapi / DLSS Enabler signature. Symlinks (Morpheus's own ReShade links) are never
// followed or removed, and the game's own libxess / FidelityFX / DLSS libraries are only removed
// when they carry a signature, never on a size+bytes match alone.

const PAYLOAD_DIRS: [&str; 7] = [
    "optiscaler-stable",
    "optiscaler-edge",
    "optiscaler-custom",
    "optiscaler-helixsr",
    "dlssenabler-stable",
    "dlssenabler-edge",
    "dlss-nr-rdna3",
];
const PROXY_NAMES: [&str; 11] = [
    "dxgi.dll", "winmm.dll", "version.dll", "wininet.dll", "winhttp.dll", "dbghelp.dll", "d3d12.dll", "optiscaler.dll",
    "fakenvapi.dll", "nvapi64.dll", "nvapi.dll",
];
const DLSSE_NAMES: [&str; 5] = [
    "dlss-enabler.dll",
    "dlss-enabler-upscaler.dll",
    "nvngx-wrapper.dll",
    "dlssg_to_fsr3_amd_is_better.dll",
    "dlssg_to_fsr3_amd_is_better-3.0.dll",
];
const OWN_PREFIXES: [&str; 6] = ["libxess", "amd_fidelityfx", "nvngx_dlss", "ffx_", "d3dcompiler", "dstorage"];

fn collect_dlls(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > 6 || out.len() > 20_000 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let p = e.path();
        if ft.is_dir() {
            collect_dlls(&p, depth + 1, out);
        } else if ft.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("dll")) {
            out.push(p);
        }
    }
}

type PayloadIndex = std::collections::HashMap<u64, Vec<PathBuf>>;

fn payload_index(base: &Path) -> PayloadIndex {
    let mut files = Vec::new();
    for d in PAYLOAD_DIRS {
        collect_dlls(&base.join(d), 0, &mut files);
    }
    let mut idx = PayloadIndex::new();
    for f in files {
        if let Ok(m) = std::fs::metadata(&f) {
            idx.entry(m.len()).or_default().push(f);
        }
    }
    idx
}

fn contains_bytes(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

fn has_signature(bytes: &[u8]) -> bool {
    let wide: Vec<u8> = "OptiScaler".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
    contains_bytes(bytes, b"OptiScaler")
        || contains_bytes(bytes, &wide)
        || contains_bytes(bytes, b"fakenvapi")
        || contains_bytes(bytes, b"DLSS Enabler")
        || contains_bytes(bytes, b"dlss-enabler")
}

/// True for a proxy-named DLL (`dxgi.dll`, `winmm.dll` ...) that carries OptiScaler / fakenvapi /
/// DLL Enabler's signature: what bgmod deploys, as opposed to a game's own DLL or ReShade.
pub fn looks_like_upscaler_proxy(p: &Path) -> bool {
    let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    PROXY_NAMES.contains(&name.as_str())
        && std::fs::metadata(p).map(|m| m.len() < 120_000_000).unwrap_or(false)
        && std::fs::read(p).map(|b| has_signature(&b)).unwrap_or(false)
}

fn is_upscaler_dll(p: &Path, payload: &PayloadIndex) -> bool {
    let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if DLSSE_NAMES.contains(&name.as_str()) {
        return true;
    }
    let Ok(md) = std::fs::metadata(p) else { return false };
    let size = md.len();
    let proxy = PROXY_NAMES.contains(&name.as_str());
    let own = OWN_PREFIXES.iter().any(|o| name.starts_with(o));
    let bytes = if size < 120_000_000 && (proxy || !own) { std::fs::read(p).ok() } else { None };
    let Some(bytes) = bytes else { return false };
    if !own || proxy {
        if let Some(cands) = payload.get(&size) {
            if cands.iter().any(|q| std::fs::read(q).map(|b| b == bytes).unwrap_or(false)) {
                return true;
            }
        }
    }
    proxy && has_signature(&bytes)
}

fn remove_in(game_dir: &Path, payload: &PayloadIndex) -> Vec<String> {
    let mut files = Vec::new();
    collect_dlls(game_dir, 0, &mut files);
    let mut removed = Vec::new();
    for p in files {
        if is_upscaler_dll(&p, payload) && std::fs::remove_file(&p).is_ok() {
            removed.push(p.strip_prefix(game_dir).unwrap_or(&p).to_string_lossy().into_owned());
        }
    }
    removed.sort();
    removed
}

/// Deletes the upscaler DLLs (OptiScaler proxy, fakenvapi, DLSS Enabler ...) bgmod left in a game
/// folder. Returns the paths removed, relative to the folder. OptiScaler.ini / logs are left alone.
pub fn remove_upscaler_dlls(game_dir: &Path) -> Vec<String> {
    let payload = base_dir().map(|b| payload_index(&b)).unwrap_or_default();
    remove_in(game_dir, &payload)
}

/// Files and folders the upscalers leave beside the game's own files (settings, logs, add-on folders).
const LEFTOVER_FILES: [&str; 10] = [
    "OptiScaler.ini", "OptiScaler.log", "fakenvapi.ini", "fakenvapi.log", "nvngx.ini", "hlx_fsr4.ini", "helixsr.ini", "dlss-enabler.log",
    "dlss-enabler-config.ini", "dlssg_to_fsr3.ini",
];
const LEFTOVER_DIRS: [&str; 2] = ["OptiScaler", "HelixSR"];

fn sweep_leftovers(dir: &Path, root: &Path, depth: u32, out: &mut Vec<String>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().into_owned();
        if ft.is_dir() {
            if LEFTOVER_DIRS.iter().any(|d| d.eq_ignore_ascii_case(&name)) {
                if std::fs::remove_dir_all(&p).is_ok() {
                    out.push(format!("{rel}/"));
                }
            } else {
                sweep_leftovers(&p, root, depth + 1, out);
            }
        } else if LEFTOVER_FILES.iter().any(|f| f.eq_ignore_ascii_case(&name)) && std::fs::remove_file(&p).is_ok() {
            out.push(rel);
        }
    }
}

/// Upscaler off: takes everything the upscalers put into a game folder back out and gives the game its own
/// files again: HLX FSR 4's swapped FidelityFX DLL goes back from its `.amd.dll` copy, Helix DLSS / DittoSR
/// are removed, then the OptiScaler / fakenvapi / DLSS Enabler DLLs, their ini and log files and the
/// `OptiScaler` / `HelixSR` folders. Symlinks are never followed. Returns what was removed or restored.
/// (Anything else the game's files lost: Steam → Properties → Installed Files → Verify integrity.)
pub fn full_cleanup(game_dir: &Path) -> Vec<String> {
    let roots = crate::hlx::roots(base_dir().as_deref());
    let mut done = crate::hlx::restore(game_dir, &roots);
    done.extend(crate::hlx::restore_dlss(game_dir));
    done.extend(crate::dittosr::restore(game_dir, &crate::dittosr::roots()));
    done.extend(remove_upscaler_dlls(game_dir));
    sweep_leftovers(game_dir, game_dir, 0, &mut done);
    restore_backups(game_dir, game_dir, 0, &mut done);
    done.sort();
    done.dedup();
    done
}

/// Puts the DLLs bgmod set aside as `<name>.dll.b` back over its own copies. A backup that is itself an
/// OptiScaler / Enabler proxy (older GOverlay versions could overwrite it) is left alone.
fn restore_backups(dir: &Path, root: &Path, depth: u32, out: &mut Vec<String>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        let p = e.path();
        if ft.is_dir() {
            restore_backups(&p, root, depth + 1, out);
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if !ft.is_file() || !name.to_ascii_lowercase().ends_with(".dll.b") {
            continue;
        }
        let target = p.with_extension("");
        let dll = target.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if PROXY_NAMES.contains(&dll.as_str()) && std::fs::read(&p).map(|b| has_signature(&b)).unwrap_or(true) {
            continue;
        }
        if std::fs::rename(&p, &target).is_ok() {
            out.push(target.strip_prefix(root).unwrap_or(&target).to_string_lossy().into_owned());
        }
    }
}

fn game_id(g: &Game) -> String {
    g.steam_appid.map(|a| format!("steam:{a}")).unwrap_or_else(|| format!("local:{}", g.name.replace('\n', " ")))
}

fn deployed_path() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("morpheus/upscaler-deployed.txt"))
}

fn deployed_set() -> Vec<String> {
    deployed_path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| t.lines().map(String::from).collect()).unwrap_or_default()
}

/// True when this game had an upscaler switched on at some point, so its folder may hold DLLs.
pub fn is_deployed(g: &Game) -> bool {
    let id = game_id(g);
    deployed_set().iter().any(|l| *l == id)
}

pub fn set_deployed(g: &Game, on: bool) {
    let Some(p) = deployed_path() else { return };
    let id = game_id(g);
    let mut set = deployed_set();
    let has = set.iter().any(|l| *l == id);
    if has == on {
        return;
    }
    if on {
        set.push(id);
    } else {
        set.retain(|l| *l != id);
    }
    let _ = write_atomic(&p, &(set.join("\n") + "\n"));
}

const GOV_SCRIPT: &str = include_str!("morpheus-gov.sh");

/// Where Morpheus keeps its launch wrapper (`morpheus-gov`).
pub fn wrapper_path() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("morpheus/morpheus-gov"))
}

/// True when the game's settings go through Morpheus's wrapper (`morpheus-gov`): an upscaler, GOverlay's
/// ReShade, or an FPS limit. The launch line then always looks the same (`MORPHEUS_* ... morpheus-gov`),
/// whichever of these is on, instead of switching to a bare `MANGOHUD=1` line when the upscaler is off.
pub fn wants_wrapper(t: &GameToggles) -> bool {
    (t.reshade && !t.rs_plan.vulkan && reshade_via_goverlay()) || upscaler_type(t.upscaler).is_some() || crate::settings::wants_mangohud(t) || !t.tweaks.env_list().is_empty()
}

/// The `OptiScaler.ini` of the payload this game's upscaler would deploy: a starting point for a
/// game folder that has none yet (Morpheus needs `LoadReshade=true` in it before the first launch).
pub fn optiscaler_ini_seed(t: &GameToggles) -> Option<PathBuf> {
    let base = base_dir()?;
    let ty = upscaler_type(t.upscaler)?;
    let conf = std::fs::read_to_string(global_dir(&base).join("bgmod.conf")).unwrap_or_default();
    let f = channel_folder(&conf_for_game(&conf, t, ty));
    let p = base.join(f).join("OptiScaler.ini");
    p.is_file().then_some(p)
}

/// The program to put in front of `%command%` for games that go through GOverlay: Morpheus's wrapper,
/// as long as GOverlay's bgmod is installed. Writes nothing, so it is cheap to call.
pub fn launch_wrapper() -> Option<PathBuf> {
    let b = base_dir()?;
    launcher(&b)?;
    wrapper_path()
}

/// Writes the wrapper script if it is missing or outdated, and makes it executable.
/// At game start it puts the game's settings (MORPHEUS_* variables on the launch line) into GOverlay's
/// global bgmod.conf / MangoHud.conf and then runs GOverlay's own launcher.
pub fn install_wrapper() -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let p = wrapper_path().ok_or_else(|| "no data folder".to_string())?;
    if std::fs::read_to_string(&p).ok().as_deref() != Some(GOV_SCRIPT) {
        write_atomic(&p, GOV_SCRIPT)?;
    }
    let mut perm = std::fs::metadata(&p).map_err(|e| e.to_string())?.permissions();
    if perm.mode() & 0o111 != 0o111 {
        perm.set_mode(0o755);
        std::fs::set_permissions(&p, perm).map_err(|e| e.to_string())?;
    }
    Ok(p)
}

/// Checks what the game needs from GOverlay and returns the program to put in front of `%command%`
/// (Morpheus's wrapper). GOverlay's config is written by that wrapper when the game starts, not here.
pub fn prepare(g: &Game, t: &GameToggles, _mh_conf: Option<&Path>) -> Prepared {
    let mut out = Prepared::default();
    let want_up = upscaler_type(t.upscaler);
    let wants = wants_wrapper(t);
    // Upscaler off: take back what bgmod put into the game folder earlier.
    if want_up.is_some() {
        set_deployed(g, true);
        crate::keys::apply_opti_ini(g.install_dir); // OptiScaler hotkeys from Settings, if set
    } else if let Some(dir) = g.install_dir {
        if is_deployed(g) {
            let gone = full_cleanup(dir);
            set_deployed(g, false);
            crate::hlx::mark(&game_id(g), false);
            crate::hlx::mark(&format!("dlss:{}", game_id(g)), false);
            crate::hlx::mark(&format!("dittosr:{}", game_id(g)), false);
            if !gone.is_empty() {
                out.warnings.push(format!("Upscaler off: removed / restored {} file(s) in {} ({})", gone.len(), g.name, gone.join(", ")));
            }
        }
    }
    // OptiScaler.ini options of this game (and putting back what was switched to Default). Only the
    // game's own ini is edited, so it is safe to run for every game in a row.
    let mut opti = if want_up.is_some() { t.opti.clone() } else { Default::default() };
    // HLX FSR 4 / Helix DLSS / DittoSR are OptiScaler add-ons (Stable or Nightly build): with another upscaler type
    // they are ignored. HelixSR takes HLX FSR 4 and DittoSR, both as a swapped-in FidelityFX DLL (its OptiScaler has
    // no custom upscalers: selecting one there stopped games from booting).
    let helix_fsr4 = t.upscaler == Upscaler::HelixSr && crate::hlx::fsr_mode(&opti.hlx_fsr4).is_some();
    opti.ditto_swap = t.upscaler == Upscaler::HelixSr && crate::dittosr::wants(&opti.hlx_fsr4);
    if t.upscaler != Upscaler::Optiscaler && !helix_fsr4 && !opti.ditto_swap {
        opti.hlx_fsr4 = None;
    }
    if t.upscaler != Upscaler::HelixSr {
        opti.helix_int8 = None;
    }
    default_upscaler(t.upscaler, &mut opti);
    let hlx_roots = crate::hlx::roots(base_dir().as_deref());
    let hlx_mode = crate::hlx::fsr_mode(&opti.hlx_fsr4).map(str::to_string);
    let hlx_src = hlx_mode.as_deref().and_then(|m| crate::hlx::find_source(&hlx_roots, crate::hlx::is_full(m)));
    if let Some(m) = hlx_mode.as_deref() {
        match &hlx_src {
            Some(_) => crate::hlx::mark(&game_id(g), true),
            None => out.warnings.push(format!(
                "{} not found: install HelixSR in GOverlay (Upscalers → HelixSR, compiled once), or put a HelixSR folder in ~/.local/share/morpheus/helixsr (or set MORPHEUS_HLX_DIR). The game keeps its own FSR DLL",
                if crate::hlx::is_full(m) { "HLX FSR 4 Full" } else { "HLX FSR 4" }
            )),
        }
    }
    // HLX FSR 4 switched off (or no HelixSR files to swap in): put the game's own FidelityFX DLL back.
    if hlx_src.is_none() && !opti.ditto_swap {
        if let Some(dir) = g.install_dir {
            if crate::hlx::is_marked(&game_id(g)) {
                let back = crate::hlx::restore(dir, &hlx_roots);
                crate::hlx::mark(&game_id(g), false);
                if !back.is_empty() {
                    out.warnings.push(format!("HLX FSR 4 off: put the game's own FSR DLL back in {} ({})", g.name, back.join(", ")));
                }
            }
        }
    }
    // Helix DLSS: HelixSR's helixsr.dll goes next to OptiScaler.ini (the wrapper copies it and hooks it in).
    let dlss_id = format!("dlss:{}", game_id(g));
    let dlss_src = if crate::hlx::wants_dlss(&opti.hlx_fsr4) {
        if crate::hlx::preset_k() {
            let k = crate::hlx::find_dlss_source_k(&hlx_roots);
            if k.is_none() {
                out.warnings.push("Helix DLSS Preset K not found in the HelixSR folder (a k/helixsr.dll): using the default runtime".into());
            }
            k.or_else(|| crate::hlx::find_dlss_source(&hlx_roots))
        } else {
            crate::hlx::find_dlss_source(&hlx_roots)
        }
    } else {
        None
    };
    if crate::hlx::wants_dlss(&opti.hlx_fsr4) {
        match &dlss_src {
            Some(_) => crate::hlx::mark(&dlss_id, true),
            None => out.warnings.push(
                "Helix DLSS not found: install HelixSR in GOverlay (Upscalers → HelixSR, compiled once), or put a HelixSR folder in ~/.local/share/morpheus/helixsr (or set MORPHEUS_HLX_DIR). OptiScaler keeps its own DLSS library".into(),
            ),
        }
    }
    if dlss_src.is_none() {
        if let Some(dir) = g.install_dir {
            if crate::hlx::is_marked(&dlss_id) {
                let gone = crate::hlx::restore_dlss(dir);
                crate::hlx::mark(&dlss_id, false);
                if !gone.is_empty() {
                    out.warnings.push(format!("Helix DLSS off: removed {} from {}", gone.join(", "), g.name));
                }
            }
        }
    }
    // DittoSR: an OptiScaler v10 custom upscaler. The wrapper copies its DLL to custom/DittoSR/ffx/ (a newer
    // DittoSR in ~/.local/share/morpheus/dittosr wins over the one built into Morpheus).
    let ditto_id = format!("dittosr:{}", game_id(g));
    let ditto_src = if crate::dittosr::wants(&opti.hlx_fsr4) { crate::dittosr::source(&crate::dittosr::roots()) } else { None };
    if crate::dittosr::wants(&opti.hlx_fsr4) {
        match &ditto_src {
            Some(_) => crate::hlx::mark(&ditto_id, true),
            None => out.warnings.push("DittoSR could not be prepared (Morpheus could not write ~/.local/share/morpheus/dittosr-bundled). OptiScaler keeps its own upscaler".into()),
        }
    }
    if ditto_src.is_none() {
        if let Some(dir) = g.install_dir {
            if crate::hlx::is_marked(&ditto_id) {
                let gone = crate::dittosr::restore(dir, &crate::dittosr::roots());
                crate::hlx::mark(&ditto_id, false);
                if !gone.is_empty() {
                    out.warnings.push(format!("DittoSR off: removed {} from {}", gone.join(", "), g.name));
                }
            }
        }
    }
    // HelixSR type: DittoSR's DLL goes the way of HLX FSR 4's (over OptiScaler's FidelityFX upscaler DLL).
    let swap_src = if opti.ditto_swap { ditto_src.clone() } else { None };
    if swap_src.is_some() {
        crate::hlx::mark(&game_id(g), true);
        // a custom/DittoSR folder left from the OptiScaler type
        if let Some(dir) = g.install_dir {
            crate::dittosr::restore(dir, &crate::dittosr::roots());
        }
    }
    // Ini keys of a missing HLX / Helix / DittoSR build must not be written: the stock DLL would then run with
    // INT8 forced (or OptiScaler would be left on a DLSS library or a custom upscaler that is not there).
    if hlx_src.is_none() && dlss_src.is_none() && ditto_src.is_none() {
        opti.hlx_fsr4 = None;
    }
    let seed = if want_up.is_some() { optiscaler_ini_seed(t).and_then(|p| std::fs::read_to_string(p).ok()) } else { None };
    let mut notes = crate::optiini::apply(&opti, g.install_dir, seed.as_deref());
    // HelixSR's implied DLSS alone is nothing the user set, so a missing ini is not worth a message.
    if t.opti.is_empty() {
        notes.retain(|n| !n.starts_with("OptiScaler.ini isn't in the game folder yet"));
    }
    out.warnings.extend(notes);
    // bgmod redeploys OptiScaler.ini at game start: the wrapper puts these keys into the fresh ini then (and
    // leaves a key alone when the ini has a value other than the stock one, i.e. one changed in OptiScaler's menu).
    let patcher_on = opti.optipatcher.as_deref() == Some("true");
    let patcher_src = if patcher_on { crate::optiini::find_optipatcher(base_dir().as_deref()) } else { None };
    if patcher_on && patcher_src.is_none() {
        out.warnings.push("OptiPatcher.asi not found: install OptiPatcher in GOverlay, or put the file in ~/.local/share/morpheus/".into());
    }
    let custom_src = if opti.ditto_swap { None } else { ditto_src.as_deref() };
    let files = crate::optiini::OverrideFiles { hlx: swap_src.as_deref().or(hlx_src.as_deref()), helix_dlss: dlss_src.as_deref(), dittosr: custom_src, optipatcher: patcher_src.as_deref() };
    crate::optiini::write_overrides(&opti, g.install_dir, g.steam_appid, seed.as_deref(), files);
    let Some(base) = base_dir() else {
        if wants {
            out.warnings.push("GOverlay data folder not found — install and open GOverlay once".into());
        }
        return out;
    };
    disable_old_profile(&base, g);
    if !wants {
        return out;
    }
    if launcher(&base).is_none() {
        out.warnings.push("GOverlay's bgmod launcher not found — open GOverlay once so it installs it".into());
        return out;
    }
    if let Some(ty) = want_up {
        // The global file still holds the previous game's type until the wrapper runs, so use this game's.
        let conf = std::fs::read_to_string(global_dir(&base).join("bgmod.conf")).unwrap_or_default();
        let f = channel_folder(&conf_for_game(&conf, t, ty));
        let empty = std::fs::read_dir(base.join(f)).map(|mut d| d.next().is_none()).unwrap_or(true);
        if empty {
            let what = if f == "optiscaler-edge" { "OptiScaler Nightly".to_string() } else { t.upscaler.label().to_string() };
            out.warnings.push(format!("{what} isn't installed in GOverlay (missing {f}) — GOverlay → Upscalers → install"));
        }
    }
    match install_wrapper() {
        Ok(p) => out.launcher = Some(p),
        Err(e) => out.warnings.push(format!("could not install Morpheus's GOverlay wrapper: {e}")),
    }
    out
}

/// What "Default" means for the ini's upscaler. HelixSR's DLSS runs on GPUs without native DLSS, so its
/// default is DLSS. The other types cannot count on that and leave the ini as it is.
fn default_upscaler(u: Upscaler, opti: &mut crate::optiini::OptiIni) {
    if u == Upscaler::HelixSr && opti.upscaler.is_none() && (crate::hlx::fsr_mode(&opti.hlx_fsr4).is_none() || opti.helix_int8.as_deref() == Some("false")) {
        opti.upscaler = Some("dlss".into());
    }
}

/// Sets (or, for `None`, removes Morpheus's own lines from) the FPS limit in a GOverlay profile's
/// `MangoHud.conf`. Everything else in that file is left as GOverlay wrote it. A limit set here
/// replaces any other `fps_limit` lines; with `None` only the block Morpheus added is removed.
pub fn write_profile_fps(path: &Path, fps: Option<f64>, _method: crate::settings::FpsMethod, vsync: crate::settings::Vsync, graph: crate::settings::HudGraph) -> Result<(), String> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = Vec::new();
    let mut after_marker = false;
    for l in text.lines() {
        let s = l.trim();
        if s == "# morpheus-fps" {
            after_marker = true;
            continue;
        }
        if s.starts_with("fps_limit") && (fps.is_some() || after_marker) {
            continue;
        }
        after_marker = false;
        lines.push(l.to_string());
    }
    crate::settings::trim_trailing_blank(&mut lines); // write_in_place pads with blank lines
    let lines = crate::settings::with_graph(crate::settings::with_vsync(lines, vsync), graph);
    let new = lines.join("\n") + "\n";
    // No "same as on disk" shortcut here: an older text for this file may still be waiting in the paced
    // writer and must be replaced by this newer one; the writer skips a write that matches the file.
    // In place, not tmp + rename: MangoHud watches this very file and crashes when its inode is swapped.
    // Debounced: only the last of several quick changes reaches the file.
    crate::settings::write_live(path, new);
    Ok(())
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::FpsMethod;

    #[test]
    fn ini_edit_keeps_rest() {
        let t = "[Config]\nA=1\nB=2\n\n[Env]\nX=1\n";
        let r = ini_set(t, "Config", "B", "9");
        assert_eq!(ini_get(&r, "Config", "B").as_deref(), Some("9"));
        let r = ini_set(&r, "Config", "C", "3");
        assert!(r.contains("[Config]\nA=1\nB=9\nC=3\n"));
        let r = ini_set(&r, "New", "K", "v");
        assert_eq!(ini_get(&r, "New", "K").as_deref(), Some("v"));
        assert_eq!(ini_get(&r, "Env", "X").as_deref(), Some("1"));
    }

    #[test]
    fn old_fps_block_leaves_the_profile_mangohud_conf() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("MangoHud.conf");
        std::fs::write(&p, "hud_compact\n# morpheus-fps\nfps_limit=60\nfps_limit_method=late\n").unwrap();
        write_profile_fps(&p, Some(30.0), FpsMethod::Live, crate::settings::Vsync::Default, crate::settings::HudGraph::Default).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(600));
        let t = std::fs::read_to_string(&p).unwrap();
        assert!(t.contains("hud_compact") && !t.contains("fps_limit") && !t.contains("morpheus-fps"));
    }

    #[test]
    fn unticked_helixsr_keeps_the_add_on_but_defaults_to_dlss() {
        let mut o = crate::optiini::OptiIni { hlx_fsr4: Some("standard".into()), helix_int8: Some("false".into()), ..Default::default() };
        default_upscaler(Upscaler::HelixSr, &mut o);
        assert_eq!(o.upscaler.as_deref(), Some("dlss"));
        assert!(o.hlx_fsr4.is_some()); // its DLL is still swapped in
    }

    #[test]
    fn helixsr_defaults_to_dlss() {
        let mut o = crate::optiini::OptiIni::default();
        default_upscaler(Upscaler::Optiscaler, &mut o);
        assert_eq!(o.upscaler, None);
        default_upscaler(Upscaler::HelixSr, &mut o);
        assert_eq!(o.upscaler.as_deref(), Some("dlss"));
        o.upscaler = Some("xess".into());
        default_upscaler(Upscaler::HelixSr, &mut o);
        assert_eq!(o.upscaler.as_deref(), Some("xess"));
    }

    #[test]
    fn game_channel_picks_the_payload_folder() {
        let mut t = GameToggles { upscaler: Upscaler::Optiscaler, ..Default::default() };
        let conf = "[Config]\nUPSCALER_TYPE=1\nOPT_CHANNEL=2\n";
        // no channel chosen: GOverlay's own OPT_CHANNEL (custom) stays
        assert_eq!(channel_folder(&conf_for_game(conf, &t, 0)), "optiscaler-custom");
        t.opti.opti_channel = Some("nightly".into());
        assert_eq!(channel_folder(&conf_for_game(conf, &t, 0)), "optiscaler-edge");
        t.opti.opti_channel = Some("stable".into());
        assert_eq!(channel_folder(&conf_for_game(conf, &t, 0)), "optiscaler-stable");
        // the channel is an OptiScaler choice: another upscaler type ignores it
        t.upscaler = Upscaler::HelixSr;
        t.opti.opti_channel = Some("nightly".into());
        assert_eq!(channel_folder(&conf_for_game(conf, &t, 3)), "optiscaler-helixsr");
    }

    #[test]
    fn keys_match_goverlay() {
        assert_eq!(sanitize_key("Indiana Jones: The Great Circle™"), "Indiana Jones_ The Great Circle_");
        assert_eq!(sanitize_key("///"), "_");
        assert_eq!(channel_folder("[Config]\nUPSCALER_TYPE=4\n"), "dlss-nr-rdna3");
    }

    #[test]
    fn upscaler_dlls_are_removed_but_nothing_else() {
        let tmp = tempfile::tempdir().unwrap();
        let g = tmp.path();
        std::fs::create_dir_all(g.join("bin")).unwrap();
        std::fs::write(g.join("bin/dxgi.dll"), b"MZ.. OptiScaler v0.7 ..").unwrap(); // OptiScaler as dxgi.dll
        std::fs::write(g.join("bin/nvapi64.dll"), b"MZ fakenvapi").unwrap();
        std::fs::write(g.join("bin/dlss-enabler.dll"), b"x").unwrap();
        std::fs::write(g.join("bin/libxess.dll"), b"the game's own xess").unwrap();
        std::fs::write(g.join("bin/GameThing.dll"), b"game").unwrap();
        std::fs::write(g.join("bin/OptiScaler.ini"), b"[Upscalers]").unwrap();
        std::fs::write(g.join("d3d9.dll"), b"MZ reshade").unwrap(); // proxy name, no signature
        std::os::unix::fs::symlink("/nonexistent/ReShade64.dll", g.join("bin/winmm.dll")).unwrap();
        let gone = remove_in(g, &PayloadIndex::new());
        assert_eq!(gone, ["bin/dlss-enabler.dll", "bin/dxgi.dll", "bin/nvapi64.dll"]);
        assert!(g.join("bin/libxess.dll").exists() && g.join("bin/GameThing.dll").exists());
        assert!(g.join("bin/OptiScaler.ini").exists() && g.join("d3d9.dll").exists());
        assert!(std::fs::symlink_metadata(g.join("bin/winmm.dll")).is_ok());
    }

    #[test]
    fn payload_copies_are_matched_by_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("goverlay");
        std::fs::create_dir_all(base.join("optiscaler-stable")).unwrap();
        std::fs::write(base.join("optiscaler-stable/OptiScaler.dll"), b"new build without marker").unwrap();
        std::fs::write(base.join("optiscaler-stable/amd_fidelityfx_dx12.dll"), b"ffx").unwrap();
        let game = tmp.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("dxgi.dll"), b"new build without marker").unwrap();
        std::fs::write(game.join("amd_fidelityfx_dx12.dll"), b"ffx").unwrap(); // game's own name: kept
        let gone = remove_in(&game, &payload_index(&base));
        assert_eq!(gone, ["dxgi.dll"]);
        assert!(game.join("amd_fidelityfx_dx12.dll").exists());
    }
}

#[cfg(test)]
mod backup_tests {
    #[test]
    fn off_restores_the_original_dll() {
        let d = std::env::temp_dir().join(format!("morpheus-dllb-{}", std::process::id()));
        std::fs::create_dir_all(d.join("bin")).unwrap();
        std::fs::write(d.join("bin/libxess.dll"), b"opti").unwrap();
        std::fs::write(d.join("bin/libxess.dll.b"), b"game").unwrap();
        let mut out = Vec::new();
        super::restore_backups(&d, &d, 0, &mut out);
        assert_eq!(std::fs::read(d.join("bin/libxess.dll")).unwrap(), b"game");
        assert!(!d.join("bin/libxess.dll.b").exists());
        std::fs::remove_dir_all(d).unwrap();
    }
}
