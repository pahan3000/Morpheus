//! ReShade for Vulkan games: the vkBasalt route, and the decision between it and the ReShade DLL.
//!
//! A ReShade DLL hooks Direct3D / OpenGL by posing as `dxgi.dll`, `d3d9.dll`, ... A Vulkan-native
//! game (The Great Circle, Doom Eternal, ...) never loads those, so ReShade starts, writes its log
//! and draws nothing. The standard answer on Linux is vkBasalt: a native Vulkan *layer*, switched
//! on with `ENABLE_VKBASALT=1`. It sees the game's Vulkan calls whether the game runs natively or
//! under Proton, and it runs ReShade `.fx` shaders. It sits after the game (and after OptiScaler /
//! other upscalers, which work before the image is presented), so it works together with them.
//!
//! Morpheus writes one vkBasalt config per game from the game's ReShade preset (the effects it turns on,
//! in order, plus their settings) and points `VKBASALT_CONFIG_FILE` at it. The file lives in the game's
//! own folder (`vkBasalt-overlay.conf` / `vkBasalt.conf`, next to where ReShade keeps its `ReShade.ini`)
//! and falls back to `~/.config/morpheus/vkbasalt/<game>.conf` when that folder can't be written.
//! A file Morpheus wrote starts with a marker line and is rebuilt at every launch; remove the marker (or
//! copy your own config over it) and Morpheus leaves it alone.
//!
//! Two layers are supported. The classic vkBasalt has no GUI and takes plain `Name = value` settings.
//! The *overlay* fork (`vkbasalt-overlay-git`, End opens an in-game menu) reads shader settings as
//! `effect.Name = value`, vectors as `effect.Name[0]`, and finds its shaders through its own
//! `shader_manager.conf`, so for that one Morpheus also keeps a patched copy of the shaders (see `vkpatch.rs`).
//! Not carried over: depth-buffer effects.

use crate::reshade::{self, Api, GameReshade, Library, ReshadeStore};
use crate::settings::{GameToggles, ReshadeMethod, ReshadePlan, Upscaler};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- is vkBasalt installed

pub fn layer_dirs() -> Vec<PathBuf> {
    let mut d: Vec<PathBuf> = Vec::new();
    if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
        d.push(PathBuf::from(x).join("vulkan/implicit_layer.d"));
    }
    if let Some(h) = dirs::home_dir() {
        d.push(h.join(".local/share/vulkan/implicit_layer.d"));
    }
    if let Some(x) = std::env::var_os("XDG_DATA_DIRS") {
        d.extend(std::env::split_paths(&x).map(|p| p.join("vulkan/implicit_layer.d")));
    }
    for p in ["/usr/local/share", "/usr/share"] {
        d.push(PathBuf::from(p).join("vulkan/implicit_layer.d"));
    }
    d.push(PathBuf::from("/etc/vulkan/implicit_layer.d"));
    d
}

fn has_layer_named(dirs: &[PathBuf], prefix: &str) -> bool {
    dirs.iter().any(|d| {
        fs::read_dir(d).into_iter().flatten().flatten().any(|e| {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            n.starts_with(prefix) && n.ends_with(".json")
        })
    })
}

fn has_layer_in(dirs: &[PathBuf]) -> bool {
    has_layer_named(dirs, "vkbasalt")
}

fn has_overlay_layer_in(dirs: &[PathBuf]) -> bool {
    has_layer_named(dirs, "vkbasalt-overlay")
}

/// vkBasalt's Vulkan layer is installed on this system. Remembered for a few seconds, because the
/// launch preview asks on every frame.
pub fn layer_installed() -> bool {
    static C: OnceLock<Mutex<Option<(Instant, bool)>>> = OnceLock::new();
    let mut slot = C.get_or_init(Default::default).lock().unwrap();
    if let Some((at, v)) = *slot {
        if at.elapsed() < Duration::from_secs(5) {
            return v;
        }
    }
    let v = has_layer_in(&layer_dirs());
    *slot = Some((Instant::now(), v));
    v
}

/// The installed layer is the overlay fork (`vkBasalt-overlay.json`), not the classic vkBasalt.
pub fn overlay_installed() -> bool {
    static C: OnceLock<Mutex<Option<(Instant, bool)>>> = OnceLock::new();
    let mut slot = C.get_or_init(Default::default).lock().unwrap();
    if let Some((at, v)) = *slot {
        if at.elapsed() < Duration::from_secs(5) {
            return v;
        }
    }
    let v = has_overlay_layer_in(&layer_dirs());
    *slot = Some((Instant::now(), v));
    v
}

/// The variable classic vkBasalt (and an unmodified overlay manifest) is switched on with.
pub const CLASSIC_ENABLE_VAR: &str = "ENABLE_VKBASALT";

/// The variable the overlay layer's manifest says switches it on (`enable_environment`). Normally the
/// same `ENABLE_VKBASALT` the classic layer uses, but it can be renamed in `vkBasalt-overlay.json`
/// (e.g. `ENABLE_VKBASALT_OVERLAY`) so that a stock vkBasalt bundled elsewhere (Proton builds ship
/// one) stays off. Falls back to `ENABLE_VKBASALT` when the manifest can't be read.
fn enable_var_in(dirs: &[PathBuf]) -> String {
    for d in dirs {
        for e in fs::read_dir(d).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            if !(n.starts_with("vkbasalt-overlay") && n.ends_with(".json")) {
                continue;
            }
            let Ok(text) = fs::read_to_string(e.path()) else { continue };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
            let var = v
                .get("layer")
                .and_then(|l| l.get("enable_environment"))
                .and_then(|m| m.as_object())
                .and_then(|m| m.keys().next())
                .map(|k| k.trim().to_string())
                .filter(|k| !k.is_empty());
            if let Some(k) = var {
                return k;
            }
        }
    }
    CLASSIC_ENABLE_VAR.to_string()
}

/// The environment variable that switches on the layer Morpheus is about to use. Remembered for a few
/// seconds, because the launch preview asks on every frame.
pub fn enable_var(overlay: bool) -> String {
    if !overlay {
        return CLASSIC_ENABLE_VAR.to_string();
    }
    static C: OnceLock<Mutex<Option<(Instant, String)>>> = OnceLock::new();
    let mut slot = C.get_or_init(Default::default).lock().unwrap();
    if let Some((at, v)) = slot.as_ref() {
        if at.elapsed() < Duration::from_secs(5) {
            return v.clone();
        }
    }
    let v = enable_var_in(&layer_dirs());
    *slot = Some((Instant::now(), v.clone()));
    v
}

