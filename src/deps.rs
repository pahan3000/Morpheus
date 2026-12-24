//! The programs Morpheus calls (it has no libraries for them): which are missing, and installing them.
//!
//! Needs a package manager it knows (pacman, apt, dnf, zypper, xbps). System packages go through `pkexec` (a password
//! prompt); packages that only exist in the AUR (kdotool) go through paru / yay, else `cargo install`.

use crate::launch::find_in_path;
use std::process::{Command, Stdio};
use std::sync::Mutex;

pub struct Dep {
    pub bin: &'static str,
    /// What Morpheus uses it for.
    pub what: &'static str,
    /// Without it a feature stops working (`true`), or only gets less convenient (`false`).
    pub needed: bool,
    pub pacman: &'static str,
    pub apt: &'static str,
    pub dnf: &'static str,
    pub zypper: &'static str,
    pub xbps: &'static str,
}

pub const DEPS: &[Dep] = &[
    Dep { bin: "curl", what: "HowLongToBeat, artwork and update downloads", needed: true, pacman: "curl", apt: "curl", dnf: "curl", zypper: "curl", xbps: "curl" },
    Dep { bin: "flatpak", what: "downloading emulators", needed: false, pacman: "flatpak", apt: "flatpak", dnf: "flatpak", zypper: "flatpak", xbps: "flatpak" },
    Dep { bin: "wpctl", what: "volume (overlay and hotkeys)", needed: true, pacman: "wireplumber", apt: "wireplumber", dnf: "wireplumber", zypper: "wireplumber", xbps: "wireplumber" },
    Dep { bin: "pactl", what: "muting only the game (overlay mute button)", needed: false, pacman: "libpulse", apt: "pulseaudio-utils", dnf: "pulseaudio-utils", zypper: "pulseaudio-utils", xbps: "pulseaudio-utils" },
    Dep { bin: "kdotool", what: "tells the overlay's Guide button if the game is in front (KDE Wayland)", needed: false, pacman: "kdotool", apt: "", dnf: "", zypper: "", xbps: "" },
    Dep { bin: "xdotool", what: "minimize / restore game windows, fullscreen detection (X11 / XWayland)", needed: false, pacman: "xdotool", apt: "xdotool", dnf: "xdotool", zypper: "xdotool", xbps: "xdotool" },
    Dep { bin: "xprop", what: "fullscreen detection for the overlay", needed: false, pacman: "xorg-xprop", apt: "x11-utils", dnf: "xorg-x11-utils", zypper: "xprop", xbps: "xprop" },
    Dep { bin: "notify-send", what: "desktop notifications", needed: false, pacman: "libnotify", apt: "libnotify-bin", dnf: "libnotify", zypper: "libnotify-tools", xbps: "libnotify" },
    Dep { bin: "zenity", what: "file / folder pickers", needed: false, pacman: "zenity", apt: "zenity", dnf: "zenity", zypper: "zenity", xbps: "zenity" },
    Dep { bin: "7z", what: "unpacking trainers (.7z)", needed: false, pacman: "7zip", apt: "7zip", dnf: "p7zip", zypper: "7zip", xbps: "7zip" },
    Dep { bin: "unzip", what: "unpacking trainers (.zip)", needed: false, pacman: "unzip", apt: "unzip", dnf: "unzip", zypper: "unzip", xbps: "unzip" },
    Dep { bin: "xdg-open", what: "opening folders, links and files", needed: false, pacman: "xdg-utils", apt: "xdg-utils", dnf: "xdg-utils", zypper: "xdg-utils", xbps: "xdg-utils" },
    Dep { bin: "xrandr", what: "monitor list and refresh rates (X11 / XWayland)", needed: false, pacman: "xorg-xrandr", apt: "x11-xserver-utils", dnf: "xrandr", zypper: "xrandr", xbps: "xrandr" },
    Dep { bin: "python3", what: "building HelixSR and other tools from source", needed: false, pacman: "python", apt: "python3", dnf: "python3", zypper: "python3", xbps: "python3" },
    Dep { bin: "git", what: "building and updating tools", needed: false, pacman: "git", apt: "git", dnf: "git", zypper: "git", xbps: "git" },
    Dep { bin: "gdbus", what: "desktop integration (KDE / GNOME)", needed: false, pacman: "glib2", apt: "libglib2.0-bin", dnf: "glib2", zypper: "glib2-tools", xbps: "glib" },
    Dep { bin: "paplay", what: "achievement sounds", needed: false, pacman: "libpulse", apt: "pulseaudio-utils", dnf: "pulseaudio-utils", zypper: "pulseaudio-utils", xbps: "pulseaudio-utils" },
    Dep { bin: "pkexec", what: "installing missing programs from Morpheus (password prompt)", needed: false, pacman: "polkit", apt: "pkexec", dnf: "polkit", zypper: "polkit", xbps: "polkit" },
    Dep { bin: "mangohud", what: "FPS limiter and HUD", needed: false, pacman: "mangohud", apt: "mangohud", dnf: "mangohud", zypper: "mangohud", xbps: "MangoHud" },
];

/// Not in `DEPS`: it is only installed when asked for (the setup wizard's upscaler page).
pub const GOVERLAY: Dep = Dep { bin: "goverlay", what: "installing upscalers", needed: false, pacman: "goverlay", apt: "goverlay", dnf: "goverlay", zypper: "goverlay", xbps: "goverlay" };

pub fn present(d: &Dep) -> bool {
    find_in_path(d.bin).is_some() || (d.bin == "7z" && (find_in_path("7zz").is_some() || find_in_path("7za").is_some()))
}

