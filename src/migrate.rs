//! One-time move from the old "lumen" folders to "morpheus" (the program was renamed).
//!
//! Runs first thing at startup. `~/.config/lumen`, `~/.local/share/lumen` and `~/.cache/lumen` are moved over
//! entry by entry (anything already present under the new name is left alone), small text files in them have
//! the old folder and variable names rewritten, and the login autostart entry is replaced. Best effort: a
//! failure just leaves the old files where they were.

use std::fs;
use std::path::Path;

const OLD: &str = "lumen";
const NEW: &str = "morpheus";
/// Text files that can hold paths or variable names of the old name.
const TEXT_EXT: &[&str] = &["json", "env", "argv", "conf", "sh", "ini", "desktop", "txt"];
const MAX_REWRITE: u64 = 1 << 20;

pub fn run() {
    if let (Some(c), Some(d), Some(k)) = (dirs::config_dir(), dirs::data_dir(), dirs::cache_dir()) {
        migrate_at(&c, &d, &k);
    }
}

pub fn migrate_at(config: &Path, data: &Path, cache: &Path) {
    for root in [config, data, cache] {
        move_dir(&root.join(OLD), &root.join(NEW));
    }
    autostart(&config.join("autostart"));
}

fn move_dir(old: &Path, new: &Path) {
    if !old.is_dir() {
        return;
    }
    if fs::create_dir_all(new).is_err() {
        return;
    }
    let Ok(rd) = fs::read_dir(old) else { return };
    for e in rd.flatten() {
        let to = new.join(e.file_name());
        if !to.exists() && fs::rename(e.path(), &to).is_ok() {
            rewrite_tree(&to);
        }
    }
    let _ = fs::remove_dir(old); // only works when nothing is left in it
}

fn rewrite_tree(p: &Path) {
    let Ok(md) = fs::symlink_metadata(p) else { return };
    if md.is_dir() {
        if let Ok(rd) = fs::read_dir(p) {
            for e in rd.flatten() {
                rewrite_tree(&e.path());
            }
        }
    } else if md.is_file() && md.len() <= MAX_REWRITE {
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !TEXT_EXT.contains(&ext) {
            return;
        }
        if let Ok(bytes) = fs::read(p) {
            let out = rename_bytes(&bytes);
            if out != bytes {
                let _ = fs::write(p, out);
            }
        }
    }
}

fn rename_bytes(b: &[u8]) -> Vec<u8> {
    let mut v = replace(b, b"/lumen/", b"/morpheus/");
    v = replace(&v, b"bin/lumen", b"bin/morpheus");
    replace(&v, b"LUMEN_", b"MORPHEUS_")
}

fn replace(h: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(h.len());
    let mut i = 0;
    while i < h.len() {
        if h[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(h[i]);
            i += 1;
        }
    }
    out
}

/// The "start when I log in" entry: the old one would launch a program that no longer exists.
fn autostart(dir: &Path) {
    let old = dir.join(format!("{OLD}.desktop"));
    let new = dir.join(format!("{NEW}.desktop"));
    if !old.is_file() {
        return;
    }
    if !new.exists() {
        let Ok(text) = fs::read_to_string(&old) else { return };
        if fs::write(&new, text.replace("Lumen", "Morpheus").replace(OLD, NEW)).is_err() {
            return;
        }
    }
    let _ = fs::remove_file(&old);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("{NEW}-migrate-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn moves_the_old_folders_and_fixes_paths() {
        let t = tmp("move");
        let (c, d, k) = (t.join("config"), t.join("data"), t.join("cache"));
        fs::create_dir_all(c.join("lumen")).unwrap();
        fs::create_dir_all(d.join("lumen/compat/profiles")).unwrap();
        fs::create_dir_all(k.join("lumen")).unwrap();
        fs::write(c.join("lumen/settings.json"), r#"{"p":"/home/me/.local/share/lumen/x"}"#).unwrap();
        fs::write(d.join("lumen/compat/profiles/1.env"), "export LUMEN_FPS='60'\n").unwrap();
        fs::write(d.join("lumen/blob.bin"), b"/lumen/").unwrap();
        migrate_at(&c, &d, &k);
        assert!(!c.join("lumen").exists() && !d.join("lumen").exists() && !k.join("lumen").exists());
        assert_eq!(fs::read_to_string(c.join("morpheus/settings.json")).unwrap(), r#"{"p":"/home/me/.local/share/morpheus/x"}"#);
        assert_eq!(fs::read_to_string(d.join("morpheus/compat/profiles/1.env")).unwrap(), "export MORPHEUS_FPS='60'\n");
        assert_eq!(fs::read(d.join("morpheus/blob.bin")).unwrap(), b"/lumen/"); // not a text file: untouched
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn keeps_what_already_exists_under_the_new_name() {
        let t = tmp("keep");
        let (c, d, k) = (t.join("config"), t.join("data"), t.join("cache"));
        fs::create_dir_all(c.join("lumen")).unwrap();
        fs::create_dir_all(c.join("morpheus")).unwrap();
        fs::write(c.join("lumen/a.json"), "old").unwrap();
        fs::write(c.join("lumen/b.json"), "old-b").unwrap();
        fs::write(c.join("morpheus/a.json"), "new").unwrap();
        migrate_at(&c, &d, &k);
        assert_eq!(fs::read_to_string(c.join("morpheus/a.json")).unwrap(), "new");
        assert_eq!(fs::read_to_string(c.join("morpheus/b.json")).unwrap(), "old-b");
        assert!(c.join("lumen/a.json").exists()); // left in place, not overwritten
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn autostart_entry_is_replaced() {
        let t = tmp("auto");
        let (c, d, k) = (t.join("config"), t.join("data"), t.join("cache"));
        fs::create_dir_all(c.join("autostart")).unwrap();
        fs::write(c.join("autostart/lumen.desktop"), "Name=Lumen\nExec=\"/home/me/.local/bin/lumen\" --minimized\n").unwrap();
        migrate_at(&c, &d, &k);
        assert!(!c.join("autostart/lumen.desktop").exists());
        let s = fs::read_to_string(c.join("autostart/morpheus.desktop")).unwrap();
        assert_eq!(s, "Name=Morpheus\nExec=\"/home/me/.local/bin/morpheus\" --minimized\n");
        migrate_at(&c, &d, &k); // second run changes nothing
        let _ = fs::remove_dir_all(&t);
    }
}
