//! The Vortex link: starts the installed Vortex (github.com/Arkazzae/VortexLinux: deb, rpm, Arch
//! package or AppImage). Without one, the link opens the download page.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const DOWNLOAD_PAGE: &str = "https://github.com/Arkazzae/VortexLinux";

fn runnable(p: &Path) -> bool {
    fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn in_path(name: &str, path: &[PathBuf]) -> Option<PathBuf> {
    if name.contains('/') {
        return Some(PathBuf::from(name)).filter(|p| runnable(p));
    }
    path.iter().map(|d| d.join(name)).find(|p| runnable(p))
}

/// The words of a desktop file's `Exec=` line, without its `%u` style fields.
fn exec_words(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' if quoted => cur.extend(chars.next()),
            ' ' if !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out.retain(|w| !w.is_empty() && !(w.len() == 2 && w.starts_with('%')));
    out
}

/// The command of a Vortex menu entry, if its program is still there.
fn from_entry(file: &Path, path: &[PathBuf]) -> Option<Vec<String>> {
    let text = fs::read_to_string(file).ok()?;
    let main = text.split("\n[").next()?;
    let value = |key: &str| main.lines().find_map(|l| l.strip_prefix(key)).map(str::trim);
    let ours = file.file_name()?.to_string_lossy().starts_with("com.nexusmods.vortex") || value("Name=") == Some("Vortex");
    if !ours || value("Hidden=") == Some("true") {
        return None;
    }
    let words = exec_words(value("Exec=")?);
    // `env A=b program`: the program must exist, and for an AppImage so must the file itself.
    let program = words.iter().find(|w| *w != "env" && !w.contains('='))?;
    in_path(program, path)?;
    Some(words)
}

/// The command that starts Vortex: its menu entry, `vortex` on PATH, or a loose AppImage.
fn find(data: &[PathBuf], path: &[PathBuf], appimages: &[PathBuf]) -> Option<Vec<String>> {
    for dir in data {
        let mut files: Vec<PathBuf> = fs::read_dir(dir.join("applications"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "desktop") && p.to_string_lossy().to_lowercase().contains("vortex"))
            .collect();
        files.sort();
        if let Some(cmd) = files.iter().find_map(|f| from_entry(f, path)) {
            return Some(cmd);
        }
    }
    if let Some(p) = in_path("vortex", path) {
        return Some(vec![p.to_string_lossy().into_owned()]);
    }
    let mut images: Vec<PathBuf> = appimages
        .iter()
        .flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            n.starts_with("vortex") && n.ends_with(".appimage") && runnable(p)
        })
        .collect();
    images.sort_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok());
    images.pop().map(|p| vec![p.to_string_lossy().into_owned()])
}

fn installed() -> Option<Vec<String>> {
    let home = dirs::home_dir()?;
    let split = |v: &str, or: &str| -> Vec<PathBuf> {
        let v = std::env::var_os(v).filter(|v| !v.is_empty()).unwrap_or_else(|| or.into());
        std::env::split_paths(&v).collect()
    };
    let mut data: Vec<PathBuf> = dirs::data_dir().into_iter().collect();
    data.extend(split("XDG_DATA_DIRS", "/usr/local/share:/usr/share"));
    let appimages = ["Applications", "AppImages", "Downloads", ".local/bin"].map(|d| home.join(d));
    find(&data, &split("PATH", "/usr/local/bin:/usr/bin"), &appimages)
}

fn start(words: &[String]) -> bool {
    let Some((program, args)) = words.split_first() else { return false };
    let child = Command::new(program)
        .args(args)
        .env_remove("LD_PRELOAD") // Steam's overlay keeps Vortex from starting
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    // waited for on the side, so a closed Vortex doesn't linger as a zombie
    child.map(|mut c| std::thread::spawn(move || c.wait())).is_ok()
}

pub fn open() {
    if !installed().is_some_and(|cmd| start(&cmd)) {
        let _ = Command::new("xdg-open").arg(DOWNLOAD_PAGE).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(p: &Path, text: &str, mode: u32) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
        fs::set_permissions(p, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn finds_the_package_then_an_appimage_and_nothing_when_removed() {
        let t = tempfile::tempdir().unwrap();
        let (data, bin, apps) = (t.path().join("share"), t.path().join("bin"), t.path().join("My Apps"));
        let look = || find(&[data.clone()], &[bin.clone()], &[apps.clone()]);
        let entry = data.join("applications/com.nexusmods.vortex.desktop");
        put(&entry, "[Desktop Entry]\nName=Vortex\nExec=vortex %u\n", 0o644);
        assert_eq!(look(), None); // a leftover entry whose program is gone
        put(&bin.join("vortex"), "", 0o755);
        assert_eq!(look(), Some(vec!["vortex".to_string()]));
        fs::remove_file(bin.join("vortex")).unwrap();
        let image = apps.join("Vortex-2.0.AppImage");
        put(&image, "", 0o755);
        assert_eq!(look(), Some(vec![image.to_string_lossy().into_owned()]));
        put(&entry, &format!("[Desktop Entry]\nExec=\"{}\" --x %U\n", image.display()), 0o644);
        assert_eq!(look(), Some(vec![image.to_string_lossy().into_owned(), "--x".to_string()]));
    }
}
