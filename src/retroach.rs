//! RetroAchievements (retroachievements.org) for emulated games and for any other local game the user
//! points at a RetroAchievements game.
//!
//! Modelled on the RetroAchievements provider of PlayniteAchievements (see the Santodan fork):
//!
//! * One account (user name + Web API key from retroachievements.org → Settings → Keys) is kept in Morpheus's
//!   achievement settings.
//! * A game is tied to a RetroAchievements **game id**. Per game this is either typed in ("RetroAchievements
//!   game id" in Manage Achievements, which always wins) or, for cartridge systems whose ROM is hashed as a
//!   whole file, found from the ROM's MD5 through RetroAchievements' own hash list. Disc systems and
//!   Nintendo DS use a console specific hash, so for them the id is typed in once.
//! * Names, descriptions, points, badges, the global percentage and the account's unlocks come from
//!   `API_GetGameInfoAndUserProgress`. The answer is cached on disk and refreshed in the background (about
//!   every 20 s while the game runs, every 10 minutes otherwise), so the panel and the pop-ups never wait.
//!
//! Everything here is network + parsing only; the window and the watcher live in `achievements.rs`/`ui`.

use crate::achievements::Def;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const API: &str = "https://retroachievements.org/API";
const BADGES: &str = "https://media.retroachievements.org/Badge";
/// ROMs bigger than this are not hashed for the automatic lookup.
const MAX_HASH_BYTES: u64 = 96 * 1024 * 1024;

/// The account the lookups run as.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Account {
    pub user: String,
    pub key: String,
}

impl Account {
    pub fn ready(&self) -> bool {
        !self.user.trim().is_empty() && !self.key.trim().is_empty()
    }
}

fn account() -> &'static Mutex<Account> {
    static A: OnceLock<Mutex<Account>> = OnceLock::new();
    A.get_or_init(|| Mutex::new(Account::default()))
}

/// Set by the UI whenever the settings are loaded or changed.
pub fn set_account(a: Account) {
    if let Ok(mut g) = account().lock() {
        *g = a;
    }
}

pub fn current_account() -> Account {
    account().lock().map(|a| a.clone()).unwrap_or_default()
}

/// What one game looks like on RetroAchievements for this account.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    pub title: String,
    pub defs: Vec<Def>,
    /// Upper-cased achievement id → unix time of the unlock.
    pub unlocked: BTreeMap<String, u64>,
    /// When the answer was downloaded (unix seconds).
    #[serde(default)]
    pub fetched: u64,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ---------------------------------------------------------------- parsing

/// Days since 1970-01-01 of a civil date (the inverse of `achievements::date`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `2024-05-01 12:34:56` (UTC, what RetroAchievements sends) as unix seconds. Anything else → `None`.
pub fn parse_time(s: &str) -> Option<u64> {
    let s = s.trim();
    let (date, time) = s.split_once([' ', 'T'])?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let time = time.trim_end_matches('Z');
    let time = time.split('.').next()?;
    let mut t = time.split(':').map(|p| p.parse::<i64>().ok());
    let (hh, mm, ss) = (t.next()??, t.next()??, t.next().flatten().unwrap_or(0));
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    let secs = days_from_civil(y, m, day) * 86_400 + hh * 3600 + mm * 60 + ss;
    u64::try_from(secs).ok().filter(|s| *s > 0)
}

