//! Playtime, handled the way the Playnite overlay does: the game's total playtime is the time recorded
//! before this run (shown as "N Hours", ALL TIME), and the session is "now minus the moment the game
//! started" (hh:mm:ss, THIS SESSION). A session is added to the total when the game ends.
//!
//! Morpheus records the sessions itself (~/.config/morpheus/playtime.json, seconds per game key). A Steam game
//! with nothing recorded yet starts from the time Steam has for it (`Playtime`, minutes, in
//! userdata/<id>/config/localconfig.vdf).
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

#[derive(Default)]
struct State {
    loaded: bool,
    totals: BTreeMap<String, u64>,
    started: HashMap<String, Instant>,
    /// Suspended since / time suspended so far in this session (only when it is to be left out).
    paused: HashMap<String, (Option<Instant>, Duration)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn path() -> std::path::PathBuf {
    dirs::config_dir().unwrap_or_else(|| std::path::PathBuf::from(".")).join("morpheus/playtime.json")
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = g.get_or_insert_with(State::default);
    if !st.loaded {
        st.loaded = true;
        st.totals = std::fs::read_to_string(path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    }
    f(st)
}

fn save(totals: &BTreeMap<String, u64>) {
    let p = path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(t) = serde_json::to_string(totals) {
        let _ = std::fs::write(p, t);
    }
}

/// Call with the keys of the games that are running now (Running or Suspended). A game that just
/// appeared starts a session; one that went away adds its session to the total.
pub fn tick(running: &HashSet<String>, suspended: &HashSet<String>, min_minutes: u32) {
    with(|st| {
        for k in running {
            let p = st.paused.entry(k.clone()).or_default();
            match (suspended.contains(k), p.0) {
                (true, None) => p.0 = Some(Instant::now()),
                (false, Some(t)) => *p = (None, p.1 + t.elapsed()),
                _ => {}
            }
        }
        let mut new = Vec::new();
        for k in running {
            st.started.entry(k.clone()).or_insert_with(|| {
                new.push(k.clone());
                Instant::now()
            });
        }
        if !new.is_empty() {
            stamp(&new);
        }
        let gone: Vec<String> = st.started.keys().filter(|k| !running.contains(*k)).cloned().collect();
        if gone.is_empty() {
            return;
        }
        for k in gone {
            if let Some(t0) = st.started.remove(&k) {
                let (since, mut off) = st.paused.remove(&k).unwrap_or_default();
                off += since.map(|t| t.elapsed()).unwrap_or_default();
                let played = t0.elapsed().saturating_sub(off).as_secs();
                if played >= u64::from(min_minutes) * 60 {
                    let base = stored(st, &k);
                    st.totals.insert(k, base + played);
                }
            }
        }
        save(&st.totals);
    });
}

fn last_path() -> std::path::PathBuf {
    path().with_file_name("lastplayed.json")
}

static LAST: Mutex<Option<BTreeMap<String, u64>>> = Mutex::new(None);

fn with_last<R>(f: impl FnOnce(&mut BTreeMap<String, u64>) -> R) -> R {
    let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(|| {
        std::fs::read_to_string(last_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }))
}

fn stamp(keys: &[String]) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    with_last(|m| {
        for k in keys {
            m.insert(k.clone(), now);
        }
        let p = last_path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(t) = serde_json::to_string(m) {
            let _ = std::fs::write(p, t);
        }
    });
}

/// When Morpheus last saw the game start (unix seconds), 0 = never.
pub fn last_played(key: &str) -> u64 {
    with_last(|m| m.get(key).copied().unwrap_or(0))
}

fn stored(st: &mut State, key: &str) -> u64 {
    if let Some(v) = st.totals.get(key) {
        return *v;
    }
    key.strip_prefix("steam:").and_then(|id| id.parse::<u32>().ok()).and_then(steam_minutes).map(|m| m * 60).unwrap_or(0)
}

/// Playtime recorded before the current session (what Playnite shows as the game's playtime).
pub fn total(key: &str) -> Duration {
    with(|st| Duration::from_secs(stored(st, key)))
}

/// How long the current session has been going, if the game is running.
pub fn session(key: &str) -> Option<Duration> {
    with(|st| {
        let t0 = st.started.get(key)?;
        let (since, off) = st.paused.get(key).copied().unwrap_or_default();
        Some(t0.elapsed().saturating_sub(off + since.map(|t| t.elapsed()).unwrap_or_default()))
    })
}

/// "4 Hours" / "1 Hour" (whole hours, like the overlay's ALL TIME).
pub fn hours_text(d: Duration) -> String {
    let h = d.as_secs() / 3600;
    format!("{h} {}", if h == 1 { "Hour" } else { "Hours" })
}

/// Playtime for the details panel: the overlay's whole hours, or minutes while under an hour.
pub fn summary_text(d: Duration) -> String {
    if d.as_secs() < 3600 {
        format!("{} min", d.as_secs() / 60)
    } else {
        hours_text(d)
    }
}

/// "hh:mm:ss" (THIS SESSION).
pub fn clock_text(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

/// What Steam's localconfig.vdf files say, read once and kept until one of them changes.
#[derive(Default)]
struct SteamTimes {
    checked: Option<Instant>,
    stamps: Vec<(PathBuf, Option<SystemTime>)>,
    minutes: HashMap<u32, u64>,
}

static STEAM: Mutex<Option<SteamTimes>> = Mutex::new(None);

/// How often the files are looked at again. The list asks for every game on every frame, so this
/// lookup must not touch the disk each time.
const RECHECK: Duration = Duration::from_secs(5);

/// Minutes Steam has for the game in localconfig.vdf (the first account that has it).
fn steam_minutes(appid: u32) -> Option<u64> {
    let mut g = STEAM.lock().unwrap_or_else(|e| e.into_inner());
    let cache = g.get_or_insert_with(SteamTimes::default);
    if cache.checked.map_or(true, |t| t.elapsed() >= RECHECK) {
        let files = crate::steamopts::config_files(&crate::steam::steam_roots());
        let stamps: Vec<_> = files.into_iter().map(|f| {
            let m = std::fs::metadata(&f).and_then(|m| m.modified()).ok();
            (f, m)
        }).collect();
        if cache.checked.is_none() || stamps != cache.stamps {
            cache.minutes.clear();
            for (f, _) in &stamps {
                let Ok(text) = std::fs::read_to_string(f) else { continue };
                for (id, m) in all_minutes(&text) {
                    cache.minutes.entry(id).or_insert(m);
                }
            }
            cache.stamps = stamps;
        }
        cache.checked = Some(Instant::now());
    }
    cache.minutes.get(&appid).copied()
}

/// Every `Playtime` in the file, by the closest enclosing block with a numeric name, in one pass.
fn all_minutes(text: &str) -> HashMap<u32, u64> {
    let mut out = HashMap::new();
    let mut blocks: Vec<Option<u32>> = Vec::new();
    let mut name = None;
    for t in text.lines().map(str::trim) {
        if t == "{" {
            blocks.push(name.take());
        } else if t == "}" {
            blocks.pop();
        } else if let Some(rest) = t.strip_prefix("\"Playtime\"") {
            if let (Some(id), Ok(m)) = (blocks.iter().rev().find_map(|b| *b), rest.trim().trim_matches('"').parse()) {
                out.entry(id).or_insert(m);
            }
        } else {
            name = t.trim_matches('"').parse().ok();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_match_the_overlay() {
        assert_eq!(hours_text(Duration::from_secs(3600)), "1 Hour");
        assert_eq!(hours_text(Duration::from_secs(4 * 3600 + 59)), "4 Hours");
        assert_eq!(clock_text(Duration::from_secs(20)), "00:00:20");
        assert_eq!(clock_text(Duration::from_secs(3 * 3600 + 61)), "03:01:01");
    }

    #[test]
    fn reads_steams_playtime() {
        let t = "\"apps\"\n{\n\t\t\"10\"\n\t\t{\n\t\t\t\"Playtime\"\t\t\"5\"\n\t\t}\n\t\t\"20\"\n\t\t{\n\t\t\t\"LastPlayed\"\t\t\"1\"\n\t\t\t\"Playtime\"\t\t\"240\"\n\t\t}\n}\n";
        let m = all_minutes(t);
        assert_eq!(m.get(&10), Some(&5));
        assert_eq!(m.get(&20), Some(&240));
        assert_eq!(m.get(&30), None);
    }
}
