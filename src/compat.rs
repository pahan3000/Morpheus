//! Morpheus as a Steam compatibility tool: one global Steam setting instead of a launch-options line
//! in every game.
//!
//! Morpheus installs a tiny tool into `<Steam>/compatibilitytools.d/Proton-Morpheus/`. Once it is chosen under
//! Steam → Settings → Compatibility → "Run other titles with", Steam starts every Windows game
//! through its `proton` script (`morpheus-proton.sh`). That script starts the real Proton you picked in
//! Morpheus and puts the game's settings around it. The settings are plain files written here:
//!
//!   `~/.local/share/morpheus/compat/profiles/<appid>.env`   `export KEY='value'` lines
//!   `~/.local/share/morpheus/compat/profiles/<appid>.argv`  the command words, NUL separated,
//!                                                       `%command%` marking where the game goes
//!   `~/.local/share/morpheus/compat/profiles/<appid>.proton` this game's own Proton folder (optional)
//!   `~/.local/share/morpheus/compat/real_proton`           folder of the real Proton
//!
//! Nothing is written to Steam's `localconfig.vdf` for games handled this way. Native Linux games
//! don't use compatibility tools, so they are not covered.

use crate::options::Resolved;
use crate::steam;
use std::collections::HashSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const SCRIPT: &str = include_str!("morpheus-proton.sh");

/// Name of the tool's folder in `compatibilitytools.d` and its internal name in Steam.
///
/// It must start with "Proton": Steam only resolves Windows save roots for Auto-Cloud
/// (`WinAppDataLocal` etc.) for tools it recognises as Proton by name. With a plain "Morpheus" name
/// games lost their saves because Cloud could not find the prefix folders.
pub const TOOL_NAME: &str = "Proton-Morpheus";
/// Folder name of earlier versions; removed on install and never offered as a real Proton.
const LEGACY_TOOL_NAME: &str = "Lumen";
/// The tool's folder under the program's old name. Games that were set to it in Steam keep working: install()
/// turns the folder into a forwarder to the current tool. Never offered as a real Proton.
const OLD_TOOL_NAME: &str = "Proton-Lumen";
/// Text that marks a tool folder as ours (in its `proton` script), under the old name.
const OLD_TOOL_MARK: &str = "Lumen compatibility tool";

pub fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/compat")
}

fn profiles_dir() -> PathBuf {
    data_dir().join("profiles")
}

/// Where the tool goes: the first Steam install found.
pub fn tool_dir() -> Option<PathBuf> {
    steam::steam_roots().into_iter().next().map(|r| r.join("compatibilitytools.d").join(TOOL_NAME))
}

/// True when the tool's files are in place and up to date.
pub fn is_installed() -> bool {
    let Some(dir) = tool_dir() else { return false };
    std::fs::read_to_string(dir.join("proton")).ok().as_deref() == Some(SCRIPT)
        && std::fs::read_to_string(data_dir().join("real_proton")).is_ok_and(|t| !t.trim().is_empty())
}

/// A Proton folder: has the `proton` script and its tool manifest.
pub fn is_proton(dir: &Path) -> bool {
    dir.join("proton").is_file() && dir.join("toolmanifest.vdf").is_file()
}

/// The Proton folders that really are on this computer right now (a name that was uninstalled, or a
/// leftover folder without the `proton` script, is not in the list). Same as `find_protons`, spelled
/// out for the places that show a choice to the user.
pub fn installed_protons() -> Vec<PathBuf> {
    find_protons().into_iter().filter(|p| is_proton(p)).collect()
}

/// The Proton saved for one game, when it is still installed; `None` = use the default one.
pub fn usable_game_proton(saved: &str) -> Option<PathBuf> {
    let p = PathBuf::from(saved.trim());
    (!saved.trim().is_empty() && is_proton(&p)).then_some(p)
}

