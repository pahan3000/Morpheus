//! Cheat Engine's own Linux build: the download on cheatengine.org, unpacked into Morpheus's folder, with its
//! version and a check for a newer one.

use eframe::egui::{self, RichText};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

const PAGE: &str = "https://www.cheatengine.org/downloads.php";

#[derive(Clone, Default)]
struct State {
    /// newest version on the download page, and its zip
    latest: Option<(String, String)>,
    checked: bool,
    busy: Option<&'static str>,
    message: String,
}

static STATE: Mutex<State> = Mutex::new(State { latest: None, checked: false, busy: None, message: String::new() });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn dir() -> PathBuf {
    dirs::data_dir().unwrap_or_default().join("morpheus/cheatengine-linux")
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// The installed program, if there is one.
pub fn exe() -> Option<PathBuf> {
    let d = dir();
    let p = d.join(read(&d.join("morpheus-binary")));
    p.is_file().then_some(p)
}

fn installed() -> Option<String> {
    exe().map(|_| read(&dir().join("morpheus-version")))
}

/// (version, zip address) from the download page.
fn parse(page: &str) -> Option<(String, String)> {
    let digits = page.split("CheatEngineLinux").skip(1).find_map(|rest| {
        let n: String = rest.chars().take_while(char::is_ascii_digit).collect();
        (!n.is_empty() && rest[n.len()..].starts_with(".zip")).then_some(n)
    })?;
    // the link's text has the dotted version
    let named = page
        .split("Download Cheat Engine ")
        .skip(1)
        .filter_map(|r| r.split_once(" For Linux").map(|(v, _)| v))
        .find(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.'));
    let version = named.map_or_else(|| digits.chars().map(String::from).collect::<Vec<_>>().join("."), str::to_string);
    Some((version, format!("https://cheatengine.org/download/CheatEngineLinux{digits}.zip")))
}

fn run(cmd: &mut Command) -> Result<Vec<u8>, String> {
    let o = cmd.stdin(Stdio::null()).output().map_err(|e| format!("{}: {e}", cmd.get_program().to_string_lossy()))?;
    if o.status.success() {
        Ok(o.stdout)
    } else {
        Err(String::from_utf8_lossy(&o.stderr).trim().to_string())
    }
}

fn fetch_latest() -> Result<(String, String), String> {
    let page = run(Command::new("curl").args(["-fsSL", "--max-time", "30", PAGE]))?;
    parse(&String::from_utf8_lossy(&page)).ok_or_else(|| "No Linux download found on cheatengine.org".into())
}

/// The program inside the unpacked folder: an ELF file named cheatengine…, the x86_64 one first.
fn find_binary(root: &Path, depth: u32) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut folders = Vec::new();
    for e in std::fs::read_dir(root).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            folders.push(p);
            continue;
        }
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        let mut magic = [0u8; 4];
        let elf = std::fs::File::open(&p).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic)).is_ok() && magic == *b"\x7fELF";
        if name.starts_with("cheatengine") && !name.contains(".so") && elf {
            found.push(p);
        }
    }
    found.sort_by_key(|p| {
        let n = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        (!n.contains("x86_64"), n.len())
    });
    found.into_iter().next().or_else(|| (depth > 0).then(|| folders.iter().find_map(|d| find_binary(d, depth - 1))).flatten())
}

