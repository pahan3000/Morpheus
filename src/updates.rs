//! Update checks and installs for the upscaler files (OptiScaler), ReShade, GE-Proton and Proton-CachyOS, done by Morpheus
//! itself: GOverlay never has to be opened. ReShade (and its shaders) reuse the library downloader in
//! `reshade.rs`; OptiScaler and GE-Proton are installed here.
//!
//! The OptiScaler folders are GOverlay's own (`<data>/goverlay/optiscaler-stable|edge`), so a build installed
//! here is the one bgmod uses. Only an already installed channel is updated (the first install brings extra
//! files and choices that stay GOverlay's job), and the old folder is kept as `<folder>.morpheus-backup`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use serde_json::Value;

use crate::progress::Handle;

const MANIFEST: &str = "https://raw.githubusercontent.com/benjamimgois/OptiScaler-builds/nightly-action/versions.json";
const GE_FEED: &str = "https://github.com/GloriousEggroll/proton-ge-custom/releases.atom";
const GE_DOWNLOAD: &str = "https://github.com/GloriousEggroll/proton-ge-custom/releases/download";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    OptiStable,
    OptiEdge,
    Reshade,
    ProtonGe,
    ProtonCachy,
    HelixSr,
    DittoSr,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub kind: Kind,
    pub name: String,
    pub installed: String,
    pub latest: String,
    /// Where the new build comes from (the archive for OptiScaler and GE-Proton, empty for ReShade).
    pub url: String,
    /// GE-Proton only: the checksum file next to the archive.
    pub sum_url: String,
    /// Whether the component is installed. Not-installed ones are listed too, with an Install button.
    pub present: bool,
}

impl Item {
    /// Stable key for "already told the user about this version".
    pub fn id(&self) -> &'static str {
        match self.kind {
            Kind::OptiStable => "opti-stable",
            Kind::OptiEdge => "opti-edge",
            Kind::Reshade => "reshade",
            Kind::ProtonGe => "ge-proton",
            Kind::ProtonCachy => "proton-cachyos",
            Kind::HelixSr => "helixsr",
            Kind::DittoSr => "dittosr",
        }
    }

    /// True when the component is on this machine (an empty version with `present` set means "installed, version unknown").
    pub fn is_installed(&self) -> bool {
        self.present
    }

    pub fn outdated(&self) -> bool {
        if !self.present {
            return false;
        }
        match self.kind {
            // a build imported by hand ("custom (...)") is the user's own choice
            Kind::OptiStable | Kind::OptiEdge => !self.installed.is_empty() && !self.installed.starts_with("custom") && self.installed != self.latest,
            Kind::Reshade => !self.installed.is_empty() && version_key(&self.latest) > version_key(&self.installed),
            Kind::ProtonGe | Kind::ProtonCachy => version_key(&self.latest) > version_key(&self.installed),
            // an unknown version (installed by hand or by GOverlay) is not nagged about
            Kind::HelixSr | Kind::DittoSr => !self.installed.is_empty() && version_key(&self.latest) > version_key(&self.installed),
        }
    }
}

/// The numbers of a version name, to compare "GE-Proton10-3" with "GE-Proton9-27" or "6.1.1" with "6.0.2".
pub fn version_key(s: &str) -> Vec<u32> {
    s.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).filter_map(|p| p.parse().ok()).collect()
}

fn get(url: &str) -> Option<String> {
    let ua = concat!("Morpheus/", env!("CARGO_PKG_VERSION"), " (desktop game launcher)");
    let out = Command::new("curl").args(["-fsSL", "--max-time", "25", "-A", ua, url]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

// ---------------------------------------------------------------- OptiScaler

/// (channel, version, url) for the stable and edge builds, from the builds manifest GOverlay reads too.
pub fn parse_manifest(json: &str) -> Vec<(Kind, String, String)> {
    let Ok(v) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    [("stable", Kind::OptiStable), ("edge", Kind::OptiEdge)]
        .into_iter()
        .filter_map(|(k, kind)| {
            let e = &v[k];
            Some((kind, e["version"].as_str()?.to_string(), e["url"].as_str().filter(|u| u.starts_with("https://"))?.to_string()))
        })
        .collect()
}

fn opti_name(kind: Kind) -> &'static str {
    if kind == Kind::OptiEdge { "optiscaler-edge" } else { "optiscaler-stable" }
}

/// The folder of an installed channel (it has `OptiScaler.dll`).
fn opti_dir(kind: Kind) -> Option<PathBuf> {
    crate::goverlay::base_dir().map(|b| b.join(opti_name(kind))).filter(|d| d.join("OptiScaler.dll").is_file())
}

/// Where a channel is installed to: GOverlay's folder, made when GOverlay was never opened.
fn opti_target(kind: Kind) -> Option<PathBuf> {
    let base = crate::goverlay::base_dir().or_else(|| dirs::data_dir().map(|d| d.join("goverlay")))?;
    Some(base.join(opti_name(kind)))
}

/// A key of `goverlay.vars` (case-insensitive, `key=value` lines).
pub fn vars_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        k.trim().eq_ignore_ascii_case(key).then(|| v.trim().to_string())
    })
}

/// The text of `goverlay.vars` with one key set (replaced in place, or added).
pub fn set_var(text: &str, key: &str, value: &str) -> String {
    let mut done = false;
    let mut lines: Vec<String> = text
        .lines()
        .map(|l| match l.split_once('=') {
            Some((k, _)) if k.trim().eq_ignore_ascii_case(key) => {
                done = true;
                format!("{key}={value}")
            }
            _ => l.to_string(),
        })
        .collect();
    if !done {
        lines.push(format!("{key}={value}"));
    }
    lines.join("\n") + "\n"
}

