//! ReShade for native Linux Vulkan, from the TheForgotten69/reshade releases: ReShade itself (overlay, `.fx`
//! effects, presets, depth) as an opt-in Vulkan layer, switched on per game with `RESHADE_ENABLE=1`.
//! It works for native Vulkan games, emulators and Direct3D games under Proton (through DXVK / VKD3D-Proton),
//! with no ReShade DLL. It is a beta: Settings → ReShade → "Native Linux ReShade".
//!
//! Morpheus downloads the newest release archive, keeps it in `~/.local/share/morpheus/reshade-native/<tag>/`
//! and runs its own `install.sh` (no optional add-ons) and `uninstall.sh`. The port keeps its own shaders,
//! configurations and logs in `~/.local/share/reshade/`; at launch Morpheus points it at its own shader library
//! and presets (`prepare`), so it behaves like the main ReShade.

use eframe::egui;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

const REPO: &str = "TheForgotten69/reshade";
const STALL: Duration = Duration::from_secs(180);

fn base() -> PathBuf {
    dirs::data_dir().unwrap_or_default().join("morpheus/reshade-native")
}

/// The Vulkan layer manifest the installer writes (any implicit layer file named after ReShade).
pub fn installed() -> bool {
    crate::vulkan::layer_dirs().iter().any(|d| {
        std::fs::read_dir(d).into_iter().flatten().flatten().any(|e| {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            n.contains("reshade") && n.ends_with(".json")
        })
    })
}

/// The release Morpheus installed (its tag), if it did.
pub fn version() -> Option<String> {
    std::fs::read_to_string(base().join("version.txt")).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

/// The newest tag in the releases feed (pre-releases included; the feed lists the newest first).
fn newest_tag(atom: &str) -> Option<String> {
    let at = atom.find(":Repository/")?;
    let id = atom[at..].split('<').next()?;
    let tag = id.rsplit('/').next()?.trim();
    (!tag.is_empty()).then(|| tag.to_string())
}

/// The x86-64 archive among a release's asset links.
fn archive_url(html: &str) -> Option<String> {
    html.split('"')
        .find(|s| s.contains("/releases/download/") && s.ends_with(".tar.xz") && s.contains("x86_64"))
        .map(|p| if p.starts_with("http") { p.to_string() } else { format!("https://github.com{p}") })
}

fn curl_text(url: &str) -> Result<String, String> {
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "30", "-A", "Mozilla/5.0 (Morpheus)", url])
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("could not reach {url}"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn find_script(dir: &Path, name: &str, depth: u32) -> Option<PathBuf> {
    let p = dir.join(name);
    if p.is_file() {
        return Some(p);
    }
    if depth == 0 {
        return None;
    }
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).find_map(|d| find_script(&d, name, depth - 1))
}

