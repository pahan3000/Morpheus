//! "Start Morpheus when I log in": an XDG autostart entry (`~/.config/autostart/morpheus.desktop`).
//! "Start minimized" adds `--minimized` to its command, so a start by hand still opens normally.
//! Only an entry carrying Morpheus's own marker is ever rewritten or removed.

use std::path::{Path, PathBuf};

const MARKER: &str = "X-Morpheus-Autostart=true";

pub fn entry_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("autostart/morpheus.desktop"))
}

/// What to run: the AppImage when there is one, otherwise this executable.
fn exe() -> Option<String> {
    std::env::var("APPIMAGE").ok().filter(|p| !p.is_empty()).or_else(|| std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned()))
}

/// A path as one argument of a desktop-entry `Exec=` line.
fn quote(path: &str) -> String {
    let mut s = String::from("\"");
    for c in path.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                s.push('\\');
                s.push(c);
            }
            '%' => s.push_str("%%"),
            _ => s.push(c),
        }
    }
    s.push('"');
    s
}

pub fn entry(exe: &str, minimized: bool) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Morpheus\nComment=Game launch manager\nExec={}{}\nTerminal=false\nHidden=false\nX-GNOME-Autostart-enabled=true\n{MARKER}\n",
        quote(exe),
        if minimized { " --minimized" } else { "" }
    )
}

fn sync_at(file: &Path, exe: &str, enabled: bool, minimized: bool) -> Result<(), String> {
    if enabled {
        let want = entry(exe, minimized);
        if std::fs::read_to_string(file).ok().as_deref() == Some(want.as_str()) {
            return Ok(());
        }
        // Someone else's morpheus.desktop is left alone.
        if let Ok(old) = std::fs::read_to_string(file) {
            if !old.contains(MARKER) {
                return Err(format!("{} exists and isn't Morpheus's", file.display()));
            }
        }
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(file, want).map_err(|e| format!("{}: {e}", file.display()))
    } else {
        match std::fs::read_to_string(file) {
            Ok(old) if old.contains(MARKER) => std::fs::remove_file(file).map_err(|e| format!("{}: {e}", file.display())),
            _ => Ok(()),
        }
    }
}

/// Makes the autostart entry match the settings (also keeps the path right after an update or a move).
pub fn sync(enabled: bool, minimized: bool) -> Result<(), String> {
    let Some(file) = entry_path() else { return Ok(()) };
    if !enabled && !file.exists() {
        return Ok(());
    }
    let Some(exe) = exe() else { return Err("can't tell where Morpheus is installed".into()) };
    sync_at(&file, &exe, enabled, minimized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_line_is_quoted_and_minimized_is_a_flag() {
        let e = entry("/home/me/My Apps/morpheus", true);
        assert!(e.contains("Exec=\"/home/me/My Apps/morpheus\" --minimized\n"));
        assert!(entry("/usr/bin/morpheus", false).contains("Exec=\"/usr/bin/morpheus\"\n"));
        assert_eq!(quote("/a/b$c\"d%e"), "\"/a/b\\$c\\\"d%%e\"");
        assert!(e.contains(MARKER));
    }

    #[test]
    fn writes_updates_and_removes_only_its_own_entry() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("autostart/morpheus.desktop");
        sync_at(&f, "/bin/morpheus", true, true).unwrap();
        assert!(std::fs::read_to_string(&f).unwrap().contains("--minimized"));
        sync_at(&f, "/bin/morpheus", true, false).unwrap(); // the minimized box was unticked
        assert!(!std::fs::read_to_string(&f).unwrap().contains("--minimized"));
        sync_at(&f, "/bin/morpheus", false, false).unwrap();
        assert!(!f.exists());
        // an entry that isn't Morpheus's: never overwritten, never removed
        std::fs::write(&f, "[Desktop Entry]\nName=mine\n").unwrap();
        assert!(sync_at(&f, "/bin/morpheus", true, false).is_err());
        sync_at(&f, "/bin/morpheus", false, false).unwrap();
        assert!(f.exists());
    }
}
