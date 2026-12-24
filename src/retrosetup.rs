//! Gets RetroArch ready to use without opening its settings: menu pictures and font, controller profiles,
//! core names, game databases, one core per system, and a few friendly defaults. Only what is missing is
//! downloaded (from libretro's own build server), and the defaults are written once, so later changes made
//! inside RetroArch stay.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const FRONTEND: &str = "https://buildbot.libretro.com/assets/frontend";
const SYSTEM: &str = "https://buildbot.libretro.com/assets/system";
const CORES: &str = "https://buildbot.libretro.com/nightly/linux/x86_64/latest";
/// Written into the config folder once the defaults are in.
const MARK: &str = ".morpheus-defaults";

/// Where this RetroArch build keeps its files, and the folders it can load cores from.
pub struct Target {
    pub dir: PathBuf,
    pub cores: Vec<PathBuf>,
    /// The folder "Load Content" opens in.
    pub games: Option<String>,
}

fn has(dir: &Path, test: impl Fn(&Path) -> bool) -> bool {
    std::fs::read_dir(dir).is_ok_and(|rd| rd.flatten().any(|f| test(&f.path())))
}

fn has_ext(dir: &Path, ext: &str) -> bool {
    has(dir, |p| p.extension().is_some_and(|e| e == ext))
}

/// (archive, folder it unpacks into, is it there already)
fn packs(dir: &Path) -> Vec<(String, PathBuf, bool)> {
    let pack = |name: &str, sub: &str, there: &dyn Fn(&Path) -> bool| {
        let to = dir.join(sub);
        let ok = there(&to);
        (format!("{FRONTEND}/{name}.zip"), to, ok)
    };
    let mut v = vec![
        pack("assets", "assets", &|d| d.join("ozone").is_dir()),
        pack("autoconfig", "autoconfig", &|d| d.join("udev").is_dir()),
        pack("info", "info", &|d| has_ext(d, "info")),
        pack("database-rdb", "database/rdb", &|d| has_ext(d, "rdb")),
    ];
    // The PSP core needs these files (they are PPSSPP's own, not a console BIOS).
    let system = dir.join("system");
    let ppsspp = system.join("PPSSPP").is_dir();
    v.push((format!("{SYSTEM}/PPSSPP.zip"), system, ppsspp));
    v
}

/// The cores to fetch: one for every system that none of the installed cores can run.
fn missing_cores(t: &Target) -> Vec<&'static str> {
    let dirs: crate::retro::CoreDirs = t.cores.iter().map(|d| (d.clone(), d.clone())).collect();
    let mut out: Vec<&'static str> = Vec::new();
    for s in crate::retro::SYSTEMS {
        if crate::retro::find_core(s, &dirs).is_some() {
            continue;
        }
        // These two start without a console BIOS more readily than the list's first choice.
        let core = match s.platform {
            "Sony PlayStation" => "pcsx_rearmed",
            _ => s.cores[0],
        };
        if !out.contains(&core) && !out.iter().any(|c| s.cores.contains(c)) {
            out.push(core);
        }
    }
    out
}

/// Anything left to do?
pub fn needed(t: &Target) -> bool {
    !t.dir.join(MARK).is_file() || packs(&t.dir).iter().any(|p| !p.2) || !missing_cores(t).is_empty()
}

fn download(h: &crate::progress::Handle, url: &str, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    let part = to.join(".morpheus-download.zip");
    let got = crate::progress::run(
        h,
        Command::new("curl").args(["-fL", "--progress-bar", "--proto", "=https", "--proto-redir", "=https", "--retry", "2", "--connect-timeout", "20", "-o"]).arg(&part).arg(url),
        Duration::from_secs(120),
    );
    let done = got.and_then(|()| unzip(&part, to));
    let _ = std::fs::remove_file(&part);
    done
}

fn unzip(zip: &Path, to: &Path) -> Result<(), String> {
    let quiet = |c: &mut Command| c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    let ok = quiet(Command::new("unzip").arg("-oq").arg(zip).arg("-d").arg(to))
        || quiet(Command::new("bsdtar").arg("-xf").arg(zip).arg("-C").arg(to))
        || quiet(Command::new("python3").args(["-m", "zipfile", "-e"]).arg(zip).arg(to));
    if ok { Ok(()) } else { Err("could not unpack (install unzip)".into()) }
}

/// Downloads what is missing, then writes the settings. A failed download doesn't stop the others; it is
/// tried again at the next start.
pub fn run(h: &crate::progress::Handle, t: &Target) -> Result<(), String> {
    let mut failed: Vec<String> = Vec::new();
    for (url, to, there) in packs(&t.dir) {
        if !there {
            let name = url.rsplit('/').next().unwrap_or_default().to_string();
            h.stage(format!("Downloading {name}…"));
            if download(h, &url, &to).is_err() {
                failed.push(name);
            }
        }
    }
    let cores = missing_cores(t);
    for (i, core) in cores.iter().enumerate() {
        h.stage(format!("Downloading core {} of {}: {core}…", i + 1, cores.len()));
        if download(h, &format!("{CORES}/{core}_libretro.so.zip"), &t.dir.join("cores")).is_err() {
            failed.push(core.to_string());
        }
    }
    if running() {
        return Err("close RetroArch, then restart Morpheus to finish its setup".into());
    }
    h.stage("Writing the settings…");
    configure(t).map_err(|e| format!("could not write retroarch.cfg: {e}"))?;
    if failed.is_empty() { Ok(()) } else { Err(format!("could not download {} (tried again at the next start)", failed.join(", "))) }
}