fn check_opti(out: &mut Vec<Item>) {
    let Some(json) = get(MANIFEST) else { return };
    for (kind, latest, url) in parse_manifest(&json) {
        let dir = opti_dir(kind);
        let vars = dir.as_ref().map(|d| std::fs::read_to_string(d.join("goverlay.vars")).unwrap_or_default()).unwrap_or_default();
        let installed = vars_value(&vars, "OptiScalerVersion").unwrap_or_default();
        let name = if kind == Kind::OptiEdge { "OptiScaler nightly (edge)" } else { "OptiScaler stable" };
        out.push(Item { kind, name: name.into(), installed, latest, url, sum_url: String::new(), present: dir.is_some() });
    }
}

/// Files bgmod keeps from the old folder: fakenvapi comes from its own newer download.
const KEEP: [&str; 3] = ["fakenvapi.dll", "fakenvapi.ini", "nvapi64.dll"];

/// Puts the files of a freshly unpacked build over `dest`; the files in `KEEP` that `dest` has are left
/// alone, and the FSR4 scratch folders GOverlay deletes after unpacking are not copied.
pub fn overlay(src: &Path, dest: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dest)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let name = e.file_name();
        let lower = name.to_string_lossy().to_lowercase();
        let to = dest.join(&name);
        if e.file_type()?.is_dir() {
            if lower == "fsr4_latest" || lower == "fsr4_int8" {
                continue;
            }
            overlay(&e.path(), &to)?;
        } else {
            if KEEP.contains(&lower.as_str()) && to.exists() {
                continue;
            }
            let _ = std::fs::remove_file(&to); // replaces the file, so a hard-linked backup stays as it was
            std::fs::copy(e.path(), &to)?;
        }
    }
    Ok(())
}

fn find_7z() -> Option<&'static str> {
    ["7z", "7zz", "7za"].into_iter().find(|b| crate::launch::find_in_path(b).is_some())
}

