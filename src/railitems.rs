//! What the sidebar holds: the built-in buttons, the user's own programs and shortcuts, their order, and how a
//! custom one is opened.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The built-in buttons as (key, name). Library is always shown.
pub const BUILTIN: [(&str, &str); 7] = [
    ("library", "Library"),
    ("hltb", "HowLongToBeat"),
    ("achievements", "Achievements"),
    ("stats", "Statistics"),
    ("steam", "Steam"),
    ("emulators", "Emulators"),
    ("recomp", "RecompLauncher"),
];
/// The order the row along the top or bottom starts with (as in Playnite's top panel).
const FLAT: [&str; 7] = ["library", "stats", "hltb", "achievements", "recomp", "steam", "emulators"];

/// A program, file, folder, link or command the user put in the sidebar.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Custom {
    pub id: String,
    pub name: String,
    pub target: String,
    pub args: String,
    /// A picture of the user's own (png / jpg); empty = the program's icon, or its first letter.
    pub icon: String,
}

/// Every button's key in display order. `saved` is the user's order (empty = the default one); buttons it
/// doesn't know yet go to the end, and keys of buttons that are gone are dropped.
pub fn order(saved: &[String], custom: &[Custom], flat: bool) -> Vec<String> {
    let mut all: Vec<String> = if flat { FLAT.iter().map(|s| s.to_string()).collect() } else { BUILTIN.iter().map(|b| b.0.to_string()).collect() };
    all.extend(custom.iter().map(|c| c.id.clone()));
    let mut out: Vec<String> = Vec::new();
    for k in saved.iter().chain(all.iter()) {
        if all.contains(k) && !out.contains(k) {
            out.push(k.clone());
        }
    }
    out
}

pub fn next_id(custom: &[Custom]) -> String {
    let n = custom.iter().filter_map(|c| c.id.strip_prefix("custom-")?.parse::<u32>().ok()).max().unwrap_or(0);
    format!("custom-{}", n + 1)
}

/// The `[Desktop Entry]` value of `key`.
fn desktop_key(text: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
        } else if inside
            && let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            return Some(v.trim().to_string());
        }
    }
    None
}

fn is_desktop(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("desktop"))
}

pub fn expand(s: &str) -> PathBuf {
    match (s.strip_prefix("~/"), dirs::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(s),
    }
}

/// True for `scheme://…` links.
fn is_link(s: &str) -> bool {
    s.split_once("://").is_some_and(|(scheme, _)| !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)))
}

/// What opening a target means.
#[derive(Debug, PartialEq)]
pub enum Plan {
    Link(String),
    /// Handed to the desktop (folders, documents, Windows programs).
    Open(PathBuf),
    Run { program: String, args: Vec<String>, dir: Option<PathBuf> },
}

pub fn plan(c: &Custom) -> Result<Plan, String> {
    let target = c.target.trim();
    if target.is_empty() {
        return Err(format!("\"{}\" has nothing to open", c.name));
    }
    if is_link(target) {
        return Ok(Plan::Link(target.to_string()));
    }
    let split = |s: &str| shlex::split(s).ok_or_else(|| format!("Unmatched quote in: {s}"));
    let mut args = split(c.args.trim())?;
    let path = expand(target);
    if path.is_dir() {
        return Ok(Plan::Open(path));
    }
    if path.is_file() {
        if is_desktop(&path) {
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            if let Some(url) = desktop_key(&text, "URL") {
                return Ok(Plan::Link(url));
            }
        }
        if crate::shortcut::is_shortcut(&path) {
            let g = crate::shortcut::resolve(&path).ok_or_else(|| format!("Couldn't read the shortcut {target}"))?;
            if !is_desktop(&path) {
                return Ok(Plan::Open(PathBuf::from(g.command)));
            }
            // "@@u" and "@@" are Flatpak's markers around file arguments.
            let mut words = split(&g.command)?.into_iter().filter(|w| !w.starts_with("@@"));
            let program = words.next().ok_or("The shortcut has no command")?;
            let mut all: Vec<String> = words.collect();
            all.append(&mut args);
            return Ok(Plan::Run { program, args: all, dir: (!g.workdir.is_empty()).then(|| PathBuf::from(g.workdir)) });
        }
        use std::os::unix::fs::PermissionsExt;
        if path.metadata().is_ok_and(|m| m.permissions().mode() & 0o111 != 0) && !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
            let dir = path.parent().map(Path::to_path_buf);
            return Ok(Plan::Run { program: path.to_string_lossy().into_owned(), args, dir });
        }
        return Ok(Plan::Open(path));
    }
    // Not a file: a command line such as `flatpak run org.example.App`.
    let mut words = split(target)?.into_iter();
    let program = words.next().ok_or("Nothing to run")?;
    let mut all: Vec<String> = words.collect();
    all.append(&mut args);
    Ok(Plan::Run { program, args: all, dir: None })
}