/// Proton versions that can run underneath: custom ones from `compatibilitytools.d`
/// (GE-Proton, proton-cachyos, ...) first, newest name first, then Valve's own.
pub fn find_protons() -> Vec<PathBuf> {
    let mut custom: Vec<PathBuf> = Vec::new();
    let mut valve: Vec<PathBuf> = Vec::new();
    // Where custom Protons live: each Steam root, the system-wide folders distros ship builds in
    // (proton-cachyos, ...) and the `~/.steam/root` link.
    let mut dirs_to_scan: Vec<PathBuf> = steam::steam_roots().iter().map(|r| r.join("compatibilitytools.d")).collect();
    dirs_to_scan.push(PathBuf::from("/usr/share/steam/compatibilitytools.d"));
    dirs_to_scan.push(PathBuf::from("/usr/local/share/steam/compatibilitytools.d"));
    if let Some(h) = dirs::home_dir() {
        dirs_to_scan.push(h.join(".steam/root/compatibilitytools.d"));
        dirs_to_scan.push(h.join(".steam/steam/compatibilitytools.d"));
    }
    for d in dirs_to_scan {
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.flatten() {
                let p = e.path();
                let n = e.file_name().to_string_lossy().to_string();
                if n != TOOL_NAME && n != LEGACY_TOOL_NAME && n != OLD_TOOL_NAME && is_proton(&p) {
                    custom.push(p);
                }
            }
        }
    }
    for root in steam::steam_roots() {
        for lib in steam::library_dirs(&root) {
            if let Ok(rd) = std::fs::read_dir(lib.join("common")) {
                for e in rd.flatten() {
                    let p = e.path();
                    if e.file_name().to_string_lossy().starts_with("Proton") && is_proton(&p) {
                        valve.push(p);
                    }
                }
            }
        }
    }
    // The same folder can be reached through several paths (symlinks): keep the first.
    let mut seen: HashSet<PathBuf> = HashSet::new();
    for v in [&mut custom, &mut valve] {
        v.sort();
        v.dedup();
        v.reverse();
        v.retain(|p| seen.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())));
    }
    custom.extend(valve);
    custom
}