fn num(v: Option<&serde_json::Value>) -> Option<f64> {
    match v? {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn text(v: Option<&serde_json::Value>) -> String {
    match v {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// The answer of `API_GetGameInfoAndUserProgress`.
///
/// RetroAchievements lists the achievements as an object keyed by id. A set can hold a few of different
/// kinds (`missable`, `progression`, `win_condition`, or none); all of them count. An unlock counts at the
/// time of the hardcore unlock when there is one (the softcore one otherwise), the way the site's own
/// progress does.
pub fn parse_progress(json: &str) -> Result<Progress, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("not JSON: {e}"))?;
    if let Some(msg) = v.get("message").or_else(|| v.get("Error")).or_else(|| v.get("error")).and_then(|m| m.as_str()) {
        return Err(msg.to_string());
    }
    let players = num(v.get("NumDistinctPlayers").or_else(|| v.get("NumDistinctPlayersCasual"))).unwrap_or(0.0);
    let Some(ach) = v.get("Achievements").and_then(|a| a.as_object()) else {
        // A game without a set has `Achievements` null or empty.
        return Ok(Progress { title: text(v.get("Title")), ..Default::default() });
    };
    let mut rows: Vec<(f64, u64, Def, Option<u64>)> = Vec::new();
    for (key, a) in ach {
        let id = {
            let t = text(a.get("ID"));
            if t.is_empty() { key.clone() } else { t }
        };
        let badge = text(a.get("BadgeName"));
        let awarded = num(a.get("NumAwarded")).unwrap_or(0.0);
        let percent = (players > 0.0).then(|| ((awarded / players) * 100.0).clamp(0.0, 100.0) as f32);
        let earned = ["DateEarnedHardcore", "DateEarned"]
            .iter()
            .filter_map(|k| a.get(*k).and_then(|d| d.as_str()).and_then(parse_time))
            .next();
        let def = Def {
            id: id.clone(),
            name: text(a.get("Title")),
            desc: text(a.get("Description")),
            hidden: false,
            icon: if badge.is_empty() { String::new() } else { format!("{BADGES}/{badge}.png") },
            percent,
        };
        rows.push((num(a.get("DisplayOrder")).unwrap_or(0.0), id.parse::<u64>().unwrap_or(0), def, earned));
    }
    // The order of the site (DisplayOrder, then id).
    rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
    let mut p = Progress { title: text(v.get("Title")), fetched: now_secs(), ..Default::default() };
    for (_, _, d, earned) in rows {
        if let Some(t) = earned {
            p.unlocked.insert(d.id.to_ascii_uppercase(), t);
        }
        p.defs.push(d);
    }
    Ok(p)
}

/// The answer of `dorequest.php?r=gameid`. `None` for an unknown hash.
pub fn parse_game_id(json: &str) -> Option<u32> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let id = num(v.get("GameID"))? as u32;
    (id > 0).then_some(id)
}

// ---------------------------------------------------------------- ROM hashing

/// What kind of file the automatic lookup understands (RetroAchievements hashes these as a whole file, with
/// the small exceptions handled in `hash_command`).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Hash {
    Whole,
    /// iNES files: the 16 byte header is not part of the hash.
    Nes,
    /// Super Nintendo: a 512 byte copier header (file size % 1024 == 512) is not part of the hash.
    Snes,
}

fn hash_kind(rom: &Path) -> Option<Hash> {
    match rom.extension()?.to_string_lossy().to_ascii_lowercase().as_str() {
        "gb" | "gbc" | "gba" | "z64" => Some(Hash::Whole),
        "nes" => Some(Hash::Nes),
        "sfc" | "smc" => Some(Hash::Snes),
        _ => None,
    }
}

/// Whether the automatic lookup can handle this ROM (otherwise the id has to be typed in).
pub fn auto_hashable(rom: &Path) -> bool {
    hash_kind(rom).is_some()
        && rom.metadata().map(|m| m.is_file() && m.len() <= MAX_HASH_BYTES).unwrap_or(false)
}

/// The MD5 of the ROM the way RetroAchievements computes it for the systems in `Hash`.
pub fn rom_md5(rom: &Path) -> Result<String, String> {
    let kind = hash_kind(rom).ok_or("this system's ROMs aren't hashed here")?;
    let len = rom.metadata().map_err(|e| e.to_string())?.len();
    let skip: u64 = match kind {
        Hash::Whole => 0,
        Hash::Nes => {
            let mut head = [0u8; 4];
            use std::io::Read;
            std::fs::File::open(rom).and_then(|mut f| f.read_exact(&mut head)).map_err(|e| e.to_string())?;
            if &head == b"NES\x1a" { 16 } else { 0 }
        }
        Hash::Snes => if len % 1024 == 512 { 512 } else { 0 },
    };
    let out = Command::new("sh")
        .arg("-c")
        .arg("tail -c +\"$1\" -- \"$2\" | md5sum")
        .arg("sh")
        .arg((skip + 1).to_string())
        .arg(rom)
        .output()
        .map_err(|e| format!("md5sum failed: {e}"))?;
    let s = String::from_utf8_lossy(&out.stdout);
    let md5 = s.split_whitespace().next().unwrap_or("");
    if md5.len() == 32 && md5.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(md5.to_ascii_lowercase())
    } else {
        Err("md5sum gave no hash".into())
    }
}

// ---------------------------------------------------------------- disk cache

fn dir() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/retroachievements")
}

fn progress_path(game: u32) -> PathBuf {
    dir().join(format!("game-{game}.json"))
}

fn ids_path() -> PathBuf {
    dir().join("rom-ids.json")
}