fn install_opti(item: &Item, h: &Handle) -> Result<String, String> {
    let dir = opti_target(item.kind).ok_or("no place to install OptiScaler to was found")?;
    let fresh = !dir.join("OptiScaler.dll").is_file();
    let sevenz = find_7z().ok_or("7z isn't installed (package 7zip or p7zip), needed to unpack OptiScaler")?;
    let tmp = std::env::temp_dir().join(format!("morpheus-opti-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let result = (|| {
        let archive = tmp.join("opti.7z");
        crate::progress::download(h, &item.url, &archive, &item.name)?;
        h.stage("Unpacking…");
        h.frac(None);
        let x = tmp.join("x");
        crate::progress::run(h, Command::new(sevenz).arg("x").arg("-y").arg(format!("-o{}", x.display())).arg(&archive), std::time::Duration::from_secs(120))?;
        // nightly has OptiScaler.dll at the top next to an OptiScaler folder of libraries; only look inside
        // that folder when the top has no DLL (a build wrapped in one folder)
        let src = if x.join("OptiScaler.dll").is_file() { x.clone() } else { x.join("OptiScaler") };
        if !src.join("OptiScaler.dll").is_file() {
            return Err("the download doesn't contain OptiScaler.dll".to_string());
        }
        h.stage("Installing…");
        let backup = dir.with_file_name(format!("{}.morpheus-backup", dir.file_name().unwrap_or_default().to_string_lossy()));
        let _ = std::fs::remove_dir_all(&backup);
        if fresh {
            // first install: nothing to back up, and nothing to put back if it fails
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            overlay(&src, &dir).map_err(|e| format!("installing failed ({e})"))?;
            let vars = dir.join("goverlay.vars");
            let text = std::fs::read_to_string(&vars).unwrap_or_default();
            std::fs::write(&vars, set_var(&text, "OptiScalerVersion", &item.latest)).map_err(|e| e.to_string())?;
            return Ok(format!("{} {} installed in {}", item.name, item.latest, dir.display()));
        }
        // hard links: the backup costs no space, and `overlay` replaces files instead of writing into them
        if !Command::new("cp").arg("-al").arg(&dir).arg(&backup).status().is_ok_and(|s| s.success()) {
            return Err("could not make a backup of the current build".into());
        }
        if let Err(e) = overlay(&src, &dir) {
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::rename(&backup, &dir);
            return Err(format!("installing failed, the old build was put back ({e})"));
        }
        let vars = dir.join("goverlay.vars");
        let text = std::fs::read_to_string(&vars).unwrap_or_default();
        std::fs::write(&vars, set_var(&text, "OptiScalerVersion", &item.latest)).map_err(|e| e.to_string())?;
        Ok(format!("{} is now {} (the old one is kept as {})", item.name, item.latest, backup.display()))
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

// ---------------------------------------------------------------- GE-Proton

/// The tag of the newest release in GitHub's release feed (no API limits, unlike api.github.com).
pub fn parse_atom_tag(xml: &str) -> Option<String> {
    let rest = &xml[xml.find("/releases/tag/")? + "/releases/tag/".len()..];
    let tag = &rest[..rest.find('"')?];
    (tag.starts_with("GE-Proton") && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_')).then(|| tag.to_string())
}

fn tools_dir() -> Option<PathBuf> {
    crate::steam::steam_roots().into_iter().next().map(|r| r.join("compatibilitytools.d"))
}

/// The newest GE-Proton folder name in the places Steam looks for custom tools.
fn installed_ge() -> Option<String> {
    let mut dirs: Vec<PathBuf> = crate::steam::steam_roots().iter().map(|r| r.join("compatibilitytools.d")).collect();
    if let Some(h) = dirs::home_dir() {
        dirs.push(h.join(".steam/root/compatibilitytools.d"));
    }
    dirs.iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .flatten()
        // GE-Proton 11 unpacks into "GE-Proton11-19-x86_64": the architecture is not part of the version
        .map(|e| e.file_name().to_string_lossy().trim_end_matches("-x86_64").trim_end_matches("-aarch64").to_string())
        .filter(|n| n.starts_with("GE-Proton"))
        .max_by_key(|n| version_key(n))
}

/// `(archive url, checksum url)` of a GE-Proton release from its file list page. Since GE-Proton 11 the files carry
/// the architecture (`GE-Proton11-19-x86_64.tar.gz`); older releases have the plain `GE-Proton10-3.tar.gz`.
pub fn ge_assets(html: &str, tag: &str) -> Option<(String, String)> {
    let base = format!("/GloriousEggroll/proton-ge-custom/releases/download/{tag}/");
    let has = |name: &str| html.split('"').any(|h| h == format!("{base}{name}"));
    [format!("{tag}-x86_64"), tag.to_string()].into_iter().find(|n| has(&format!("{n}.tar.gz"))).map(|n| (format!("https://github.com{base}{n}.tar.gz"), format!("https://github.com{base}{n}.sha512sum")))
}

fn check_ge(out: &mut Vec<Item>) {
    let installed = installed_ge();
    let Some(tag) = get(GE_FEED).and_then(|x| parse_atom_tag(&x)) else { return };
    let listed = get(&format!("https://github.com/GloriousEggroll/proton-ge-custom/releases/expanded_assets/{tag}")).and_then(|h| ge_assets(&h, &tag));
    // the page not answering: the x86_64 name current releases use
    let (url, sum_url) = listed.unwrap_or_else(|| (format!("{GE_DOWNLOAD}/{tag}/{tag}-x86_64.tar.gz"), format!("{GE_DOWNLOAD}/{tag}/{tag}-x86_64.sha512sum")));
    out.push(Item { kind: Kind::ProtonGe, name: "GE-Proton".into(), present: installed.is_some(), installed: installed.unwrap_or_default(), latest: tag, url, sum_url });
}

fn install_ge(item: &Item, h: &Handle) -> Result<String, String> {
    let dest = tools_dir().ok_or("Steam's compatibilitytools.d folder wasn't found")?;
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let tmp = std::env::temp_dir().join(format!("morpheus-ge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let result = (|| {
        let file = item.url.rsplit('/').next().unwrap_or("ge.tar.gz").to_string();
        let archive = tmp.join(&file);
        crate::progress::download(h, &item.url, &archive, &item.latest)?;
        h.stage("Checking the download…");
        h.frac(None);
        let sums = get(&item.sum_url).ok_or("could not fetch the checksum")?;
        let want = sums.split_whitespace().next().unwrap_or("").to_lowercase();
        let got = Command::new("sha512sum").arg(&archive).output().map_err(|e| format!("sha512sum: {e}"))?;
        let got = String::from_utf8_lossy(&got.stdout).split_whitespace().next().unwrap_or("").to_lowercase();
        if want.len() != 128 || want != got {
            return Err("the download doesn't match its checksum, nothing was installed".into());
        }
        h.stage("Unpacking…");
        crate::progress::run(h, Command::new("tar").arg("-xf").arg(&archive).arg("-C").arg(&dest), std::time::Duration::from_secs(900))?;
        Ok(format!("{} installed in {} (choose it in Steam's compatibility list or Morpheus's Proton setting)", item.latest, dest.display()))
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

// ---------------------------------------------------------------- Proton-CachyOS

/// `11.0-20261204` out of a release tag (`cachyos-11.0-20261204-slr`) or an unpacked folder
/// (`proton-cachyos-11.0-20261204-slr-x86_64`). Undated folders (the distro's package) give nothing.
pub fn cachy_version(name: &str) -> Option<String> {
    let rest = name.strip_prefix("proton-cachyos-").or_else(|| name.strip_prefix("cachyos-"))?;
    let mut parts = rest.split('-');
    let (base, date) = (parts.next()?, parts.next()?);
    let ok = base.chars().all(|c| c.is_ascii_digit() || c == '.') && date.len() == 8 && date.chars().all(|c| c.is_ascii_digit());
    ok.then(|| format!("{base}-{date}"))
}

/// The build in one compatibility tool folder. Its `version` file (`<time> cachyos-11.0-...`) also
/// works for folders named without a version, such as `Proton-CachyOS Latest`.
fn folder_version(dir: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(dir.join("version"))
        .ok()
        .and_then(|t| t.split_whitespace().find_map(cachy_version))
        .or_else(|| cachy_version(&dir.file_name()?.to_string_lossy()))
}

fn installed_cachy() -> Option<String> {
    let mut dirs: Vec<PathBuf> = crate::steam::steam_roots().iter().map(|r| r.join("compatibilitytools.d")).collect();
    if let Some(h) = dirs::home_dir() {
        dirs.push(h.join(".steam/root/compatibilitytools.d"));
    }
    dirs.iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .flatten()
        .filter_map(|e| folder_version(&e.path()))
        .max_by_key(|v| version_key(v))
}

/// The newest stable release. Only the plain x86_64 build is taken: it runs on every 64-bit CPU,
/// while the v3 and v4 builds do not.
fn check_cachy(out: &mut Vec<Item>) {
    const REPO: &str = "https://github.com/CachyOS/proton-cachyos/releases";
    // "latest" skips the nightly and experimental pre-releases
    let Some(page) = get(&format!("{REPO}/latest")) else { return };
    let Some(tag) = page.split("expanded_assets/").nth(1).and_then(|r| r.split('"').next()) else { return };
    let Some(version) = cachy_version(tag) else { return };
    let file = format!("proton-{tag}-x86_64");
    let installed = installed_cachy();
    out.push(Item {
        kind: Kind::ProtonCachy,
        name: "Proton-CachyOS".into(),
        present: installed.is_some(),
        installed: installed.unwrap_or_default(),
        latest: version,
        url: format!("{REPO}/download/{tag}/{file}.tar.xz"),
        sum_url: format!("{REPO}/download/{tag}/{file}.sha512sum"),
    });
}

// ---------------------------------------------------------------- ReShade

fn check_reshade(out: &mut Vec<Item>) {
    let lib = crate::reshade::Library::open();
    let present = lib.is_installed();
    let installed = lib.version().filter(|_| present).unwrap_or_default();
    let Some(latest) = crate::reshade::latest_remote() else { return };
    out.push(Item { kind: Kind::Reshade, name: "ReShade and shaders".into(), installed, latest, url: String::new(), sum_url: String::new(), present });
}

// ---------------------------------------------------------------- HelixSR and DittoSR (GitHub releases)

/// `(tag, zip url)` of the newest release of `owner/repo`, from GitHub's API (one call, only when the list is checked).
pub fn parse_release(json: &str, repo_hint: Option<&str>) -> Option<(String, String)> {
    let v: Value = serde_json::from_str(json).ok()?;
    let tag = v["tag_name"].as_str()?.to_string();
    let zips: Vec<&str> = v["assets"]
        .as_array()?
        .iter()
        .filter_map(|a| a["browser_download_url"].as_str())
        .filter(|u| u.starts_with("https://") && u.to_lowercase().ends_with(".zip"))
        .collect();
    // the package named after the project wins over any other zip (a release may carry tools or samples too)
    let url = zips
        .iter()
        .find(|u| repo_hint.is_some_and(|h| u.rsplit('/').next().unwrap_or("").to_lowercase().contains(&h.to_lowercase())))
        .or(zips.first())
        .map(|u| u.to_string())
        // no uploaded asset: the source archive of the tag
        .or_else(|| v["zipball_url"].as_str().filter(|u| u.starts_with("https://")).map(str::to_string))?;
    Some((tag, url))
}

/// The first `.zip` a release page links under `/releases/download/` (the page GitHub shows for a tag's files).
pub fn zip_from_assets_html(html: &str, repo: &str) -> Option<String> {
    let prefix = format!("/{repo}/releases/download/");
    html.split('"')
        .filter(|h| h.starts_with(&prefix) && h.to_lowercase().ends_with(".zip") && !h.contains(' '))
        .map(|h| format!("https://github.com{h}"))
        .next()
}

/// The newest release of `owner/repo`. GitHub's API first (one call); when it refuses (its limit for
/// anonymous callers is low, and it answers 403 then), the release feed and the tag's file list page, which
/// have no such limit. A release without an uploaded zip falls back to the tag's source archive.
fn latest_release(repo: &str) -> Option<(String, String)> {
    if let Some(r) = get(&format!("https://api.github.com/repos/{repo}/releases/latest")).and_then(|j| parse_release(&j, repo.rsplit('/').next())) {
        return Some(r);
    }
    let feed = get(&format!("https://github.com/{repo}/releases.atom"))?;
    let marker = format!("/{repo}/releases/tag/");
    let rest = &feed[feed.find(&marker)? + marker.len()..];
    let tag = rest[..rest.find('"')?].to_string();
    if tag.is_empty() || !tag.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_')) {
        return None;
    }
    let url = get(&format!("https://github.com/{repo}/releases/expanded_assets/{tag}"))
        .and_then(|h| zip_from_assets_html(&h, repo))
        .unwrap_or_else(|| format!("https://github.com/{repo}/archive/refs/tags/{tag}.zip"));
    Some((tag, url))
}

const HELIX_REPO: &str = "lonewolf0622/HelixSR";
const DITTO_REPO: &str = "Vancete/DittoSR";
const VERSION_FILE: &str = ".morpheus-version";

fn helix_home() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("morpheus/helixsr"))
}

fn ditto_home() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("morpheus/dittosr"))
}

/// The version Morpheus wrote when it installed `dir` ("" when it was installed some other way).
fn stamped(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(VERSION_FILE)).map(|t| t.trim().to_string()).unwrap_or_default()
}

/// Tag and zip address of HelixSR's newest release.
pub fn latest_helixsr() -> Option<(String, String)> {
    latest_release(HELIX_REPO)
}

fn check_helix(out: &mut Vec<Item>) {
    let Some(dir) = crate::goverlay::base_dir().map(|b| b.join("optiscaler-helixsr")) else { return };
    if !dir.is_dir() {
        return;
    }
    let Some((latest, url)) = latest_release(HELIX_REPO) else { return };
    let installed = crate::hlxvk::installed_version(&dir);
    out.push(Item { kind: Kind::HelixSr, name: "HelixSR".into(), installed, latest, url, sum_url: String::new(), present: true });
}

fn check_ditto(out: &mut Vec<Item>) {
    let Some((latest, url)) = latest_release(DITTO_REPO) else { return };
    let home = ditto_home();
    let on_disk = home.as_ref().is_some_and(|h| crate::dittosr::find_in(std::slice::from_ref(h)).is_some());
    // DittoSR is built into Morpheus, so it is always "installed"; a downloaded newer build is stamped
    let installed = home.as_ref().map(|h| stamped(h)).filter(|v| !v.is_empty() && on_disk).unwrap_or_else(|| crate::dittosr::BUNDLED_VERSION.to_string());
    out.push(Item { kind: Kind::DittoSr, name: "DittoSR".into(), installed, latest, url, sum_url: String::new(), present: true });
}

/// Unpacks a zip into `dest` (`unzip`, else `7z`).
fn unzip(h: &Handle, zip: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    if crate::launch::find_in_path("unzip").is_some() {
        crate::progress::run(h, Command::new("unzip").arg("-q").arg("-o").arg(zip).arg("-d").arg(dest), std::time::Duration::from_secs(180))
    } else if let Some(sz) = find_7z() {
        crate::progress::run(h, Command::new(sz).arg("x").arg("-y").arg(format!("-o{}", dest.display())).arg(zip), std::time::Duration::from_secs(180))
    } else {
        Err("neither unzip nor 7z is installed (Settings → Dependencies)".into())
    }
}

/// Downloads the release zip and replaces `home` with its contents (the old folder is kept as `<home>.morpheus-backup`).
fn install_zip(item: &Item, h: &Handle, home: PathBuf, must_have: &dyn Fn(&Path) -> bool) -> Result<String, String> {
    let tmp = std::env::temp_dir().join(format!("morpheus-zip-{}-{}", item.id(), std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let result = (|| {
        let zip = tmp.join("pkg.zip");
        crate::progress::download(h, &item.url, &zip, &item.name)?;
        h.stage("Unpacking…");
        h.frac(None);
        let x = tmp.join("x");
        unzip(h, &zip, &x)?;
        // a zip often has one folder around everything
        let mut root = x.clone();
        if let Ok(rd) = std::fs::read_dir(&x) {
            let v: Vec<_> = rd.flatten().collect();
            if v.len() == 1 && v[0].path().is_dir() {
                root = v[0].path();
            }
        }
        if !must_have(&root) && !must_have(&x) {
            return Err("the download doesn't hold the expected files, nothing was installed".into());
        }
        let root = if must_have(&root) { root } else { x.clone() };
        h.stage("Installing…");
        let backup = home.with_file_name(format!("{}.morpheus-backup", home.file_name().unwrap_or_default().to_string_lossy()));
        if home.is_dir() {
            let _ = std::fs::remove_dir_all(&backup);
            std::fs::rename(&home, &backup).map_err(|e| format!("could not move the old copy aside: {e}"))?;
        }
        if let Some(parent) = home.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let moved = Command::new("cp").arg("-a").arg(&root).arg(&home).status().is_ok_and(|s| s.success());
        if !moved {
            let _ = std::fs::remove_dir_all(&home);
            if backup.is_dir() {
                let _ = std::fs::rename(&backup, &home);
            }
            return Err("copying the files failed, the old copy was put back".into());
        }
        std::fs::write(home.join(VERSION_FILE), &item.latest).map_err(|e| e.to_string())?;
        Ok(format!("{} {} installed in {}", item.name, item.latest, home.display()))
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

#[allow(dead_code)]
fn install_helix(item: &Item, h: &Handle) -> Result<String, String> {
    let home = helix_home().ok_or("no data folder")?;
    let msg = install_zip(item, h, home, &|d| d.join(crate::hlxvk::SCRIPT).is_file())?;
    Ok(format!("{msg}. Run its one-time build (it fetches NVIDIA's DLSS DLL) with Settings → Upscaler → Build Vulkan kernels / DirectX 12 bridge."))
}

fn install_ditto(item: &Item, h: &Handle) -> Result<String, String> {
    let home = ditto_home().ok_or("no data folder")?;
    install_zip(item, h, home, &|d| crate::dittosr::find_in(&[d.to_path_buf()]).is_some())
}

// ---------------------------------------------------------------- what GOverlay manages (shown, never changed)

/// One upscaler component GOverlay installs and updates. Morpheus only shows what is on disk.
#[derive(Clone, Debug)]
pub struct Managed {
    pub kind: Option<Kind>,
    pub name: &'static str,
    /// Version found on disk, "" when the component doesn't record one.
    pub version: String,
    pub found: bool,
    /// When no version is recorded: the date the files were last changed ("" when unknown).
    pub changed: String,
}

/// Every `key=value` line of the `goverlay.vars` files in GOverlay's folder and the folders directly in it,
/// the key reduced to lower-case letters and digits.
fn gov_vars(base: &Path) -> Vec<(String, String)> {
    let mut dirs = vec![base.to_path_buf()];
    if let Ok(rd) = std::fs::read_dir(base) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                dirs.push(e.path());
            }
        }
    }
    let mut out = Vec::new();
    for d in dirs {
        let Ok(text) = std::fs::read_to_string(d.join("goverlay.vars")) else { continue };
        for l in text.lines() {
            if let Some((k, v)) = l.split_once('=') {
                let k: String = k.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect();
                let v = v.trim().trim_matches('"').trim().to_string();
                if !v.is_empty() {
                    out.push((k, v));
                }
            }
        }
    }
    out
}

/// A recorded version: a `...version...` key of the vars files that also holds `needle`.
fn var_version(vars: &[(String, String)], needle: &str) -> String {
    vars.iter().find(|(k, _)| k.contains("version") && k.contains(needle)).map(|(_, v)| v.clone()).unwrap_or_default()
}

/// The first file or folder called one of `names` (case-insensitive) in `dir`, looking `depth` levels down.
/// The per-game profiles and logs are skipped.
fn find_named(dir: &Path, depth: u32, names: &[&str]) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut subs = Vec::new();
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_lowercase();
        if names.contains(&n.as_str()) {
            return Some(e.path());
        }
        if e.path().is_dir() && !matches!(n.as_str(), "gameconfig" | "logs" | "cache") {
            subs.push(e.path());
        }
    }
    if depth == 0 {
        return None;
    }
    subs.sort();
    subs.into_iter().find_map(|s| find_named(&s, depth - 1, names))
}

/// The date a file or folder was last changed, "" when unknown.
fn changed_on(p: &Path) -> String {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| crate::achievements::date(d.as_secs()))
        .unwrap_or_default()
}