pub fn open(c: &Custom) -> Result<(), String> {
    let (program, args, dir) = match plan(c)? {
        Plan::Link(url) => ("xdg-open".to_string(), vec![url], None),
        Plan::Open(path) => ("xdg-open".to_string(), vec![path.to_string_lossy().into_owned()], None),
        Plan::Run { program, args, dir } => (program, args, dir),
    };
    let mut cmd = Command::new(&program);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(d) = dir.filter(|d| d.is_dir()) {
        cmd.current_dir(d);
    }
    let mut child = cmd.spawn().map_err(|e| format!("Couldn't start {program}: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn data_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    if let Some(d) = dirs::data_dir() {
        v.push(d.join("flatpak/exports/share"));
        v.insert(0, d);
    }
    for d in ["/var/lib/flatpak/exports/share", "/usr/local/share", "/usr/share", "/var/lib/snapd/desktop"] {
        v.push(PathBuf::from(d));
    }
    v
}

/// The installed applications as (name, .desktop file), sorted by name. A user's entry hides the system one.
pub fn installed_apps() -> Vec<(String, PathBuf)> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for dir in data_dirs() {
        let Ok(files) = std::fs::read_dir(dir.join("applications")) else { continue };
        for p in files.flatten().map(|f| f.path()).filter(|p| is_desktop(p)) {
            if !seen.insert(p.file_name().map(|n| n.to_owned())) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            let hidden = ["NoDisplay", "Hidden"].iter().any(|k| desktop_key(&text, k).as_deref() == Some("true"));
            if !hidden
                && desktop_key(&text, "Exec").is_some()
                && let Some(name) = desktop_key(&text, "Name")
            {
                out.push((name, p));
            }
        }
    }
    out.sort_by_key(|a| a.0.to_lowercase());
    out
}

/// The picture for a custom button: the user's own, the target itself when it is a picture, or the icon its
/// `.desktop` entry names (png / jpg only).
pub fn icon_file(c: &Custom) -> Option<PathBuf> {
    let picture = |p: &Path| p.is_file() && p.extension().is_some_and(|e| ["png", "jpg", "jpeg"].iter().any(|x| e.eq_ignore_ascii_case(x)));
    if !c.icon.trim().is_empty() {
        let p = expand(c.icon.trim());
        return picture(&p).then_some(p);
    }
    let target = expand(c.target.trim());
    if picture(&target) {
        return Some(target);
    }
    if !is_desktop(&target) {
        return None;
    }
    let name = desktop_key(&std::fs::read_to_string(&target).ok()?, "Icon")?;
    if Path::new(&name).is_absolute() {
        return picture(Path::new(&name)).then(|| PathBuf::from(&name));
    }
    data_dirs().iter().find_map(|d| {
        ["256x256", "128x128", "96x96", "64x64", "48x48", "512x512", "32x32"]
            .iter()
            .map(|s| d.join(format!("icons/hicolor/{s}/apps/{name}.png")))
            .chain([d.join(format!("pixmaps/{name}.png"))])
            .find(|p| p.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(id: &str, target: &str, args: &str) -> Custom {
        Custom { id: id.into(), name: "x".into(), target: target.into(), args: args.into(), icon: String::new() }
    }

    #[test]
    fn saved_order_wins_and_new_or_gone_buttons_are_handled() {
        let c = [custom("custom-2", "a", "")];
        let saved: Vec<String> = ["custom-2", "steam", "custom-9"].map(String::from).to_vec();
        let o = order(&saved, &c, false);
        assert_eq!(o[..3], ["custom-2", "steam", "library"]);
        assert_eq!(o.len(), BUILTIN.len() + 1);
        assert_eq!(order(&[], &[], true), FLAT);
        assert_eq!(next_id(&c), "custom-3");
    }

    #[test]
    fn a_target_is_a_link_a_folder_a_shortcut_or_a_command() {
        assert_eq!(plan(&custom("", "steam://open/games", "")), Ok(Plan::Link("steam://open/games".into())));
        assert_eq!(plan(&custom("", "/", "")), Ok(Plan::Open("/".into())));
        assert_eq!(
            plan(&custom("", "flatpak run org.a.B", "--x \"two words\"")),
            Ok(Plan::Run { program: "flatpak".into(), args: ["run", "org.a.B", "--x", "two words"].map(String::from).to_vec(), dir: None })
        );
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.desktop");
        std::fs::write(&f, "[Desktop Entry]\nName=A\nExec=flatpak run org.a.B @@u %u @@\n").unwrap();
        assert_eq!(
            plan(&custom("", f.to_str().unwrap(), "")),
            Ok(Plan::Run { program: "flatpak".into(), args: ["run", "org.a.B"].map(String::from).to_vec(), dir: None })
        );
        assert!(plan(&custom("", " ", "")).is_err());
    }
}
