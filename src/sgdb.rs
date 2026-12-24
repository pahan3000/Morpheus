//! Artwork from SteamGridDB (https://www.steamgriddb.com): a cover and a wide banner per game.
//!
//! * Needs a free API key (steamgriddb.com → Preferences → API). Without one nothing here runs.
//! * Only the Steam app id (or, for a game Morpheus can't match to one, its name) is sent.
//! * Requests go through `curl`, like the Steam store lookup. Pictures are kept in
//!   `~/.cache/morpheus/sgdb/<game>/` as `cover.<ext>` / `hero.<ext>`; a game with nothing there gets a
//!   `.miss` file so it isn't asked about again on every start ("Refresh artwork" clears it).

use crate::metadata::percent_encode;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const API: &str = "https://www.steamgriddb.com/api/v2";

pub struct Job {
    pub key: String,
    pub appid: u32,
    pub name: String,
}

pub struct Outcome {
    pub key: String,
    pub error: Option<String>,
}

pub fn cache_root() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/sgdb")
}

fn dir_for(key: &str) -> PathBuf {
    let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    cache_root().join(safe)
}

fn find(dir: &Path, stem: &str) -> Option<PathBuf> {
    ["jpg", "jpeg", "png"].iter().map(|e| dir.join(format!("{stem}.{e}"))).find(|p| p.is_file())
}

/// What is already on disk for a game: (cover, banner).
pub fn cached(key: &str) -> (Option<PathBuf>, Option<PathBuf>) {
    let d = dir_for(key);
    (find(&d, "cover"), find(&d, "hero"))
}

/// True when a lookup already ran (found something or found nothing).
pub fn attempted(key: &str) -> bool {
    let d = dir_for(key);
    d.join(".miss").is_file() || find(&d, "cover").is_some() || find(&d, "hero").is_some()
}

pub fn clear(key: &str) {
    let _ = std::fs::remove_dir_all(dir_for(key));
}

fn curl(args: &[&str], key: Option<&str>, url: &str) -> Result<Vec<u8>, String> {
    let curl = crate::launch::find_in_path("curl").ok_or("curl isn't installed")?;
    std::thread::sleep(Duration::from_millis(250));
    let mut c = Command::new(curl);
    c.args(["-fsSL", "--max-time", "30", "--proto", "=https", "-A", "Morpheus"]).args(args);
    if let Some(k) = key {
        c.arg("-H").arg(format!("Authorization: Bearer {k}"));
    }
    let out = c.arg(url).stdin(Stdio::null()).stderr(Stdio::null()).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(out.stdout)
    } else if out.status.code() == Some(22) {
        Err("SteamGridDB said no (wrong API key, or not found)".into())
    } else {
        Err("couldn't reach SteamGridDB".into())
    }
}

fn first_url(json: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(json).ok()?;
    v.get("data")?.as_array()?.iter().find_map(|i| i.get("url")?.as_str().map(str::to_string))
}

fn game_id(api_key: &str, name: &str) -> Result<Option<u64>, String> {
    let body = curl(&[], Some(api_key), &format!("{API}/search/autocomplete/{}", percent_encode(name)))?;
    let v: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    Ok(v.get("data").and_then(Value::as_array).and_then(|a| a.first()).and_then(|g| g.get("id")).and_then(Value::as_u64))
}

fn download(url: &str, dir: &Path, stem: &str) -> Result<(), String> {
    let ext = url.rsplit('.').next().map(|e| e.to_ascii_lowercase()).filter(|e| matches!(e.as_str(), "jpg" | "jpeg" | "png")).unwrap_or_else(|| "jpg".into());
    let bytes = curl(&[], None, url)?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(format!("{stem}.{ext}")), bytes).map_err(|e| e.to_string())
}

/// Looks one game up and stores its artwork. `Ok(false)`: SteamGridDB has nothing for it.
fn fetch(api_key: &str, job: &Job) -> Result<bool, String> {
    let dir = dir_for(&job.key);
    let (grid_path, hero_path) = if job.appid > 0 {
        (format!("grids/steam/{}", job.appid), format!("heroes/steam/{}", job.appid))
    } else {
        let Some(id) = game_id(api_key, &job.name)? else { return Ok(false) };
        (format!("grids/game/{id}"), format!("heroes/game/{id}"))
    };
    let mut any = false;
    let want_cover = find(&dir, "cover").is_none();
    let want_hero = find(&dir, "hero").is_none();
    if want_cover {
        let q = format!("{API}/{grid_path}?dimensions=600x900,342x482&types=static&mimes=image/jpeg,image/png");
        if let Some(u) = first_url(&curl(&[], Some(api_key), &q).unwrap_or_default()) {
            download(&u, &dir, "cover")?;
            any = true;
        }
    }
    if want_hero {
        let q = format!("{API}/{hero_path}?dimensions=1920x620,3840x1240,1600x650&types=static&mimes=image/jpeg,image/png");
        if let Some(u) = first_url(&curl(&[], Some(api_key), &q).unwrap_or_default()) {
            download(&u, &dir, "hero")?;
            any = true;
        }
    }
    Ok(any)
}