/// What the last download of this game said (nothing before the first one finishes).
pub fn cached(game: u32) -> Option<Progress> {
    std::fs::read_to_string(progress_path(game)).ok().and_then(|s| serde_json::from_str(&s).ok())
}

/// Forget every download (Settings → clear caches).
pub fn clear_cache() {
    let _ = std::fs::remove_dir_all(dir());
}

fn write_json<T: Serialize>(path: &Path, v: &T) {
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(t) = serde_json::to_string(v) {
        let _ = std::fs::write(path, t);
    }
}

// ---------------------------------------------------------------- network

fn curl(url: &str) -> Result<String, String> {
    let curl = crate::launch::find_in_path("curl").ok_or("curl isn't installed")?;
    let out = Command::new(curl)
        .args(["-sSL", "--max-time", "20", "-A", "Morpheus", url])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("request failed ({})", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn enc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for b in s.trim().bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

pub fn progress_url(acc: &Account, game: u32) -> String {
    format!("{API}/API_GetGameInfoAndUserProgress.php?z={u}&y={k}&u={u}&g={game}&a=1", u = enc(&acc.user), k = enc(&acc.key))
}

pub fn hash_url(md5: &str) -> String {
    format!("https://retroachievements.org/dorequest.php?r=gameid&m={}", enc(md5))
}

fn download(acc: &Account, game: u32) -> Result<Progress, String> {
    let body = curl(&progress_url(acc, game))?;
    let t = body.trim();
    if t.starts_with('<') {
        return Err("RetroAchievements answered with a web page (wrong user name or key?)".into());
    }
    if t.contains("Invalid API Key") || t.contains("Unauthorized") {
        return Err("RetroAchievements didn't accept the user name / Web API key".into());
    }
    parse_progress(t)
}

// ---------------------------------------------------------------- background jobs

fn in_flight() -> &'static Mutex<HashSet<u32>> {
    static S: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashSet::new()))
}

fn errors() -> &'static Mutex<HashMap<u32, String>> {
    static S: OnceLock<Mutex<HashMap<u32, String>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}

/// When a failed download may be tried again.
fn retry_at() -> &'static Mutex<HashMap<u32, std::time::Instant>> {
    static S: OnceLock<Mutex<HashMap<u32, std::time::Instant>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn fetching(game: u32) -> bool {
    in_flight().lock().map(|s| s.contains(&game)).unwrap_or(false)
}

pub fn fetch_error(game: u32) -> Option<String> {
    errors().lock().ok().and_then(|m| m.get(&game).cloned())
}

/// Makes sure the cached answer for `game` is not older than `max_age`; starts a download when it is (or
/// there is none). Does nothing without an account, while one is running, or shortly after a failure.
/// `repaint` wakes the UI when a download finished.
pub fn ensure(game: u32, max_age: Duration, repaint: impl Fn() + Send + 'static) {
    let acc = current_account();
    if !acc.ready() {
        return;
    }
    let fresh = cached(game).is_some_and(|p| now_secs().saturating_sub(p.fetched) < max_age.as_secs());
    if fresh {
        return;
    }
    if retry_at().lock().ok().and_then(|m| m.get(&game).copied()).is_some_and(|t| std::time::Instant::now() < t) {
        return;
    }
    {
        let Ok(mut s) = in_flight().lock() else { return };
        if !s.insert(game) {
            return;
        }
    }
    std::thread::spawn(move || {
        match download(&acc, game) {
            Ok(p) => {
                write_json(&progress_path(game), &p);
                if let Ok(mut e) = errors().lock() {
                    e.remove(&game);
                }
                if let Ok(mut r) = retry_at().lock() {
                    r.remove(&game);
                }
            }
            Err(e) => {
                crate::achievements::log(&format!("retroachievements game {game}: {e}"));
                if let Ok(mut m) = errors().lock() {
                    m.insert(game, e);
                }
                if let Ok(mut r) = retry_at().lock() {
                    r.insert(game, std::time::Instant::now() + Duration::from_secs(60));
                }
            }
        }
        if let Ok(mut s) = in_flight().lock() {
            s.remove(&game);
        }
        repaint();
    });
}

// ---- finding the game id of a ROM

fn rom_ids() -> &'static Mutex<HashMap<String, u32>> {
    static S: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    S.get_or_init(|| {
        let m: HashMap<String, u32> = std::fs::read_to_string(ids_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        Mutex::new(m)
    })
}

fn lookups() -> &'static Mutex<HashSet<String>> {
    static S: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashSet::new()))
}