/// A version number written in a small text file (`VERSION`, `version.txt` ...), or a `...VERSION=x.y.z` line of a script.
fn version_in_dir(dir: &Path) -> String {
    for f in ["VERSION", "version", "version.txt", "VERSION.txt", ".morpheus-version"] {
        if let Ok(t) = std::fs::read_to_string(dir.join(f)) {
            let t = t.trim();
            if !t.is_empty() && t.len() < 40 && !t.contains('\n') {
                return t.trim_start_matches('v').to_string();
            }
        }
    }
    String::new()
}

fn version_in_script(path: &Path) -> String {
    use std::io::Read;
    let mut buf = vec![0u8; 16 * 1024];
    let n = std::fs::File::open(path).and_then(|mut f| f.read(&mut buf)).unwrap_or(0);
    let text = String::from_utf8_lossy(&buf[..n]).into_owned();
    regex::Regex::new(r#"(?im)^\s*(?:export\s+)?[A-Za-z_]*VERSION[A-Za-z_]*\s*=\s*["']?v?(\d[\w.\-]*)"#)
        .ok()
        .and_then(|re| re.captures(&text).map(|c| c[1].to_string()))
        .unwrap_or_default()
}

/// The version number inside a folder's name ("helixsr-3.4.0" -> "3.4.0").
fn version_in_name(p: &Path) -> String {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    regex::Regex::new(r"\d+\.\d+(?:\.\d+)*").ok().and_then(|re| re.find(&name).map(|m| m.as_str().to_string())).unwrap_or_default()
}

/// What GOverlay manages, read from its folders (no network): OptiScaler stable and nightly, HelixSR,
/// DittoSR (built into Morpheus), FSR 4 DLLs, DLSS Enabler, fakenvapi and bgmod. `hlx_override` is the HelixSR
/// folder chosen in Settings.
pub fn managed(hlx_override: &str) -> Vec<Managed> {
    let base = crate::goverlay::base_dir();
    let vars = base.as_deref().map(gov_vars).unwrap_or_default();
    let mut out = Vec::new();

    for kind in [Kind::OptiStable, Kind::OptiEdge] {
        let name = if kind == Kind::OptiEdge { "OptiScaler nightly (edge)" } else { "OptiScaler stable" };
        let dir = opti_dir(kind);
        let version = dir
            .as_ref()
            .map(|d| std::fs::read_to_string(d.join("goverlay.vars")).unwrap_or_default())
            .and_then(|v| vars_value(&v, "OptiScalerVersion"))
            .unwrap_or_default();
        let changed = dir.as_ref().map(|d| changed_on(&d.join("OptiScaler.dll"))).unwrap_or_default();
        out.push(Managed { kind: Some(kind), name, version, found: dir.is_some(), changed });
    }

    // HelixSR: the folder that holds helixsr-setup.sh, else any HelixSR folder that exists
    let script = crate::hlxvk::find(hlx_override);
    let hroots = crate::hlx::roots(base.as_deref());
    let hdir = script.as_ref().and_then(|s| s.parent().map(Path::to_path_buf)).or_else(|| hroots.first().cloned());
    let mut hv = String::new();
    if let Some(d) = &hdir {
        hv = version_in_dir(d);
        if hv.is_empty() {
            hv = var_version(&vars, "helix");
        }
        if hv.is_empty() {
            hv = script.as_deref().map(version_in_script).unwrap_or_default();
        }
        if hv.is_empty() {
            hv = version_in_name(d);
        }
    }
    let hchanged = hdir.as_ref().map(|d| changed_on(d)).unwrap_or_default();
    out.push(Managed { kind: Some(Kind::HelixSr), name: "HelixSR", version: hv, found: hdir.is_some(), changed: hchanged });

    // DittoSR travels inside Morpheus
    let ditto = ditto_home().as_ref().map(|h| stamped(h)).filter(|v| !v.is_empty() && ditto_home().is_some_and(|h| crate::dittosr::find_in(std::slice::from_ref(&h)).is_some()));
    out.push(Managed { kind: Some(Kind::DittoSr), name: "DittoSR", version: ditto.unwrap_or_else(|| crate::dittosr::BUNDLED_VERSION.to_string()), found: true, changed: String::new() });

    // the rest: a version in goverlay.vars when GOverlay writes one, else the files' date
    let b = base.as_deref();
    let item = |name: &'static str, needle: &str, files: &[&str]| -> Managed {
        let hit = b.and_then(|b| find_named(b, 4, files));
        let mut version = var_version(&vars, needle);
        if version.is_empty() {
            if let Some(p) = &hit {
                version = if p.is_dir() { version_in_dir(p) } else { p.parent().map(version_in_dir).unwrap_or_default() };
            }
        }
        let changed = hit.as_ref().map(|p| changed_on(p)).unwrap_or_default();
        Managed { kind: None, name, version, found: hit.is_some(), changed }
    };
    out.push(item("FSR 4 DLLs", "fsr4", &["amd_fidelityfx_upscaler_dx12.dll", "amd_fidelityfx_dx12.dll", "amdxcffx64.dll", "fsr4_latest", "fsr4_int8", "fsr4"]));
    out.push(item("DLSS Enabler", "enabler", &["dlss-enabler.dll", "dlss-enabler-upscaler.dll", "dlss-enabler", "dlssenabler"]));
    out.push(item("fakenvapi", "fakenvapi", &["fakenvapi.dll", "fakenvapi"]));
    let mut bg = item("bgmod", "bgmod", &["bgmod"]);
    if bg.version.is_empty() {
        if let Some(l) = b.and_then(|b| crate::goverlay::launcher(b)) {
            bg.version = version_in_script(&l);
            bg.found = true;
        }
    }
    out.push(bg);
    out
}