/// A worker thread that takes jobs one at a time (the site is polite about request rates, so are we).
pub fn start(repaint: impl Fn() + Send + 'static) -> (mpsc::Sender<(String, Job)>, mpsc::Receiver<Outcome>) {
    let (tx, rx) = mpsc::channel::<(String, Job)>();
    let (otx, orx) = mpsc::channel::<Outcome>();
    std::thread::spawn(move || {
        while let Ok((api_key, job)) = rx.recv() {
            let error = match fetch(&api_key, &job) {
                Ok(true) => None,
                Ok(false) => {
                    let d = dir_for(&job.key);
                    let _ = std::fs::create_dir_all(&d);
                    let _ = std::fs::write(d.join(".miss"), "");
                    None
                }
                Err(e) => Some(e),
            };
            let _ = otx.send(Outcome { key: job.key, error });
            repaint();
        }
    });
    (tx, orx)
}

// ---------------------------------------------------------------- the picker (right-click a cover or banner)

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Cover,
    Hero,
}

impl Kind {
    pub fn stem(self) -> &'static str {
        match self {
            Kind::Cover => "cover",
            Kind::Hero => "hero",
        }
    }
    fn endpoint(self) -> &'static str {
        match self {
            Kind::Cover => "grids",
            Kind::Hero => "heroes",
        }
    }
    fn dimensions(self) -> &'static str {
        match self {
            Kind::Cover => "600x900,342x482,660x930",
            Kind::Hero => "1920x620,3840x1240,1600x650",
        }
    }
}

/// One picture SteamGridDB offers for a game.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub id: u64,
    pub url: String,
    pub thumb: String,
    pub width: u32,
    pub height: u32,
    pub author: String,
}

/// The pictures of one SteamGridDB response page.
pub fn parse_choices(json: &[u8]) -> Vec<Choice> {
    let Ok(v) = serde_json::from_slice::<Value>(json) else { return Vec::new() };
    let Some(arr) = v.get("data").and_then(Value::as_array) else { return Vec::new() };
    arr.iter()
        .filter_map(|i| {
            let url = i.get("url")?.as_str()?.to_string();
            let thumb = i.get("thumb").and_then(Value::as_str).unwrap_or(&url).to_string();
            Some(Choice {
                id: i.get("id").and_then(Value::as_u64).unwrap_or(0),
                width: i.get("width").and_then(Value::as_u64).unwrap_or(0) as u32,
                height: i.get("height").and_then(Value::as_u64).unwrap_or(0) as u32,
                author: i.get("author").and_then(|a| a.get("name")).and_then(Value::as_str).unwrap_or_default().to_string(),
                url,
                thumb,
            })
        })
        .collect()
}

fn ext_of(url: &str) -> &'static str {
    match url.rsplit('.').next().map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("png") => "png",
        _ => "jpg",
    }
}

fn picker_dir(key: &str) -> PathBuf {
    dir_for(key).join("picker")
}

/// Where the thumbnail of a choice is (or will be) stored.
pub fn thumb_path(key: &str, kind: Kind, c: &Choice) -> PathBuf {
    picker_dir(key).join(format!("{}-{}.{}", kind.stem(), c.id, ext_of(&c.thumb)))
}

/// One page (up to 50) of choices for a game. `appid` 0 = look the game up by name.
pub fn list(api_key: &str, appid: u32, name: &str, kind: Kind, page: u32) -> Result<Vec<Choice>, String> {
    let path = if appid > 0 {
        format!("{}/steam/{appid}", kind.endpoint())
    } else {
        let Some(id) = game_id(api_key, name)? else { return Ok(Vec::new()) };
        format!("{}/game/{id}", kind.endpoint())
    };
    let q = format!("{API}/{path}?dimensions={}&types=static&mimes=image/jpeg,image/png&page={page}", kind.dimensions());
    Ok(parse_choices(&curl(&[], Some(api_key), &q)?))
}

