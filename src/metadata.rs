//! Game information for local games, from Steam's public store (no account, no key): description,
//! developer, publisher, genres, release date, Metacritic score and a cover.
//!
//! * Only the game's name is sent, to `store.steampowered.com`. Settings → Library can switch it off.
//! * Requests go through `curl` (installed on practically every Linux), so Morpheus needs no extra library.
//! * Like the overlay, existing values are never overwritten: a cover you chose, a description you wrote
//!   stay. "Refresh metadata" in a game's panel replaces what an earlier lookup filled in.
//! * Names found on disk ("DarksidersGenesis", "Game-Win64-Shipping") are cleaned first (`names.rs`),
//!   and a game whose name looks machine-made gets Steam's spelling when it is the same title.

use crate::library::{LocalGame, Meta};
use crate::names;
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub struct Job {
    pub id: String,
    pub name: String,
    /// Replace what an earlier lookup stored (the Refresh button).
    pub refresh: bool,
    /// Download a cover (the game has none, or only one a lookup made).
    pub want_cover: bool,
    /// A Steam app id to look up directly (0 = search by name).
    pub appid: u32,
    /// A background download: no progress bar, and not counted by it.
    pub quiet: bool,
}

/// The store's rate limit: try again later, but the connection is fine.
pub const BUSY: &str = "busy";

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// Steam's name for the game.
    pub name: String,
    pub meta: Meta,
}

pub struct Outcome {
    pub id: String,
    pub refresh: bool,
    /// `Err`: the store couldn't be reached; nothing is stored and the game is tried again later.
    pub result: Result<Option<Found>, String>,
    pub cover: Option<PathBuf>,
}

// ---- HTTP ----

#[derive(Debug, Clone, PartialEq)]
pub enum Fail {
    /// The server answered with an error (not found, ...).
    Status,
    /// No answer at all: no network, no curl, a timeout.
    Net(String),
}

pub trait Http {
    fn get(&self, url: &str) -> Result<Vec<u8>, Fail>;
}

pub struct Curl;

impl Http for Curl {
    fn get(&self, url: &str) -> Result<Vec<u8>, Fail> {
        let Some(curl) = crate::launch::find_in_path("curl") else { return Err(Fail::Net("curl isn't installed".into())) };
        // The store asks for no more than a few requests a second.
        std::thread::sleep(Duration::from_millis(300));
        let out = Command::new(curl)
            .args(["-fsSL", "--max-time", "20", "--proto", "=https", "-A", concat!("Morpheus/", env!("CARGO_PKG_VERSION"), " (desktop game launcher)")])
            .arg(url)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(|e| Fail::Net(e.to_string()))?;
        if out.status.success() {
            Ok(out.stdout)
        } else if out.status.code() == Some(22) {
            Err(Fail::Status) // curl's "HTTP error" exit code
        } else {
            Err(Fail::Net(format!("curl exited with {}", out.status.code().map(|c| c.to_string()).unwrap_or_else(|| "a signal".into()))))
        }
    }
}

pub fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn search_url(name: &str) -> String {
    format!("https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=us", percent_encode(name))
}

pub fn details_url(appid: u32) -> String {
    format!("https://store.steampowered.com/api/appdetails?appids={appid}&l=english")
}

pub fn cover_urls(appid: u32) -> [String; 3] {
    [
        format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{appid}/library_600x900.jpg"),
        format!("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{appid}/library_600x900.jpg"),
        format!("https://cdn.akamai.steamstatic.com/steam/apps/{appid}/library_600x900.jpg"),
    ]
}

pub fn store_page(appid: u32) -> String {
    format!("https://store.steampowered.com/app/{appid}")
}

// ---- parsing ----

/// `(app id, name)` of the games in a store search answer.
pub fn parse_search(json: &str) -> Vec<(u32, String)> {
    let Ok(v) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    let Some(items) = v.get("items").and_then(Value::as_array) else { return Vec::new() };
    items
        .iter()
        .filter_map(|i| {
            if i.get("type").and_then(Value::as_str).unwrap_or("app") != "app" {
                return None;
            }
            let id = u32::try_from(i.get("id")?.as_u64()?).ok()?;
            Some((id, i.get("name")?.as_str()?.to_string()))
        })
        .collect()
}