/// The key a ROM is remembered under (its path and size, so a replaced file is looked up again).
fn rom_key(rom: &Path) -> String {
    format!("{}|{}", rom.display(), rom.metadata().map(|m| m.len()).unwrap_or(0))
}

// ---- finding the game by its title (disc systems, or a ROM whose hash is unknown)

/// RetroAchievements' console number of a Morpheus system (`emu.rs` platform names).
pub fn console_id(platform: &str) -> Option<u32> {
    Some(match platform {
        "Sony PlayStation" => 12,
        "Sony PlayStation 2" => 21,
        "Sony PSP" => 41,
        "Nintendo GameCube" => 16,
        "Nintendo Wii" => 19,
        "Nintendo 64" => 2,
        "Super Nintendo" => 3,
        "Nintendo Entertainment System" => 7,
        "Game Boy" => 4,
        "Game Boy Color" => 6,
        "Game Boy Advance" => 5,
        "Nintendo DS" => 18,
        _ => return None,
    })
}

/// One entry of RetroAchievements' game list of a console (only games that have achievements).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListGame {
    pub id: u32,
    pub title: String,
    #[serde(default)]
    pub achievements: u32,
}

/// The answer of `API_GetGameList.php`.
pub fn parse_game_list(json: &str) -> Result<Vec<ListGame>, String> {
    let v: serde_json::Value = serde_json::from_str(json.trim()).map_err(|_| "RetroAchievements sent a list Morpheus can't read".to_string())?;
    let Some(list) = v.as_array() else {
        let m = text(v.get("message"));
        return Err(if m.trim().is_empty() { "RetroAchievements sent no game list".to_string() } else { m });
    };
    Ok(list
        .iter()
        .filter_map(|g| {
            let id = num(g.get("ID"))? as u32;
            let title = text(g.get("Title"));
            (id > 0 && !title.is_empty()).then(|| ListGame { id, title, achievements: num(g.get("NumAchievements")).unwrap_or(0.0) as u32 })
        })
        .collect())
}

/// A title reduced to what two spellings of the same game share: lower case, no tags in brackets, "Zelda,
/// The" turned round, no punctuation, no leading article.
pub fn norm_title(s: &str) -> String {
    let mut depth = 0i32;
    let mut t = String::new();
    for c in s.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ if depth == 0 => t.push(c),
            _ => {}
        }
    }
    let t = t.to_lowercase().replace('&', " and ");
    static ART: OnceLock<regex::Regex> = OnceLock::new();
    let art = ART.get_or_init(|| regex::Regex::new(r"^(.*?), (the|a|an)(\s*[:\-\u{2013}].*)?$").unwrap());
    let t = match art.captures(&t) {
        Some(c) => format!("{} {}{}", &c[2], &c[1], c.get(3).map_or("", |m| m.as_str())),
        None => t,
    };
    let words: Vec<String> = t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect();
    let words: &[String] = match words.first().map(String::as_str) {
        Some("the" | "a" | "an") if words.len() > 1 => &words[1..],
        _ => &words,
    };
    words.join(" ")
}

/// The game of a console's list that `title` means: the same title, else a very close one. Hacks, demos and
/// subsets ("~Hack~ ...") never count.
pub fn pick_by_title(list: &[ListGame], title: &str) -> Option<u32> {
    let want = norm_title(title);
    if want.is_empty() {
        return None;
    }
    let real = |g: &&ListGame| !g.title.starts_with('~') && !g.title.contains("[Subset");
    let best = |it: Vec<&ListGame>| it.into_iter().max_by_key(|g| g.achievements).map(|g| g.id);
    if let Some(id) = best(list.iter().filter(real).filter(|g| norm_title(&g.title) == want).collect()) {
        return Some(id);
    }
    let ws: HashSet<&str> = want.split(' ').collect();
    let mut scored: Vec<(f32, &ListGame)> = list
        .iter()
        .filter(real)
        .filter_map(|g| {
            let n = norm_title(&g.title);
            let gs: HashSet<&str> = n.split(' ').collect();
            let (i, u) = (ws.intersection(&gs).count() as f32, ws.union(&gs).count() as f32);
            (u > 0.0 && i / u >= 0.8).then_some((i / u, g))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.achievements.cmp(&a.1.achievements)));
    // only when the best is clearly ahead of the next one
    match scored.as_slice() {
        [] => None,
        [one] => Some(one.1.id),
        [a, b, ..] => (a.0 > b.0).then_some(a.1.id),
    }
}

fn games_path(console: u32) -> PathBuf {
    dir().join(format!("games-{console}.json"))
}