/// One line about which vkBasalt layer is installed and what switches it on, for the Settings window.
pub fn layer_status() -> String {
    if !layer_installed() {
        return INSTALL_HINT.to_string();
    }
    if overlay_installed() {
        "vkBasalt (overlay fork) is installed. End opens its menu in game.".to_string()
    } else {
        "vkBasalt is installed (no in-game menu).".to_string()
    }
}

pub const INSTALL_HINT: &str =
    "vkBasalt isn't installed (CachyOS / Arch: sudo pacman -S vkbasalt lib32-vkbasalt, or the overlay fork with an in-game menu: download it in Settings → ReShade → ReShade / vkBasalt; they can't be installed together)";

// ---------------------------------------------------------------- optional download of the overlay fork

/// The AUR package of the overlay fork. Morpheus doesn't ship or install it unless asked to.
pub const OVERLAY_PACKAGE: &str = "vkbasalt-overlay-git";

/// The AUR helper that can fetch the fork (`paru` or `yay`, on a pacman system).
pub fn overlay_helper() -> Option<&'static str> {
    crate::launch::find_in_path("pacman")?;
    ["paru", "yay"].into_iter().find(|h| crate::launch::find_in_path(h).is_some())
}

/// Terminals to try, with what each needs before the command to run.
const TERMINALS: &[(&str, &[&str])] = &[
    ("xdg-terminal-exec", &["--"]),
    ("konsole", &["-e"]),
    ("kitty", &["-e"]),
    ("alacritty", &["-e"]),
    ("wezterm", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("xfce4-terminal", &["-x"]),
    ("xterm", &["-e"]),
];

/// The shell script the terminal runs. No `--noconfirm`: pacman has to ask before it replaces
/// classic vkBasalt, and the helper asks for the password.
fn overlay_install_script(helper: &str) -> String {
    format!("{helper} -S --needed {OVERLAY_PACKAGE}; echo; read -r -p 'Press Enter to close…' _")
}

/// Opens a terminal that downloads, builds and installs the fork.
pub fn install_overlay() -> Result<(), String> {
    let helper = overlay_helper().ok_or("An AUR helper (paru or yay) is needed")?;
    let (term, before) = TERMINALS
        .iter()
        .find(|(t, _)| crate::launch::find_in_path(t).is_some())
        .ok_or_else(|| format!("No terminal found. Run: {helper} -S {OVERLAY_PACKAGE}"))?;
    let mut child = std::process::Command::new(term)
        .args(*before)
        .args(["bash", "-c", &overlay_install_script(helper)])
        .spawn()
        .map_err(|e| format!("{term}: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

// ---------------------------------------------------------------- what kind of game is it (cached)

fn api_cache() -> &'static Mutex<HashMap<PathBuf, Option<Api>>> {
    static C: OnceLock<Mutex<HashMap<PathBuf, Option<Api>>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Looking inside a big exe takes a moment, so it is done once per exe and remembered.
fn api_now(exe: &Path) -> Api {
    if let Some(Some(a)) = api_cache().lock().unwrap().get(exe) {
        return *a;
    }
    let a = reshade::guess_api(exe);
    api_cache().lock().unwrap().insert(exe.to_path_buf(), Some(a));
    a
}

/// Same, without waiting: `None` while it is still being looked up in the background.
fn api_peek(exe: &Path) -> Option<Api> {
    {
        let mut c = api_cache().lock().unwrap();
        match c.get(exe) {
            Some(r) => return *r,
            None => {
                c.insert(exe.to_path_buf(), None);
            }
        }
    }
    let exe = exe.to_path_buf();
    let _ = std::thread::Builder::new().name("morpheus-api-guess".into()).spawn(move || {
        let a = reshade::guess_api(&exe);
        api_cache().lock().unwrap().insert(exe, Some(a));
    });
    None
}

// ---------------------------------------------------------------- the decision

/// Should this game's ReShade go through vkBasalt instead of a ReShade DLL?
pub fn decide(method: ReshadeMethod, api: Api, upscaler: Upscaler, lib_ready: bool, goverlay_reshade: bool, layer: bool) -> bool {
    match method {
        ReshadeMethod::Vulkan | ReshadeMethod::Native => true,
        ReshadeMethod::Dll => false,
        ReshadeMethod::Auto => {
            if api == Api::Vulkan {
                return true;
            }
            if goverlay_reshade {
                return false; // GOverlay's ReShade copes with its own upscalers
            }
            // These upscaler payloads use proxy DLL names Morpheus can't see, so a ReShade DLL could collide.
            let clash = matches!(upscaler, Upscaler::DlssEnabler | Upscaler::DlssNr);
            // No ReShade DLL to use at all: vkBasalt still gives the effects.
            (clash || !lib_ready) && layer
        }
    }
}

/// Does this game's ReShade go through the native Linux ReShade layer? Forced by the "Native" method, and the
/// default under Auto for every game (Vulkan, Direct3D under Proton via DXVK / VKD3D-Proton, emulators) as long as
/// the native layer is installed; otherwise Auto keeps the old picks (vkBasalt / ReShade DLL).
pub fn use_native(method: ReshadeMethod, _api: Api, _emulator: bool, native_installed: bool) -> bool {
    match method {
        ReshadeMethod::Native => true,
        ReshadeMethod::Auto => native_installed,
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// About to launch: may take a moment, and writes the vkBasalt config.
    Launch,
    /// Only for showing the launch line: never waits, never writes.
    Preview,
}

fn game_exe(dir: Option<&Path>, cfg: &GameReshade) -> Option<PathBuf> {
    let manual = cfg.exe_dir.trim();
    let base = if manual.is_empty() { dir.map(Path::to_path_buf) } else { Some(crate::library::expand_tilde(manual)) }?;
    reshade::find_game_exe(&base)
}

/// Library key of a game that was added from a ROM folder (`emu.rs`): `local:emu-...`.
pub fn is_emulator_key(key: &str) -> bool {
    key.strip_prefix("local:").is_some_and(|id| id.starts_with(crate::emu::ID_PREFIX))
}

/// Fills `t.rs_plan`: which way this game's ReShade goes and what that needs. Does nothing unless
/// ReShade is on for the game.
pub fn resolve_reshade(key: &str, dir: Option<&Path>, t: &mut GameToggles, mode: Mode, warnings: &mut Vec<String>) {
    t.rs_plan = ReshadePlan::default();
    if !t.reshade {
        return;
    }
    let cfg = ReshadeStore::load().get(key);
    let lib = Library::open();
    let goverlay_rs = crate::goverlay::reshade_via_goverlay();
    let layer = layer_installed();
    let api = match (game_exe(dir, &cfg), mode) {
        (Some(e), Mode::Launch) => api_now(&e),
        (Some(e), Mode::Preview) => api_peek(&e).unwrap_or(Api::Unknown),
        (None, _) => Api::Unknown,
    };
    // An emulator (PCSX2, Dolphin, ...) is a native Linux program: there is no Windows exe to inspect and a
    // ReShade DLL has nothing to load into, so under Auto the effects go through vkBasalt (which works when the
    // emulator renders with Vulkan).
    let emulator = is_emulator_key(key);
    let native_auto = t.reshade_method == ReshadeMethod::Auto && crate::nativers::installed();
    let vulkan = native_auto
        || (emulator && t.reshade_method == ReshadeMethod::Auto)
        || decide(t.reshade_method, api, t.upscaler, lib.is_installed(), goverlay_rs, layer);
    let hook = cfg.resolved_hook(api);
    let mut plan = ReshadePlan { vulkan, hook, ..Default::default() };
    if vulkan && use_native(t.reshade_method, api, emulator, crate::nativers::installed()) {
        plan.native = true;
        plan.native_dir = Some(crate::nativers::game_dir(key));
        if mode == Mode::Launch {
            warnings.extend(crate::nativers::prepare(key, &cfg));
        }
        if !crate::nativers::installed() {
            warnings.push("Native Linux ReShade isn't installed (Settings → ReShade / vkBasalt → Native Linux ReShade → Download and install).".into());
        }
        if emulator {
            warnings.push("Native Linux ReShade only works when the emulator renders with Vulkan, and the emulator must be the native build, not the Flatpak.".into());
        }
    } else if vulkan {
        let overlay = overlay_installed();
        let mut target = conf_target(key, dir, &cfg, overlay);
        plan.vk_overlay = overlay;
        if !layer {
            warnings.push(INSTALL_HINT.into());
        }
        if emulator {
            warnings.push("vkBasalt only works when the emulator's renderer is Vulkan (PCSX2: Settings → Graphics → Renderer).".into());
        }
        if mode == Mode::Launch {
            let mut res = write_config(&lib, &cfg, &target, overlay);
            if let Err(e) = &res {
                let fallback = conf_path(key);
                if target != fallback {
                    warnings.push(format!("vkBasalt config in the game folder: {e}; using {} instead", fallback.display()));
                    target = fallback;
                    res = write_config(&lib, &cfg, &target, overlay);
                }
            }
            match res {
                Ok(notes) => warnings.extend(notes),
                Err(e) => warnings.push(format!("vkBasalt config: {e}")),
            }
        }
        plan.vk_conf = Some(target);
    } else {
        // OptiScaler takes dxgi.dll by default, so ReShade is loaded through it. With another proxy name
        // chosen for OptiScaler the two don't meet and ReShade keeps its own hook DLL.
        // ReShade keeps its own hook DLL; OptiScaler moves to winmm.dll when they would share a name (it never
        // loads ReShade as ReShade64.dll: that doesn't work on Linux).
        if !goverlay_rs {
            if let Some(name) = crate::reshade::opti_proxy_for_dll(t, hook) {
                t.opti.proxy_dll = Some(name.into());
                warnings.push(format!("ReShade hooks {}.dll, so OptiScaler's proxy DLL was moved to {name} for this launch.", hook.dll()));
            }
        }
        plan.loader = false;
    }
    t.rs_plan = plan;
}

/// One line for the details panel: how ReShade will be applied, and why.
pub fn describe(t: &GameToggles, api: Option<Api>) -> String {
    if !t.reshade {
        return String::new();
    }
    let why = match (t.reshade_method, api) {
        (ReshadeMethod::Auto, _) if t.rs_plan.native => " (default)",
        (ReshadeMethod::Auto, Some(Api::Vulkan)) => " (Vulkan game)",
        (ReshadeMethod::Auto, None) => " (checking the game…)",
        (ReshadeMethod::Auto, _) => "",
        _ => " (chosen)",
    };
    if t.rs_plan.native {
        format!("ReShade → native Linux ReShade{why} · Home opens it{}", if crate::nativers::installed() { "" } else { " · NOT INSTALLED" })
    } else if t.rs_plan.vulkan {
        let name = if t.rs_plan.vk_overlay { "vkBasalt overlay" } else { "vkBasalt" };
        let menu = if t.rs_plan.vk_overlay { " · End opens the in-game menu" } else { "" };
        format!("ReShade → {name}{why}{menu}{}", if layer_installed() { "" } else { " · NOT INSTALLED" })
    } else if t.rs_plan.loader {
        format!("ReShade → loaded by OptiScaler as {}{why}", "ReShade64.dll")
    } else if crate::goverlay::reshade_via_goverlay() && t.upscaler.needs_bgmod() {
        format!("ReShade → GOverlay{why}")
    } else {
        format!("ReShade → {}.dll{why}", t.rs_plan.hook.dll())
    }
}

/// The exe check for the details panel, without waiting.
pub fn peek_api(dir: Option<&Path>, key: &str) -> Option<Api> {
    let cfg = ReshadeStore::load().get(key);
    game_exe(dir, &cfg).and_then(|e| api_peek(&e))
}

// ---------------------------------------------------------------- the config

pub fn conf_path(key: &str) -> PathBuf {
    let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/vkbasalt").join(format!("{safe}.conf"))
}

#[derive(Debug, Default, PartialEq)]
struct Preset {
    techniques: Vec<String>,
    sorting: Vec<String>,
    /// (section, key, value) for every `key=value` line.
    values: Vec<(String, String, String)>,
}

fn parse_preset(text: &str) -> Preset {
    let mut p = Preset::default();
    let mut sec = String::new();
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') && t.ends_with(']') {
            sec = t[1..t.len() - 1].trim().to_string();
        } else if let Some((k, v)) = t.split_once('=') {
            let (k, v) = (k.trim(), v.trim());
            let list = |v: &str| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>();
            if k.eq_ignore_ascii_case("Techniques") {
                p.techniques = list(v);
            } else if k.eq_ignore_ascii_case("TechniqueSorting") {
                p.sorting = list(v);
            } else {
                p.values.push((sec.clone(), k.to_string(), v.to_string()));
            }
        }
    }
    p
}

/// Settings of vkBasalt itself; a shader setting with one of these names must not overwrite them.
const RESERVED: [&str; 18] = [
    "effects", "reshadetexturepath", "reshadeincludepath", "depthcapture", "togglekey", "enableonlaunch", "cassharpness", "dlssharpness", "dlsdenoise",
    "fxaaqualitysubpix", "fxaaqualityedgethreshold", "fxaaqualityedgethresholdmin", "smaaedgedetection", "smaathreshold", "smaamaxsearchsteps",
    "smaamaxsearchstepsdiag", "smaacornerrounding", "lutfile",
];

fn effect_name(file: &str, taken: &[(String, PathBuf)]) -> String {
    let stem = file.rsplit_once('.').map(|(s, _)| s).unwrap_or(file);
    let base: String = format!("morpheus_{}", stem.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>());
    let mut name = base.clone();
    let mut n = 2;
    while taken.iter().any(|(t, _)| *t == name) {
        name = format!("{base}_{n}");
        n += 1;
    }
    name
}

/// Finds a shader file by name anywhere under the library's `Shaders` folder.
fn find_shader(root: &Path, name: &str) -> Option<PathBuf> {
    fn walk(dir: &Path, name: &str, depth: u32) -> Option<PathBuf> {
        let mut subs = Vec::new();
        for e in fs::read_dir(dir).ok()?.flatten() {
            let p = e.path();
            if p.is_dir() {
                subs.push(p);
            } else if e.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
                return Some(p);
            }
        }
        if depth == 0 {
            return None;
        }
        subs.into_iter().find_map(|d| walk(&d, name, depth - 1))
    }
    walk(root, name, 4)
}

/// First line of every config Morpheus writes. A file that starts with it is rebuilt from the ReShade
/// preset at each launch; without it the file is yours and is never rewritten.
pub const MARKER: &str = "# morpheus-generated";
const MARKER_LINE: &str = "# morpheus-generated: rebuilt from the game's ReShade preset at every launch. Delete this line (or copy your own config over the file) and Morpheus leaves it alone.\n";

/// Morpheus wrote this text (the old location's header counts too).
pub fn is_generated(text: &str) -> bool {
    text.starts_with(MARKER) || text.starts_with("# Written by Morpheus")
}

pub const OVERLAY_CONF: &str = "vkBasalt-overlay.conf";
pub const CLASSIC_CONF: &str = "vkBasalt.conf";

/// Is `dir` an existing folder this user can write to?
fn writable_dir(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    if !dir.is_dir() {
        return false;
    }
    match std::ffi::CString::new(dir.as_os_str().as_bytes()) {
        Ok(c) => unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 },
        Err(_) => false,
    }
}