fn drop_marks(name: &str) -> String {
    name.replace(['™', '®', '©'], "")
}

fn drop_the(n: &str) -> &str {
    n.strip_prefix("the").filter(|r| r.len() >= 3).unwrap_or(n)
}

/// The name without edition words and "the", letters and digits only.
fn edition_key(name: &str) -> String {
    let n = drop_marks(name);
    let stripped = names::fallback_names(&n).pop().unwrap_or(n);
    drop_the(&names::norm(&stripped)).to_string()
}

/// The part of a title after its first ": " or " - " ("The Elder Scrolls V: Skyrim Special Edition" ->
/// "Skyrim Special Edition"), the way a franchise name is put in front of a game's own name.
fn after_separator(name: &str) -> Option<String> {
    let n = drop_marks(name);
    let cut = [n.find(": ").map(|i| i + 2), n.find(" - ").map(|i| i + 3), n.find(" \u{2013} ").map(|i| i + 3)].into_iter().flatten().min()?;
    let rest = n[cut..].trim();
    (!rest.is_empty()).then(|| rest.to_string())
}

/// The search results worth looking at for this title, best first (at most three). A title that is
/// merely close ("Hades II" for "Hades") is not a match: wrong information is worse than none.
pub fn pick(search: &str, items: &[(u32, String)]) -> Vec<(u32, String)> {
    let want = names::norm(&drop_marks(search));
    if want.is_empty() {
        return Vec::new();
    }
    let want_key = edition_key(search);
    let mut ranked: Vec<(u8, usize, &(u32, String))> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let n = names::norm(&drop_marks(&item.1));
        let rank = if n == want {
            0
        } else if !want_key.is_empty() && edition_key(&item.1) == want_key {
            1
        } else if after_separator(&item.1).is_some_and(|r| edition_key(&r) == want_key && want_key.len() >= 6)
            || after_separator(search).is_some_and(|r| edition_key(&r) == edition_key(&item.1) && edition_key(&r).len() >= 6)
        {
            // only a franchise name in front of the game's own name ("Skyrim Special Edition"); a title that
            // merely starts with this one ("Assassin's Creed" / "Assassin's Creed Valhalla") is another game
            2
        } else {
            continue;
        };
        ranked.push((rank, i, item));
    }
    ranked.sort_by_key(|(rank, i, _)| (*rank, *i));
    ranked.into_iter().take(3).map(|(_, _, item)| item.clone()).collect()
}

fn clean_text(s: &str) -> String {
    let tags = regex::Regex::new(r"<[^>]*>").unwrap();
    let no_tags = tags.replace_all(s, " ");
    let decoded = no_tags
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn names_of(v: Option<&Value>) -> String {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "))
        .unwrap_or_default()
}

/// The store's page for one app. `None` when Steam doesn't know it or it isn't a game
/// (soundtracks, DLC, demos, tools, videos).
/// Cuts a long text after its last whole sentence within `max` characters.
fn shorten(t: &str, max: usize) -> String {
    if t.chars().count() <= max {
        return t.to_string();
    }
    let cut: String = t.chars().take(max).collect();
    match cut.rfind(". ") {
        Some(i) => cut[..=i].to_string(),
        None => format!("{}…", cut.trim_end()),
    }
}

pub fn parse_details(json: &str, appid: u32, now: u64) -> Option<Found> {
    let v: Value = serde_json::from_str(json).ok()?;
    let entry = v.get(appid.to_string())?;
    if entry.get("success")?.as_bool() != Some(true) {
        return None;
    }
    let d = entry.get("data")?;
    if d.get("type").and_then(Value::as_str) != Some("game") {
        return None;
    }
    let genres: Vec<String> = d
        .get("genres")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|g| g.get("description").and_then(Value::as_str)).map(str::to_string).collect())
        .unwrap_or_default();
    let meta = Meta {
        description: ["short_description", "about_the_game", "detailed_description"]
            .iter()
            .map(|k| clean_text(d.get(*k).and_then(Value::as_str).unwrap_or("")))
            .find(|t| !t.is_empty())
            .map(|t| shorten(&t, 700))
            .unwrap_or_default(),
        developer: names_of(d.get("developers")),
        publisher: names_of(d.get("publishers")),
        genres,
        release: d.get("release_date").and_then(|r| r.get("date")).and_then(Value::as_str).unwrap_or("").trim().to_string(),
        score: d.get("metacritic").and_then(|m| m.get("score")).and_then(Value::as_u64).map(|s| s as u32).unwrap_or(0),
        steam_appid: appid,
        checked: now,
        facts_done: true,
    };
    Some(Found { name: clean_text(d.get("name").and_then(Value::as_str).unwrap_or("")), meta })
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ---- the lookup ----