pub fn game_list_url(acc: &Account, console: u32) -> String {
    format!("{API}/API_GetGameList.php?z={u}&y={k}&i={console}&f=1", u = enc(&acc.user), k = enc(&acc.key))
}

/// A console's list of games with achievements: from the disk when it is under a week old, else downloaded.
fn console_games(acc: &Account, console: u32) -> Result<Vec<ListGame>, String> {
    let path = games_path(console);
    let fresh = path.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age < Duration::from_secs(7 * 86_400));
    if fresh {
        if let Some(list) = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Vec<ListGame>>(&s).ok()) {
            return Ok(list);
        }
    }
    let body = curl(&game_list_url(acc, console))?;
    if body.trim_start().starts_with('<') {
        return Err("RetroAchievements answered with a web page (wrong user name or key?)".into());
    }
    let list = parse_game_list(&body)?;
    write_json(&path, &list);
    Ok(list)
}

// ---- who is asking

/// What Morpheus knows about an emulated game: its ROM, the system and the name in the library.
#[derive(Debug, Clone, Copy, Default)]
pub struct Who<'a> {
    pub rom: Option<&'a Path>,
    pub platform: &'a str,
    pub title: &'a str,
}

impl Who<'_> {
    /// Whether there is anything to look the game up by.
    fn can_look(&self) -> bool {
        self.rom.is_some_and(auto_hashable) || (console_id(self.platform).is_some() && !self.title.trim().is_empty())
    }
    /// Where the answer is remembered. The ROM's path and size, so a replaced file is looked up again, and the
    /// name, so a renamed game is. The trailing number changes when the way of looking changes.
    fn key(&self) -> String {
        format!("{}|{}|{}|v2", self.rom.map(rom_key).unwrap_or_default(), self.platform, self.title.trim())
    }
}

fn retry_at_lookup() -> &'static Mutex<HashMap<String, std::time::Instant>> {
    static S: OnceLock<Mutex<HashMap<String, std::time::Instant>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The game id found for this game so far (never blocks). `None` while unknown or not found.
fn found_game(who: &Who) -> Option<u32> {
    rom_ids().lock().ok().and_then(|m| m.get(&who.key()).copied()).filter(|id| *id > 0)
}

/// Looks the game up in the background (once per game): the ROM's hash first, then its title in the console's
/// list. Not finding it is remembered as 0 so it is not asked again every few seconds; a network failure is
/// retried after a minute.
fn spawn_lookup(who: &Who, repaint: impl Fn() + Send + 'static) {
    if !who.can_look() {
        return;
    }
    let key = who.key();
    if rom_ids().lock().map(|m| m.contains_key(&key)).unwrap_or(true) {
        return;
    }
    if retry_at_lookup().lock().ok().and_then(|m| m.get(&key).copied()).is_some_and(|t| t > std::time::Instant::now()) {
        return;
    }
    {
        let Ok(mut s) = lookups().lock() else { return };
        if !s.insert(key.clone()) {
            return;
        }
    }
    let (rom, platform, title) = (who.rom.map(Path::to_path_buf), who.platform.to_string(), who.title.trim().to_string());
    let acc = current_account();
    std::thread::spawn(move || {
        let result = look_up(&acc, rom.as_deref(), &platform, &title);
        match result {
            Ok(id) => {
                crate::achievements::log(&format!("retroachievements: {title} ({platform}) is game {}", if id > 0 { id.to_string() } else { "unknown".into() }));
                if let Ok(mut m) = rom_ids().lock() {
                    m.insert(key.clone(), id);
                    write_json(&ids_path(), &*m);
                }
            }
            Err(e) => {
                crate::achievements::log(&format!("retroachievements: looking up {title} failed: {e}"));
                if let Ok(mut m) = retry_at_lookup().lock() {
                    m.insert(key.clone(), std::time::Instant::now() + Duration::from_secs(60));
                }
            }
        }
        if let Ok(mut s) = lookups().lock() {
            s.remove(&key);
        }
        repaint();
    });
}

/// 0 = RetroAchievements doesn't know the game.
fn look_up(acc: &Account, rom: Option<&Path>, platform: &str, title: &str) -> Result<u32, String> {
    let opts = crate::emuach::config();
    if let Some(rom) = rom.filter(|r| !opts.no_hash && auto_hashable(r)) {
        let md5 = rom_md5(rom)?;
        crate::achievements::log(&format!("retroachievements: {} has the hash {md5}", rom.display()));
        let id = parse_game_id(&curl(&hash_url(&md5))?).unwrap_or(0);
        if id > 0 {
            return Ok(id);
        }
    }
    let Some(console) = console_id(platform).filter(|_| !opts.no_name && !title.is_empty()) else { return Ok(0) };
    Ok(pick_by_title(&console_games(acc, console)?, title).unwrap_or(0))
}