// ---------------------------------------------------------------- all of it

/// Looks everything up (network); installed components only. Slow: run it off the UI thread.
pub fn check_all() -> Vec<Item> {
    let mut out = Vec::new();
    check_opti(&mut out);
    check_reshade(&mut out);
    check_helix(&mut out);
    check_ditto(&mut out);
    check_ge(&mut out);
    check_cachy(&mut out);
    out
}

/// Installs OptiScaler, ReShade or GE-Proton as a background task with a progress bar. The result is read with `take_result`.
pub fn start_install(item: Item) {
    static BUSY: Mutex<bool> = Mutex::new(false);
    {
        let mut b = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        if *b {
            return;
        }
        *b = true;
    }
    std::thread::spawn(move || {
        let h = crate::progress::begin(format!("{} {}", if item.present { "Updating" } else { "Installing" }, item.name));
        let r = match item.kind {
            Kind::OptiStable | Kind::OptiEdge => install_opti(&item, &h),
            Kind::ProtonGe | Kind::ProtonCachy => install_ge(&item, &h),
            Kind::HelixSr => install_helix(&item, &h),
            Kind::DittoSr => install_ditto(&item, &h),
            Kind::Reshade => crate::reshade::install_blocking(item.present, &h),
        };
        drop(h);
        *RESULT.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
        *BUSY.lock().unwrap_or_else(|e| e.into_inner()) = false;
    });
}

