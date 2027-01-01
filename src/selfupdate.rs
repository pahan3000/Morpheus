//! Updates for Morpheus itself (Settings → Updates): only published GitHub releases count.
//! The installed commit is compared with the latest release's tag; updating builds that tag in
//! Morpheus's own copy of the source, so a developer's clone is never touched.

use eframe::egui::{self, RichText};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

const REPO_URL: &str = "https://github.com/pahan3000/Morpheus";

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Status {
    #[default]
    NotChecked,
    UpToDate,
    Available,
    Unknown,
    NoRelease,
    Failed,
}

struct State {
    status: Status,
    busy: bool,
    message: String,
    latest: String,
    latest_commit: String,
    notified: bool,
}

static STATE: Mutex<State> = Mutex::new(State { status: Status::NotChecked, busy: false, message: String::new(), latest: String::new(), latest_commit: String::new(), notified: false });

fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share/morpheus")
}

fn read(name: &str) -> Option<String> {
    let s = std::fs::read_to_string(data_dir().join(name)).ok()?.trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn git(dir: Option<&Path>, args: &[&str]) -> Result<String, String> {
    let mut c = Command::new("git");
    c.env("GIT_TERMINAL_PROMPT", "0").args(["-c", "http.lowSpeedLimit=1000", "-c", "http.lowSpeedTime=20"]);
    if let Some(d) = dir {
        c.arg("-C").arg(d);
    }
    let o = c.args(args).stdin(Stdio::null()).output().map_err(|e| format!("git: {e}"))?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&o.stderr).trim().to_string())
    }
}

/// Settings → Updates can follow the nightly pre-release instead of the published releases.
fn nightly() -> bool {
    read("update_channel").as_deref() == Some("nightly")
}

fn set_nightly(on: bool) {
    let _ = std::fs::create_dir_all(data_dir());
    let _ = std::fs::write(data_dir().join("update_channel"), if on { "nightly" } else { "stable" });
}

/// The tag to install on the chosen channel; none when nothing is published there.
fn wanted_release() -> Result<Option<String>, String> {
    if !nightly() {
        return latest_release();
    }
    let out = git(None, &["ls-remote", REPO_URL, "refs/tags/nightly"])?;
    Ok((!out.is_empty()).then(|| "nightly".to_string()))
}

/// The git clone Morpheus was last built from (to see whether it already contains a release).
fn built_from() -> PathBuf {
    read("source_repo").map(PathBuf::from).filter(|p| p.join(".git").exists()).unwrap_or_else(|| data_dir().join("repo"))
}

/// The tag in the address that `/releases/latest` redirects to; none without a release.
fn tag_from_redirect(url: &str) -> Option<String> {
    let tag = url.trim().split_once("/releases/tag/")?.1;
    let safe = !tag.is_empty() && !tag.starts_with('-') && tag.chars().all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c));
    safe.then(|| tag.to_string())
}

/// The newest published release (drafts and pre-releases do not count). Uses the web page's
/// redirect, which has no API rate limit.
fn latest_release() -> Result<Option<String>, String> {
    let o = Command::new("curl")
        .args(["-s", "--max-time", "20", "--proto", "=https", "-o", "/dev/null", "-w", "%{http_code} %{redirect_url}"])
        .arg(format!("{REPO_URL}/releases/latest"))
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    let out = String::from_utf8_lossy(&o.stdout);
    if !o.status.success() || !out.starts_with("302") {
        return Err("GitHub could not be reached. Check your internet connection.".into());
    }
    Ok(tag_from_redirect(&out))
}

fn tag_commit(tag: &str) -> Result<String, String> {
    let plain = format!("refs/tags/{tag}");
    let peeled = format!("{plain}^{{}}");
    let out = git(None, &["ls-remote", REPO_URL, &plain, &peeled])?;
    // an annotated tag lists its commit on the "^{}" line, which comes last
    out.lines().last().and_then(|l| l.split_whitespace().next()).map(str::to_string).ok_or_else(|| "The release has no tag.".into())
}

/// `contains_latest`: the installed build already includes GitHub's newest commit (e.g. it has
/// local commits on top of it).
fn compare(installed: Option<&str>, latest: &str, contains_latest: bool) -> Status {
    match installed {
        None => Status::Unknown,
        Some(i) if i == latest || contains_latest => Status::UpToDate,
        Some(_) => Status::Available,
    }
}

fn look() -> Result<(Status, String, String), String> {
    let Some(tag) = wanted_release()? else { return Ok((Status::NoRelease, String::new(), String::new())) };
    let latest = tag_commit(&tag)?;
    let installed = read("installed_commit");
    let contains = installed.as_deref().is_some_and(|i| git(Some(&built_from()), &["merge-base", "--is-ancestor", &latest, i]).is_ok());
    Ok((compare(installed.as_deref(), &latest, contains), tag, latest))
}