fn write_text(path: &Path, text: &str) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tmp = path.with_extension("morpheus.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

fn compatibilitytool_vdf() -> String {
    format!(
        "\"compatibilitytools\"\n{{\n\t\"compat_tools\"\n\t{{\n\t\t\"{TOOL_NAME}\"\n\t\t{{\n\t\t\t\"install_path\" \".\"\n\t\t\t\"display_name\" \"{TOOL_NAME} (per-game settings)\"\n\t\t\t\"from_oslist\" \"windows\"\n\t\t\t\"to_oslist\" \"linux\"\n\t\t}}\n\t}}\n}}\n"
    )
}

/// No `require_tool_appid`: the script starts the Steam Linux Runtime itself, so the wrappers on
/// the line (gamescope, gamemoderun, GOverlay's bgmod) run on the host, as with a launch option.
const TOOL_MANIFEST: &str = "\"manifest\"\n{\n\t\"version\" \"2\"\n\t\"commandline\" \"/proton %verb%\"\n\t\"use_sessions\" \"1\"\n\t\"compatmanager_layer_name\" \"proton\"\n}\n";

/// Installs (or refreshes) the tool and remembers which Proton it runs underneath.
/// Returns the folder it was installed into.
pub fn install(real_proton: &Path) -> Result<PathBuf, String> {
    if !is_proton(real_proton) {
        return Err(format!("{} is not a Proton folder", real_proton.display()));
    }
    let dir = tool_dir().ok_or("Steam folder not found")?;
    // Remove the old "Morpheus" folder, but only if it really is ours.
    if let Some(old) = dir.parent().map(|d| d.join(LEGACY_TOOL_NAME)) {
        let ours = std::fs::read_to_string(old.join("proton"))
            .map(|t| t.contains(OLD_TOOL_MARK))
            .unwrap_or(false);
        if ours {
            let _ = std::fs::remove_dir_all(&old);
        }
    }
    if let Some(parent) = dir.parent() {
        forward_old_tool(parent, &dir);
    }
    write_text(&dir.join("compatibilitytool.vdf"), &compatibilitytool_vdf())?;
    write_text(&dir.join("toolmanifest.vdf"), TOOL_MANIFEST)?;
    let script = dir.join("proton");
    write_text(&script, SCRIPT)?;
    let mut perm = std::fs::metadata(&script).map_err(|e| e.to_string())?.permissions();
    perm.set_mode(0o755);
    std::fs::set_permissions(&script, perm).map_err(|e| e.to_string())?;
    write_text(&data_dir().join("real_proton"), &format!("{}\n", real_proton.display()))?;
    Ok(dir)
}

/// Deletes the tool from Steam's `compatibilitytools.d`, with the old-name forwarder if it is ours.
/// Game prefixes and saves live elsewhere and are not touched.
pub fn uninstall() -> Result<(), String> {
    let dir = tool_dir().ok_or("Steam folder not found")?;
    uninstall_in(dir.parent().ok_or("Steam folder not found")?)
}

fn uninstall_in(parent: &Path) -> Result<(), String> {
    let old = parent.join(OLD_TOOL_NAME);
    if std::fs::read_to_string(old.join("proton")).is_ok_and(|t| t.contains(OLD_TOOL_MARK)) {
        std::fs::remove_dir_all(&old).map_err(|e| e.to_string())?;
    }
    match std::fs::remove_dir_all(parent.join(TOOL_NAME)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// If the tool still exists under the program's old name ("Proton-Lumen", which games may be set to in
/// Steam), rewrites it so it hands every call to the current tool. Only touches a folder that is ours.
fn forward_old_tool(parent: &Path, new_dir: &Path) {
    let old = parent.join(OLD_TOOL_NAME);
    let script = old.join("proton");
    let ours = std::fs::read_to_string(&script).map(|t| t.contains(OLD_TOOL_MARK)).unwrap_or(false);
    if !ours {
        return;
    }
    let vdf = compatibilitytool_vdf()
        .replace(TOOL_NAME, OLD_TOOL_NAME)
        .replace("(per-game settings)", "(old name, now Morpheus)");
    let fwd = format!("#!/usr/bin/env bash\n# {OLD_TOOL_MARK}: the old name, forwards to {TOOL_NAME}\nexec {} \"$@\"\n", sh_quote(&new_dir.join("proton").to_string_lossy()));
    if write_text(&old.join("compatibilitytool.vdf"), &vdf).is_err() || write_text(&script, &fwd).is_err() {
        return;
    }
    let _ = write_text(&old.join("toolmanifest.vdf"), TOOL_MANIFEST);
    if let Ok(md) = std::fs::metadata(&script) {
        let mut perm = md.permissions();
        perm.set_mode(0o755);
        let _ = std::fs::set_permissions(&script, perm);
    }
}

// ---- per-game profiles

fn sh_quote(v: &str) -> String {
    format!("'{}'", v.replace('\'', "'\\''"))
}

fn valid_name(k: &str) -> bool {
    let mut c = k.chars();
    c.next().is_some_and(|f| f.is_ascii_alphabetic() || f == '_') && c.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The `.env` and `.argv` file contents for what a launch line would hold.
pub fn profile_text(r: &Resolved) -> (String, Vec<u8>) {
    let env: String = r.env.iter().filter(|(k, _)| valid_name(k)).map(|(k, v)| format!("export {k}={}\n", sh_quote(v))).collect();
    let mut argv = Vec::new();
    for w in &r.words {
        argv.extend_from_slice(w.as_bytes());
        argv.push(0);
    }
    (env, argv)
}

fn paths(appid: u32) -> (PathBuf, PathBuf) {
    let d = profiles_dir();
    (d.join(format!("{appid}.env")), d.join(format!("{appid}.argv")))
}

fn proton_path(appid: u32) -> PathBuf {
    profiles_dir().join(format!("{appid}.proton"))
}

fn write_if_changed(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if bytes.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    if std::fs::read(path).ok().as_deref() == Some(bytes) {
        return Ok(());
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)
}

/// Writes (or, when there is nothing to apply, removes) the game's profile.
/// `proton` is the game's own Proton folder (empty, or one that is gone = the default one).
pub fn write_profile(appid: u32, r: &Resolved, proton: &str) -> Result<(), String> {
    let (env, argv) = profile_text(r);
    let (pe, pa) = paths(appid);
    let own = usable_game_proton(proton).map(|p| format!("{}\n", p.display())).unwrap_or_default();
    write_if_changed(&pe, env.as_bytes())
        .and_then(|_| write_if_changed(&pa, &argv))
        .and_then(|_| write_if_changed(&proton_path(appid), own.as_bytes()))
        .map_err(|e| format!("profile for {appid}: {e}"))
}

/// Deletes profiles of games that are no longer in `keep` (all of them with an empty set).
pub fn prune(keep: &HashSet<u32>) {
    let Ok(rd) = std::fs::read_dir(profiles_dir()) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let id = p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<u32>().ok());
        if let Some(id) = id {
            if !keep.contains(&id) {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uninstall_removes_only_our_folders() {
        let parent = std::env::temp_dir().join(format!("morpheus-uninstall-{}", std::process::id()));
        for name in [TOOL_NAME, OLD_TOOL_NAME, "GE-Proton"] {
            std::fs::create_dir_all(parent.join(name)).unwrap();
            std::fs::write(parent.join(name).join("proton"), "someone else's").unwrap();
        }
        uninstall_in(&parent).unwrap();
        assert!(!parent.join(TOOL_NAME).exists());
        assert!(parent.join(OLD_TOOL_NAME).exists() && parent.join("GE-Proton").exists());
        uninstall_in(&parent).unwrap(); // already gone is fine
        std::fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn old_tool_folder_becomes_a_forwarder() {
        let root = std::env::temp_dir().join(format!("morpheus-fwd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (old, new) = (root.join(OLD_TOOL_NAME), root.join(TOOL_NAME));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("proton"), format!("#!/bin/bash\n# {OLD_TOOL_MARK}\n")).unwrap();
        forward_old_tool(&root, &new);
        let s = std::fs::read_to_string(old.join("proton")).unwrap();
        assert!(s.contains(&format!("exec '{}/proton' \"$@\"", new.display())));
        let vdf = std::fs::read_to_string(old.join("compatibilitytool.vdf")).unwrap();
        assert!(vdf.contains(&format!("\"{OLD_TOOL_NAME}\"")) && !vdf.contains(TOOL_NAME));
        forward_old_tool(&root, &new); // again: still ours, still fine
        // a folder that is not ours is left alone
        std::fs::write(old.join("proton"), "#!/bin/bash\necho other\n").unwrap();
        forward_old_tool(&root, &new);
        assert_eq!(std::fs::read_to_string(old.join("proton")).unwrap(), "#!/bin/bash\necho other\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn res(env: &[(&str, &str)], words: &[&str]) -> Resolved {
        Resolved { env: env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), words: words.iter().map(|w| w.to_string()).collect() }
    }

    #[test]
    fn a_game_proton_must_still_exist() {
        let d = tempfile::tempdir().unwrap();
        assert!(usable_game_proton("").is_none());
        assert!(usable_game_proton(&d.path().to_string_lossy()).is_none());
        std::fs::write(d.path().join("proton"), "").unwrap();
        std::fs::write(d.path().join("toolmanifest.vdf"), "").unwrap();
        assert_eq!(usable_game_proton(&format!(" {} ", d.path().display())), Some(d.path().to_path_buf()));
    }

    #[test]
    fn quotes_values_for_sh() {
        assert_eq!(sh_quote("a b"), "'a b'");
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn profile_has_env_lines_and_nul_separated_words() {
        let r = res(&[("FOO", "it's"), ("BAD KEY", "x"), ("MANGOHUD", "1")], &["gamemoderun", "%command%", "-novid"]);
        let (env, argv) = profile_text(&r);
        assert_eq!(env, "export FOO='it'\\''s'\nexport MANGOHUD='1'\n");
        assert_eq!(argv, b"gamemoderun\0%command%\0-novid\0");
        assert_eq!(profile_text(&Resolved::default()), (String::new(), Vec::new()));
    }

    #[test]
    fn manifests_name_the_tool() {
        assert!(compatibilitytool_vdf().contains(&format!("\"{TOOL_NAME}\"")));
        assert!(TOOL_MANIFEST.contains("/proton %verb%"));
    }
}