static RESULT: Mutex<Option<Result<String, String>>> = Mutex::new(None);

pub fn take_result() -> Option<Result<String, String>> {
    RESULT.lock().unwrap_or_else(|e| e.into_inner()).take()
}

static CHECKED: Mutex<Option<Vec<Item>>> = Mutex::new(None);

/// Runs `check_all` on a background thread; `take_checked` returns the answer once.
pub fn start_check() {
    static BUSY: Mutex<bool> = Mutex::new(false);
    {
        let mut b = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        if *b {
            return;
        }
        *b = true;
    }
    std::thread::spawn(|| {
        let items = check_all();
        *CHECKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(items);
        *BUSY.lock().unwrap_or_else(|e| e.into_inner()) = false;
    });
}

pub fn take_checked() -> Option<Vec<Item>> {
    CHECKED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_their_numbers() {
        assert!(version_key("GE-Proton10-3") > version_key("GE-Proton9-27"));
        assert!(version_key("GE-Proton10-10") > version_key("GE-Proton10-9"));
        assert!(version_key("6.1.1") > version_key("6.0.2"));
    }

    #[test]
    fn the_manifest_gives_both_channels() {
        let j = r#"{"stable":{"version":"stable-0.9.5","url":"https://x/a.7z"},"edge":{"version":"edge-2026.12.16-ce7aba6e","url":"https://x/b.7z"},"dlssenabler_stable":{"version":"1","url":"https://x/c"}}"#;
        let m = parse_manifest(j);
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].0, m[0].1.as_str()), (Kind::OptiStable, "stable-0.9.5"));
        assert!(parse_manifest(r#"{"stable":{"version":"v","url":"http://insecure"}}"#).is_empty());
        assert!(parse_manifest("not json").is_empty());
    }

    #[test]
    fn ge_assets_use_the_arch_name_when_there_is_one() {
        let b = "/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton11-19/";
        let new = format!("<a href=\"{b}GE-Proton11-19-aarch64.tar.gz\"><a href=\"{b}GE-Proton11-19-x86_64.tar.gz\">");
        assert_eq!(ge_assets(&new, "GE-Proton11-19").unwrap().0, format!("https://github.com{b}GE-Proton11-19-x86_64.tar.gz"));
        assert!(ge_assets(&new, "GE-Proton11-19").unwrap().1.ends_with("GE-Proton11-19-x86_64.sha512sum"));
        let old = format!("<a href=\"{b}GE-Proton11-19.tar.gz\">");
        assert_eq!(ge_assets(&old, "GE-Proton11-19").unwrap().0, format!("https://github.com{b}GE-Proton11-19.tar.gz"));
        assert!(ge_assets("<a href=\"/x\">", "GE-Proton11-19").is_none());
    }

    #[test]
    fn cachyos_version_file_beats_the_folder_name() {
        let d = tempfile::tempdir().unwrap();
        let latest = d.path().join("Proton-CachyOS Latest");
        std::fs::create_dir(&latest).unwrap();
        assert_eq!(folder_version(&latest), None);
        std::fs::write(latest.join("version"), "1792530497 cachyos-11.0-20261015-slr\n").unwrap();
        assert_eq!(folder_version(&latest).as_deref(), Some("11.0-20261015"));
    }

    #[test]
    fn cachyos_versions_come_from_tags_and_folders() {
        assert_eq!(cachy_version("cachyos-11.0-20261204-slr").as_deref(), Some("11.0-20261204"));
        assert_eq!(cachy_version("proton-cachyos-10.0-20260228-slr-x86_64").as_deref(), Some("10.0-20260228"));
        assert_eq!(cachy_version("proton-cachyos-slr"), None);
        assert!(version_key("11.0-20261204") > version_key("10.0-20260425"));
    }

    #[test]
    fn the_newest_ge_tag_comes_from_the_release_feed() {
        let x = r#"<entry><link rel="alternate" type="text/html" href="https://github.com/GloriousEggroll/proton-ge-custom/releases/tag/GE-Proton10-3"/></entry><entry><link href="https://github.com/x/releases/tag/GE-Proton10-2"/>"#;
        assert_eq!(parse_atom_tag(x).as_deref(), Some("GE-Proton10-3"));
        assert_eq!(parse_atom_tag(r#"<link href="https://github.com/x/releases/tag/evil;rm"/>"#), None);
        assert_eq!(parse_atom_tag("<feed/>"), None);
    }

    #[test]
    fn vars_are_read_and_set_without_touching_other_lines() {
        let t = "fsrversion=4.0\noptiScalerVersion=stable-0.9.4\nxessversion=2\n";
        assert_eq!(vars_value(t, "OptiScalerVersion").as_deref(), Some("stable-0.9.4"));
        assert_eq!(set_var(t, "OptiScalerVersion", "stable-0.9.5"), "fsrversion=4.0\nOptiScalerVersion=stable-0.9.5\nxessversion=2\n");
        assert_eq!(set_var("a=1\n", "OptiScalerVersion", "v"), "a=1\nOptiScalerVersion=v\n");
    }

    #[test]
    fn outdated_ignores_custom_and_unknown_builds() {
        let mk = |kind, installed: &str, latest: &str| Item { kind, name: String::new(), installed: installed.into(), latest: latest.into(), url: String::new(), sum_url: String::new(), present: true };
        assert!(mk(Kind::OptiStable, "stable-0.9.4", "stable-0.9.5").outdated());
        assert!(!mk(Kind::OptiStable, "stable-0.9.5", "stable-0.9.5").outdated());
        assert!(!mk(Kind::OptiStable, "custom (mybuild)", "stable-0.9.5").outdated());
        assert!(!mk(Kind::OptiEdge, "", "edge-1").outdated());
        assert!(mk(Kind::ProtonGe, "GE-Proton9-27", "GE-Proton10-3").outdated());
        assert!(!mk(Kind::ProtonGe, "GE-Proton10-3", "GE-Proton10-3").outdated());
    }

    #[test]
    fn a_missing_component_is_never_outdated() {
        let i = Item { kind: Kind::ProtonGe, name: String::new(), installed: String::new(), latest: "GE-Proton10-3".into(), url: String::new(), sum_url: String::new(), present: false };
        assert!(!i.outdated() && !i.is_installed());
    }

    #[test]
    fn a_release_gives_its_tag_and_zip() {
        let j = r#"{"tag_name":"v2.0","zipball_url":"https://x/zip","assets":[{"browser_download_url":"https://x/a.tar.gz"},{"browser_download_url":"https://x/H.ZIP"}]}"#;
        assert_eq!(parse_release(j, None), Some(("v2.0".into(), "https://x/H.ZIP".into())));
        let two = r#"{"tag_name":"v3","assets":[{"browser_download_url":"https://x/tools.zip"},{"browser_download_url":"https://x/HelixSR-3.zip"}]}"#;
        assert_eq!(parse_release(two, Some("HelixSR")), Some(("v3".into(), "https://x/HelixSR-3.zip".into())));
        assert_eq!(parse_release(r#"{"tag_name":"v1","assets":[],"zipball_url":"https://x/z"}"#, None), Some(("v1".into(), "https://x/z".into())));
        assert_eq!(parse_release("{}", None), None);
        let html = r#"<a href="/o/R/releases/download/v1/R.AppImage"></a><a href="/o/R/releases/download/v1/R-1.zip"></a><a href="/o/R/archive/refs/tags/v1.zip"></a>"#;
        assert_eq!(zip_from_assets_html(html, "o/R").as_deref(), Some("https://github.com/o/R/releases/download/v1/R-1.zip"));
        assert_eq!(zip_from_assets_html("<a href=\"/o/R/archive/x.zip\">", "o/R"), None);
    }

    #[test]
    fn an_update_keeps_fakenvapi_and_skips_the_fsr4_scratch_folders() {
        let t = tempfile::tempdir().unwrap();
        let (src, dest) = (t.path().join("src"), t.path().join("dest"));
        std::fs::create_dir_all(src.join("FSR4_LATEST")).unwrap();
        std::fs::create_dir_all(src.join("plugins")).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        for (p, c) in [("OptiScaler.dll", "new"), ("fakenvapi.dll", "old build"), ("plugins/a.asi", "n"), ("FSR4_LATEST/x.dll", "x")] {
            std::fs::write(src.join(p), c).unwrap();
        }
        std::fs::write(dest.join("OptiScaler.dll"), "old").unwrap();
        std::fs::write(dest.join("fakenvapi.dll"), "newer fakenvapi").unwrap();
        overlay(&src, &dest).unwrap();
        assert_eq!(std::fs::read_to_string(dest.join("OptiScaler.dll")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(dest.join("fakenvapi.dll")).unwrap(), "newer fakenvapi");
        assert!(dest.join("plugins/a.asi").is_file() && !dest.join("FSR4_LATEST").exists());
    }
}