/// Where a game's lookup stands, for the window's note.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Match {
    /// Nothing to look it up by (not an emulated game of a known system).
    Nothing,
    NeedAccount,
    Looking,
    NotFound,
    Found(u32),
}

pub fn match_state(typed: Option<u32>, who: &Who) -> Match {
    if let Some(id) = typed.filter(|id| *id > 0) {
        return Match::Found(id);
    }
    if !who.can_look() {
        return Match::Nothing;
    }
    if let Some(id) = found_game(who) {
        return Match::Found(id);
    }
    if !current_account().ready() {
        return Match::NeedAccount;
    }
    match rom_ids().lock().map(|m| m.contains_key(&who.key())) {
        Ok(true) => Match::NotFound,
        _ => Match::Looking,
    }
}

/// The RetroAchievements game of a local game: the id typed in (which always wins), else the one found by
/// the ROM's hash or the game's title (looked up in the background, only with an account set up). `None`
/// while unknown.
pub fn game_for(typed: Option<u32>, who: &Who, repaint: impl Fn() + Send + 'static) -> Option<u32> {
    if let Some(id) = typed.filter(|id| *id > 0) {
        return Some(id);
    }
    if let Some(id) = found_game(who) {
        return Some(id);
    }
    if current_account().ready() {
        spawn_lookup(who, repaint);
    }
    None
}

// ---- is the account good?

/// What RetroAchievements says about the user name and key.
#[derive(Debug, Clone, PartialEq)]
pub enum Login {
    /// Nothing typed in yet.
    None,
    Checking,
    Ok { user: String, points: u64 },
    Failed(String),
}

/// The answer of `API_GetUserProfile.php`: the user name as RetroAchievements writes it, and the points.
pub fn parse_profile(body: &str) -> Result<(String, u64), String> {
    let t = body.trim();
    if t.starts_with('<') {
        return Err("RetroAchievements answered with a web page, try again later".into());
    }
    let low = t.to_lowercase();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(t) {
        let user = text(v.get("User"));
        if !user.is_empty() {
            return Ok((user, num(v.get("TotalPoints")).unwrap_or(0.0) as u64));
        }
        let msg = text(v.get("message")).to_lowercase();
        if msg.contains("not found") || msg.contains("no user") {
            return Err("RetroAchievements has no user with that name".into());
        }
    }
    if low.contains("invalid api key") || low.contains("unauthorized") || low.contains("unauthenticated") {
        return Err("RetroAchievements didn't accept this Web API key (check the key and the user name)".into());
    }
    if low.contains("not found") {
        return Err("RetroAchievements has no user with that name".into());
    }
    Err("RetroAchievements gave an answer Morpheus doesn't understand".into())
}

fn check_login(acc: &Account) -> Login {
    let url = format!("{API}/API_GetUserProfile.php?z={u}&y={k}&u={u}", u = enc(&acc.user), k = enc(&acc.key));
    match curl(&url) {
        Err(e) => Login::Failed(format!("Couldn't reach RetroAchievements ({e})")),
        Ok(body) => match parse_profile(&body) {
            Ok((user, points)) => Login::Ok { user, points },
            Err(e) => Login::Failed(e),
        },
    }
}

struct LoginState {
    acc: Account,
    since: std::time::Instant,
    started: bool,
    result: Login,
}

fn login_state() -> &'static Mutex<Option<LoginState>> {
    static S: OnceLock<Mutex<Option<LoginState>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

/// Whether the account works. Checked in the background once the user name and key have stood still for a
/// moment (so typing doesn't ask for every letter), and again when either changes.
pub fn login(acc: &Account, repaint: impl Fn() + Send + 'static) -> Login {
    if !acc.ready() {
        return Login::None;
    }
    let Ok(mut g) = login_state().lock() else { return Login::Checking };
    if g.as_ref().is_none_or(|s| s.acc != *acc) {
        *g = Some(LoginState { acc: acc.clone(), since: std::time::Instant::now(), started: false, result: Login::Checking });
    }
    let Some(s) = g.as_mut() else { return Login::Checking };
    if !s.started && s.since.elapsed() >= Duration::from_millis(700) {
        s.started = true;
        let acc = acc.clone();
        std::thread::spawn(move || {
            let r = check_login(&acc);
            if let Ok(mut g) = login_state().lock() {
                if let Some(s) = g.as_mut().filter(|s| s.acc == acc) {
                    s.result = r;
                }
            }
            repaint();
        });
    }
    s.result.clone()
}