fn install(version: &str, url: &str) -> Result<(), String> {
    let to = dir();
    let new = to.with_extension("new");
    let zip = to.with_extension("zip");
    let _ = std::fs::remove_dir_all(&new);
    std::fs::create_dir_all(&new).map_err(|e| e.to_string())?;
    run(Command::new("curl").args(["-fsSL", "--max-time", "900", "-o"]).arg(&zip).arg(url))?;
    run(Command::new("unzip").args(["-q", "-o"]).arg(&zip).arg("-d").arg(&new))
        .or_else(|_| run(Command::new("bsdtar").arg("-xf").arg(&zip).arg("-C").arg(&new)))
        .or_else(|_| run(Command::new("python3").args(["-m", "zipfile", "-e"]).arg(&zip).arg(&new)))?;
    let _ = std::fs::remove_file(&zip);
    let bin = find_binary(&new, 3).ok_or("The download has no Linux program in it")?;
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    let rel = bin.strip_prefix(&new).map_err(|e| e.to_string())?.to_string_lossy().into_owned();
    std::fs::write(new.join("morpheus-binary"), rel).map_err(|e| e.to_string())?;
    std::fs::write(new.join("morpheus-version"), version).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&to);
    std::fs::rename(&new, &to).map_err(|e| e.to_string())
}

/// Checks the download page in the background; with `get` also downloads and installs what it finds.
fn start_job(ctx: &egui::Context, get: bool) {
    {
        let mut s = state();
        if s.busy.is_some() {
            return;
        }
        s.busy = Some(if get { "Downloading…" } else { "Checking for updates…" });
        s.checked = true;
        s.message.clear();
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let result = fetch_latest().and_then(|(v, url)| {
            state().latest = Some((v.clone(), url.clone()));
            if get { install(&v, &url) } else { Ok(()) }
        });
        let mut s = state();
        s.busy = None;
        s.message = result.err().unwrap_or_default();
        drop(s);
        ctx.request_repaint();
    });
}

pub fn download(ctx: &egui::Context) {
    start_job(ctx, true);
}

/// The version line with Download / Update and "Check for updates". Returns true when a download was asked for.
pub fn ui(ui: &mut egui::Ui) -> bool {
    if !state().checked {
        start_job(ui.ctx(), false);
    }
    let s = state().clone();
    let have = installed();
    let mut get = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(match &have {
            Some(v) => format!("Linux version {v}"),
            None => "Linux version not installed".into(),
        });
        if let Some(job) = s.busy {
            ui.spinner();
            ui.label(job);
            return;
        }
        let latest = s.latest.as_ref().map(|(v, _)| v.as_str());
        match (&have, latest) {
            (None, _) => get = ui.button(latest.map_or_else(|| "Download".into(), |v| format!("Download {v}"))).clicked(),
            (Some(h), Some(v)) if h != v => get = ui.button(format!("Update to {v}")).clicked(),
            (Some(_), Some(_)) => {
                ui.label(RichText::new("up to date").weak());
            }
            _ => {}
        }
        if ui.small_button("Check for updates").clicked() {
            start_job(ui.ctx(), false);
        }
    });
    if !s.message.is_empty() {
        ui.label(s.message);
    }
    get
}

/// Starts the Linux program, with the game's table when there is one.
pub fn launch(exe: &Path, table: Option<&Path>) -> Result<String, String> {
    let mut c = Command::new(exe);
    if let Some(d) = exe.parent() {
        c.current_dir(d);
    }
    if let Some(t) = table {
        c.arg(t);
    }
    let mut child = c.stdin(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok("Starting Cheat Engine".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_download_page_is_read() {
        let page = r#"<a href="x.exe">Download Cheat Engine 7.7</a> <a href="https://cheatengine.org/download/CheatEngineLinux7731.zip"><img>Download Cheat Engine 7.7.3.1 For Linux</a>"#;
        assert_eq!(parse(page), Some(("7.7.3.1".into(), "https://cheatengine.org/download/CheatEngineLinux7731.zip".into())));
        assert_eq!(parse("CheatEngineLinux773.zip").map(|p| p.0), Some("7.7.3".into()));
        assert_eq!(parse("nothing"), None);
    }

    #[test]
    fn the_program_is_found_in_a_subfolder() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("Cheat Engine");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("cheatengine-x86_64.exe"), b"MZ..").unwrap();
        std::fs::write(d.join("cheatengine-x86_64"), b"\x7fELF..").unwrap();
        assert_eq!(find_binary(t.path(), 3), Some(d.join("cheatengine-x86_64")));
    }
}