/// RetroArch writes its settings back when it quits, which would undo ours.
fn running() -> bool {
    has(Path::new("/proc"), |p| std::fs::read_to_string(p.join("comm")).is_ok_and(|c| c.trim() == "retroarch"))
}

fn configure(t: &Target) -> std::io::Result<()> {
    std::fs::create_dir_all(&t.dir)?;
    let path = t.dir.join("retroarch.cfg");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let first = !t.dir.join(MARK).is_file();
    if first && !old.is_empty() {
        let backup = t.dir.join("retroarch.cfg.morpheus-backup");
        if !backup.exists() {
            std::fs::write(backup, &old)?;
        }
    }
    let new = edit(&old, t, first);
    if new != old {
        let tmp = t.dir.join("retroarch.cfg.morpheus-new");
        std::fs::write(&tmp, new)?;
        std::fs::rename(tmp, &path)?;
    }
    std::fs::write(t.dir.join(MARK), "1\n")
}

fn get<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"'))
    })
}

fn set(lines: &mut Vec<String>, key: &str, value: &str) {
    let line = format!("{key} = \"{value}\"");
    match lines.iter_mut().find(|l| l.split_once('=').is_some_and(|(k, _)| k.trim() == key)) {
        Some(l) => *l = line,
        None => lines.push(line),
    }
}

/// The new text of retroarch.cfg. `first`: also the preferences, which are set only once.
fn edit(old: &str, t: &Target, first: bool) -> String {
    let mut lines: Vec<String> = old.lines().map(str::to_string).collect();
    let resolve = |v: &str| -> PathBuf {
        if let Some(rest) = v.strip_prefix("~/") {
            dirs::home_dir().unwrap_or_default().join(rest)
        } else if let Some(rest) = v.strip_prefix(":/") {
            t.dir.join(rest)
        } else {
            PathBuf::from(v)
        }
    };
    // A folder setting is replaced only when the one in use has nothing in it and ours does.
    let mut folder = |key: &str, ours: PathBuf, good: &dyn Fn(&Path) -> bool| {
        let in_use = get(old, key).filter(|v| !v.is_empty() && *v != "default").map(resolve);
        if !in_use.is_some_and(|p| good(&p)) && good(&ours) {
            set(&mut lines, key, &ours.to_string_lossy());
        }
    };
    let d = &t.dir;
    folder("assets_directory", d.join("assets"), &|p| p.join("ozone").is_dir());
    folder("joypad_autoconfig_dir", d.join("autoconfig"), &|p| p.join("udev").is_dir());
    folder("libretro_info_path", d.join("info"), &|p| has_ext(p, "info"));
    folder("content_database_path", d.join("database/rdb"), &|p| has_ext(p, "rdb"));
    folder("libretro_directory", d.join("cores"), &|p| has_ext(p, "so"));
    folder("system_directory", d.join("system"), &|p| p.is_dir());
    if let Some(games) = &t.games {
        folder("rgui_browser_directory", PathBuf::from(games), &|p| p.is_dir());
    }
    if first {
        for (k, v) in [
            ("menu_driver", "ozone"),
            ("video_fullscreen", "true"),
            ("input_autodetect_enable", "true"),
            // L3 + R3 opens the menu; Start + Select, pressed twice, quits.
            ("input_menu_toggle_gamepad_combo", "2"),
            ("input_quit_gamepad_combo", "4"),
            ("quit_press_twice", "true"),
            // Menu entries that only get in the way.
            ("content_show_images", "false"),
            ("content_show_video", "false"),
            ("content_show_music", "false"),
            ("content_show_netplay", "false"),
            ("content_show_contentless_cores", "0"),
        ] {
            set(&mut lines, k, v);
        }
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(dir: &Path) -> Target {
        Target { dir: dir.into(), cores: vec![dir.join("cores")], games: None }
    }

    #[test]
    fn a_broken_folder_is_replaced_and_preferences_are_set_once() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("assets/ozone")).unwrap();
        let t = target(d.path());
        let new = edit("assets_directory = \"/nowhere\"\nmenu_driver = \"rgui\"\nkeep = \"me\"\n", &t, true);
        assert_eq!(get(&new, "assets_directory"), Some(d.path().join("assets").to_str().unwrap()));
        assert_eq!(get(&new, "menu_driver"), Some("ozone"));
        assert_eq!(get(&new, "keep"), Some("me"));
        // nothing downloaded there: the setting is left alone
        assert_eq!(get(&new, "joypad_autoconfig_dir"), None);
        assert_eq!(get(&edit("menu_driver = \"xmb\"\n", &t, false), "menu_driver"), Some("xmb"));
    }

    #[test]
    fn one_core_per_system_without_doubles() {
        let d = tempfile::tempdir().unwrap();
        let t = target(d.path());
        let all = missing_cores(&t);
        assert!(all.contains(&"pcsx_rearmed") && all.contains(&"genesis_plus_gx"));
        assert_eq!(all.iter().filter(|c| **c == "gambatte").count(), 1);
        std::fs::create_dir_all(d.path().join("cores")).unwrap();
        std::fs::write(d.path().join("cores/picodrive_libretro.so"), b"x").unwrap();
        // Genesis is covered now; Game Gear still needs genesis_plus_gx.
        assert!(missing_cores(&t).contains(&"genesis_plus_gx"));
    }
}
