//! The app icon, put where the desktop looks for it. The taskbar (Wayland above all) takes the icon from the
//! `.desktop` entry and the icon theme, not from the window, so Morpheus installs its own icon at start
//! instead of relying on the install script: all sizes into `~/.local/share/icons/hicolor`, and the menu entry
//! pointed at the picture by its full path (that works without an icon-cache refresh).

use std::path::PathBuf;

const ICON: &[u8] = include_bytes!("assets/icon.png");
const SIZES: [u32; 8] = [16, 22, 24, 32, 48, 64, 128, 256];

fn data_home() -> Option<PathBuf> {
    dirs::data_dir()
}

/// Installs the icon when it is missing or differs from the one built in (a new version), and makes sure the
/// menu entry exists and points at it. The entry is what the taskbar matches the window to (`StartupWMClass`),
/// so without it the window gets the theme's generic fallback icon. Cheap when up to date.
pub fn ensure() {
    let Some(data) = data_home() else { return };
    let big = data.join("icons/hicolor/256x256/apps/morpheus.png");
    let icon_ok = std::fs::read(&big).ok().as_deref() == Some(ICON);
    let desktop_changed = ensure_desktop(&data, &big);
    // One-time repair: the start menu entry can keep a stale / generic icon (a cached or older entry), so the first
    // start with this version rebuilds every size, adds a scalable icon and forces a full menu cache rebuild.
    let marker = data.join("morpheus/menu-icon-v2");
    let repaired = marker.is_file();
    if icon_ok && !desktop_changed && repaired {
        return;
    }
    if !icon_ok || !repaired {
        write_scalable(&data);
        if let Ok(img) = image::load_from_memory(ICON) {
            let img = img.to_rgba8();
            for n in SIZES {
                let dir = data.join(format!("icons/hicolor/{n}x{n}/apps"));
                if std::fs::create_dir_all(&dir).is_err() {
                    continue;
                }
                let path = dir.join("morpheus.png");
                if n == 256 {
                    let _ = std::fs::write(&path, ICON);
                } else {
                    let small = image::imageops::resize(&img, n, n, image::imageops::FilterType::Lanczos3);
                    let _ = small.save(&path);
                }
            }
        }
    }
    if !repaired {
        if let Some(d) = marker.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&marker, "1");
    }
    // Ask KDE / GTK to re-read their caches (quietly, in the background; absent tools are fine).
    for (tool, args) in [("kbuildsycoca6", vec!["--noincremental".to_string()]), ("update-desktop-database", vec![data.join("applications").to_string_lossy().into_owned()]), ("gtk-update-icon-cache", vec!["-q".to_string(), "-t".into(), "-f".into(), data.join("icons/hicolor").to_string_lossy().into_owned()])] {
        let _ = std::process::Command::new(tool).args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
    }
}

/// Creates `morpheus.desktop` when it is missing and points its `Icon=` at the picture by full path (no theme
/// lookup, no cache refresh needed). True when the file was written.
fn ensure_desktop(data: &std::path::Path, icon: &std::path::Path) -> bool {
    let desktop = data.join("applications/morpheus.desktop");
    let line = format!("Icon={}", icon.display());
    let out = match std::fs::read_to_string(&desktop) {
        Ok(text) => {
            let mut lines: Vec<String> = text.lines().map(|l| if l.starts_with("Icon=") { line.clone() } else { l.to_string() }).collect();
            if !lines.iter().any(|l| l.starts_with("StartupWMClass=")) {
                lines.push("StartupWMClass=morpheus".into());
            }
            let out = lines.join("\n") + "\n";
            if out == text {
                return false;
            }
            out
        }
        Err(_) => {
            let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "morpheus".into());
            format!("[Desktop Entry]\nType=Application\nName=Morpheus\nComment=Game launcher with per-game FPS limits and launch options\nExec={exe}\n{line}\nTerminal=false\nCategories=Game;\nStartupWMClass=morpheus\n")
        }
    };
    if std::fs::create_dir_all(desktop.parent().unwrap_or(data)).is_err() {
        return false;
    }
    std::fs::write(&desktop, out).is_ok()
}

/// `icons/hicolor/scalable/apps/morpheus.svg`: the picture wrapped in an SVG, so a theme lookup at any size (menu,
/// search results, task manager) finds the Morpheus icon instead of falling back to a generic one.
fn write_scalable(data: &std::path::Path) {
    let b64 = base64(ICON);
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"256\" height=\"256\" viewBox=\"0 0 256 256\"><image width=\"256\" height=\"256\" xlink:href=\"data:image/png;base64,{b64}\"/></svg>\n"
    );
    let dir = data.join("icons/hicolor/scalable/apps");
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join("morpheus.svg"), svg);
    }
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_the_standard_encoding() {
        assert_eq!(super::base64(b""), "");
        assert_eq!(super::base64(b"f"), "Zg==");
        assert_eq!(super::base64(b"fo"), "Zm8=");
        assert_eq!(super::base64(b"foo"), "Zm9v");
    }
}