/// The ROM a launcher entry starts: the last word of its arguments that is an existing file.
pub fn rom_of_args(args: &str) -> Option<PathBuf> {
    let words = shlex::split(args)?;
    words.iter().rev().map(PathBuf::from).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_utc_unix_seconds() {
        assert_eq!(parse_time("1970-01-02 00:00:00"), Some(86_400));
        assert_eq!(parse_time("2024-05-01 12:34:56"), Some(1_714_566_896));
        assert_eq!(parse_time("2024-05-01T12:34:56Z"), Some(1_714_566_896));
        assert_eq!(parse_time("nonsense"), None);
        assert_eq!(parse_time("2024-13-01 00:00:00"), None);
    }

    #[test]
    fn dates_round_trip_with_the_window_formatter() {
        let t = parse_time("2026-09-01 23:10:00").unwrap();
        assert_eq!(crate::achievements::date(t), "2026-09-01");
    }

    const SAMPLE: &str = r#"{
        "ID": 1, "Title": "Sonic the Hedgehog", "NumDistinctPlayers": 1000,
        "Achievements": {
            "9": {"ID": 9, "Title": "Second", "Description": "d2", "BadgeName": "222", "DisplayOrder": 2,
                  "NumAwarded": 500, "NumAwardedHardcore": 400},
            "7": {"ID": 7, "Title": "First", "Description": "d1", "BadgeName": "111", "DisplayOrder": 1,
                  "NumAwarded": 250, "NumAwardedHardcore": 200, "DateEarned": "2024-05-01 12:00:00",
                  "DateEarnedHardcore": "2024-05-02 12:00:00"}
        }}"#;

    #[test]
    fn progress_is_parsed_in_the_sites_order() {
        let p = parse_progress(SAMPLE).unwrap();
        assert_eq!(p.title, "Sonic the Hedgehog");
        let ids: Vec<&str> = p.defs.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["7", "9"]);
        assert_eq!(p.defs[0].icon, "https://media.retroachievements.org/Badge/111.png");
        assert_eq!(p.defs[0].percent, Some(25.0));
        assert_eq!(p.defs[1].percent, Some(50.0));
        // The hardcore time wins over the softcore one; the locked one is not in the map.
        assert_eq!(p.unlocked.get("7"), parse_time("2024-05-02 12:00:00").as_ref());
        assert!(!p.unlocked.contains_key("9"));
    }

    #[test]
    fn a_game_without_a_set_is_empty_not_an_error() {
        let p = parse_progress(r#"{"ID": 5, "Title": "X", "Achievements": null}"#).unwrap();
        assert!(p.defs.is_empty());
        assert_eq!(p.title, "X");
    }

    #[test]
    fn api_errors_are_reported() {
        assert_eq!(parse_progress(r#"{"message":"Invalid API Key"}"#).unwrap_err(), "Invalid API Key");
        assert!(parse_progress("<html>").is_err());
    }

    #[test]
    fn game_ids_from_the_hash_list() {
        assert_eq!(parse_game_id(r#"{"Success":true,"GameID":1234}"#), Some(1234));
        assert_eq!(parse_game_id(r#"{"Success":true,"GameID":0}"#), None);
        assert_eq!(parse_game_id("garbage"), None);
    }

    #[test]
    fn urls_are_escaped() {
        let acc = Account { user: "A B".into(), key: "k&y".into() };
        let u = progress_url(&acc, 7);
        assert!(u.contains("z=A%20B&y=k%26y&u=A%20B&g=7"));
    }

    #[test]
    fn only_whole_file_systems_are_hashed() {
        assert!(hash_kind(Path::new("a.GBA")).is_some());
        assert!(hash_kind(Path::new("a.sfc")).is_some());
        assert!(hash_kind(Path::new("a.iso")).is_none());
        assert!(hash_kind(Path::new("a.nds")).is_none());
    }

    #[test]
    fn nes_and_snes_headers_are_skipped() {
        let d = tempfile::tempdir().unwrap();
        // iNES: 16 byte header + "abc"
        let nes = d.path().join("g.nes");
        let mut bytes = b"NES\x1a".to_vec();
        bytes.extend([0u8; 12]);
        bytes.extend(b"abc");
        std::fs::write(&nes, bytes).unwrap();
        assert_eq!(rom_md5(&nes).unwrap(), "900150983cd24fb0d6963f7d28e17f72"); // md5("abc")
        // SNES: a 512 byte copier header in front of the same bytes as a headerless dump
        let smc = d.path().join("g.smc");
        let mut s = vec![0u8; 512];
        s.extend(b"abc");
        s.extend(vec![0u8; 1021]); // 512 + 1024 bytes: size % 1024 == 512
        std::fs::write(&smc, &s).unwrap();
        let plain = d.path().join("p.sfc");
        let mut p = b"abc".to_vec();
        p.extend(vec![0u8; 1021]);
        std::fs::write(&plain, &p).unwrap();
        assert_eq!(rom_md5(&smc).unwrap(), rom_md5(&plain).unwrap());
    }

    #[test]
    fn the_rom_is_the_last_existing_file_in_the_arguments() {
        let d = tempfile::tempdir().unwrap();
        let rom = d.path().join("My Game.gba");
        std::fs::write(&rom, b"x").unwrap();
        let args = format!("-f -- '{}'", rom.display());
        assert_eq!(rom_of_args(&args), Some(rom));
        assert_eq!(rom_of_args("--flag only"), None);
    }

    fn lg(id: u32, title: &str, n: u32) -> ListGame {
        ListGame { id, title: title.into(), achievements: n }
    }

    #[test]
    fn titles_are_compared_by_what_they_share() {
        assert_eq!(norm_title("Legend of Zelda, The - Ocarina of Time (USA) [!]"), "legend of zelda ocarina of time");
        assert_eq!(norm_title("The Legend of Zelda: Ocarina of Time"), "legend of zelda ocarina of time");
        assert_eq!(norm_title("Crash Bandicoot"), "crash bandicoot");
        assert_eq!(norm_title("Tom & Jerry"), "tom and jerry");
    }

    #[test]
    fn a_game_is_picked_by_its_title() {
        let list = vec![lg(1, "~Hack~ Crash Bandicoot Remix", 50), lg(2, "Crash Bandicoot", 40), lg(3, "Crash Bandicoot 2: Cortex Strikes Back", 45), lg(4, "Final Fantasy VII", 60), lg(5, "Zelda, The Legend of", 10)];
        assert_eq!(pick_by_title(&list, "Crash Bandicoot"), Some(2));
        assert_eq!(pick_by_title(&list, "Final Fantasy VII"), Some(4));
        assert_eq!(pick_by_title(&list, "crash bandicoot 2 - cortex strikes back"), Some(3));
        assert_eq!(pick_by_title(&list, "Something Else Entirely"), None);
        assert_eq!(pick_by_title(&list, ""), None);
        // the same title twice (two regions): the one with more achievements
        let two = vec![lg(7, "Game", 5), lg(8, "Game", 9)];
        assert_eq!(pick_by_title(&two, "Game"), Some(8));
    }

    #[test]
    fn the_game_list_and_the_console_numbers() {
        let l = parse_game_list(r#"[{"Title":"Sonic","ID":1,"ConsoleID":1,"NumAchievements":30},{"Title":"","ID":2}]"#).unwrap();
        assert_eq!(l, vec![lg(1, "Sonic", 30)]);
        assert!(parse_game_list(r#"{"message":"Invalid API Key"}"#).unwrap_err().contains("Invalid API Key"));
        assert_eq!(console_id("Sony PlayStation"), Some(12));
        assert_eq!(console_id("Nintendo DS"), Some(18));
        assert_eq!(console_id(""), None);
    }

    #[test]
    fn the_login_answer_is_understood() {
        assert_eq!(parse_profile(r#"{"User":"Danka322","TotalPoints":1234,"ID":5}"#).unwrap(), ("Danka322".to_string(), 1234));
        assert!(parse_profile(r#"{"message":"Invalid API Key"}"#).unwrap_err().contains("Web API key"));
        assert!(parse_profile("Invalid API Key").unwrap_err().contains("Web API key"));
        assert!(parse_profile(r#"{"message":"User not found"}"#).unwrap_err().contains("no user"));
        assert!(parse_profile("<html>").is_err());
    }

    #[test]
    fn a_game_can_be_looked_up_by_title_alone() {
        let who = Who { rom: None, platform: "Sony PlayStation", title: "Crash Bandicoot" };
        assert!(who.can_look());
        assert!(!Who { rom: None, platform: "", title: "Crash" }.can_look());
        assert_eq!(match_state(Some(5), &who), Match::Found(5));
        assert_eq!(match_state(None, &Who::default()), Match::Nothing);
    }
}