/// Downloads the thumbnails (a few at a time) into the picker folder; `repaint` after each one.
pub fn spawn_thumbs(key: &str, kind: Kind, choices: Vec<Choice>, repaint: impl Fn() + Send + Sync + 'static) {
    let dir = picker_dir(key);
    let _ = std::fs::create_dir_all(&dir);
    let todo: Vec<(String, PathBuf)> = choices.iter().map(|c| (c.thumb.clone(), thumb_path(key, kind, c))).filter(|(_, p)| !p.is_file()).collect();
    let queue = std::sync::Arc::new(std::sync::Mutex::new(todo));
    let repaint = std::sync::Arc::new(repaint);
    for _ in 0..4 {
        let (queue, repaint) = (queue.clone(), repaint.clone());
        std::thread::spawn(move || {
            loop {
                let Some((url, path)) = queue.lock().ok().and_then(|mut q| q.pop()) else { break };
                let Some(curl) = crate::launch::find_in_path("curl") else { break };
                let out = Command::new(curl).args(["-fsSL", "--max-time", "30", "--proto", "=https", "-A", "Morpheus", &url]).stdin(Stdio::null()).stderr(Stdio::null()).output();
                if let Ok(o) = out {
                    if o.status.success() && !o.stdout.is_empty() {
                        let tmp = path.with_extension("part");
                        if std::fs::write(&tmp, &o.stdout).is_ok() {
                            let _ = std::fs::rename(&tmp, &path);
                        }
                    }
                }
                repaint();
            }
        });
    }
}

// ---- the picture the user chose (kept apart from the cache, so "clear cache" never undoes it)

fn chosen_dir(key: &str) -> PathBuf {
    let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/art").join(safe)
}

fn chosen_file(key: &str, kind: Kind) -> Option<PathBuf> {
    let rd = std::fs::read_dir(chosen_dir(key)).ok()?;
    let prefix = format!("{}-", kind.stem());
    rd.flatten().map(|e| e.path()).find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&prefix) && (n.ends_with(".jpg") || n.ends_with(".png"))))
}

/// What the user picked for this game: (cover, banner).
pub fn chosen(key: &str) -> (Option<PathBuf>, Option<PathBuf>) {
    (chosen_file(key, Kind::Cover), chosen_file(key, Kind::Hero))
}

/// Forget the user's pick (the automatic art shows again).
pub fn reset_chosen(key: &str, kind: Kind) {
    if let Some(p) = chosen_file(key, kind) {
        let _ = std::fs::remove_file(p);
    }
}

/// Downloads the picture the user chose and keeps it. The file name carries the id, so a new pick is never
/// mistaken for the old one by the image cache.
pub fn choose(key: &str, kind: Kind, c: &Choice) -> Result<PathBuf, String> {
    let bytes = {
        let curl = crate::launch::find_in_path("curl").ok_or("curl isn't installed")?;
        let out = Command::new(curl).args(["-fsSL", "--max-time", "60", "--proto", "=https", "-A", "Morpheus", &c.url]).stdin(Stdio::null()).stderr(Stdio::null()).output().map_err(|e| e.to_string())?;
        if !out.status.success() || out.stdout.is_empty() {
            return Err("couldn't download that picture".into());
        }
        out.stdout
    };
    let dir = chosen_dir(key);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    reset_chosen(key, kind);
    let path = dir.join(format!("{}-{}.{}", kind.stem(), c.id, ext_of(&c.url)));
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod picker_tests {
    use super::*;

    #[test]
    fn choices_are_parsed() {
        let j = br#"{"success":true,"data":[
            {"id":5,"url":"https://cdn2.steamgriddb.com/grid/a.png","thumb":"https://cdn2.steamgriddb.com/thumb/a.jpg","width":600,"height":900,"author":{"name":"bob"}},
            {"id":6,"url":"https://cdn2.steamgriddb.com/grid/b.jpg"},
            {"id":7}]}"#;
        let c = parse_choices(j);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].id, c[0].width, c[0].author.as_str()), (5, 600, "bob"));
        assert_eq!(c[1].thumb, c[1].url);
        assert!(parse_choices(b"nope").is_empty());
    }

    #[test]
    fn a_pick_replaces_the_old_one() {
        let key = format!("test-pick-{}", std::process::id());
        let dir = chosen_dir(&key);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("cover-1.png"), b"x").unwrap();
        std::fs::write(dir.join("hero-9.jpg"), b"y").unwrap();
        assert_eq!(chosen(&key).0, Some(dir.join("cover-1.png")));
        assert_eq!(chosen(&key).1, Some(dir.join("hero-9.jpg")));
        reset_chosen(&key, Kind::Cover);
        assert_eq!(chosen(&key).0, None);
        assert!(chosen(&key).1.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }
}