/// Looks a game up: every spelling of its name in turn, the best few search hits for each.
/// `Ok(None)`: Steam has no such game. `Err`: the store couldn't be reached.
pub fn lookup(http: &dyn Http, game_name: &str, now: u64) -> Result<Option<Found>, String> {
    let mut asked: HashSet<u32> = HashSet::new();
    for name in names::search_candidates(game_name) {
        let body = match http.get(&search_url(&name)) {
            Ok(b) => b,
            Err(Fail::Net(e)) => return Err(e),
            Err(Fail::Status) => continue,
        };
        let items = parse_search(&String::from_utf8_lossy(&body));
        for (id, _) in pick(&name, &items) {
            if !asked.insert(id) {
                continue;
            }
            match http.get(&details_url(id)) {
                Ok(b) => {
                    if let Some(found) = parse_details(&String::from_utf8_lossy(&b), id, now) {
                        return Ok(Some(found));
                    }
                }
                Err(Fail::Net(e)) => return Err(e),
                Err(Fail::Status) => {}
            }
        }
    }
    Ok(None)
}

pub fn covers_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/covers")
}

fn is_image(b: &[u8]) -> bool {
    b.starts_with(&[0xFF, 0xD8, 0xFF]) || b.starts_with(&[0x89, b'P', b'N', b'G'])
}

/// Downloads the game's cover into `dir`. Only real images are kept.
pub fn fetch_cover(http: &dyn Http, dir: &Path, id: &str, appid: u32) -> Option<PathBuf> {
    if appid == 0 {
        return None;
    }
    for url in cover_urls(appid) {
        match http.get(&url) {
            Ok(bytes) if is_image(&bytes) => {
                std::fs::create_dir_all(dir).ok()?;
                let dest = dir.join(format!("{id}.jpg"));
                let tmp = dir.join(format!("{id}.jpg.tmp"));
                std::fs::write(&tmp, &bytes).ok()?;
                std::fs::rename(&tmp, &dest).ok()?;
                return Some(dest);
            }
            Err(Fail::Net(_)) => return None,
            _ => {}
        }
    }
    None
}

/// One Steam app's store page. `Ok(None)`: not a game Steam describes.
fn lookup_appid(http: &dyn Http, appid: u32, now: u64) -> Result<Option<Found>, String> {
    match http.get(&details_url(appid)) {
        Ok(b) => Ok(parse_details(&String::from_utf8_lossy(&b), appid, now)),
        Err(Fail::Net(e)) => Err(e),
        // Usually the store's rate limit: not an answer, so it must not be remembered as "nothing there".
        Err(Fail::Status) => Err(BUSY.into()),
    }
}

pub fn work(http: &dyn Http, covers: &Path, job: Job) -> Outcome {
    let now = now();
    let mut result = if job.appid > 0 { lookup_appid(http, job.appid, now) } else { lookup(http, &job.name, now) };
    // Delisted apps and special editions often have no page of their own: look for the game by name.
    let plain: String = job.name.chars().filter(|c| !matches!(c, '™' | '®' | '©')).collect();
    if job.appid > 0 && matches!(result, Ok(None)) {
        if let Ok(Some(f)) = lookup(http, &plain, now) {
            result = Ok(Some(f));
        }
    }
    // Nobody else knows it (a ROM, an old console game): Wikipedia's summary, no key needed.
    if matches!(result, Ok(None)) {
        match crate::wiki::lookup(http, &plain, now) {
            Ok(Some(f)) => result = Ok(Some(f)),
            Ok(None) => {}
            Err(e) => result = Err(e),
        }
    }
    // Known to the store but without a description: Wikipedia's summary fills the gap.
    if let Ok(Some(f)) = &mut result {
        if f.meta.description.is_empty() {
            if let Ok(Some(w)) = crate::wiki::lookup(http, &job.name, now) {
                f.meta.description = w.meta.description;
            }
        }
    }
    let cover = match &result {
        Ok(Some(f)) if job.want_cover => fetch_cover(http, covers, &job.id, f.meta.steam_appid),
        _ => None,
    };
    Outcome { id: job.id, refresh: job.refresh, result, cover }
}