/// Where this game's config goes: in the game folder when it can be written (like ReShade's own
/// `ReShade.ini`), else Morpheus's own folder.
pub fn conf_target(key: &str, dir: Option<&Path>, cfg: &GameReshade, overlay: bool) -> PathBuf {
    let file = if overlay { OVERLAY_CONF } else { CLASSIC_CONF };
    let manual = cfg.exe_dir.trim();
    let base = dir.map(Path::to_path_buf).or_else(|| (!manual.is_empty()).then(|| crate::library::expand_tilde(manual)));
    match base {
        Some(b) if writable_dir(&b) => b.join(file),
        _ => conf_path(key),
    }
}

/// The file exists and is not one Morpheus wrote: Morpheus won't touch it.
pub fn conf_is_own(path: &Path) -> bool {
    fs::read_to_string(path).map(|t| !is_generated(&t)).unwrap_or(false)
}

/// Puts the game's own config aside (`.bak`), so the next launch builds a fresh one from the preset.
pub fn reset_conf(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Ok(());
    }
    let bak = PathBuf::from(format!("{}.bak", path.display()));
    fs::rename(path, bak).map_err(|e| e.to_string())
}

/// Configs saved from the overlay's own menu (`~/.config/vkBasalt-overlay/configs/*.conf`).
pub fn overlay_configs() -> Vec<(String, PathBuf)> {
    let dir = crate::vkpatch::overlay_dir().join("configs");
    let mut v: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().into_string().ok()?;
            let stem = n.strip_suffix(".conf")?.to_string();
            e.path().is_file().then(|| (stem, e.path()))
        })
        .collect();
    v.sort_by_key(|(n, _)| n.to_ascii_lowercase());
    v
}