/// Check GitHub in the background. With `notify`, a desktop notification is sent once per run
/// when a newer version exists.
pub fn check(ctx: &egui::Context, notify: bool) {
    {
        let Ok(mut s) = STATE.lock() else { return };
        if s.busy {
            return;
        }
        s.busy = true;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let result = look();
        if let Ok(mut s) = STATE.lock() {
            s.busy = false;
            match result {
                Ok((status, tag, commit)) => {
                    s.latest_commit = commit;
                    s.status = status;
                    s.latest = tag;
                    s.message.clear();
                    if notify && status == Status::Available && !s.notified {
                        s.notified = true;
                        let _ = Command::new("notify-send").args(["Morpheus", "A new version is available: Settings → Updates."]).status();
                    }
                }
                Err(e) => {
                    s.status = Status::Failed;
                    s.message = e;
                }
            }
        }
        ctx.request_repaint();
    });
}

/// Get the release's source into Morpheus's own copy, then let install.sh build it (it opens
/// its own terminal).
fn get_and_build() -> Result<(), String> {
    let tag = wanted_release()?.ok_or("There is no release yet.")?;
    let dir = data_dir().join("repo");
    if !dir.join(".git").exists() {
        std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
        git(None, &["clone", REPO_URL, &dir.to_string_lossy()])?;
    } else {
        git(Some(&dir), &["fetch", "--tags", "--force", "origin"])?;
    }
    git(Some(&dir), &["checkout", "--force", "--detach", &format!("refs/tags/{tag}")])?;
    let mut child = Command::new("bash")
        .arg(dir.join("install.sh"))
        .current_dir(&dir)
        .env_remove("MORPHEUS_INSTALL_IN_TERM")
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn update(ctx: &egui::Context) {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let message = match get_and_build() {
            Ok(()) => "Building in a terminal window. When it says Done, close Morpheus and open it again.".to_string(),
            Err(e) => format!("Could not update, nothing changed: {e}"),
        };
        if let Ok(mut s) = STATE.lock() {
            s.busy = false;
            s.status = Status::NotChecked;
            s.message = message;
        }
        ctx.request_repaint();
    });
}

pub fn ui(ui: &mut egui::Ui) {
    ui.label(RichText::new("Morpheus").strong());
    ui.label("Get the newest Morpheus from GitHub. Updating downloads it and builds it in a terminal, which takes a few minutes.");
    let Ok(mut s) = STATE.lock() else { return };
    let mut channel = nightly();
    ui.add_enabled_ui(!s.busy, |ui| {
        egui::ComboBox::from_label("Update channel")
            .selected_text(if channel { "Nightly (newest, untested)" } else { "Stable" })
            .show_ui(ui, |ui| {
                let stable = ui.selectable_value(&mut channel, false, "Stable").changed();
                let night = ui.selectable_value(&mut channel, true, "Nightly (newest, untested)").changed();
                if stable || night {
                    set_nightly(channel);
                    s.status = Status::NotChecked;
                    s.message.clear();
                }
            });
    });
    let built = read("installed_commit").map(|c| c.chars().take(7).collect::<String>());
    ui.label(format!("Installed version: {}", built.as_deref().unwrap_or("unknown")));
    let (status, busy) = (s.status, s.busy);
    // a build that already contains the stable release can still go back to it
    let different = status == Status::UpToDate && read("installed_commit").is_some_and(|i| i != s.latest_commit);
    let available = if s.latest == "nightly" { "A newer nightly build is available.".to_string() } else { format!("Version {} is available.", s.latest) };
    ui.label(match status {
        Status::NotChecked => "",
        Status::UpToDate => "You are up to date.",
        Status::Available => available.as_str(),
        Status::NoRelease => "No release has been published yet.",
        Status::Unknown => "Can't tell which version is installed. Updating once fixes this.",
        Status::Failed => "Could not check.",
    });
    let (mut do_check, mut do_update) = (false, false);
    ui.horizontal(|ui| {
        do_check = ui.add_enabled(!busy, egui::Button::new("Check for a new version")).clicked();
        do_update = ui.add_enabled(!busy && (different || matches!(status, Status::Available | Status::Unknown)), egui::Button::new(if different { "Install this version" } else { "Update Morpheus" })).clicked();
        if busy {
            ui.spinner();
        }
    });
    if !s.message.is_empty() {
        ui.label(&s.message);
    }
    if do_update {
        s.busy = true;
        s.message.clear();
    }
    drop(s);
    if do_check {
        check(ui.ctx(), false);
    }
    if do_update {
        update(ui.ctx());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert_eq!(compare(None, "b", false), Status::Unknown);
        assert_eq!(compare(Some("b"), "b", false), Status::UpToDate);
        assert_eq!(compare(Some("c"), "b", true), Status::UpToDate);
        assert_eq!(compare(Some("a"), "b", false), Status::Available);
    }

    #[test]
    fn reads_release_tag() {
        assert_eq!(tag_from_redirect("302 https://github.com/a/b/releases/tag/1.0.1"), Some("1.0.1".into()));
        assert_eq!(tag_from_redirect("302 https://github.com/a/b/releases"), None);
        assert_eq!(tag_from_redirect("302 https://github.com/a/b/releases/tag/--x"), None);
    }
}