// ---- Steam library games: their information is kept in one file, not in the local game list ----

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct Cached {
    meta: Meta,
}

static STEAM: std::sync::Mutex<Option<std::collections::HashMap<u32, Cached>>> = std::sync::Mutex::new(None);
static ASKED: std::sync::Mutex<Option<HashSet<u32>>> = std::sync::Mutex::new(None);

fn steam_file() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/steam_meta.json")
}

fn with_steam<R>(f: impl FnOnce(&mut std::collections::HashMap<u32, Cached>) -> R) -> R {
    let mut g = STEAM.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(|| std::fs::read_to_string(steam_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default());
    f(map)
}

/// Descriptions an older, looser name match took from another game ("Assassin's Creed" got "Assassin's Creed
/// Valhalla"'s) are dropped once, so they are looked up again with the strict match. A Steam game whose
/// stored information came from a different store page than its own app id is the sign.
pub fn forget_mismatched_steam() -> usize {
    with_steam(|m| {
        let bad: Vec<u32> = m.iter().filter(|(id, c)| c.meta.steam_appid != 0 && c.meta.steam_appid != **id).map(|(id, _)| *id).collect();
        for id in &bad {
            m.remove(id);
        }
        if !bad.is_empty() {
            if let Ok(t) = serde_json::to_string(&*m) {
                let _ = std::fs::write(steam_file(), t);
            }
        }
        bad.len()
    })
}

const META_REV: u32 = 2;

/// Once per install of this fix: forgets the information the loose name match may have got wrong, so it is
/// looked up again (with the strict match). Local games that were matched to a Steam page lose what that
/// page filled in (the old list is kept as `local_games.json.before-match-fix`); Steam library games lose
/// entries stored under a different app id. Returns true when a local game changed.
pub fn migrate_matches(games: &mut [LocalGame]) -> bool {
    let dir = dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus");
    let marker = dir.join("meta_rev");
    let rev: u32 = std::fs::read_to_string(&marker).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
    if rev >= META_REV {
        return false;
    }
    forget_mismatched_steam();
    let list = dir.join("local_games.json");
    if list.is_file() {
        let _ = std::fs::copy(&list, dir.join("local_games.json.before-match-fix"));
    }
    let mut changed = false;
    for g in games.iter_mut().filter(|g| g.meta.steam_appid != 0) {
        g.meta = Meta::default();
        changed = true;
    }
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(&marker, META_REV.to_string());
    changed
}

/// What is known about a Steam library game (empty fields until the lookup has run).
pub fn steam_meta(appid: u32) -> Option<Meta> {
    with_steam(|m| m.get(&appid).map(|c| c.meta.clone()))
}

pub fn store_steam(appid: u32, meta: Option<Meta>, now: u64) {
    with_steam(|m| {
        let meta = meta.unwrap_or_else(|| Meta { checked: now, ..Meta::default() });
        m.insert(appid, Cached { meta });
        if let Some(d) = steam_file().parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(t) = serde_json::to_string(&*m) {
            let _ = std::fs::write(steam_file(), t);
        }
    });
}

/// Nothing to ask for: there is a description, or the game was looked up in the last 30 days and
/// nobody had one. (A refused or failed lookup leaves `checked` alone, so it is asked again.)
pub fn settled(m: &Meta, now: u64) -> bool {
    !m.description.is_empty() || (m.checked > 0 && now.saturating_sub(m.checked) < 30 * 24 * 60 * 60)
}

/// Asks (once per run) for a Steam game's information when it isn't known yet.
pub fn want_steam(tx: &mpsc::Sender<Job>, appid: u32, name: &str) {
    let known = with_steam(|m| m.get(&appid).is_some_and(|c| settled(&c.meta, now())));
    if known {
        return;
    }
    let first = ASKED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).insert(appid);
    if first {
        queued();
        let _ = tx.send(Job { id: format!("steam:{appid}"), name: name.to_string(), refresh: false, want_cover: false, appid, quiet: false });
    }
}

