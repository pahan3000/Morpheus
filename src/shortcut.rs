//! Turns a dropped shortcut (.desktop, or a Windows .lnk) into a local game.

use crate::library::LocalGame;
use std::path::{Path, PathBuf};

pub fn is_shortcut(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("desktop") || e.eq_ignore_ascii_case("lnk"))
}

/// The game a shortcut starts (without an id), or None when it can't be followed.
pub fn resolve(p: &Path) -> Option<LocalGame> {
    let stem = p.file_stem()?.to_string_lossy().into_owned();
    if p.extension()?.eq_ignore_ascii_case("desktop") {
        return desktop(&std::fs::read_to_string(p).ok()?, stem);
    }
    let (target, args) = lnk(p, &std::fs::read(p).ok()?)?;
    Some(LocalGame { name: stem, command: target.to_string_lossy().into_owned(), args, ..Default::default() })
}

fn desktop(text: &str, stem: String) -> Option<LocalGame> {
    let mut inside = false;
    let (mut name, mut exec, mut dir) = (stem, String::new(), String::new());
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
        } else if let Some((k, v)) = line.split_once('=').filter(|_| inside) {
            match k.trim() {
                "Name" => name = v.trim().to_string(),
                "Exec" => exec = v.trim().to_string(),
                "Path" => dir = v.trim().to_string(),
                _ => {}
            }
        }
    }
    // %f, %U and friends are placeholders for files, which a game launch has none of.
    for code in ["%f", "%F", "%u", "%U", "%i", "%c", "%k"] {
        exec = exec.replace(code, "");
    }
    let command = exec.replace("%%", "%").trim().to_string();
    (!command.is_empty()).then(|| LocalGame { name, command, workdir: dir, ..Default::default() })
}

/// The target and arguments of a Windows shortcut.
fn lnk(at: &Path, b: &[u8]) -> Option<(PathBuf, String)> {
    let u16_at = |i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize);
    let u32_at = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize);
    if u32_at(0)? != 0x4c {
        return None;
    }
    let flags = u32_at(0x14)?;
    let mut i = 0x4c;
    if flags & 1 != 0 {
        i += 2 + u16_at(i)?;
    }
    let mut full = None;
    if flags & 2 != 0 {
        if u32_at(i + 8)? & 1 != 0 {
            let s = b.get(i + u32_at(i + 16)?..)?;
            full = Some(String::from_utf8_lossy(&s[..s.iter().position(|&c| c == 0)?]).into_owned());
        }
        i += u32_at(i)?;
    }
    // Then the optional strings, in this order: name, relative path, working folder, arguments.
    let mut strings: [String; 4] = Default::default();
    for (n, bit) in [4, 8, 0x10, 0x20].into_iter().enumerate() {
        if flags & bit != 0 {
            let len = u16_at(i)? * if flags & 0x80 != 0 { 2 } else { 1 };
            let raw = b.get(i + 2..i + 2 + len)?;
            strings[n] = if flags & 0x80 != 0 {
                String::from_utf16_lossy(&raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
            } else {
                String::from_utf8_lossy(raw).into_owned()
            };
            i += 2 + len;
        }
    }
    let [_, relative, _, args] = strings;
    let here = at.parent()?;
    let target = full
        .and_then(|w| windows_path(here, &w))
        .or_else(|| (!relative.is_empty()).then(|| follow(here, &relative)).flatten())?;
    Some((target, args))
}

/// C: is the prefix the shortcut is in (its `drive_c`), Z: is Wine's name for `/`.
fn windows_path(here: &Path, w: &str) -> Option<PathBuf> {
    let (drive, rest) = w.split_once(':')?;
    let root = match drive {
        "c" | "C" => here.ancestors().find(|a| a.file_name().is_some_and(|n| n == "drive_c"))?,
        "z" | "Z" => Path::new("/"),
        _ => return None,
    };
    follow(root, rest.trim_start_matches('\\'))
}

/// Walks a Windows-style path, ignoring upper / lower case. The result must be a file.
fn follow(from: &Path, rel: &str) -> Option<PathBuf> {
    let mut p = from.to_path_buf();
    for part in rel.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                p.pop();
            }
            _ if p.join(part).exists() => p.push(part),
            _ => p = std::fs::read_dir(&p).ok()?.flatten().find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(part))?.path(),
        }
    }
    p.is_file().then_some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_file_gives_name_and_command() {
        let g = desktop("[Desktop Entry]\nName=Hades\nExec=wine \"/g/Hades.exe\" %U\n[Other]\nName=No\n", "x".into()).unwrap();
        assert_eq!((g.name.as_str(), g.command.as_str()), ("Hades", "wine \"/g/Hades.exe\""));
    }

    #[test]
    fn windows_paths_ignore_case() {
        let d = std::env::temp_dir().join(format!("morpheus-lnk-{}", std::process::id()));
        std::fs::create_dir_all(d.join("drive_c/Games")).unwrap();
        std::fs::write(d.join("drive_c/Games/a.exe"), b"MZ").unwrap();
        assert_eq!(windows_path(&d.join("drive_c/users"), "C:\\games\\A.EXE"), Some(d.join("drive_c/Games/a.exe")));
        let _ = std::fs::remove_dir_all(&d);
    }
}