/// Copies a config saved in the overlay into the game's config; from then on it is the game's own.
pub fn use_overlay_config(src: &Path, name: &str, target: &Path) -> Result<(), String> {
    let text = fs::read_to_string(src).map_err(|e| e.to_string())?;
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let out = format!("# Copied by Morpheus from the overlay config \"{name}\". This file is yours: Morpheus doesn't rewrite it.\n{text}");
    fs::write(target, out).map_err(|e| e.to_string())
}

const BUILTIN_EFFECTS: [&str; 6] = ["cas", "dls", "fxaa", "smaa", "lut", "deband"];

/// Effect name inside the overlay: the shader's file name, kept recognisable. A name the overlay's
/// built-in effects use gets a prefix so the two can't be mixed up.
fn overlay_effect_name(file: &str, taken: &[(String, PathBuf)]) -> String {
    let stem = file.rsplit_once('.').map(|(s, _)| s).unwrap_or(file);
    let mut base: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if base.is_empty() || BUILTIN_EFFECTS.contains(&base.to_ascii_lowercase().as_str()) {
        base = format!("morpheus_{base}");
    }
    let mut name = base.clone();
    let mut n = 2;
    while taken.iter().any(|(t, _)| *t == name) {
        name = format!("{base}_{n}");
        n += 1;
    }
    name
}

fn is_number(v: &str) -> bool {
    v.parse::<f64>().is_ok()
}