/// Is this cover one a lookup downloaded (so a refresh may replace it)?
/// Jobs handed to the worker and jobs it has finished, so the window can say "3/459".
static QUEUE: std::sync::Mutex<(usize, usize)> = std::sync::Mutex::new((0, 0));

/// Counts one more job going to the worker. Call right before sending it.
pub fn queued() {
    if let Ok(mut q) = QUEUE.lock() {
        q.0 += 1;
    }
}

/// One job done: returns (done, total), and starts over once nothing is left.
fn finished() -> (usize, usize, bool) {
    let Ok(mut q) = QUEUE.lock() else { return (0, 0, true) };
    q.1 += 1;
    let r = (q.1, q.0, q.1 >= q.0);
    if r.2 {
        *q = (0, 0);
    }
    r
}

fn counts() -> (usize, usize) {
    QUEUE.lock().map(|q| (q.1, q.0)).unwrap_or((0, 0))
}

/// The text for the progress bar: which game, and how far along.
fn show(h: &crate::progress::Handle, name: &str, done: usize, total: usize) {
    h.stage(format!("{name}  ({}/{total})", (done + 1).min(total.max(1))));
    h.frac(Some(done as f32 / total.max(1) as f32));
}

pub fn is_ours(cover: &str, dir: &Path) -> bool {
    !cover.trim().is_empty() && Path::new(cover.trim()).starts_with(dir)
}

/// Stores a lookup's result in the game. Returns true when the game changed.
pub fn apply(g: &mut LocalGame, out: &Outcome, now: u64) -> bool {
    let Ok(result) = &out.result else { return false };
    let before = g.clone();
    // a refused facts request must be asked again
    g.meta.facts_done |= result.as_ref().is_none_or(|f| f.meta.facts_done);
    match result {
        None => g.meta.checked = now,
        Some(f) => {
            let m = &f.meta;
            let fill = |dst: &mut String, src: &str, replace: bool| {
                if !src.is_empty() && (replace || dst.is_empty()) {
                    *dst = src.to_string();
                }
            };
            fill(&mut g.meta.description, &m.description, out.refresh);
            fill(&mut g.meta.developer, &m.developer, out.refresh);
            fill(&mut g.meta.publisher, &m.publisher, out.refresh);
            fill(&mut g.meta.release, &m.release, out.refresh);
            if !m.genres.is_empty() && (out.refresh || g.meta.genres.is_empty()) {
                g.meta.genres = m.genres.clone();
            }
            if m.score > 0 && (out.refresh || g.meta.score == 0) {
                g.meta.score = m.score;
            }
            g.meta.steam_appid = m.steam_appid;
            g.meta.checked = now;
            // Steam's spelling, for a name that was made from a file name and is the same title.
            if names::looks_auto(&g.name) && names::norm(&names::clean(&g.name)) == names::norm(&f.name) {
                g.name = f.name.clone();
            }
            if let Some(c) = &out.cover {
                if g.cover.trim().is_empty() || is_ours(&g.cover, &covers_dir()) {
                    g.cover = c.to_string_lossy().into_owned();
                }
            }
        }
    }
    *g != before
}