fn do_install(h: &crate::progress::Handle) -> Result<String, String> {
    for tool in ["curl", "tar", "bash"] {
        if crate::launch::find_in_path(tool).is_none() {
            return Err(format!("{tool} isn't installed"));
        }
    }
    h.stage("Looking for the newest release…");
    let tag = newest_tag(&curl_text(&format!("https://github.com/{REPO}/releases.atom"))?).ok_or("no release found")?;
    let url = curl_text(&format!("https://github.com/{REPO}/releases/expanded_assets/{tag}"))
        .ok()
        .and_then(|h| archive_url(&h))
        .unwrap_or_else(|| format!("https://github.com/{REPO}/releases/download/{tag}/reshade-linux-vulkan-{tag}-x86_64.tar.xz"));
    let dir = base().join(&tag);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let archive = dir.join("release.tar.xz");
    h.stage(format!("Downloading {tag}…"));
    crate::progress::run(
        h,
        Command::new("curl").args(["-fL", "--progress-bar", "--proto", "=https", "--proto-redir", "=https", "--retry", "2", "--connect-timeout", "20", "-A", "Mozilla/5.0 (Morpheus)", "-o"]).arg(&archive).arg(&url),
        STALL,
    )?;
    h.stage("Unpacking…");
    crate::progress::run(h, Command::new("tar").arg("-xJf").arg(&archive).arg("-C").arg(&dir), STALL)?;
    let _ = std::fs::remove_file(&archive);
    let script = find_script(&dir, "install.sh", 2).ok_or("the archive has no install.sh")?;
    h.stage("Installing (no optional add-ons)…");
    let folder = script.parent().unwrap_or(&dir).to_path_buf();
    crate::progress::run(h, Command::new("bash").arg(&script).current_dir(&folder).env("INSTALL_ADDONS", ""), STALL)?;
    std::fs::write(base().join("version.txt"), &tag).map_err(|e| e.to_string())?;
    std::fs::write(base().join("folder.txt"), folder.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    // Older downloads are not needed any more.
    for e in std::fs::read_dir(base()).into_iter().flatten().flatten() {
        if e.path().is_dir() && e.path() != dir {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    Ok(format!("Native Linux ReShade {tag} installed"))
}

fn do_remove(h: &crate::progress::Handle) -> Result<String, String> {
    let folder = std::fs::read_to_string(base().join("folder.txt")).map(|t| PathBuf::from(t.trim())).map_err(|_| "Morpheus didn't install it: run its uninstall.sh from the folder you extracted it to".to_string())?;
    let script = folder.join("uninstall.sh");
    if !script.is_file() {
        return Err(format!("{} is gone", script.display()));
    }
    h.stage("Removing…");
    crate::progress::run(h, Command::new("bash").arg(&script).current_dir(&folder), STALL)?;
    let _ = std::fs::remove_dir_all(base());
    Ok("Native Linux ReShade removed (its own settings and logs stay in ~/.local/share/reshade)".into())
}

static TASK: Mutex<Option<u64>> = Mutex::new(None);
static NOTE: Mutex<String> = Mutex::new(String::new());

fn start(title: &str, work: fn(&crate::progress::Handle) -> Result<String, String>) {
    let h = crate::progress::begin(title);
    if let Ok(mut t) = TASK.lock() {
        *t = Some(h.id);
    }
    std::thread::spawn(move || {
        let r = work(&h);
        drop(h);
        if let Ok(mut n) = NOTE.lock() {
            *n = r.unwrap_or_else(|e| format!("Native Linux ReShade: {e}"));
        }
        if let Ok(mut t) = TASK.lock() {
            *t = None;
        }
    });
}

/// The port's own data folder (it keeps its default shaders, `ReShade.ini` and logs here).
fn port_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_default().join("reshade")
}

/// Per-game folder Morpheus gives the layer as its base path (`RESHADE_BASE_PATH_OVERRIDE`): holds that game's
/// `ReShade.ini` (and its own `ReShadePreset.ini` when the game keeps its own preset). Not under `base()`:
/// installing an update wipes everything there.
pub fn game_dir(key: &str) -> PathBuf {
    let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    dirs::data_dir().unwrap_or_default().join("morpheus/reshade-native-games").join(safe)
}

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// The `ReShade.ini` text for a game: the shader / texture folders of Morpheus's own ReShade library (the same
/// merged set the Windows ReShade and vkBasalt use) and the same preset the game gets there. Everything else in an
/// existing file (hotkeys, overlay state, ...) stays.
fn ini_text(old: &str, lib: &crate::reshade::Library, preset: Option<&str>, own_preset: &Path) -> String {
    use crate::reshade::ini_set_anywhere as set;
    let merged = lib.merged_dir();
    let mut t = if old.trim().is_empty() { "[GENERAL]\n".to_string() } else { old.to_string() };
    t = set(&t, "GENERAL", "EffectSearchPaths", &format!("{}/**", slash(&merged.join("Shaders"))));
    t = set(&t, "GENERAL", "TextureSearchPaths", &format!("{}/**", slash(&merged.join("Textures"))));
    let preset_path = match preset {
        Some(n) => slash(&lib.presets_dir().join(n)),
        None => slash(own_preset),
    };
    t = set(&t, "GENERAL", "PresetPath", &preset_path);
    t = set(&t, "OVERLAY", "TutorialProgress", "4"); // no first-run tutorial
    // compile only the enabled effects unless Settings → ReShade says to load them all (same switch as the DLL one)
    set(&t, "GENERAL", "SkipLoadingDisabledEffects", if lib.compile_all() { "0" } else { "1" })
}

/// The game's own copy of its preset, in the game's folder (`preset-run/`). ReShade saves every change made in its
/// overlay straight into the preset file it runs, so running the shared file in Morpheus's presets folder let the
/// tweaks from one game leak into every other game that uses the preset. The copy takes those writes instead.
/// It is made once, from the stored preset, and then left alone: values changed in the game stay for every later
/// launch. To start over from the stored preset, delete the copy (or the game's `preset-run` folder).
fn snapshot_preset(lib: &crate::reshade::Library, dir: &Path, name: &str) -> Option<PathBuf> {
    let src = lib.presets_dir().join(name);
    let dst = dir.join("preset-run").join(Path::new(name).file_name()?);
    if dst.is_file() {
        return Some(dst); // already made: keep the user's changes
    }
    std::fs::create_dir_all(dst.parent()?).ok()?;
    std::fs::copy(&src, &dst).ok()?;
    Some(dst)
}

fn write_if_changed(path: &Path, text: &str) -> std::io::Result<()> {
    if std::fs::read_to_string(path).ok().as_deref() == Some(text) {
        return Ok(());
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(path, text)
}

/// Every `ReShade.ini` under `dir` (a few levels down): the port may keep one per game or per profile.
fn find_inis(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_file() && e.file_name().to_string_lossy().eq_ignore_ascii_case("ReShade.ini") {
            out.push(p);
        } else if depth > 0 && p.is_dir() && !e.file_type().map(|t| t.is_symlink()).unwrap_or(false) {
            find_inis(&p, depth - 1, out);
        }
    }
}

/// The layer makes its per-game `ReShade.ini` (named after the app) on the first launch, after `prepare` ran, so that
/// first launch would not get the preset. For a minute after the launch, any new `ReShade.ini` is pointed at
/// Morpheus's shaders and the game's preset as well (the preset takes effect once the layer re-reads its config,
/// otherwise from the next launch on, which `prepare` already covers).
fn follow_new_configs(known: Vec<PathBuf>, preset: Option<String>, snap: Option<PathBuf>) {
    let _ = std::thread::Builder::new().name("morpheus-rs-follow".into()).spawn(move || {
        let lib = crate::reshade::Library::open();
        let mut known = known;
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let mut found = Vec::new();
            find_inis(&port_dir(), 3, &mut found);
            if let Some(c) = dirs::config_dir() {
                find_inis(&c.join("reshade"), 3, &mut found);
            }
            for f in found {
                if known.contains(&f) {
                    continue;
                }
                known.push(f.clone());
                let own = f.with_file_name("ReShadePreset.ini");
                let old = std::fs::read_to_string(&f).unwrap_or_default();
                let text = match &snap {
                    Some(copy) => ini_text(&old, &lib, None, copy),
                    None => ini_text(&old, &lib, preset.as_deref(), &own),
                };
                if write_if_changed(&f, &text).is_ok() {
                    crate::launchlog::log(&format!("native ReShade: new config {} → preset {}", f.display(), preset.as_deref().unwrap_or("(game's own)")));
                }
            }
        }
    });
}

/// Before a launch: makes the native ReShade use Morpheus's shaders and presets, exactly as the main ReShade does
/// (the game's own preset pick, else the global one). Returns notes for the launch log.
pub fn prepare(key: &str, cfg: &crate::reshade::GameReshade) -> Vec<String> {
    let mut notes = Vec::new();
    let lib = crate::reshade::Library::open();
    lib.refresh_shaders_if_stale();
    if !lib.merged_dir().join("Shaders").is_dir() {
        notes.push("Native Linux ReShade: no ReShade shaders downloaded yet (Settings → ReShade → download them), so it only has its own".into());
        return notes;
    }
    let preset = lib.effective_preset(cfg);
    let dir = game_dir(key);
    let snap = preset.as_deref().and_then(|n| snapshot_preset(&lib, &dir, n));
    // Our own per-game folder (the layer is told to use it as its base path) ...
    let mut targets = vec![(dir.join("ReShade.ini"), dir.join("ReShadePreset.ini"))];
    // ... the port's own ReShade.ini (or ones it made), and its settings folder under ~/.config, in case it reads
    // its settings from there instead of the base-path override.
    let mut found = Vec::new();
    find_inis(&port_dir(), 3, &mut found);
    if let Some(c) = dirs::config_dir() {
        find_inis(&c.join("reshade"), 3, &mut found);
    }
    if !found.iter().any(|p| p == &port_dir().join("ReShade.ini")) {
        found.push(port_dir().join("ReShade.ini"));
    }
    for f in found {
        let own = f.with_file_name("ReShadePreset.ini");
        targets.push((f, own));
    }
    let known: Vec<PathBuf> = targets.iter().map(|(i, _)| i.clone()).collect();
    follow_new_configs(known, preset.clone(), snap.clone());
    for (ini, own) in &targets {
        let old = std::fs::read_to_string(ini).unwrap_or_default();
        // With a preset picked, run the launch's private copy of it; otherwise the game's own preset file.
        let text = match &snap {
            Some(copy) => ini_text(&old, &lib, None, copy),
            None => ini_text(&old, &lib, preset.as_deref(), own),
        };
        match write_if_changed(ini, &text) {
            Ok(()) => {
                if let Some(d) = ini.parent() {
                    crate::keys::apply_reshade_ini(d);
                }
                crate::launchlog::log(&format!("native ReShade: {} → shaders {}, preset {}", ini.display(), lib.merged_dir().join("Shaders").display(), preset.as_deref().unwrap_or("(game's own)")));
            }
            Err(e) => notes.push(format!("Native Linux ReShade: {}: {e}", ini.display())),
        }
    }
    notes
}

/// The block on the Native Linux ReShade method tab in Settings → ReShade / vkBasalt.
pub fn ui(ui: &mut egui::Ui) {
    ui.add_space(6.0);
    ui.strong("Native Linux ReShade (Vulkan, beta)");
    ui.label(
        egui::RichText::new("The real ReShade on Linux, for Vulkan, Proton and native emulators (not Flatpak). Home opens it in game.")
            .small()
            .weak(),
    );
    let task = TASK.lock().ok().and_then(|t| *t).and_then(crate::progress::snapshot);
    if let Some(s) = task {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(&s.stage);
            ui.weak(crate::progress::clock(s.elapsed));
        });
        return;
    }
    let have = installed();
    match (have, version()) {
        (true, Some(v)) => ui.colored_label(egui::Color32::from_rgb(120, 200, 140), format!("Installed — {v}")),
        (true, None) => ui.colored_label(egui::Color32::from_rgb(120, 200, 140), "Installed"),
        (false, _) => ui.colored_label(egui::Color32::from_rgb(230, 170, 90), "Not installed"),
    };
    ui.horizontal(|ui| {
        if ui.button(if have { "Update" } else { "Download and install" }).on_hover_text("Fetches the newest release from GitHub and runs its installer (no optional add-ons)").clicked() {
            start("Native Linux ReShade — installing", do_install);
        }
        if have && base().join("folder.txt").is_file() && ui.button("Remove").clicked() {
            start("Native Linux ReShade — removing", do_remove);
        }
    });
    if let Ok(n) = NOTE.lock() {
        if !n.is_empty() {
            ui.label(egui::RichText::new(n.as_str()).small());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_newest_tag_and_the_archive() {
        let atom = "<feed><id>tag:github.com,2008:https://github.com/X/reshade/releases</id><entry><id>tag:github.com,2008:Repository/1352962918/v6.8.0-beta.3</id></entry><entry><id>tag:github.com,2008:Repository/1352962918/v6.8.0-beta.2</id></entry></feed>";
        assert_eq!(newest_tag(atom).as_deref(), Some("v6.8.0-beta.3"));
        let html = r#"<a href="/TheForgotten69/reshade/releases/download/v6.8.0-beta.3/reshade-linux-vulkan-v6.8.0-beta.3-x86_64.tar.xz" rel="nofollow">x</a><a href="/other.zip">"#;
        assert_eq!(archive_url(html).unwrap(), "https://github.com/TheForgotten69/reshade/releases/download/v6.8.0-beta.3/reshade-linux-vulkan-v6.8.0-beta.3-x86_64.tar.xz");
    }

    #[test]
    fn the_ini_points_at_morpheus_shaders_and_the_chosen_preset() {
        let lib = crate::reshade::Library { root: PathBuf::from("/lib") };
        let t = ini_text("[GENERAL]\r\nEffectSearchPaths=/old\r\n[INPUT]\r\nKeyOverlay=36,0,0,0\r\n", &lib, Some("a.ini"), Path::new("/g/ReShadePreset.ini"));
        assert!(t.contains("EffectSearchPaths=/lib/merged/Shaders/**"), "{t}");
        assert!(t.contains("TextureSearchPaths=/lib/merged/Textures/**"));
        assert!(t.contains("PresetPath=/lib/presets/a.ini"));
        assert!(t.contains("KeyOverlay=36,0,0,0"));
        let own = ini_text("", &lib, None, Path::new("/g/ReShadePreset.ini"));
        assert!(own.contains("PresetPath=/g/ReShadePreset.ini"));
    }
}