/// The overlay's lines for one shader's settings: `effect.Name = v`, vectors as `effect.Name[i] = v`.
fn overlay_params(effect: &str, values: &[&(String, String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (_, k, v) in values {
        if k.is_empty() || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        if is_number(v) {
            out.push(format!("{effect}.{k} = {v}"));
        } else {
            let parts: Vec<&str> = v.split(',').map(str::trim).collect();
            if parts.len() >= 2 && parts.len() <= 4 && parts.iter().all(|p| is_number(p)) {
                for (i, p) in parts.iter().enumerate() {
                    out.push(format!("{effect}.{k}[{i}] = {p}"));
                }
            }
        }
    }
    out
}

/// `NAME=VALUE` pairs of the preset's global PreprocessorDefinitions.
fn preset_defines(p: &Preset) -> Vec<(String, String)> {
    let Some((_, _, raw)) = p.values.iter().find(|(s, k, _)| s.is_empty() && k.eq_ignore_ascii_case("PreprocessorDefinitions")) else {
        return Vec::new();
    };
    raw.split(',')
        .filter_map(|d| d.split_once('='))
        .map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))
        .filter(|(n, v)| !n.is_empty() && !v.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .collect()
}

/// The vkBasalt config for a game, and notes about what couldn't be carried over.
/// `overlay` writes for the overlay fork (settings prefixed with the effect name); otherwise for the
/// classic vkBasalt (one flat list of plain numeric settings).
fn build_config(preset: Option<&str>, shaders: &Path, textures: &Path, find: &dyn Fn(&str) -> Option<PathBuf>, overlay: bool) -> (String, Vec<String>) {
    let mut notes: Vec<String> = Vec::new();
    let mut effects: Vec<(String, PathBuf)> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    let mut uniforms: Vec<(String, String)> = Vec::new();
    let mut extra: Vec<String> = Vec::new(); // overlay: settings and macro definitions

    if let Some(text) = preset {
        let p = parse_preset(text);
        // ReShade runs the enabled techniques in `TechniqueSorting` order.
        let order: Vec<&String> = if p.sorting.is_empty() {
            p.techniques.iter().collect()
        } else {
            p.sorting.iter().filter(|t| p.techniques.contains(t)).collect()
        };
        for tech in order {
            let Some((_, file)) = tech.rsplit_once('@') else { continue };
            if files.iter().any(|f| f.eq_ignore_ascii_case(file)) {
                continue;
            }
            match find(file) {
                Some(path) => {
                    let name = if overlay { overlay_effect_name(file, &effects) } else { effect_name(file, &effects) };
                    effects.push((name, path));
                    files.push(file.to_string());
                }
                None => notes.push(format!("vkBasalt: shader {file} isn't in the ReShade library")),
            }
        }
        if overlay {
            let defs = preset_defines(&p);
            for ((name, path), file) in effects.iter().zip(&files) {
                let mine: Vec<&(String, String, String)> = p.values.iter().filter(|(s, _, _)| s.eq_ignore_ascii_case(file)).collect();
                extra.extend(overlay_params(name, &mine));
                if !defs.is_empty() {
                    let src = fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
                    for (n, v) in &defs {
                        if src.contains(n.as_str()) {
                            extra.push(format!("{name}@{n} = {v}"));
                        }
                    }
                }
            }
        } else {
            // Plain numeric settings of those shaders. A name used by two shaders is left alone: vkBasalt
            // has one flat list, so it couldn't tell them apart.
            let mut seen: HashMap<String, usize> = HashMap::new();
            let mine: Vec<&(String, String, String)> = p.values.iter().filter(|(s, _, _)| files.iter().any(|f| f.eq_ignore_ascii_case(s))).collect();
            for (_, k, _) in &mine {
                *seen.entry(k.to_ascii_lowercase()).or_default() += 1;
            }
            for (_, k, v) in mine {
                let lk = k.to_ascii_lowercase();
                let ok_name = k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                if ok_name && !RESERVED.contains(&lk.as_str()) && seen[&lk] == 1 && v.parse::<f64>().is_ok() {
                    uniforms.push((k.clone(), v.clone()));
                }
            }
        }
    }

    let mut out = String::from(MARKER_LINE);
    if effects.is_empty() {
        notes.push(if preset.is_some() {
            "vkBasalt: the preset has no usable effects, using sharpening only".into()
        } else {
            "vkBasalt: no ReShade preset chosen (Settings → ReShade), using sharpening only".into()
        });
        out.push_str("effects = cas\ncasSharpness = 0.4\n");
    } else {
        out.push_str(&format!("effects = {}\n", effects.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(":")));
    }
    out.push_str(&format!("reshadeTexturePath = \"{}\"\n", textures.display()));
    out.push_str(&format!("reshadeIncludePath = \"{}\"\n", shaders.display()));
    out.push_str("depthCapture = off\ntoggleKey = Home\nenableOnLaunch = True\n");
    for (name, path) in &effects {
        out.push_str(&format!("{name} = \"{}\"\n", path.display()));
    }
    for (k, v) in &uniforms {
        out.push_str(&format!("{k} = {v}\n"));
    }
    for l in &extra {
        out.push_str(l);
        out.push('\n');
    }
    (out, notes)
}

/// Writes the game's vkBasalt config to `target`. A config that isn't Morpheus's (copied over it, or
/// edited with the marker line removed) is left exactly as it is. Returns notes worth showing.
pub fn write_config(lib: &Library, cfg: &GameReshade, target: &Path, overlay: bool) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    // Like ReShade's presets: the preset picked for the game (or the global one) is what the config is built from
    // at every launch. A config that is the player's own (a saved overlay config, or one edited by hand) stays until
    // a preset is picked again, which puts it aside.
    if conf_is_own(target) {
        return Ok(notes);
    }
    let merged = lib.merged_dir();
    let (shaders, textures) = if overlay {
        match crate::vkpatch::ensure_tree(&lib.root) {
            Ok(t) => {
                if let Err(e) = crate::vkpatch::ensure_registered(&crate::vkpatch::overlay_dir(), &t.root) {
                    notes.push(format!("vkBasalt overlay: couldn't add Morpheus's shaders to shader_manager.conf: {e}"));
                }
                (t.shaders, t.textures)
            }
            Err(e) => {
                notes.push(format!("vkBasalt overlay: {e}"));
                (merged.join("Shaders"), merged.join("Textures"))
            }
        }
    } else {
        (merged.join("Shaders"), merged.join("Textures"))
    };
    // a game with no pick of its own takes vkBasalt's global preset, when one is set
    // (a picked preset that has since been removed falls back the same way)
    let own_pick = (!cfg.vk_preset.is_empty() && lib.vk_presets().contains(&cfg.vk_preset)).then(|| cfg.vk_preset.clone());
    let vk = own_pick.or_else(|| cfg.preset.is_empty().then(|| lib.vk_global_preset()).flatten());
    let preset = match &vk {
        Some(n) => fs::read_to_string(lib.vk_presets_dir().join(n)).ok(),
        None => lib.effective_preset(cfg).and_then(|n| fs::read_to_string(lib.presets_dir().join(n)).ok()),
    };
    let (text, mut more) = match (&vk, &preset) {
        // a .conf is already a vkBasalt config: used as it is, marked so a later choice can replace it
        (Some(n), Some(conf)) if n.to_ascii_lowercase().ends_with(".conf") => (format!("{MARKER_LINE}{conf}"), Vec::new()),
        _ => build_config(preset.as_deref(), &shaders, &textures, &|n| find_shader(&shaders, n), overlay),
    };
    notes.append(&mut more);
    if !shaders.is_dir() && !notes.iter().any(|n| n.contains("no ReShade shaders")) {
        notes.push("vkBasalt: no ReShade shaders downloaded yet (Settings → ReShade)".into());
    }
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    if fs::read_to_string(target).ok().as_deref() != Some(text.as_str()) {
        let tmp = target.with_extension("conf.tmp");
        fs::write(&tmp, &text).map_err(|e| e.to_string())?;
        fs::rename(&tmp, target).map_err(|e| e.to_string())?;
    }
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reshade::Hook;

    #[test]
    fn auto_uses_native_reshade_for_vulkan_games_when_installed() {
        use ReshadeMethod::*;
        assert!(use_native(Auto, Api::Vulkan, false, true));
        assert!(!use_native(Auto, Api::Vulkan, false, false)); // not installed: vkBasalt
        assert!(use_native(Auto, Api::Unknown, false, true)); // default for every game
        assert!(use_native(Auto, Api::Hook(Hook::Dxgi), false, true)); // Direct3D under Proton too
        assert!(use_native(Auto, Api::Vulkan, true, true)); // and emulators
        assert!(use_native(Native, Api::Unknown, true, false));
        assert!(!use_native(Vulkan, Api::Vulkan, false, true));
        assert!(!use_native(Dll, Api::Vulkan, false, true));
    }

    #[test]
    fn emulator_games_are_recognised_by_their_key() {
        assert!(is_emulator_key("local:emu-3f9a"));
        assert!(!is_emulator_key("local:12"));
        assert!(!is_emulator_key("steam:620"));
    }

    #[test]
    fn auto_picks_vkbasalt_for_vulkan_games_and_dll_for_the_rest() {
        use ReshadeMethod::*;
        let d = |m, api, up, lib, gov, layer| decide(m, api, up, lib, gov, layer);
        // Vulkan-native: even though GOverlay's ReShade is installed, a DLL can't work
        assert!(d(Auto, Api::Vulkan, Upscaler::Off, true, true, true));
        assert!(d(Auto, Api::Vulkan, Upscaler::HelixSr, true, false, false)); // layer missing: still vulkan, warns
        // Direct3D game: the DLL
        assert!(!d(Auto, Api::Hook(Hook::Dxgi), Upscaler::Off, true, false, true));
        assert!(!d(Auto, Api::Hook(Hook::Dxgi), Upscaler::Optiscaler, true, false, true));
        assert!(!d(Auto, Api::Unknown, Upscaler::Off, true, false, true));
        // upscalers with unknown DLL names go through the layer when it exists
        assert!(d(Auto, Api::Hook(Hook::Dxgi), Upscaler::DlssEnabler, true, false, true));
        assert!(!d(Auto, Api::Hook(Hook::Dxgi), Upscaler::DlssEnabler, true, false, false));
        assert!(!d(Auto, Api::Hook(Hook::Dxgi), Upscaler::DlssEnabler, true, true, true)); // GOverlay handles it
        // no ReShade DLL downloaded: vkBasalt if present
        assert!(d(Auto, Api::Hook(Hook::Dxgi), Upscaler::Off, false, false, true));
        assert!(!d(Auto, Api::Hook(Hook::Dxgi), Upscaler::Off, false, false, false));
        assert!(!d(Auto, Api::Hook(Hook::Dxgi), Upscaler::Off, false, true, true));
        // manual choice always wins
        assert!(d(Vulkan, Api::Hook(Hook::Dxgi), Upscaler::Off, true, false, false));
        assert!(!d(Dll, Api::Vulkan, Upscaler::Off, true, false, true));
    }

    #[test]
    fn preset_becomes_an_effect_chain_with_numeric_settings() {
        let preset = "PreprocessorDefinitions=\nTechniques=SMAA@SMAA.fx,LiftGammaGain@LiftGammaGain.fx\nTechniqueSorting=LiftGammaGain@LiftGammaGain.fx,SMAA@SMAA.fx,Off@Off.fx\n\n[SMAA.fx]\nEdgeThreshold=0.100000\nUseFoo=1\nStrength=0.5\n\n[LiftGammaGain.fx]\nStrength=0.9\nGamma=1.0,1.0,1.0\nName=hello\nGain=1.200000\n";
        let find = |n: &str| Some(PathBuf::from("/lib/Shaders").join(n));
        let (c, notes) = build_config(Some(preset), Path::new("/lib/Shaders"), Path::new("/lib/Textures"), &find, false);
        assert!(notes.is_empty(), "{notes:?}");
        // order follows TechniqueSorting, disabled techniques are skipped
        assert!(c.contains("effects = morpheus_LiftGammaGain:morpheus_SMAA\n"));
        assert!(c.contains("morpheus_SMAA = \"/lib/Shaders/SMAA.fx\"\n"));
        assert!(c.contains("reshadeTexturePath = \"/lib/Textures\"\n"));
        assert!(c.contains("reshadeIncludePath = \"/lib/Shaders\"\n"));
        // plain numbers carried over...
        assert!(c.contains("EdgeThreshold = 0.100000\n"));
        assert!(c.contains("Gain = 1.200000\n"));
        assert!(c.contains("UseFoo = 1\n"));
        // ...but not: a name used by two shaders, vectors, text
        assert!(!c.contains("Strength = "));
        assert!(!c.contains("Gamma = "));
        assert!(!c.contains("hello"));
        assert!(c.contains("toggleKey = Home") && c.contains("enableOnLaunch = True"));
    }

    #[test]
    fn missing_shaders_and_missing_preset_fall_back_to_sharpening() {
        let none = |_: &str| None;
        let (c, notes) = build_config(Some("Techniques=A@a.fx"), Path::new("/s"), Path::new("/t"), &none, false);
        assert!(c.contains("effects = cas\n") && c.contains("casSharpness"));
        assert!(notes.iter().any(|n| n.contains("a.fx")));
        let (c, notes) = build_config(None, Path::new("/s"), Path::new("/t"), &none, false);
        assert!(c.contains("effects = cas\n"));
        assert!(notes.iter().any(|n| n.contains("no ReShade preset")));
    }

    #[test]
    fn effect_names_are_unique_and_safe() {
        let taken = vec![("morpheus_a_b".to_string(), PathBuf::new())];
        assert_eq!(effect_name("a b.fx", &taken), "morpheus_a_b_2");
        assert_eq!(effect_name("Clarity.fx", &[]), "morpheus_Clarity");
    }

    #[test]
    fn shaders_are_found_in_subfolders_ignoring_case() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir_all(t.path().join("Shaders/Sub")).unwrap();
        fs::write(t.path().join("Shaders/Sub/Vibrance.fx"), "x").unwrap();
        assert_eq!(find_shader(&t.path().join("Shaders"), "vibrance.FX"), Some(t.path().join("Shaders/Sub/Vibrance.fx")));
        assert_eq!(find_shader(&t.path().join("Shaders"), "nope.fx"), None);
    }

    #[test]
    fn the_layer_manifest_is_recognised() {
        let t = tempfile::tempdir().unwrap();
        assert!(!has_layer_in(&[t.path().to_path_buf()]));
        fs::write(t.path().join("VkLayer_other.json"), "{}").unwrap();
        assert!(!has_layer_in(&[t.path().to_path_buf()]));
        fs::write(t.path().join("vkBasalt.json"), "{}").unwrap();
        assert!(has_layer_in(&[t.path().to_path_buf()]));
    }

    #[test]
    fn describe_names_the_route() {
        let mut t = GameToggles { reshade: true, ..Default::default() };
        t.rs_plan.vulkan = true;
        assert!(describe(&t, Some(Api::Vulkan)).starts_with("ReShade → vkBasalt (Vulkan game)"));
        t.rs_plan = ReshadePlan { hook: Hook::D3d9, ..Default::default() };
        assert_eq!(describe(&t, Some(Api::Hook(Hook::D3d9))), "ReShade → d3d9.dll");
        t.rs_plan.loader = true;
        assert!(describe(&t, None).contains("OptiScaler"));
        t.reshade = false;
        assert_eq!(describe(&t, None), "");
    }
    const PRESET: &str = "PreprocessorDefinitions=RESHADE_DEPTH_LINEARIZATION_FAR_PLANE=1000,UNUSED_MACRO=3\nTechniques=SMAA@SMAA.fx,LiftGammaGain@LiftGammaGain.fx,Deband@Deband.fx\nTechniqueSorting=LiftGammaGain@LiftGammaGain.fx,SMAA@SMAA.fx,Deband@Deband.fx\n\n[SMAA.fx]\nEdgeThreshold=0.100000\nStrength=0.5\n\n[LiftGammaGain.fx]\nStrength=0.9\nGamma=1.0,1.0,1.0\nName=hello\nGain=1.200000\n";

    #[test]
    fn overlay_config_prefixes_settings_with_the_effect_name() {
        let t = tempfile::tempdir().unwrap();
        for f in ["SMAA.fx", "LiftGammaGain.fx", "Deband.fx"] {
            let body = if f == "LiftGammaGain.fx" { "uniform float Gain; // RESHADE_DEPTH_LINEARIZATION_FAR_PLANE" } else { "x" };
            fs::write(t.path().join(f), body).unwrap();
        }
        let dir = t.path().to_path_buf();
        let find = move |n: &str| Some(dir.join(n));
        let (c, notes) = build_config(Some(PRESET), t.path(), Path::new("/lib/Textures"), &find, true);
        assert!(notes.is_empty(), "{notes:?}");
        assert!(c.starts_with(MARKER));
        // built-in names are not reused: Deband gets a prefix, order follows TechniqueSorting
        assert!(c.contains("effects = LiftGammaGain:morpheus_SMAA:morpheus_Deband\n"), "{c}");
        assert!(c.contains(&format!("morpheus_SMAA = \"{}\"\n", t.path().join("SMAA.fx").display())));
        // the same setting name in two shaders is fine now, and vectors become indexed lines
        assert!(c.contains("morpheus_SMAA.Strength = 0.5\n") && c.contains("LiftGammaGain.Strength = 0.9\n"));
        assert!(c.contains("LiftGammaGain.Gamma[0] = 1.0\n") && c.contains("LiftGammaGain.Gamma[2] = 1.0\n"));
        assert!(c.contains("LiftGammaGain.Gain = 1.200000\n"));
        assert!(!c.contains("hello"));
        // no flat names, those would be ignored by the overlay
        assert!(!c.lines().any(|l| l.starts_with("Gain =") || l.starts_with("Strength =")));
        // a macro is passed on only to the shader whose source mentions it
        assert!(c.contains("LiftGammaGain@RESHADE_DEPTH_LINEARIZATION_FAR_PLANE = 1000\n"));
        assert!(!c.contains("UNUSED_MACRO"));
        assert!(!c.contains("morpheus_SMAA@RESHADE"));
    }

    #[test]
    fn effect_names_for_the_overlay_are_plain_unique_and_safe() {
        assert_eq!(overlay_effect_name("Clarity.fx", &[]), "Clarity");
        assert_eq!(overlay_effect_name("CAS.fx", &[]), "morpheus_CAS");
        assert_eq!(overlay_effect_name("a b.fx", &[]), "a_b");
        let taken = vec![("Clarity".to_string(), PathBuf::new())];
        assert_eq!(overlay_effect_name("Clarity.fx", &taken), "Clarity_2");
    }

    #[test]
    fn overlay_layer_is_told_apart_from_classic() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("vkBasalt.json"), "{}").unwrap();
        assert!(has_layer_in(&[t.path().to_path_buf()]));
        assert!(!has_overlay_layer_in(&[t.path().to_path_buf()]));
        fs::write(t.path().join("vkBasalt-overlay.json"), "{}").unwrap();
        assert!(has_overlay_layer_in(&[t.path().to_path_buf()]));
    }

    #[test]
    fn overlay_enable_variable_comes_from_its_manifest() {
        let t = tempfile::tempdir().unwrap();
        let dirs = [t.path().to_path_buf()];
        // no manifest, or one we can't understand: the classic variable
        assert_eq!(enable_var_in(&dirs), "ENABLE_VKBASALT");
        fs::write(t.path().join("vkBasalt-overlay.json"), "{}").unwrap();
        assert_eq!(enable_var_in(&dirs), "ENABLE_VKBASALT");
        fs::write(t.path().join("vkBasalt-overlay.json"), "not json").unwrap();
        assert_eq!(enable_var_in(&dirs), "ENABLE_VKBASALT");
        // unmodified overlay manifest
        fs::write(t.path().join("vkBasalt-overlay.json"), r#"{"layer":{"enable_environment":{"ENABLE_VKBASALT":"1"}}}"#).unwrap();
        assert_eq!(enable_var_in(&dirs), "ENABLE_VKBASALT");
        // renamed so a bundled stock vkBasalt stays off
        fs::write(t.path().join("vkBasalt-overlay.json"), r#"{"layer":{"enable_environment":{"ENABLE_VKBASALT_OVERLAY":"1"}}}"#).unwrap();
        assert_eq!(enable_var_in(&dirs), "ENABLE_VKBASALT_OVERLAY");
        // the classic layer's manifest is never read for this
        let c = tempfile::tempdir().unwrap();
        fs::write(c.path().join("vkBasalt.json"), r#"{"layer":{"enable_environment":{"SOMETHING_ELSE":"1"}}}"#).unwrap();
        assert_eq!(enable_var_in(&[c.path().to_path_buf()]), "ENABLE_VKBASALT");
        assert_eq!(enable_var(false), "ENABLE_VKBASALT");
    }

    #[test]
    fn the_vkbasalt_global_preset_drives_games_without_their_own_pick() {
        let t = tempfile::tempdir().unwrap();
        let lib = Library { root: t.path().join("lib") };
        let src = t.path().join("mine.conf");
        fs::write(&src, "effects = cas\ncasSharpness = 0.9\n").unwrap();
        lib.import_vk_presets(&src).unwrap();
        lib.set_vk_global_preset(Some("mine.conf")).unwrap();
        let target = t.path().join("vkBasalt.conf");
        write_config(&lib, &GameReshade::default(), &target, false).unwrap();
        let text = fs::read_to_string(&target).unwrap();
        assert!(is_generated(&text) && text.contains("casSharpness = 0.9"), "{text}");
    }

    #[test]
    fn config_goes_in_the_game_folder_when_it_can() {
        let t = tempfile::tempdir().unwrap();
        let cfg = GameReshade::default();
        let p = conf_target("k1", Some(t.path()), &cfg, true);
        assert_eq!(p, t.path().join("vkBasalt-overlay.conf"));
        assert_eq!(conf_target("k1", Some(t.path()), &cfg, false), t.path().join("vkBasalt.conf"));
        // no folder, or one that isn't there: Morpheus's own folder
        assert_eq!(conf_target("k1", None, &cfg, true), conf_path("k1"));
        assert_eq!(conf_target("k1", Some(&t.path().join("nope")), &cfg, true), conf_path("k1"));
        // a manual exe folder is used when there is no game folder
        let manual = GameReshade { exe_dir: t.path().to_string_lossy().into_owned(), ..Default::default() };
        assert_eq!(conf_target("k1", None, &manual, true), t.path().join("vkBasalt-overlay.conf"));
    }

    #[test]
    fn a_config_you_made_is_never_rewritten() {
        let t = tempfile::tempdir().unwrap();
        let lib = Library { root: t.path().join("lib") };
        let target = t.path().join("game/vkBasalt-overlay.conf");
        let cfg = GameReshade::default();
        // first launch: Morpheus writes its own (no shaders yet -> sharpening only, with a note)
        let notes = write_config(&lib, &cfg, &target, false).unwrap();
        assert!(!notes.is_empty());
        let first = fs::read_to_string(&target).unwrap();
        assert!(first.starts_with(MARKER) && first.contains("effects = cas"));
        assert!(!conf_is_own(&target));
        // the same text again changes nothing
        write_config(&lib, &cfg, &target, false).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), first);
        // copying an overlay config over it makes it the game's own
        let saved = t.path().join("mine.conf");
        fs::write(&saved, "effects = cas\ncasSharpness = 0.9\n").unwrap();
        use_overlay_config(&saved, "mine", &target).unwrap();
        assert!(conf_is_own(&target));
        let own = fs::read_to_string(&target).unwrap();
        assert!(own.contains("casSharpness = 0.9"));
        assert!(write_config(&lib, &cfg, &target, false).unwrap().is_empty());
        assert_eq!(fs::read_to_string(&target).unwrap(), own);
        // "rebuild" puts it aside and the next launch writes a fresh one
        use_overlay_config(&saved, "mine", &target).unwrap();
        reset_conf(&target).unwrap();
        assert!(!target.exists() && target.with_extension("conf.bak").exists());
        write_config(&lib, &cfg, &target, false).unwrap();
        assert!(fs::read_to_string(&target).unwrap().starts_with(MARKER));
    }

    #[test]
    fn older_morpheus_files_count_as_morpheus() {
        assert!(is_generated("# Written by Morpheus for this game: it is rebuilt\neffects = cas\n"));
        assert!(!is_generated("effects = cas\n"));
    }

    #[test]
    fn overlay_launch_builds_the_patched_tree_and_registers_it() {
        let t = tempfile::tempdir().unwrap();
        let lib = Library { root: t.path().join("lib") };
        let sh = lib.root.join("merged/Shaders/Pack");
        fs::create_dir_all(&sh).unwrap();
        fs::create_dir_all(lib.root.join("merged/Textures")).unwrap();
        fs::write(sh.join("Clarity.fx"), "#include \"\\Pack\\h.fxh\"\n").unwrap();
        fs::create_dir_all(lib.presets_dir()).unwrap();
        fs::write(lib.presets_dir().join("p.ini"), "Techniques=Clarity@Clarity.fx\n\n[Clarity.fx]\nRadius=3\n").unwrap();
        let cfg = GameReshade { preset: "p.ini".into(), ..Default::default() };
        let target = t.path().join("game/vkBasalt-overlay.conf");
        // XDG_CONFIG_HOME is process-wide, so this is the only test that sets it
        let xdg = t.path().join("xdg");
        unsafe { std::env::set_var("XDG_CONFIG_HOME", &xdg) };
        let notes = write_config(&lib, &cfg, &target, true).unwrap();
        unsafe { std::env::remove_var("XDG_CONFIG_HOME") };
        assert!(notes.is_empty(), "{notes:?}");
        let c = fs::read_to_string(&target).unwrap();
        let patched = lib.root.join("vkbasalt-overlay/Shaders/Pack/Clarity.fx");
        assert!(c.contains("effects = Clarity\n") && c.contains(&format!("Clarity = \"{}\"\n", patched.display())), "{c}");
        assert!(c.contains("Clarity.Radius = 3\n"));
        assert_eq!(fs::read_to_string(&patched).unwrap(), "#include \"Pack/h.fxh\"\n");
        let reg = fs::read_to_string(xdg.join("vkBasalt-overlay/shader_manager.conf")).unwrap();
        assert!(reg.contains(&format!("shaderPath = {}\n", lib.root.join("vkbasalt-overlay/Shaders").display())));
    }
}