/// Starts the lookup thread. `wake` is called after each result (to repaint the window).
pub fn start(wake: impl Fn() + Send + 'static) -> (mpsc::Sender<Job>, mpsc::Receiver<Outcome>) {
    let (job_tx, job_rx) = mpsc::channel::<Job>();
    let (out_tx, out_rx) = mpsc::channel::<Outcome>();
    std::thread::spawn(move || {
        let dir = covers_dir();
        let mut offline = false;
        // The bar at the bottom of the window, alive while there are games waiting.
        let mut bar: Option<crate::progress::Handle> = None;
        for job in job_rx {
            let skip = !job.quiet && (offline || bar.as_ref().is_some_and(|b| b.cancelled()));
            let quiet = job.quiet;
            let out = if skip {
                Outcome { id: job.id, refresh: job.refresh, result: Err("offline".into()), cover: None }
            } else if quiet {
                work(&Curl, &dir, job)
            } else {
                let h = bar.get_or_insert_with(|| crate::progress::begin("Downloading game info"));
                let (done, total) = counts();
                show(h, &job.name, done, total);
                wake();
                work(&Curl, &dir, job)
            };
            if !quiet && matches!(&out.result, Err(e) if e != "offline" && e != BUSY) {
                offline = true;
                if let Some(b) = &bar {
                    b.stage("No connection - will try again later");
                }
            }
            if !quiet {
                let (_, _, last) = finished();
                if last {
                    bar = None;
                    offline = false;
                }
            }
            if out_tx.send(out).is_err() {
                break;
            }
            wake();
        }
    });
    (job_tx, out_rx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Fake(HashMap<String, Result<Vec<u8>, Fail>>);

    impl Http for Fake {
        fn get(&self, url: &str) -> Result<Vec<u8>, Fail> {
            self.0.get(url).cloned().unwrap_or(Err(Fail::Status))
        }
    }

    fn search_json(items: &[(u32, &str)]) -> Vec<u8> {
        let list: Vec<String> = items.iter().map(|(id, n)| format!(r#"{{"type":"app","name":"{n}","id":{id}}}"#)).collect();
        format!(r#"{{"total":{},"items":[{}]}}"#, items.len(), list.join(",")).into_bytes()
    }

    const HADES: &str = r#"{"1145360":{"success":true,"data":{"type":"game","name":"Hades","steam_appid":1145360,
        "short_description":"Defy the god of the dead as you hack and slash out of the Underworld in this rogue-like dungeon crawler from the creators of <b>Bastion</b> &amp; Transistor.",
        "developers":["Supergiant Games"],"publishers":["Supergiant Games"],
        "genres":[{"id":"1","description":"Action"},{"id":"25","description":"Adventure"}],
        "release_date":{"coming_soon":false,"date":"17 Sep, 2020"},"metacritic":{"score":93,"url":"x"}}}}"#;

    #[test]
    fn a_game_without_a_description_is_not_asked_again_for_a_month() {
        let mut m = Meta::default();
        assert!(!settled(&m, 5_000_000));
        m.checked = 5_000_000;
        assert!(settled(&m, 5_000_100));
        assert!(!settled(&m, 5_000_000 + 31 * 24 * 60 * 60));
    }

    #[test]
    fn urls_are_encoded() {
        assert_eq!(percent_encode("Hades II: Ünï"), "Hades%20II%3A%20%C3%9Cn%C3%AF");
        assert_eq!(percent_encode("a-b_c.d~e"), "a-b_c.d~e");
        assert_eq!(search_url("Half-Life 2"), "https://store.steampowered.com/api/storesearch/?term=Half-Life%202&l=english&cc=us");
        assert_eq!(details_url(7), "https://store.steampowered.com/api/appdetails?appids=7&l=english");
    }

    #[test]
    fn search_answers_are_read() {
        let json = String::from_utf8(search_json(&[(1, "Hades"), (2, "Hades II")])).unwrap();
        assert_eq!(parse_search(&json), [(1, "Hades".to_string()), (2, "Hades II".to_string())]);
        assert!(parse_search("nonsense").is_empty());
        assert!(parse_search(r#"{"total":0}"#).is_empty());
        // bundles and other non-apps are skipped
        assert_eq!(parse_search(r#"{"items":[{"type":"sub","name":"Bundle","id":5},{"type":"app","name":"A","id":6}]}"#), [(6, "A".to_string())]);
    }

    #[test]
    fn the_right_title_is_picked_and_close_ones_are_not() {
        let it = |l: &[(u32, &str)]| l.iter().map(|(i, n)| (*i, n.to_string())).collect::<Vec<_>>();
        // exact wins over everything, whatever the order
        assert_eq!(pick("Hades", &it(&[(2, "Hades II"), (1, "Hades")])), it(&[(1, "Hades")]));
        // a sequel is not the game
        assert!(pick("Hades", &it(&[(2, "Hades II")])).is_empty());
        assert!(pick("Half-Life", &it(&[(70, "Half-Life 2")])).is_empty());
        assert!(pick("Doom", &it(&[(1, "Doom Eternal")])).is_empty());
        // edition words and "the" don't matter
        assert_eq!(pick("Max Payne 3 Complete Edition", &it(&[(204100, "Max Payne 3")])), it(&[(204100, "Max Payne 3")]));
        assert_eq!(pick("Witcher 3", &it(&[(1, "The Witcher 3")])).len(), 1);
        // a subtitle in front is fine
        assert_eq!(pick("Skyrim Special Edition", &it(&[(489830, "The Elder Scrolls V: Skyrim Special Edition")])).len(), 1);
        // a longer title that merely starts or ends with this one is another game
        assert!(pick("Assassin's Creed", &it(&[(2208920, "Assassin's Creed Valhalla"), (812140, "Assassin's Creed Odyssey")])).is_empty());
        assert!(pick("Tomb Raider", &it(&[(203160, "Rise of the Tomb Raider")])).is_empty());
        assert!(pick("Far Cry", &it(&[(1, "Far Cry 3")])).is_empty());
        // trademark signs
        assert_eq!(pick("Hollow Knight", &it(&[(9, "Hollow Knight™")])).len(), 1);
        // at most three, in the store's order
        let many = it(&[(1, "Portal 2"), (2, "Portal 2"), (3, "Portal 2"), (4, "Portal 2")]);
        assert_eq!(pick("Portal 2", &many).len(), 3);
        assert!(pick("", &many).is_empty());
    }

    #[test]
    fn a_store_page_is_read_into_metadata() {
        let f = parse_details(HADES, 1145360, 5).unwrap();
        assert_eq!(f.name, "Hades");
        let m = &f.meta;
        assert_eq!(m.developer, "Supergiant Games");
        assert_eq!(m.genres, ["Action", "Adventure"]);
        assert_eq!((m.release.as_str(), m.score, m.steam_appid, m.checked), ("17 Sep, 2020", 93, 1145360, 5));
        assert!(m.description.starts_with("Defy the god of the dead"));
        assert!(m.description.ends_with("from the creators of Bastion & Transistor."), "{}", m.description);
        assert!(!m.description.contains('<'));
    }

    #[test]
    fn only_games_count() {
        let dlc = HADES.replace("\"type\":\"game\"", "\"type\":\"dlc\"");
        assert!(parse_details(&dlc, 1145360, 0).is_none());
        assert!(parse_details(r#"{"1":{"success":false}}"#, 1, 0).is_none());
        assert!(parse_details("{}", 1, 0).is_none());
        assert!(parse_details("garbage", 1, 0).is_none());
    }

    fn store() -> Fake {
        let mut m = HashMap::new();
        m.insert(search_url("Hades"), Ok(search_json(&[(1145360, "Hades"), (1145350, "Hades II")])));
        m.insert(details_url(1145360), Ok(HADES.as_bytes().to_vec()));
        Fake(m)
    }

    #[test]
    fn a_game_is_found_through_search_and_details() {
        let f = lookup(&store(), "Hades", 9).unwrap().unwrap();
        assert_eq!((f.name.as_str(), f.meta.steam_appid), ("Hades", 1145360));
    }

    #[test]
    fn a_name_made_from_a_file_is_cleaned_before_searching() {
        let f = lookup(&store(), "Hades-Win64-Shipping.exe", 9).unwrap().unwrap();
        assert_eq!(f.meta.steam_appid, 1145360);
    }

    #[test]
    fn an_unknown_game_is_not_an_error() {
        assert_eq!(lookup(&store(), "Some Obscure Homebrew", 9), Ok(None));
    }

    #[test]
    fn no_network_is_an_error_and_a_server_error_is_not() {
        let mut m = HashMap::new();
        m.insert(search_url("Hades"), Err(Fail::Net("curl isn't installed".into())));
        assert_eq!(lookup(&Fake(m), "Hades", 0), Err("curl isn't installed".to_string()));
        let mut m = HashMap::new();
        m.insert(search_url("Hades"), Err(Fail::Status));
        assert_eq!(lookup(&Fake(m), "Hades", 0), Ok(None));
    }

    #[test]
    fn covers_are_only_kept_when_they_are_images() {
        let t = tempfile::tempdir().unwrap();
        let mut m = HashMap::new();
        m.insert(cover_urls(1)[0].clone(), Ok(b"<html>not an image</html>".to_vec()));
        m.insert(cover_urls(1)[1].clone(), Ok(vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3]));
        let p = fetch_cover(&Fake(m), t.path(), "abc", 1).unwrap();
        assert_eq!(p, t.path().join("abc.jpg"));
        assert_eq!(std::fs::read(&p).unwrap()[..3], [0xFF, 0xD8, 0xFF]);
        assert!(fetch_cover(&Fake(HashMap::new()), t.path(), "x", 2).is_none());
    }

    fn found() -> Found {
        parse_details(HADES, 1145360, 100).unwrap()
    }

    fn outcome(result: Result<Option<Found>, String>, cover: Option<PathBuf>, refresh: bool) -> Outcome {
        Outcome { id: "1".into(), refresh, result, cover }
    }

    #[test]
    fn a_lookup_fills_only_what_is_empty() {
        let mut g = LocalGame { id: "1".into(), name: "Hades".into(), command: "x".into(), ..Default::default() };
        g.meta.description = "my own words".into();
        g.cover = "/my/cover.png".into();
        let out = outcome(Ok(Some(found())), Some(PathBuf::from("/covers/1.jpg")), false);
        assert!(apply(&mut g, &out, 200));
        assert_eq!(g.meta.description, "my own words");
        assert_eq!(g.cover, "/my/cover.png");
        assert_eq!((g.meta.developer.as_str(), g.meta.score, g.meta.steam_appid, g.meta.checked), ("Supergiant Games", 93, 1145360, 200));
        assert!(!apply(&mut g, &out, 200), "nothing new the second time");
    }

    #[test]
    fn a_refresh_replaces_what_a_lookup_stored() {
        let mut g = LocalGame { id: "1".into(), name: "Hades".into(), command: "x".into(), ..Default::default() };
        g.meta.description = "old".into();
        g.meta.score = 50;
        assert!(apply(&mut g, &outcome(Ok(Some(found())), None, true), 300));
        assert!(g.meta.description.starts_with("Defy"));
        assert_eq!(g.meta.score, 93);
    }

    #[test]
    fn a_cover_made_by_a_lookup_may_be_replaced_a_chosen_one_not() {
        let dir = covers_dir();
        let ours = dir.join("1.jpg").to_string_lossy().into_owned();
        assert!(is_ours(&ours, &dir) && !is_ours("/home/me/cover.png", &dir) && !is_ours("", &dir));
        let mut g = LocalGame { id: "1".into(), name: "Hades".into(), command: "x".into(), cover: ours, ..Default::default() };
        apply(&mut g, &outcome(Ok(Some(found())), Some(PathBuf::from("/new/1.jpg")), true), 1);
        assert_eq!(g.cover, "/new/1.jpg");
    }

    #[test]
    fn steams_spelling_replaces_a_machine_made_name_only_for_the_same_title() {
        let mut g = LocalGame { id: "1".into(), name: "hades".into(), command: "x".into(), ..Default::default() };
        apply(&mut g, &outcome(Ok(Some(found())), None, false), 1);
        assert_eq!(g.name, "Hades");
        let mut typed = LocalGame { id: "2".into(), name: "My Hades Run".into(), command: "x".into(), ..Default::default() };
        apply(&mut typed, &outcome(Ok(Some(found())), None, false), 1);
        assert_eq!(typed.name, "My Hades Run");
    }

    #[test]
    fn not_found_is_remembered_and_no_network_is_not() {
        let mut g = LocalGame { id: "1".into(), name: "Homebrew".into(), command: "x".into(), ..Default::default() };
        assert!(!apply(&mut g, &outcome(Err("no network".into()), None, false), 5));
        assert_eq!(g.meta.checked, 0);
        assert!(apply(&mut g, &outcome(Ok(None), None, false), 5));
        assert_eq!(g.meta.checked, 5);
        assert!(!g.meta.has_info());
    }
}