pub fn missing() -> Vec<&'static Dep> {
    DEPS.iter().filter(|d| !present(d)).collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pm {
    Pacman,
    Apt,
    Dnf,
    Zypper,
    Xbps,
}

fn manager() -> Option<Pm> {
    if find_in_path("pacman").is_some() {
        Some(Pm::Pacman)
    } else if find_in_path("apt-get").is_some() {
        Some(Pm::Apt)
    } else if find_in_path("dnf").is_some() {
        Some(Pm::Dnf)
    } else if find_in_path("zypper").is_some() {
        Some(Pm::Zypper)
    } else if find_in_path("xbps-install").is_some() {
        Some(Pm::Xbps)
    } else {
        None
    }
}

static STATUS: Mutex<String> = Mutex::new(String::new());
static BUSY: Mutex<bool> = Mutex::new(false);

pub fn status() -> String {
    STATUS.lock().map(|s| s.clone()).unwrap_or_default()
}

pub fn busy() -> bool {
    BUSY.lock().map(|b| *b).unwrap_or(false)
}

fn say(s: impl Into<String>) {
    if let Ok(mut g) = STATUS.lock() {
        *g = s.into();
    }
}

fn run(cmd: &str, args: &[String]) -> Result<(), String> {
    let o = Command::new(cmd).args(args).stdin(Stdio::null()).output().map_err(|e| format!("{cmd}: {e}"))?;
    if o.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&o.stderr);
    let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("failed");
    Err(format!("{cmd}: {last}"))
}

/// Installs everything missing, in the background; `status()` says how it went. `ctx` is repainted at the end.
pub fn install_missing(ctx: eframe::egui::Context) {
    install(missing(), ctx);
}

/// The same for a chosen list of programs.
pub fn install(wanted: Vec<&'static Dep>, ctx: eframe::egui::Context) {
    if busy() {
        return;
    }
    if let Ok(mut b) = BUSY.lock() {
        *b = true;
    }
    say("Installing…");
    std::thread::spawn(move || {
        let result = install_now(&wanted);
        say(match result {
            Ok(m) => m,
            Err(e) => e,
        });
        if let Ok(mut b) = BUSY.lock() {
            *b = false;
        }
        ctx.request_repaint();
    });
}

fn install_now(wanted: &[&'static Dep]) -> Result<String, String> {
    let miss: Vec<&Dep> = wanted.iter().copied().filter(|d| !present(d)).collect();
    if miss.is_empty() {
        return Ok("Everything is installed".into());
    }
    let pm = manager().ok_or("No supported package manager (pacman, apt, dnf, zypper or xbps). Install the missing programs by hand.")?;
    let mut notes: Vec<String> = Vec::new();
    let mut official: Vec<String> = Vec::new();
    let mut aur: Vec<&str> = Vec::new();
    for d in &miss {
        let pkg = match pm {
            Pm::Pacman => d.pacman,
            Pm::Apt => d.apt,
            Pm::Dnf => d.dnf,
            Pm::Zypper => d.zypper,
            Pm::Xbps => d.xbps,
        };
        if pkg.is_empty() {
            notes.push(format!("{}: no package on this system", d.bin));
        } else {
            official.push(pkg.to_string());
        }
    }
    if !official.is_empty() {
        say(format!("Installing {} (a password prompt may appear)…", official.join(", ")));
        let mut args: Vec<String> = match pm {
            Pm::Pacman => vec!["pacman".into(), "-S".into(), "--needed".into(), "--noconfirm".into()],
            Pm::Apt => vec!["apt-get".into(), "install".into(), "-y".into()],
            Pm::Dnf => vec!["dnf".into(), "install".into(), "-y".into()],
            Pm::Zypper => vec!["zypper".into(), "--non-interactive".into(), "install".into()],
            Pm::Xbps => vec!["xbps-install".into(), "-Sy".into()],
        };
        args.extend(official.iter().cloned());
        let r = if find_in_path("pkexec").is_some() { run("pkexec", &args) } else { Err("pkexec isn't installed (polkit)".to_string()) };
        if let Err(e) = r {
            // pacman refuses the whole list when one name is unknown (kdotool is not in every repo): go one by one.
            if pm == Pm::Pacman {
                for p in &official {
                    let mut one = args[..4].to_vec();
                    one.push(p.clone());
                    if run("pkexec", &one).is_err() {
                        aur.push(Box::leak(p.clone().into_boxed_str()));
                    }
                }
            } else {
                return Err(e);
            }
        }
    }
    // Not in the repositories: the AUR through a helper, else cargo (kdotool is on crates.io).
    for p in aur {
        say(format!("Building {p} from the AUR / crates.io…"));
        let helper = ["paru", "yay"].into_iter().find(|h| find_in_path(h).is_some());
        let ok = match helper {
            Some(h) => run(h, &["-S".into(), "--needed".into(), "--noconfirm".into(), p.to_string()]).is_ok(),
            None => false,
        };
        if !ok && p == "kdotool" && find_in_path("cargo").is_some() {
            let root = dirs::home_dir().map(|h| h.join(".local")).unwrap_or_default();
            if run("cargo", &["install".into(), "kdotool".into(), "--root".into(), root.display().to_string()]).is_ok() {
                continue;
            }
        } else if ok {
            continue;
        }
        notes.push(format!("{p}: not installed (needs an AUR helper such as paru / yay, or cargo)"));
    }
    let still: Vec<&str> = wanted.iter().filter(|d| !present(d)).map(|d| d.bin).collect();
    if still.is_empty() {
        Ok("All installed".into())
    } else {
        notes.push(format!("still missing: {}", still.join(", ")));
        Err(notes.join("; "))
    }
}
