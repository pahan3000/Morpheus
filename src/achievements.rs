//! Achievements for games that run through Proton, ported in spirit from the Playnite
//! "PlayniteAchievements" (Santodan fork) Local provider.
//!
//! * **Steam itself:** Steam keeps the account's unlocks and the achievement schema (names, descriptions, icons,
//!   hidden flags) in `<steam>/appcache/stats` (`UserGameStats_<account>_<app>.bin`,
//!   `UserGameStatsSchema_<app>.bin`), the same files Windows tools read. No key, no network.
//! * **Where unlocks are read from:** the Wine prefix of the game (Goldberg / GSE saves, OnlineFix,
//!   CODEX, RUNE) and the game folder (`achievements.json` / `achievements.ini`, any depth up to 5).
//!   JSON objects are progress files, JSON arrays are schemas (Goldberg's `steam_settings/achievements.json`).
//! * **Where names / descriptions come from:** a local schema file if the game has one, else the Steam
//!   Web API (needs a key, optional) merged with the public global-percentage list (no key needed).
//! * Requests go through `curl`, like the rest of Morpheus, in a background thread.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Def {
    pub id: String,
    pub name: String,
    pub desc: String,
    pub hidden: bool,
    pub icon: String,
    pub percent: Option<f32>,
}

/// Per-game settings (only used for Local games that Steam doesn't know the id of).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Overrides {
    #[serde(default)]
    pub appid: Option<u32>,
    /// Extra folder to look for achievement files in.
    #[serde(default)]
    pub folder: String,
    /// RetroAchievements game id (wins over the one found from the ROM's hash).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ra_game: Option<u32>,
    /// Save folder or file picked by hand (may hold path variables). Only it is read for unlocks.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub save: String,
    /// Keep cached unlocks on refresh. `None` = the global setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preserve: Option<bool>,
    /// Read everything again when the game closes. `None` = the global setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_close: Option<bool>,
}

impl Overrides {
    /// What `discover` takes as its extra folder: `=path` when a save source was picked by hand.
    pub fn source(&self, vars: &[(&str, String)]) -> String {
        if self.save.trim().is_empty() {
            self.folder.clone()
        } else {
            format!("={}", expand_vars(self.save.trim(), vars))
        }
    }
}

pub fn expand_vars(path: &str, vars: &[(&str, String)]) -> String {
    vars.iter().fold(path.to_string(), |p, (k, v)| p.replace(k, v))
}

fn kept_path(key: &str) -> PathBuf {
    let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    dirs::cache_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/unlocked").join(format!("{safe}.json"))
}

/// Forgets the cached unlocks (the save source was changed, so they may be another save's).
pub fn forget_kept(key: &str) {
    let _ = std::fs::remove_file(kept_path(key));
}

/// Cached unlock protection. An empty reading never clears anything. Otherwise `preserve` keeps every
/// unlock ever seen, and without it the new reading replaces the cache.
pub fn protect(key: &str, now: &mut BTreeMap<String, u64>, preserve: bool) {
    protect_at(&kept_path(key), now, preserve)
}

fn protect_at(path: &Path, now: &mut BTreeMap<String, u64>, preserve: bool) {
    let old: BTreeMap<String, u64> = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    if now.is_empty() {
        *now = old;
        return;
    }
    if preserve {
        for (id, t) in &old {
            let e = now.entry(id.clone()).or_insert(*t);
            if *e == 0 {
                *e = *t;
            }
        }
    }
    if *now != old {
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(t) = serde_json::to_string(now) {
            let _ = std::fs::write(path, t);
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub steam_api_key: String,
    /// Desktop notification + sound on unlock (on unless this is set).
    #[serde(default)]
    pub no_notify: bool,
    /// RetroAchievements account (user name + Web API key).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ra_user: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ra_key: String,
    #[serde(default)]
    pub games: BTreeMap<String, Overrides>,
    /// Global "preserve cached unlocks" switched off (it is on otherwise).
    #[serde(default)]
    pub no_preserve: bool,
    /// Global "refresh when a game closes".
    #[serde(default)]
    pub refresh_on_close: bool,
    /// Per emulator: switched off / data folder (see `emuach`).
    #[serde(default)]
    pub emulators: BTreeMap<String, crate::emuach::Cfg>,
    /// Emulator log files picked by hand, for instant RetroAchievements unlocks.
    #[serde(default)]
    pub emulator_logs: BTreeMap<String, String>,
    /// RetroAchievements: don't find games by ROM hash / by name.
    #[serde(default)]
    pub ra_no_hash: bool,
    #[serde(default)]
    pub ra_no_name: bool,
}

fn store_path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/achievements.json")
}

fn cache_path(appid: u32) -> PathBuf {
    dirs::cache_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/achievements").join(format!("{appid}.json"))
}

impl Store {
    pub fn load() -> Store {
        std::fs::read_to_string(store_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self) -> Result<(), String> {
        let p = store_path();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(p, text).map_err(|e| e.to_string())
    }
    pub fn over(&self, key: &str) -> Overrides {
        self.games.get(key).cloned().unwrap_or_default()
    }
}

// ---------------------------------------------------------------- parsing

fn as_text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Object(o) => o
            .get("english")
            .or_else(|| o.values().next())
            .map(as_text)
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn as_bool(v: Option<&serde_json::Value>) -> bool {
    match v {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(serde_json::Value::String(s)) => matches!(s.trim(), "1" | "true" | "True"),
        _ => false,
    }
}

/// Goldberg / GSE schema (`[{"name": ..., "displayName": ..., "description": ..., "hidden": ..., "icon": ...}]`).
pub fn parse_schema_json(s: &str) -> Option<Vec<Def>> {
    let v: serde_json::Value = serde_json::from_str(s).ok()?;
    let arr = v.as_array()?;
    let defs: Vec<Def> = arr
        .iter()
        .filter_map(|e| {
            let id = e.get("name").map(as_text).filter(|n| !n.is_empty())?;
            Some(Def {
                name: e.get("displayName").map(as_text).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone()),
                desc: e.get("description").map(as_text).unwrap_or_default(),
                hidden: as_bool(e.get("hidden")),
                icon: e.get("icon").map(as_text).unwrap_or_default(),
                percent: e.get("percent").and_then(|p| p.as_f64()).map(|p| p as f32),
                id,
            })
        })
        .collect();
    (!defs.is_empty()).then_some(defs)
}

/// Goldberg / GSE progress file: `{"ACH": {"earned": true, "earned_time": 1700000000}}`. Keys are upper-cased.
pub fn parse_progress_json(s: &str) -> Option<BTreeMap<String, u64>> {
    let v: serde_json::Value = serde_json::from_str(s).ok()?;
    let obj = v.as_object()?;
    let mut out = BTreeMap::new();
    for (k, e) in obj {
        if as_bool(e.get("earned")) || as_bool(e.get("achieved")) || as_bool(e.get("unlocked")) {
            let t = e.get("earned_time").or_else(|| e.get("unlock_time")).and_then(|t| t.as_u64()).unwrap_or(0);
            out.insert(k.to_ascii_uppercase(), t);
        }
    }
    Some(out)
}

/// CODEX / RUNE / OnlineFix style: `[ACH_NAME]` sections with `Achieved=1` and `UnlockTime=...`.
pub fn parse_ini(s: &str) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    let mut cur: Option<String> = None;
    let (mut done, mut time) = (false, 0u64);
    let flush = |cur: &mut Option<String>, done: &mut bool, time: &mut u64, out: &mut BTreeMap<String, u64>| {
        if let Some(name) = cur.take() {
            if *done {
                out.insert(name.to_ascii_uppercase(), *time);
            }
        }
        *done = false;
        *time = 0;
    };
    for line in s.lines() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            flush(&mut cur, &mut done, &mut time, &mut out);
            cur = Some(name.trim().to_string());
        } else if let Some((k, v)) = line.split_once('=') {
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            match k.as_str() {
                "achieved" | "earned" | "unlocked" | "unlockedstate" | "isachieved" => {
                    let v = v.trim_matches('"').to_ascii_lowercase();
                    done = matches!(v.as_str(), "true" | "yes" | "on") || v.parse::<i64>().is_ok_and(|n| n != 0);
                }
                "unlocktime" | "unlock_time" | "unlockedtime" | "timeunlocked" | "time_unlocked" | "timestamp" | "earned_time" | "time" => {
                    time = v.trim_matches('"').parse().unwrap_or(0)
                }
                _ => {}
            }
        }
    }
    flush(&mut cur, &mut done, &mut time, &mut out);
    out
}

// ---------------------------------------------------------------- discovery

const WANTED: [&str; 2] = ["achievements.json", "achievements.ini"];

/// Folders (relative to a Windows user profile) where cracks / emulators keep per-app saves. Matched without
/// regard to case: a Wine prefix on Linux is case sensitive, and prefixes differ (`documents`, `Documents`,
/// `My Documents`, ...). `Public` is a user of its own in a prefix, so `C:\Users\Public\Documents\...`
/// (CODEX, RUNE, OnlineFix) is covered by the same list.
const SAVE_ROOTS: [&str; 12] = [
    "AppData/Roaming/GSE Saves",
    "AppData/Roaming/Goldberg SteamEmu Saves",
    "Documents/OnlineFix",
    "My Documents/OnlineFix",
    "Documents/Steam/CODEX",
    "My Documents/Steam/CODEX",
    "Documents/Steam/RUNE",
    "My Documents/Steam/RUNE",
    "AppData/Roaming/Steam/CODEX",
    "AppData/Roaming/Steam/RUNE",
    "Application Data/GSE Saves",
    "Application Data/Goldberg SteamEmu Saves",
];

/// Where a *native* Linux Goldberg / GSE build (libsteam_api.so) keeps its saves, relative to the home folder.
const NATIVE_ROOTS: [&str; 4] = [
    ".local/share/GSE Saves",
    ".local/share/Goldberg SteamEmu Saves",
    ".config/GSE Saves",
    ".config/Goldberg SteamEmu Saves",
];

/// Every folder `base/rel` names, with each segment of `rel` matched ignoring case (a prefix can even hold
/// `Documents` and `documents` side by side, so all matches are returned).
fn join_ci(base: &Path, rel: &str) -> Vec<PathBuf> {
    let mut cur = vec![base.to_path_buf()];
    for seg in rel.split('/').filter(|s| !s.is_empty()) {
        let mut next = Vec::new();
        for dir in &cur {
            let Ok(rd) = std::fs::read_dir(dir) else { continue };
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().eq_ignore_ascii_case(seg) {
                    next.push(e.path());
                }
            }
        }
        cur = next;
        if cur.is_empty() {
            break;
        }
    }
    cur.retain(|p| p.is_dir());
    cur
}

/// Folders called `name` (any case) up to `depth` levels below `base`. Links are followed one level at a time, so a
/// link back up cannot loop.
fn dirs_named(base: &Path, name: &str, depth: u32) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if depth == 0 {
        return out;
    }
    for e in std::fs::read_dir(base).into_iter().flatten().flatten() {
        let p = e.path();
        if !std::fs::metadata(&p).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        if e.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
            out.push(p);
        } else {
            out.extend(dirs_named(&p, name, depth - 1));
        }
    }
    out
}

/// The text of a save / schema file. Cracks write UTF-8 (often with a BOM), UTF-16 (Windows tools) or a
/// legacy code page; an invalid byte must not make the whole file unreadable (it used to).
fn read_text(p: &Path) -> Option<String> {
    let b = std::fs::read(p).ok()?;
    if let Some(rest) = b.strip_prefix(&[0xFF, 0xFE]).or_else(|| b.strip_prefix(&[0xFE, 0xFF])) {
        let be = b.starts_with(&[0xFE, 0xFF]);
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
        return Some(String::from_utf16_lossy(&units));
    }
    let s = String::from_utf8_lossy(&b).into_owned();
    Some(s.trim_start_matches('\u{feff}').to_string())
}

fn walk(dir: &Path, depth: u32, budget: &mut u32, out: &mut Vec<PathBuf>) {
    if depth == 0 || *budget == 0 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let p = e.path();
        // `metadata` follows symlinks (a prefix's `Documents` is often a link; `depth` stops loops).
        let Ok(md) = std::fs::metadata(&p) else { continue };
        if md.is_dir() {
            walk(&p, depth - 1, budget, out);
        } else if let Some(n) = p.file_name().and_then(|n| n.to_str()) {
            if WANTED.iter().any(|w| n.eq_ignore_ascii_case(w)) {
                out.push(p);
            }
        }
    }
}

pub fn steam_prefix(install_dir: &Path, appid: u32) -> PathBuf {
    install_dir
        .parent()
        .and_then(Path::parent)
        .map(|steamapps| steamapps.join("compatdata").join(appid.to_string()))
        .unwrap_or_default()
}

/// The Steam app id of a local game: the one set by hand, else `steam_appid.txt`, else the store page
/// its description came from. The last only for PC games: a console game can share its name with a
/// Steam release, whose achievements are not its own.
pub fn local_appid(g: &crate::library::LocalGame, chosen: Option<u32>, dir: Option<&Path>) -> Option<u32> {
    let program = crate::library::Entry::local_folder(g, "");
    let pc = (g.platform.trim().is_empty() || g.platform.trim() == crate::grouping::DEFAULT_PLATFORM)
        && !g.id.starts_with(crate::emu::ID_PREFIX)
        && !g.id.starts_with(crate::recomp::ID_PREFIX);
    chosen
        .or_else(|| program.as_deref().filter(|_| pc).and_then(appid_from_folder))
        .or_else(|| dir.and_then(appid_from_folder))
        .or_else(|| Some(g.meta.steam_appid).filter(|&a| pc && a != 0))
}

/// `steam_appid.txt` next to the game, which most cracked builds ship.
pub fn appid_from_folder(dir: &Path) -> Option<u32> {
    let mut found = Vec::new();
    let mut budget = 4000;
    fn find(dir: &Path, depth: u32, budget: &mut u32, out: &mut Vec<PathBuf>) {
        if depth == 0 || *budget == 0 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            *budget = budget.saturating_sub(1);
            let p = e.path();
            if p.is_dir() {
                find(&p, depth - 1, budget, out);
            } else if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("steam_appid.txt")) {
                out.push(p);
            }
        }
    }
    find(dir, 3, &mut budget, &mut found);
    found.iter().find_map(|p| read_text(p)?.trim().parse().ok())
}

/// `RealAppId` / `FakeAppId` from an OnlineFix.ini in the game folder (a few levels down).
fn onlinefix_ids(dir: &Path) -> Vec<u32> {
    fn find(dir: &Path, depth: u32, budget: &mut u32, out: &mut Vec<PathBuf>) {
        if depth == 0 || *budget == 0 {
            return;
        }
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            *budget = budget.saturating_sub(1);
            let p = e.path();
            if p.is_dir() {
                find(&p, depth - 1, budget, out);
            } else if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("onlinefix.ini")) {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    find(dir, 4, &mut 4000, &mut files);
    let mut ids = Vec::new();
    for f in files {
        let Some(text) = read_text(&f) else { continue };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            if matches!(k.trim().to_ascii_lowercase().as_str(), "realappid" | "fakeappid") {
                if let Ok(n) = v.trim().trim_matches('"').parse::<u32>() {
                    if n != 0 && !ids.contains(&n) {
                        ids.push(n);
                    }
                }
            }
        }
    }
    ids
}

/// The other Wine prefixes on this machine a game could have been run in: Steam's compatdata folders, Morpheus's
/// own prefixes and ~/.wine. `own` (the game's prefix, already searched) is left out.
fn other_prefixes(own: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut add_children = |base: PathBuf| {
        for e in std::fs::read_dir(base).into_iter().flatten().flatten() {
            if e.path().is_dir() && e.path() != own {
                out.push(e.path());
            }
        }
    };
    if let Some(data) = dirs::data_dir() {
        add_children(data.join("morpheus/prefixes"));
        add_children(data.join("Steam/steamapps/compatdata"));
    }
    if let Some(home) = dirs::home_dir() {
        add_children(home.join(".steam/steam/steamapps/compatdata"));
        out.push(home.join(".wine"));
    }
    out.sort();
    out.dedup();
    out.truncate(200);
    out
}

/// Every achievement file that could belong to this game.
pub fn discover(prefix: &Path, game_dir: Option<&Path>, extra: &str, appid: Option<u32>) -> Vec<PathBuf> {
    if extra.starts_with("emu:") {
        return crate::emuach::files(extra);
    }
    let mut out = Vec::new();
    let mut budget = 30_000;
    if let Some(picked) = extra.strip_prefix('=') {
        // keep only the lists (names, texts) from the usual places; unlocks come from the pick
        out = discover(prefix, game_dir, "", appid);
        out.retain(|f| match steam_bin_kind(f) {
            Some(k) => matches!(k, SteamBin::Schema),
            None => f.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) && read_text(f).is_some_and(|t| parse_schema_json(&t).is_some()),
        });
        let p = crate::library::expand_tilde(picked.trim());
        if p.is_file() {
            out.push(p);
        } else {
            walk(&p, 4, &mut budget, &mut out);
        }
        out.sort();
        out.dedup();
        return out;
    }
    if let Some(id) = appid {
        out.extend(steam_stats_files(id));
        // OnlineFix names its save folder after the app id in its own OnlineFix.ini, which is not always the one
        // in steam_appid.txt (a fix can run the game under Spacewar's 480): look under those ids too.
        let mut ids = vec![id];
        if let Some(d) = game_dir {
            for extra_id in onlinefix_ids(d) {
                if !ids.contains(&extra_id) {
                    ids.push(extra_id);
                }
            }
        }
        for id in ids.iter().copied() {
        let id_s = id.to_string();
        let before = out.len();
        for drive_c in [prefix.join("pfx/drive_c"), prefix.join("drive_c")] {
            let Ok(users) = std::fs::read_dir(drive_c.join("users")) else { continue };
            for u in users.flatten() {
                for rel in SAVE_ROOTS {
                    for dir in join_ci(&u.path(), &format!("{rel}/{id_s}")) {
                        walk(&dir, 4, &mut budget, &mut out);
                    }
                }
                // OnlineFix writes to `Public\Documents\OnlineFix\<appid>`, but the Documents folder of a prefix can be
                // named otherwise (localized, linked): find the OnlineFix folder wherever it is under the user.
                for fix in dirs_named(&u.path(), "OnlineFix", 3) {
                    walk(&fix.join(&id_s), 4, &mut budget, &mut out);
                }
            }
        }
        // Nothing in this game's own prefix: the game may have been run in another one (a Steam shortcut's
        // compatdata, an older Morpheus prefix, ~/.wine). Look for the fix's save folder there, cheaply.
        if out.len() == before {
            for pfx in other_prefixes(prefix) {
                for drive_c in [pfx.join("pfx/drive_c"), pfx.join("drive_c")] {
                    let Ok(users) = std::fs::read_dir(drive_c.join("users")) else { continue };
                    for u in users.flatten() {
                        for rel in SAVE_ROOTS {
                            for dir in join_ci(&u.path(), &format!("{rel}/{id_s}")) {
                                walk(&dir, 4, &mut budget, &mut out);
                            }
                        }
                    }
                }
            }
        }
        }
        // A native Linux Goldberg / GSE game saves under the real home folder.
        let id_s = id.to_string();
        if let Some(home) = dirs::home_dir() {
            for rel in NATIVE_ROOTS {
                for dir in join_ci(&home, &format!("{rel}/{id_s}")) {
                    walk(&dir, 4, &mut budget, &mut out);
                }
            }
        }
    }
    if let Some(d) = game_dir {
        walk(d, 5, &mut budget, &mut out);
    }
    if !extra.trim().is_empty() {
        walk(&crate::library::expand_tilde(extra.trim()), 4, &mut budget, &mut out);
    }
    // The game runs on an emulator / crack (OnlineFix, GSE / Goldberg, RUNE, CODEX): its own save is the game's
    // progress, and a Steam account's cached stats for the same app id are not (they only hold the schema, which
    // is kept). This is what picking the emulator's file by hand did; now it is automatic.
    if out.iter().any(|f| is_emulator_save(f)) {
        out.retain(|f| steam_bin_kind(f) != Some(SteamBin::User));
    }
    out.sort();
    out.dedup();
    out
}

/// A file in an emulator's / crack's save folder (OnlineFix, GSE / Goldberg, RUNE, CODEX).
pub fn is_emulator_save(p: &Path) -> bool {
    let t = p.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    ["/onlinefix/", "/gse saves/", "/goldberg steamemu saves/", "/steam/rune/", "/steam/codex/"].iter().any(|m| t.contains(m))
}

/// A schema's relative icon path (`images/ach.jpg`) → the absolute file, when it exists next to the schema
/// (or one folder up, or in an `images` folder). Web URLs and unknown paths come back unchanged.
pub fn resolve_icon(schema_dir: &Path, icon: &str) -> String {
    if icon.is_empty() || icon.starts_with("http") {
        return icon.to_string();
    }
    let rel = icon.replace('\\', "/");
    let name = Path::new(&rel).file_name().map(|n| n.to_owned());
    let mut tries = vec![schema_dir.join(&rel)];
    if let Some(up) = schema_dir.parent() {
        tries.push(up.join(&rel));
    }
    if let Some(n) = name {
        tries.push(schema_dir.join("images").join(&n));
    }
    tries.into_iter().find(|p| p.is_file()).map(|p| p.display().to_string()).unwrap_or_else(|| icon.to_string())
}

/// (unlocked ids → unix time, schema found next to the game or in Steam's own stats cache).
pub fn read_files(files: &[PathBuf]) -> (BTreeMap<String, u64>, Vec<Def>) {
    if let Some(r) = crate::emuach::read(files) {
        return r;
    }
    let mut unlocked = BTreeMap::new();
    let mut schema = Vec::new();
    let mut steam_schema: Vec<((String, u32), Def)> = Vec::new();
    let mut steam_user: BTreeMap<(String, u32), u64> = BTreeMap::new();
    for f in files {
        if let Some(kind) = steam_bin_kind(f) {
            let Ok(bytes) = std::fs::read(f) else { continue };
            let Some(v) = crate::vdf::parse_binary(&bytes) else { continue };
            match kind {
                SteamBin::Schema => steam_schema = steam_schema_defs(&v),
                SteamBin::User => steam_user.extend(steam_user_unlocks(&v)),
            }
            continue;
        }
        let Some(text) = read_text(f) else { continue };
        let is_ini = f.extension().is_some_and(|e| e.eq_ignore_ascii_case("ini"));
        if is_ini {
            unlocked.extend(parse_ini(&text));
        } else if let Some(mut s) = parse_schema_json(&text) {
            if schema.is_empty() {
                if let Some(dir) = f.parent() {
                    for d in &mut s {
                        d.icon = resolve_icon(dir, &d.icon);
                    }
                }
                schema = s;
            }
        } else if let Some(p) = parse_progress_json(&text) {
            unlocked.extend(p);
        }
    }
    if !steam_schema.is_empty() {
        let mut defs = Vec::with_capacity(steam_schema.len());
        for (key, d) in steam_schema {
            if let Some(t) = steam_user.get(&key) {
                unlocked.insert(d.id.to_ascii_uppercase(), *t);
            }
            defs.push(d);
        }
        if schema.is_empty() {
            schema = defs;
        }
    }
    (unlocked, schema)
}

// ---------------------------------------------------------------- Steam's own stats cache

#[derive(Debug, Clone, Copy, PartialEq)]
enum SteamBin {
    Schema,
    User,
}

fn steam_bin_kind(p: &Path) -> Option<SteamBin> {
    let n = p.file_name()?.to_str()?;
    if !n.to_ascii_lowercase().ends_with(".bin") {
        return None;
    }
    if n.starts_with("UserGameStatsSchema_") {
        Some(SteamBin::Schema)
    } else if n.starts_with("UserGameStats_") {
        Some(SteamBin::User)
    } else {
        None
    }
}

/// True for the files Steam itself writes (as opposed to cracks / emulators).
pub fn is_steam_stats(p: &Path) -> bool {
    steam_bin_kind(p).is_some()
}

/// `<steam>/appcache/stats` of every Steam install.
fn steam_stats_dirs() -> Vec<PathBuf> {
    crate::steam::steam_roots().into_iter().map(|r| r.join("appcache/stats")).filter(|d| d.is_dir()).collect()
}

/// Steam's schema file for the app plus the newest `UserGameStats_<account>_<app>.bin` (the account that
/// played last), when they exist.
pub fn steam_stats_files(appid: u32) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    let suffix = format!("_{appid}.bin");
    for dir in steam_stats_dirs() {
        let schema = dir.join(format!("UserGameStatsSchema_{appid}.bin"));
        if schema.is_file() && !out.contains(&schema) {
            out.push(schema);
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name();
            let Some(n) = name.to_str() else { continue };
            if !n.starts_with("UserGameStats_") || !n.ends_with(&suffix) {
                continue;
            }
            let m = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            if newest.as_ref().is_none_or(|(t, _)| m > *t) {
                newest = Some((m, e.path()));
            }
        }
    }
    out.extend(newest.map(|(_, p)| p));
    out
}

fn vdf_text(v: Option<&crate::vdf::Value>) -> String {
    use crate::vdf::Value;
    match v {
        Some(Value::Str(s)) => s.clone(),
        Some(m @ Value::Map(_)) => m
            .str("english")
            .map(str::to_owned)
            .or_else(|| m.entries().iter().find_map(|(_, x)| if let Value::Str(s) = x { Some(s.clone()) } else { None }))
            .unwrap_or_default(),
        None => String::new(),
    }
}

/// `(stat id, bit)` → definition, from `UserGameStatsSchema_<app>.bin`.
fn steam_schema_defs(v: &crate::vdf::Value) -> Vec<((String, u32), Def)> {
    use crate::vdf::Value;
    let found = v.entries().iter().find_map(|(k, a)| matches!(a, Value::Map(_)).then(|| a.get("stats").map(|s| (k.parse::<u32>().ok(), s))).flatten());
    let (appid, stats) = match found {
        Some(f) => f,
        None => match v.get("stats") {
            Some(s) => (None, s),
            None => return Vec::new(),
        },
    };
    let mut out = Vec::new();
    for (sid, stat) in stats.entries() {
        let Some(bits) = stat.get("bits") else { continue };
        for (bit, b) in bits.entries() {
            let (Ok(bit), Some(id)) = (bit.parse::<u32>(), b.str("name").filter(|n| !n.is_empty())) else { continue };
            let display = b.get("display");
            let name = vdf_text(display.and_then(|d| d.get("name")));
            let icon = display.and_then(|d| d.str("icon")).or_else(|| b.str("icon")).unwrap_or_default();
            let hidden = matches!(display.and_then(|d| d.str("hidden")).or_else(|| b.str("hidden")), Some("1" | "true"));
            let icon = match (appid, icon.is_empty()) {
                (Some(app), false) if !icon.starts_with("http") => {
                    let hash = icon.trim_end_matches(".jpg");
                    format!("https://cdn.cloudflare.steamstatic.com/steamcommunity/public/images/apps/{app}/{hash}.jpg")
                }
                _ => icon.to_string(),
            };
            out.push(((sid.clone(), bit), Def {
                id: id.to_string(),
                name: if name.is_empty() { id.to_string() } else { name },
                desc: vdf_text(display.and_then(|d| d.get("desc"))),
                hidden,
                icon,
                percent: None,
            }));
        }
    }
    out
}

/// `(stat id, bit)` → unlock time (0 when Steam has the bit but no time), from `UserGameStats_<account>_<app>.bin`.
fn steam_user_unlocks(v: &crate::vdf::Value) -> Vec<((String, u32), u64)> {
    let mut out = Vec::new();
    let Some(cache) = v.get("cache") else { return out };
    for (sid, st) in cache.entries() {
        let mut times: BTreeMap<u32, u64> = BTreeMap::new();
        if let Some(t) = st.get("AchievementTimes") {
            for (bit, time) in t.entries() {
                if let (Ok(bit), crate::vdf::Value::Str(time)) = (bit.parse::<u32>(), time) {
                    times.insert(bit, time.parse::<i64>().unwrap_or(0).max(0) as u64);
                }
            }
        }
        if let Some(mask) = st.str("data").and_then(|m| m.parse::<i64>().ok()) {
            let mask = mask as u32;
            for bit in 0..32u32 {
                if mask & (1 << bit) != 0 {
                    times.entry(bit).or_insert(0);
                }
            }
        }
        out.extend(times.into_iter().map(|(bit, t)| ((sid.clone(), bit), t)));
    }
    out
}

/// An achievement's counter in the schema: `bits/<n>/progress { value { operand1 <stat> } min_val max_val }`.
/// `(stat id, bit)` -> (stat name, min, max).
fn steam_schema_progress(v: &crate::vdf::Value) -> (Vec<((String, u32), (String, i64, i64))>, BTreeMap<String, (String, bool)>) {
    use crate::vdf::Value;
    let found = v.entries().iter().find_map(|(_, a)| matches!(a, Value::Map(_)).then(|| a.get("stats")).flatten());
    let Some(stats) = found.or_else(|| v.get("stats")) else { return (Vec::new(), BTreeMap::new()) };
    let (mut goals, mut names) = (Vec::new(), BTreeMap::new());
    for (sid, stat) in stats.entries() {
        if let Some(n) = stat.str("name").filter(|n| !n.is_empty()) {
            // a stat of its own: its name, and whether it is a float (type 2)
            names.insert(n.to_string(), (sid.clone(), stat.str("type") == Some("2")));
        }
        let Some(bits) = stat.get("bits") else { continue };
        for (bit, b) in bits.entries() {
            let Ok(bit) = bit.parse::<u32>() else { continue };
            let Some(pr) = b.get("progress") else { continue };
            let Some(stat_name) = pr.get("value").and_then(|x| x.str("operand1")).filter(|n| !n.is_empty()) else { continue };
            let num = |k: &str| pr.str(k).and_then(|x| x.parse::<f64>().ok()).map(|x| x as i64);
            let Some(max) = num("max_val").filter(|m| *m > 0) else { continue };
            goals.push(((sid.clone(), bit), (stat_name.to_string(), num("min_val").unwrap_or(0), max)));
        }
    }
    (goals, names)
}

/// Current values of the stats, `stat id` -> value, from `UserGameStats_<account>_<app>.bin` (`data` is the
/// integer, or the bits of a float for a float stat).
fn steam_user_stats(v: &crate::vdf::Value, floats: &std::collections::HashSet<String>) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    let Some(cache) = v.get("cache") else { return out };
    for (sid, st) in cache.entries() {
        let Some(raw) = st.str("data").and_then(|m| m.parse::<i64>().ok()) else { continue };
        let val = if floats.contains(sid) { f32::from_bits(raw as u32) as f64 } else { raw as f64 };
        out.insert(sid.clone(), val);
    }
    out
}

/// The counters ("5 / 10 Blackstones") of Steam's achievements, from Steam's own stats cache: the schema says
/// which stat counts for which achievement and where it ends, the user file has the stat's value.
pub fn steam_progress(files: &[PathBuf]) -> BTreeMap<String, (u64, u64)> {
    let (mut schema, mut user) = (None, None);
    for f in files {
        let Some(kind) = steam_bin_kind(f) else { continue };
        let Ok(bytes) = std::fs::read(f) else { continue };
        let Some(v) = crate::vdf::parse_binary(&bytes) else { continue };
        match kind {
            SteamBin::Schema => schema = Some(v),
            SteamBin::User => user = Some(v),
        }
    }
    let (Some(schema), Some(user)) = (schema, user) else { return BTreeMap::new() };
    progress_from(&schema, &user)
}

fn progress_from(schema: &crate::vdf::Value, user: &crate::vdf::Value) -> BTreeMap<String, (u64, u64)> {
    let (goals, names) = steam_schema_progress(schema);
    if goals.is_empty() {
        return BTreeMap::new();
    }
    let floats: std::collections::HashSet<String> = names.values().filter(|(_, f)| *f).map(|(id, _)| id.clone()).collect();
    let values = steam_user_stats(user, &floats);
    let ids: BTreeMap<(String, u32), String> = steam_schema_defs(schema).into_iter().map(|(k, d)| (k, d.id.to_ascii_uppercase())).collect();
    let mut out = BTreeMap::new();
    for (key, (stat, min, max)) in goals {
        let (Some(id), Some((sid, _))) = (ids.get(&key), names.get(&stat)) else { continue };
        let now = values.get(sid).copied().unwrap_or(0.0).floor() as i64;
        out.insert(id.clone(), ((now - min).clamp(0, max - min) as u64, (max - min) as u64));
    }
    out
}

// ---------------------------------------------------------------- schema from the web

fn curl(url: &str) -> Result<String, String> {
    let curl = crate::launch::find_in_path("curl").ok_or("curl isn't installed")?;
    let out = Command::new(curl)
        .args(["-sSLf", "--max-time", "20", url])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("request failed ({})", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Only internal names (or nothing): names, texts and icons still have to be downloaded.
fn incomplete(defs: &[Def]) -> bool {
    defs.is_empty() || defs.iter().all(|d| d.name == d.id && d.icon.is_empty())
}

/// Steam's public achievement list (no key): ids with names, texts, icons and global percentages.
pub fn parse_game_achievements(appid: u32, json: &str) -> Vec<Def> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let list = v.pointer("/response/achievements").and_then(|a| a.as_array()).cloned().unwrap_or_default();
    list.iter()
        .filter_map(|a| {
            let text = |k: &str| a.get(k).map(as_text).unwrap_or_default();
            let id = text("internal_name");
            if id.is_empty() {
                return None;
            }
            let icon = text("icon");
            Some(Def {
                name: Some(text("localized_name")).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone()),
                desc: text("localized_desc"),
                hidden: as_bool(a.get("hidden")),
                icon: if icon.is_empty() || icon.starts_with("http") { icon } else { format!("https://cdn.cloudflare.steamstatic.com/steamcommunity/public/images/apps/{appid}/{icon}") },
                percent: a.get("player_percent_unlocked").and_then(|p| p.as_f64().or_else(|| p.as_str()?.parse().ok())).map(|p| p as f32),
                id,
            })
        })
        .collect()
}

/// Names + descriptions (needs `key`) merged with the public global percentages (no key).
pub fn fetch_schema(appid: u32, key: &str) -> Result<Vec<Def>, String> {
    let url = format!("https://api.steampowered.com/IPlayerService/GetGameAchievements/v1/?appid={appid}&language=english");
    if let Ok(text) = curl(&url) {
        let list = parse_game_achievements(appid, &text);
        if !list.is_empty() {
            return Ok(list);
        }
    }
    // the older sources, should that one fail
    let mut defs: Vec<Def> = Vec::new();
    if !key.trim().is_empty() {
        let url = format!("https://api.steampowered.com/ISteamUserStats/GetSchemaForGame/v2/?key={}&appid={appid}&l=english", key.trim());
        let v: serde_json::Value = serde_json::from_str(&curl(&url)?).map_err(|e| e.to_string())?;
        if let Some(list) = v.pointer("/game/availableGameStats/achievements").and_then(|a| a.as_array()) {
            for a in list {
                let id = a.get("name").map(as_text).unwrap_or_default();
                if id.is_empty() {
                    continue;
                }
                defs.push(Def {
                    name: a.get("displayName").map(as_text).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone()),
                    desc: a.get("description").map(as_text).unwrap_or_default(),
                    hidden: as_bool(a.get("hidden")),
                    icon: a.get("icon").map(as_text).unwrap_or_default(),
                    percent: None,
                    id,
                });
            }
        }
    }
    let url = format!("https://api.steampowered.com/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/?gameid={appid}");
    if let Ok(text) = curl(&url) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(list) = v.pointer("/achievementpercentages/achievements").and_then(|a| a.as_array()) {
                for a in list {
                    let id = a.get("name").map(as_text).unwrap_or_default();
                    let pct = a.get("percent").and_then(|p| p.as_f64().or_else(|| p.as_str()?.parse().ok())).map(|p| p as f32);
                    match defs.iter_mut().find(|d| d.id.eq_ignore_ascii_case(&id)) {
                        Some(d) => d.percent = pct,
                        None if !id.is_empty() => defs.push(Def { name: id.clone(), id, percent: pct, ..Default::default() }),
                        None => {}
                    }
                }
            }
        }
    }
    if defs.is_empty() {
        return Err("Steam has no achievement list for this app id (or no network)".into());
    }
    // No key: the public community page has names, descriptions and icons but not the api ids,
    // so it is lined up with the percentage list (both are sorted by percentage).
    if key.trim().is_empty() {
        if let Ok(html) = curl(&format!("https://steamcommunity.com/stats/{appid}/achievements/?l=english")) {
            if let Some(merged) = merge_stats_page(&defs, &parse_stats_page(&html)) {
                defs = merged;
            }
        }
    }
    Ok(defs)
}

// ---------------------------------------------------------------- keyless source: community stats page

#[derive(Debug, Clone, PartialEq)]
pub struct PageRow {
    pub name: String,
    pub desc: String,
    pub icon: String,
    pub percent: f32,
}

pub fn html_decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|e| *e <= 8) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => ent
                .strip_prefix('#')
                .and_then(|n| match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => n.parse().ok(),
                })
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// Rows of `steamcommunity.com/stats/<appid>/achievements/` in page order.
pub fn parse_stats_page(html: &str) -> Vec<PageRow> {
    let img = regex::Regex::new(r#"(?s)<img[^>]*\ssrc="([^"]+)""#).unwrap();
    let h3 = regex::Regex::new(r"(?s)<h3[^>]*>(.*?)</h3>").unwrap();
    let h5 = regex::Regex::new(r"(?s)<h5[^>]*>(.*?)</h5>").unwrap();
    let pct = regex::Regex::new(r#"(?s)achievePercent[^>]*>\s*([0-9]+(?:[.,][0-9]+)?)\s*%"#).unwrap();
    html.split("class=\"achieveRow").skip(1)
        .filter_map(|chunk| {
            let name = html_decode(&h3.captures(chunk)?[1]);
            let percent = pct.captures(chunk)?[1].replace(',', ".").parse().ok()?;
            Some(PageRow {
                desc: h5.captures(chunk).map(|c| html_decode(&c[1])).unwrap_or_default(),
                icon: img.captures(chunk).map(|c| html_decode(&c[1])).unwrap_or_default(),
                name,
                percent,
            })
        })
        .collect()
}

/// Give percent-only defs the names / descriptions / icons of the page rows. Only done when the two
/// lists are the same length and every percentage agrees (rounded to 0.1); otherwise `None`.
/// Achievements with the same percentage keep the order both lists have, so a swap among exact ties is possible.
pub fn merge_stats_page(defs: &[Def], rows: &[PageRow]) -> Option<Vec<Def>> {
    if defs.is_empty() || defs.len() != rows.len() {
        return None;
    }
    let mut sorted: Vec<&Def> = defs.iter().collect();
    sorted.sort_by(|a, b| b.percent.unwrap_or(0.0).total_cmp(&a.percent.unwrap_or(0.0)));
    let mut out = Vec::with_capacity(defs.len());
    for (d, r) in sorted.iter().zip(rows) {
        if (d.percent.unwrap_or(0.0) - r.percent).abs() > 0.051 {
            return None;
        }
        out.push(Def {
            id: d.id.clone(),
            name: r.name.clone(),
            desc: r.desc.clone(),
            hidden: d.hidden,
            icon: r.icon.clone(),
            percent: d.percent,
        });
    }
    Some(out)
}

// ---------------------------------------------------------------- live unlocks while the game runs

// Steam only writes its `UserGameStats_*.bin` when it syncs (game start / close), so an unlock made in a
// running Steam game never shows up in those files until later. While the game runs, the watcher therefore
// also asks the public community profile (`/profiles/<id>/stats/<app>/?xml=1`), which Steam updates the
// moment the game unlocks something. It needs the profile's "Game details" to be public.

static RUNNING: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

/// True while the watcher sees at least one of the watched games running.
pub(crate) fn any_game_running() -> bool {
    running().lock().map(|g| !g.is_empty()).unwrap_or(false)
}

fn running() -> &'static Mutex<HashSet<String>> {
    RUNNING.get_or_init(|| Mutex::new(HashSet::new()))
}

/// The keys of the games that are running right now (set by the UI).
pub fn set_running(keys: HashSet<String>) {
    if let Ok(mut r) = running().lock() {
        *r = keys;
    }
}

/// The keys of the games that have at least one live process.
fn running_keys(groups: &crate::procs::Groups) -> HashSet<String> {
    groups.iter().filter(|(_, v)| !v.is_empty()).map(|(k, _)| k.clone()).collect()
}

fn is_running(key: &str) -> bool {
    running().lock().map(|r| r.contains(key)).unwrap_or(false)
}

/// Appends a line to `~/.cache/morpheus/achievements.log` (trimmed when it gets big), best effort.
pub fn log(msg: &str) {
    use std::io::Write;
    if !crate::advanced::log_enabled("achievements") {
        return;
    }
    let path = dirs::cache_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/achievements.log");
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if path.metadata().is_ok_and(|m| m.len() > 200_000) {
        let _ = std::fs::remove_file(&path);
    }
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{secs}] {msg}");
    }
}

const STEAMID64_BASE: u64 = 76_561_197_960_265_728;

/// The account that played last, from the `UserGameStats_<account>_<app>.bin` Morpheus already found.
fn steam_id64(files: &[PathBuf]) -> Option<u64> {
    files.iter().find_map(|f| {
        let n = f.file_name()?.to_str()?;
        let rest = n.strip_prefix("UserGameStats_")?;
        let acct: u64 = rest.split('_').next()?.parse().ok()?;
        (acct > 0).then_some(STEAMID64_BASE + acct)
    })
}

/// `<achievement closed="1">` blocks of the profile's stats XML: the unlocked ones, with name, text,
/// icon and time. `Err` carries the reason when the page has none (private profile, no such stats).
pub fn parse_profile_xml(xml: &str) -> Result<Vec<(Def, u64)>, String> {
    let block = regex::Regex::new(r#"(?s)<achievement closed="1">(.*?)</achievement>"#).unwrap();
    let tag = |chunk: &str, name: &str| -> String {
        let re = regex::Regex::new(&format!(r"(?s)<{name}>\s*(?:<!\[CDATA\[)?(.*?)(?:\]\]>)?\s*</{name}>")).unwrap();
        re.captures(chunk).map(|c| html_decode(&c[1])).unwrap_or_default()
    };
    let mut out = Vec::new();
    for c in block.captures_iter(xml) {
        let chunk = &c[1];
        let id = tag(chunk, "apiname");
        if id.is_empty() {
            continue;
        }
        let def = Def { name: Some(tag(chunk, "name")).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone()), id, desc: tag(chunk, "description"), hidden: false, icon: tag(chunk, "iconClosed"), percent: None };
        out.push((def, tag(chunk, "unlockTimestamp").parse().unwrap_or(0)));
    }
    if out.is_empty() && !xml.contains("<achievements>") {
        let why = if xml.contains("<error>") || xml.contains("privacyState") { "the profile's game details are not public" } else { "no stats page for this profile / game" };
        return Err(why.to_string());
    }
    Ok(out)
}

fn fetch_profile_unlocks(steam_id: u64, appid: u32) -> Result<Vec<(Def, u64)>, String> {
    let curl = crate::launch::find_in_path("curl").ok_or("curl isn't installed")?;
    let url = format!("https://steamcommunity.com/profiles/{steam_id}/stats/{appid}/?xml=1&l=english");
    let out = Command::new(curl).args(["-sSLf", "--max-time", "8", &url]).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("request failed ({})", String::from_utf8_lossy(&out.stderr).trim()));
    }
    parse_profile_xml(&String::from_utf8_lossy(&out.stdout))
}

// ---------------------------------------------------------------- icons

/// Deletes the downloaded icons (and their grey copies) and the cached schemas.
pub fn clear_cache() {
    let _ = std::fs::remove_dir_all(dirs::cache_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/achievements"));
}

fn icons_dir() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/achievements/icons")
}

fn icon_file_name(url: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    let ext = if url.to_ascii_lowercase().contains(".png") { "png" } else { "jpg" };
    format!("{h:016x}.{ext}")
}

fn icons_in_flight() -> &'static Mutex<HashSet<String>> {
    static M: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// Icons whose download failed, with the time: they are tried again after `ICON_RETRY`, not only after a restart.
fn icons_failed() -> &'static Mutex<HashMap<String, Instant>> {
    static M: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

const ICON_RETRY: Duration = Duration::from_secs(30);

/// True while the icon of this url is being downloaded.
fn icon_pending(url: &str) -> bool {
    icons_in_flight().lock().is_ok_and(|s| s.contains(url))
}

/// Path of the downloaded icon, or `None` while it is still being fetched (a background `curl` is started once; `repaint` fires when it lands).
pub fn icon_file(url: &str, repaint: impl Fn() + Send + 'static) -> Option<PathBuf> {
    if !url.starts_with("http") {
        // A local file (resolved from the schema); only formats the image loader has are shown.
        let p = Path::new(url);
        let ok = p.is_absolute() && p.is_file() && p.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png"));
        return ok.then(|| p.to_path_buf());
    }
    let path = icons_dir().join(icon_file_name(url));
    if path.metadata().is_ok_and(|m| m.len() > 0) {
        return Some(path);
    }
    if icons_failed().lock().is_ok_and(|m| m.get(url).is_some_and(|t| t.elapsed() < ICON_RETRY)) {
        return None; // failed a moment ago
    }
    {
        let Ok(mut s) = icons_in_flight().lock() else { return None };
        if !s.insert(url.to_string()) {
            return None;
        }
    }
    let url = url.to_string();
    std::thread::spawn(move || {
        if let (Some(curl), Some(dir)) = (crate::launch::find_in_path("curl"), path.parent()) {
            let _ = std::fs::create_dir_all(dir);
            let tmp = path.with_extension("part");
            let ok = Command::new(curl).args(["-sSLf", "--max-time", "20", "-o"]).arg(&tmp).arg(&url).status().is_ok_and(|s| s.success());
            if ok {
                let _ = std::fs::rename(&tmp, &path);
            } else {
                let _ = std::fs::remove_file(&tmp);
            }
        }
        // A failed download is remembered for a while and then tried again (it used to be dropped for the whole session).
        if let Ok(mut m) = icons_failed().lock() {
            if path.exists() {
                m.remove(&url);
            } else {
                m.insert(url.clone(), Instant::now());
            }
        }
        if let Ok(mut s) = icons_in_flight().lock() {
            s.remove(&url);
        }
        repaint();
    });
    None
}

/// Like `icon_file`, but waits up to `max` for a download that is under way, so a pop-up can show the icon
/// instead of an empty square. `None` when it did not arrive in time (or failed).
pub fn icon_file_wait(url: &str, max: Duration) -> Option<PathBuf> {
    if let Some(p) = icon_file(url, || {}) {
        return Some(p);
    }
    if !url.starts_with("http") {
        return None;
    }
    let path = icons_dir().join(icon_file_name(url));
    let t0 = Instant::now();
    while icon_pending(url) && t0.elapsed() < max {
        std::thread::sleep(Duration::from_millis(80));
    }
    path.metadata().is_ok_and(|m| m.len() > 0).then_some(path)
}

/// The icon of this url if it is already on disk, never downloading anything (what a pop-up uses: nothing is
/// fetched while a game runs, `prefetch_icons` has done it beforehand).
pub fn icon_cached(url: &str) -> Option<PathBuf> {
    if !url.starts_with("http") {
        let p = Path::new(url);
        let ok = p.is_absolute() && p.is_file() && p.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png"));
        return ok.then(|| p.to_path_buf());
    }
    let path = icons_dir().join(icon_file_name(url));
    path.metadata().is_ok_and(|m| m.len() > 0).then_some(path)
}

fn prefetch_pending() -> &'static Mutex<HashSet<String>> {
    static M: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// Three background workers that download queued icons, so a library of many games does not start hundreds of `curl`s at once.
fn prefetch_queue() -> &'static std::sync::mpsc::Sender<String> {
    static TX: OnceLock<std::sync::mpsc::Sender<String>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let rx = std::sync::Arc::new(Mutex::new(rx));
        for _ in 0..3 {
            let rx = rx.clone();
            std::thread::spawn(move || loop {
                let next = match rx.lock() {
                    Ok(g) => g.recv(),
                    Err(_) => break,
                };
                let Ok(url) = next else { break };
                let _ = icon_file_wait(&url, Duration::from_secs(25));
                if let Ok(mut p) = prefetch_pending().lock() {
                    p.remove(&url);
                }
            });
        }
        tx
    })
}

/// Queues the icons of a game's achievements that are not on disk yet. Called for every game the watcher knows,
/// not only the running one, so a game's icons are downloaded when it is added to the library (and for the games
/// that were there already) and are in place before it is ever started. Looked at again once a minute, which
/// also retries the ones that failed.
fn prefetch_icons(key: &str, defs: &[Def]) {
    static LAST: OnceLock<Mutex<HashMap<String, (usize, Instant)>>> = OnceLock::new();
    {
        let Ok(mut last) = LAST.get_or_init(Default::default).lock() else { return };
        if last.get(key).is_some_and(|(n, t)| *n == defs.len() && t.elapsed() < Duration::from_secs(60)) {
            return;
        }
        last.insert(key.to_string(), (defs.len(), Instant::now()));
    }
    let mut queued = 0;
    for d in defs {
        if !d.icon.starts_with("http") || icon_cached(&d.icon).is_some() {
            continue;
        }
        let Ok(mut pending) = prefetch_pending().lock() else { return };
        if pending.insert(d.icon.clone()) {
            queued += 1;
            let _ = prefetch_queue().send(d.icon.clone());
        }
    }
    if queued > 0 {
        log(&format!("{key}: downloading {queued} achievement icon(s) in the background"));
    }
}

/// Locked achievements are shown in grey, like Steam's own `icongray`. Local schemas have no grey
/// icon, so one is made from the colour icon once and kept next to it. `None` while either is pending.
pub fn icon_gray_file(url: &str, repaint: impl Fn() + Send + Clone + 'static) -> Option<PathBuf> {
    let src = icon_file(url, repaint.clone())?;
    let mut h: u64 = 0xcbf29ce484222325;
    for b in src.to_string_lossy().bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    let out = icons_dir().join(format!("{h:016x}.gray.png"));
    if out.metadata().is_ok_and(|m| m.len() > 0) {
        return Some(out);
    }
    let key = format!("gray:{}", out.display());
    {
        let Ok(mut s) = icons_in_flight().lock() else { return None };
        if !s.insert(key.clone()) {
            return None;
        }
    }
    std::thread::spawn(move || {
        let made = image::open(&src).ok().and_then(|img| {
            let gray = image::DynamicImage::ImageRgba8(img.to_rgba8()).grayscale().to_rgba8();
            // Keep the original alpha (grayscale() alone drops nothing, but be explicit).
            let mut rgba = img.to_rgba8();
            for (o, g) in rgba.pixels_mut().zip(gray.pixels()) {
                o.0[0] = g.0[0];
                o.0[1] = g.0[0];
                o.0[2] = g.0[0];
            }
            let dir = out.parent()?;
            std::fs::create_dir_all(dir).ok()?;
            let tmp = out.with_extension("part");
            rgba.save_with_format(&tmp, image::ImageFormat::Png).ok()?;
            std::fs::rename(&tmp, &out).ok()
        });
        if made.is_some() {
            if let Ok(mut s) = icons_in_flight().lock() {
                s.remove(&key);
            }
        }
        repaint();
    });
    None
}

// ---------------------------------------------------------------- unlock notifications

/// Defs unlocked in `next` that were not in `prev` (same app only).
pub fn new_unlocks<'a>(prev: &View, next: &'a View) -> Vec<&'a Def> {
    if prev.appid != next.appid {
        return Vec::new();
    }
    next.defs.iter().filter(|d| {
        let k = d.id.to_ascii_uppercase();
        next.unlocked.contains_key(&k) && !prev.unlocked.contains_key(&k)
    }).collect()
}

/// Morpheus's pop-up plus the unlock sound; a system notification only when the pop-up can't be shown.
pub fn notify(d: &Def, icon: Option<&Path>, sound: bool) {
    // Morpheus's own pop-up (Steamstation 5 style). On Wayland a helper process shows it in the exact
    // corner, over the game; elsewhere the window picks it up from the queue.
    let card = crate::toast::Toast { title: d.name.clone(), desc: d.desc.clone(), icon: icon.map(|p| p.to_path_buf()), percent: d.percent, look: crate::notify::cfg().toast_look };
    if crate::toast::use_helper() {
        log(&format!("pop-up \"{}\": through the helper window", d.name));
        crate::toast::show_via_helper(card);
        if sound {
            std::thread::spawn(play_sound);
        }
        return;
    }
    log(&format!("pop-up \"{}\": in Morpheus's own window (system notification if it is hidden)", d.name));
    crate::toast::push(crate::toast::Toast { title: d.name.clone(), desc: d.desc.clone(), icon: icon.map(|p| p.to_path_buf()), percent: d.percent, look: crate::notify::cfg().toast_look });
    if sound {
        std::thread::spawn(play_sound);
    }
    // A hidden or minimised Morpheus window draws no frames, so nobody would ever show the card (the
    // usual case: the game is in front). If it is still queued after a moment, use the system one.
    let (d, icon) = (d.clone(), icon.map(|p| p.to_path_buf()));
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        if !crate::toast::showing() && crate::toast::take_queued(&d.name) {
            log(&format!("pop-up \"{}\": Morpheus's window drew nothing, sent a system notification", d.name));
            system_notify(&d, icon.as_deref(), false);
        }
    });
}

pub(crate) fn system_notify(d: &Def, icon: Option<&Path>, sound: bool) {
    let body = if d.desc.is_empty() { d.name.clone() } else { format!("{}\n{}", d.name, d.desc) };
    let icon = icon.map(|p| p.display().to_string());
    std::thread::spawn(move || {
        use crate::launch::find_in_path;
        if let Some(ns) = find_in_path("notify-send") {
            let mut c = Command::new(ns);
            c.args(["-a", "Morpheus", "-u", "normal"]);
            if let Some(i) = &icon {
                c.args(["-i", i]);
            }
            match c.args(["Achievement unlocked", &body]).output() {
                Ok(o) if o.status.success() => log("system notification sent"),
                Ok(o) => log(&format!("notify-send failed ({}): {}", o.status, String::from_utf8_lossy(&o.stderr).trim())),
                Err(e) => log(&format!("notify-send could not be started: {e}")),
            }
        } else {
            log("no system notification: notify-send is not installed (package libnotify)");
        }
        if sound {
            play_sound();
        }
    });
}

/// What the last attempt to play the unlock sound did (shown next to the test button in Settings).
pub fn last_sound_result() -> String {
    sound_note().lock().map(|s| s.clone()).unwrap_or_default()
}

fn sound_note() -> &'static Mutex<String> {
    static M: OnceLock<Mutex<String>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// The unlock sound that ships with Morpheus (the PlayStation trophy sound).
const UNLOCK_WAV: &[u8] = include_bytes!("assets/unlock.wav");

/// The sound of the Steam Style pop-up preset.
const STEAM_WAV: &[u8] = include_bytes!("assets/steam_toast.wav");

/// The sound files to try, in order: Morpheus's own (written once to the cache folder, so any player can
/// open it) and then the freedesktop "complete" sound when the system has it.
fn sound_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    if let Some(dir) = dirs::cache_dir().map(|d| d.join("morpheus")) {
        let (name, wav) = match crate::notify::cfg().toast_look {
            crate::notify::ToastLook::Steamstation5 => ("unlock-trophy.wav", UNLOCK_WAV),
            crate::notify::ToastLook::Steam => ("unlock-steam.wav", STEAM_WAV),
        };
        let own = dir.join(name);
        let there = own.metadata().map(|m| m.len() == wav.len() as u64).unwrap_or(false);
        if there || (std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&own, wav).is_ok()) {
            files.push(own);
        }
    }
    for f in ["/usr/share/sounds/freedesktop/stereo/complete.oga", "/usr/share/sounds/freedesktop/stereo/message.oga"] {
        if Path::new(f).is_file() {
            files.push(PathBuf::from(f));
            break;
        }
    }
    files
}

/// The unlock sound. Tries `paplay`, `pw-play`, `aplay` and `canberra-gtk-play` in turn, with Morpheus's
/// own sound and then the system one, until one of them succeeds. Every failure is logged and
/// kept for Settings, so a silent unlock can be traced.
pub fn play_sound() {
    use crate::launch::find_in_path;
    let mut tried: Vec<String> = Vec::new();
    let note = |s: String| {
        log(&format!("unlock sound: {s}"));
        if let Ok(mut n) = sound_note().lock() {
            *n = s;
        }
    };
    for file in sound_files() {
        let is_wav = file.extension().is_some_and(|e| e == "wav");
        for player in ["paplay", "pw-play", "aplay"] {
            if player == "aplay" && !is_wav {
                continue;
            }
            let Some(bin) = find_in_path(player) else { continue };
            let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            match Command::new(bin).arg(&file).output() {
                Ok(o) if o.status.success() => return note(format!("played {name} with {player}")),
                Ok(o) => tried.push(format!("{player} {name}: {} {}", o.status, String::from_utf8_lossy(&o.stderr).trim())),
                Err(e) => tried.push(format!("{player} could not start: {e}")),
            }
        }
    }
    if let Some(bin) = find_in_path("canberra-gtk-play") {
        match Command::new(bin).args(["-i", "complete"]).output() {
            Ok(o) if o.status.success() => return note("played with canberra-gtk-play".to_string()),
            Ok(o) => tried.push(format!("canberra-gtk-play: {} {}", o.status, String::from_utf8_lossy(&o.stderr).trim())),
            Err(e) => tried.push(format!("canberra-gtk-play could not start: {e}")),
        }
    }
    if tried.is_empty() {
        note("no sound player found. Install pulseaudio-utils (paplay) or pipewire-pulse / pipewire-audio (pw-play), or alsa-utils (aplay)".to_string());
    } else {
        note(format!("no player worked: {}", tried.join(" | ")));
    }
}

fn in_flight() -> &'static Mutex<HashSet<u32>> {
    static M: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

fn errors() -> &'static Mutex<BTreeMap<u32, String>> {
    static M: OnceLock<Mutex<BTreeMap<u32, String>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

pub fn fetch_error(appid: u32) -> Option<String> {
    errors().lock().ok()?.get(&appid).cloned()
}

pub fn fetching(appid: u32) -> bool {
    in_flight().lock().map(|s| s.contains(&appid)).unwrap_or(false)
}

fn cached_schema(appid: u32) -> Vec<Def> {
    std::fs::read_to_string(cache_path(appid)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Start the download in the background (once per app id at a time); `repaint` wakes the UI when done.
pub fn spawn_fetch(appid: u32, key: String, repaint: impl Fn() + Send + 'static) {
    {
        let Ok(mut s) = in_flight().lock() else { return };
        if !s.insert(appid) {
            return;
        }
    }
    if let Ok(mut e) = errors().lock() {
        e.remove(&appid);
    }
    std::thread::spawn(move || {
        match fetch_schema(appid, &key) {
            Ok(defs) => {
                let p = cache_path(appid);
                if let Some(d) = p.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                if let Ok(t) = serde_json::to_string(&defs) {
                    let _ = std::fs::write(p, t);
                }
            }
            Err(e) => {
                if let Ok(mut m) = errors().lock() {
                    m.insert(appid, e);
                }
            }
        }
        if let Ok(mut s) = in_flight().lock() {
            s.remove(&appid);
        }
        repaint();
    });
}

// ---------------------------------------------------------------- pinned achievements (in-game overlay)

type PinMap = BTreeMap<String, std::collections::BTreeSet<String>>;

fn pins_path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/achievement_pins.json")
}

fn pin_map() -> &'static Mutex<PinMap> {
    static M: OnceLock<Mutex<PinMap>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(std::fs::read_to_string(pins_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()))
}

/// Flips one pin in `map`; returns whether the achievement is pinned afterwards. Ids compare in upper case.
fn flip_pin(map: &mut PinMap, key: &str, id: &str) -> bool {
    let id = id.to_ascii_uppercase();
    let set = map.entry(key.to_string()).or_default();
    let now = !set.remove(&id);
    if now {
        set.insert(id);
    }
    if set.is_empty() {
        map.remove(key);
    }
    now
}

/// The ids (upper case) pinned for a game.
pub fn pins(key: &str) -> std::collections::BTreeSet<String> {
    pin_map().lock().ok().and_then(|m| m.get(key).cloned()).unwrap_or_default()
}

/// Pins or unpins an achievement and saves the list. Returns whether it is pinned now.
pub fn toggle_pin(key: &str, id: &str) -> bool {
    let Ok(mut m) = pin_map().lock() else { return false };
    let now = flip_pin(&mut m, key, id);
    let path = pins_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(&*m) {
        let _ = std::fs::write(path, text);
    }
    now
}

// ---------------------------------------------------------------- the view the UI shows

#[derive(Debug, Clone)]
pub struct View {
    pub appid: Option<u32>,
    /// The RetroAchievements game the list comes from (then there are no files and no Steam app id).
    pub ra: Option<u32>,
    pub files: Vec<PathBuf>,
    pub defs: Vec<Def>,
    pub unlocked: BTreeMap<String, u64>,
    /// Steam's counters of the locked achievements that have one ("5 / 10"): upper-cased id -> (now, goal).
    pub progress: BTreeMap<String, (u64, u64)>,
    pub reloaded: Instant,
}

impl View {
    pub fn done(&self) -> usize {
        self.defs.iter().filter(|d| self.unlocked.contains_key(&d.id.to_ascii_uppercase())).count()
    }
}

pub struct Where<'a> {
    pub appid: Option<u32>,
    pub ra: Option<u32>,
    pub prefix: &'a Path,
    pub game_dir: Option<&'a Path>,
    pub extra: &'a str,
    pub api_key: &'a str,
}

/// Build (or refresh) the view. Pass the previous one to skip the folder walk; `rescan` forces it.
pub fn load_view(prev: Option<&View>, w: &Where, rescan: bool, repaint: impl Fn() + Send + 'static) -> View {
    if let Some(game) = w.ra {
        // RetroAchievements: the cached download, refreshed in the background (the panel being open is
        // reason enough to look again every 20 s).
        crate::retroach::ensure(game, Duration::from_secs(if rescan { 0 } else { 20 }), repaint);
        let p = crate::retroach::cached(game).unwrap_or_default();
        return View { appid: None, ra: Some(game), files: Vec::new(), defs: p.defs, unlocked: p.unlocked, progress: BTreeMap::new(), reloaded: Instant::now() };
    }
    let files = match prev {
        Some(p) if !rescan && p.appid == w.appid => p.files.clone(),
        _ => discover(w.prefix, w.game_dir, w.extra, w.appid),
    };
    let (unlocked, local) = read_files(&files);
    let mut defs = local;
    if let Some(id) = w.appid {
        // The public percentages (and, with no local schema, the whole list) come from the cached download.
        if defs.is_empty() || defs.iter().any(|d| d.percent.is_none() || d.icon.is_empty() || d.name == d.id) {
            let cached = cached_schema(id);
            if defs.is_empty() {
                defs = cached.clone();
            } else {
                merge_percents(&mut defs, &cached);
                fill_details(&mut defs, &cached);
            }
            if incomplete(&cached) && !fetching(id) && fetch_error(id).is_none() {
                spawn_fetch(id, w.api_key.to_string(), repaint);
            }
        }
    }
    // Unlocks the schema doesn't know (no schema at all, or a stale one) still show up.
    for id in unlocked.keys() {
        if !defs.iter().any(|d| d.id.eq_ignore_ascii_case(id)) {
            defs.push(Def { id: id.clone(), name: id.clone(), ..Default::default() });
        }
    }
    let progress = steam_progress(&files);
    View { appid: w.appid, ra: None, files, defs, unlocked, progress, reloaded: Instant::now() }
}

/// Names, texts and icons from `from` (matched by id) for defs that lack them.
fn fill_details(defs: &mut [Def], from: &[Def]) {
    for d in defs.iter_mut() {
        let Some(o) = from.iter().find(|o| o.id.eq_ignore_ascii_case(&d.id)) else { continue };
        if d.name.is_empty() || d.name == d.id {
            d.name = o.name.clone();
        }
        if d.desc.is_empty() {
            d.desc = o.desc.clone();
        }
        if d.icon.is_empty() {
            d.icon = o.icon.clone();
        }
    }
}

/// Downloads the list of every game that doesn't have a complete one, one game at a time.
fn fetch_all(appids: Vec<u32>) {
    static TRIED: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();
    let new: Vec<u32> = match TRIED.get_or_init(Default::default).lock() {
        Ok(mut t) => appids.into_iter().filter(|id| t.insert(*id)).collect(),
        Err(_) => return,
    };
    std::thread::spawn(move || {
        for id in new {
            if !incomplete(&cached_schema(id)) {
                continue;
            }
            match fetch_schema(id, "") {
                Ok(defs) => {
                    let p = cache_path(id);
                    if let Some(d) = p.parent() {
                        let _ = std::fs::create_dir_all(d);
                    }
                    if let Ok(t) = serde_json::to_string(&defs) {
                        let _ = std::fs::write(p, t);
                    }
                }
                Err(e) => log(&format!("achievement list of app {id}: {e}")),
            }
        }
    });
}

/// Gives one def its percentage from `from` (matched by id) when it has none.
pub fn fill_percent(d: &mut Def, from: &[Def]) {
    merge_percents(std::slice::from_mut(d), from);
}

/// Copy `percent` over from `from` (matched by id) into defs that have none.
pub fn merge_percents(defs: &mut [Def], from: &[Def]) {
    for d in defs.iter_mut().filter(|d| d.percent.is_none()) {
        d.percent = from.iter().find(|o| o.id.eq_ignore_ascii_case(&d.id)).and_then(|o| o.percent);
    }
}

/// `YYYY-MM-DD` from a unix time (no date crate needed). 0 → empty.
pub fn date(ts: u64) -> String {
    if ts == 0 {
        return String::new();
    }
    let z = (ts / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Playnite's format in the achievements window: `9/1/2026 11:10 PM`, in local time. 0 → empty.
pub fn local_datetime(ts: u64) -> String {
    if ts == 0 {
        return String::new();
    }
    let t = ts as libc::time_t;
    // SAFETY: `tm` is plain data; localtime_r only writes into it.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return date(ts);
        }
        tm
    };
    let h12 = if tm.tm_hour % 12 == 0 { 12 } else { tm.tm_hour % 12 };
    format!("{}/{}/{} {}:{:02} {}", tm.tm_mon + 1, tm.tm_mday, tm.tm_year + 1900, h12, tm.tm_min, if tm.tm_hour < 12 { "AM" } else { "PM" })
}

/// Steam's way of writing an unlock time: "Nov 10, 2026, 7:13 PM".
pub fn steam_datetime(ts: u64) -> String {
    if ts == 0 {
        return String::new();
    }
    let t = ts as libc::time_t;
    // SAFETY: `tm` is plain data; localtime_r only writes into it.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return date(ts);
        }
        tm
    };
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let h12 = if tm.tm_hour % 12 == 0 { 12 } else { tm.tm_hour % 12 };
    format!("{} {}, {}, {}:{:02} {}", MONTHS[(tm.tm_mon as usize).min(11)], tm.tm_mday, tm.tm_year + 1900, h12, tm.tm_min, if tm.tm_hour < 12 { "AM" } else { "PM" })
}

// ---------------------------------------------------------------- background watcher

/// One game the watcher keeps an eye on (set by the UI from the library).
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub key: String,
    pub appid: Option<u32>,
    /// RetroAchievements game id typed in for the game (wins over the ROM's hash).
    pub ra: Option<u32>,
    /// The ROM of an emulated game, hashed to find its RetroAchievements game.
    pub rom: Option<PathBuf>,
    /// The system and the library name of an emulated game: its RetroAchievements game is found by the title
    /// when the ROM's hash doesn't tell (empty for a PC game).
    pub platform: String,
    pub title: String,
    pub prefix: PathBuf,
    pub game_dir: Option<PathBuf>,
    pub extra: String,
    pub preserve: bool,
    pub on_close: bool,
}

struct Watched {
    target: Target,
    files: Vec<PathBuf>,
    discovered: Option<Instant>,
    /// Upper-cased ids already unlocked at the last look. `None` until the first look (which never notifies).
    seen: Option<HashSet<String>>,
    /// Unlocks the community profile reports while the game runs (see "live unlocks").
    live: Option<Vec<(Def, u64)>>,
    live_at: Option<Instant>,
    live_base: bool,
    live_err: Option<String>,
    /// When this game was last looked at (running games are looked at every second, the rest every 5).
    checked: Option<Instant>,
    /// Newest change time of Steam's stats files at the last look, to log when Steam writes them.
    stats_stamp: Option<std::time::SystemTime>,
}

static TARGETS: OnceLock<Mutex<Vec<Target>>> = OnceLock::new();
static SUMMARY: OnceLock<Mutex<BTreeMap<String, (usize, usize)>>> = OnceLock::new();
static NOTIFY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Bumped whenever the list of games to watch changes; `DONE_GEN` is the value the last finished pass started with.
static GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static DONE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn targets() -> &'static Mutex<Vec<Target>> {
    TARGETS.get_or_init(|| Mutex::new(Vec::new()))
}

fn summaries() -> &'static Mutex<BTreeMap<String, (usize, usize)>> {
    SUMMARY.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// Turn unlock notifications on or off (the watcher is the only place that sends them).
pub fn set_notify(on: bool) {
    NOTIFY.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Replace the list of games to watch.
pub fn set_targets(list: Vec<Target>) {
    fetch_all(list.iter().filter_map(|t| t.appid).collect());
    if let Ok(mut t) = targets().lock() {
        *t = list;
    }
    GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

/// True once the watcher has looked at every game of the current list at least once (the splash waits for it,
/// so the sidebar counts are there when the window shows).
pub fn first_pass_done() -> bool {
    DONE_GEN.load(std::sync::atomic::Ordering::SeqCst) == GEN.load(std::sync::atomic::Ordering::SeqCst)
}

/// `(unlocked, total)` for a game, once the watcher has found its achievement files. `total` is 0 when
/// the schema isn't known (yet).
pub fn summary(key: &str) -> Option<(usize, usize)> {
    summaries().lock().ok().and_then(|m| m.get(key).copied())
}

/// Folds what the public profile reports into `now` (the ids unlocked right now).
///
/// The first successful look at the profile is the baseline: what it already holds is not news, so it goes
/// into `seen` as well. That must happen even when the profile holds nothing yet. Before, the baseline was only
/// taken once the profile listed at least one unlock, so in a game with no achievements yet the very first
/// unlock was taken for the baseline and never announced.
fn fold_live(seen: &mut Option<HashSet<String>>, live: Option<&[(Def, u64)]>, live_base: &mut bool, now: &mut HashSet<String>) {
    let Some(rows) = live else { return };
    let ids: Vec<String> = rows.iter().map(|(d, _)| d.id.to_ascii_uppercase()).collect();
    if !*live_base {
        if let Some(seen) = seen.as_mut() {
            seen.extend(ids.iter().cloned());
        }
        *live_base = true;
    }
    now.extend(ids);
}

/// How long a game waits between two looks at its achievement files.
fn poll_gap(running: bool) -> std::time::Duration {
    std::time::Duration::from_secs(if running { 1 } else { 5 })
}

/// One look at a RetroAchievements game. Returns true when something the UI shows changed.
fn watch_ra(w: &mut Watched, t: &Target, game: u32, running: bool) -> bool {
    use std::sync::atomic::Ordering;
    // While the game runs the answer is asked for every 20 s (an unlock shows up within that), otherwise
    // every 10 minutes keeps the sidebar count current without hammering the site.
    // an unlock line in the emulator's log asks RetroAchievements right away
    let instant = running && crate::emuach::log_unlocked();
    crate::retroach::ensure(game, Duration::from_secs(if instant { 0 } else if running { 20 } else { 600 }), || {});
    let Some(p) = crate::retroach::cached(game) else {
        w.seen.get_or_insert_with(HashSet::new);
        return false;
    };
    if !p.defs.is_empty() {
        prefetch_icons(&t.key, &p.defs);
    }
    let now: HashSet<String> = p.unlocked.keys().cloned().collect();
    let mut changed = false;
    if w.seen.is_none() {
        log(&format!("baseline for {} (RetroAchievements {game}): {} unlocked, not announced", t.key, now.len()));
    }
    if let Some(prev) = &w.seen {
        let fresh: Vec<&String> = now.difference(prev).collect();
        if !fresh.is_empty() && (!NOTIFY.load(Ordering::Relaxed) || fresh.len() > 3) {
            log(&format!("{} new unlock(s) in {} not announced ({})", fresh.len(), t.key, if fresh.len() > 3 { "more than 3 at once = old progress" } else { "notifications are off" }));
        }
        if NOTIFY.load(Ordering::Relaxed) && fresh.len() <= 3 {
            for id in fresh {
                let def = p.defs.iter().find(|d| d.id.eq_ignore_ascii_case(id)).cloned().unwrap_or_else(|| Def { id: id.clone(), name: id.clone(), ..Default::default() });
                log(&format!("unlock {} in {} (RetroAchievements {game}) -> pop-up", def.id, t.key));
                let icon = if def.icon.is_empty() { None } else { icon_cached(&def.icon) };
                notify(&def, icon.as_deref(), crate::notify::achievement_sound());
            }
        }
    }
    if w.seen.as_ref().is_none_or(|prev| !now.is_subset(prev)) {
        changed = true;
    }
    let mut keep = w.seen.take().unwrap_or_default();
    keep.extend(now);
    w.seen = Some(keep);
    if let Ok(mut m) = summaries().lock() {
        let v = (p.defs.iter().filter(|d| p.unlocked.contains_key(&d.id.to_ascii_uppercase())).count(), p.defs.len());
        if m.insert(t.key.clone(), v) != Some(v) {
            changed = true;
        }
    }
    changed
}

/// Start the watcher thread (once). It looks at every target every few seconds, whether or not the
/// Achievements panel is open, keeps the sidebar counts current and sends the unlock notifications.
pub fn start_watcher(repaint: impl Fn() + Send + 'static) {
    use std::sync::atomic::Ordering;
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let mut watched: BTreeMap<String, Watched> = BTreeMap::new();
        // Which games run is worked out here too. It used to come only from the window's update loop, and
        // a minimised or hidden window (the usual case while a game is in front) draws no frames, so the
        // list went stale: the game never counted as running, the profile was never asked and an unlock
        // only showed up when Steam synced after the game closed.
        let mut last_scan: Option<Instant> = None;
        let mut was_running: HashSet<String> = HashSet::new();
        loop {
            if last_scan.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(2)) {
                let live = running_keys(&crate::procs::scan());
                for k in live.difference(&was_running) {
                    log(&format!("{k} is running"));
                }
                for k in was_running.difference(&live) {
                    log(&format!("{k} stopped"));
                    // "Refresh when game closes": look for the files again now and renew the list
                    if let Some(w) = watched.get_mut(k).filter(|w| w.target.on_close) {
                        w.discovered = None;
                        w.checked = None;
                        if let Some(app) = w.target.appid.filter(|a| !fetching(*a)) {
                            spawn_fetch(app, String::new(), || {});
                        }
                    }
                }
                set_running(live.clone());
                was_running = live;
                last_scan = Some(Instant::now());
            }
            let gen_at_start = GEN.load(Ordering::SeqCst);
            let list = targets().lock().map(|t| t.clone()).unwrap_or_default();
            watched.retain(|k, _| list.iter().any(|t| &t.key == k));
            let mut changed = false;
            for t in list {
                let w = watched.entry(t.key.clone()).or_insert_with(|| Watched { target: t.clone(), files: Vec::new(), discovered: None, seen: None, live: None, live_at: None, live_base: false, live_err: None, checked: None, stats_stamp: None });
                // Steam's stats files are the source: a running game is looked at every second so an unlock
                // shows within about a second of Steam writing it, every other game every 5 s.
                let running = is_running(&t.key);
                if w.checked.is_some_and(|c| c.elapsed() < poll_gap(running)) {
                    continue;
                }
                w.checked = Some(Instant::now());
                if w.target != t {
                    w.target = t.clone();
                    w.files.clear();
                    w.discovered = None;
                    w.seen = None;
                }
                // RetroAchievements games have no files to look at: the account's progress is downloaded (by
                // `retroach::ensure`) and compared with what was seen before.
                if let Some(game) = crate::retroach::game_for(t.ra, &crate::retroach::Who { rom: t.rom.as_deref(), platform: &t.platform, title: &t.title }, || {}) {
                    changed |= watch_ra(w, &t, game, running);
                    continue;
                }
                // Look for files on the first pass; while the game runs, every few seconds (the progress file
                // of a Goldberg / GSE / OnlineFix game only appears with the first unlock, and a schema that
                // sits in the game folder already counts as "found", so waiting minutes made the pop-up late
                // or, with several unlocks in a row, lost). Otherwise once every 20 s while none were found,
                // every 2 minutes after that.
                let account = t.key.strip_prefix("local:").filter(|id| id.starts_with(crate::heroic::ID_PREFIX));
                if let Some(id) = account.filter(|_| running || t.game_dir.is_some()) {
                    crate::heroic::refresh_achievements(id, Duration::from_secs(if running { 30 } else { 6 * 3600 }));
                }
                let every = if running { 6 } else if w.files.is_empty() { 20 } else { 120 };
                if w.discovered.is_none_or(|d| d.elapsed().as_secs() >= every) {
                    let found = discover(&t.prefix, t.game_dir.as_deref(), &t.extra, t.appid);
                    if found != w.files {
                        log(&format!("watching {}: {} achievement file(s){}", t.key, found.len(), found.iter().map(|f| format!("\n    {}", f.display())).collect::<String>()));
                    }
                    w.files = found;
                    w.discovered = Some(Instant::now());
                }
                if w.files.is_empty() {
                    // Nothing yet: the baseline is "nothing unlocked", so the first unlock (which is
                    // what creates the file) is announced instead of silently becoming the baseline.
                    // Epic's and GOG's list comes from the account: its first answer is old progress, not news.
                    if account.is_none() {
                        w.seen.get_or_insert_with(HashSet::new);
                    }
                    if let Ok(mut m) = summaries().lock() {
                        changed |= m.remove(&t.key).is_some();
                    }
                    continue;
                }
                if running {
                    let stamp = w.files.iter().filter(|f| is_steam_stats(f)).filter_map(|f| f.metadata().ok()?.modified().ok()).max();
                    if stamp != w.stats_stamp {
                        if w.stats_stamp.is_some() {
                            log(&format!("steam stats file of {} was written", t.key));
                        }
                        w.stats_stamp = stamp;
                    }
                }
                let (mut unlocked, local) = read_files(&w.files);
                protect(&t.key, &mut unlocked, t.preserve);
                let defs = if local.is_empty() { t.appid.map(cached_schema).unwrap_or_default() } else { local };
                // The global percentages (the pop-up's rarity trophy) are downloaded once per game, in the
                // background, even when the achievements themselves come from a local schema (Goldberg / GSE /
                // OnlineFix) and the Achievements panel was never opened: only the panel used to start that
                // download, so such a game's pop-ups had no rarity.
                if let Some(app) = t.appid {
                    if !cache_path(app).exists() && !fetching(app) && fetch_error(app).is_none() {
                        log(&format!("downloading the global percentages of {} (app {app}) for the pop-ups", t.key));
                        spawn_fetch(app, String::new(), || {});
                    }
                }
                if !defs.is_empty() {
                    prefetch_icons(&t.key, &defs);
                }
                let done = if defs.is_empty() {
                    unlocked.len()
                } else {
                    defs.iter().filter(|d| unlocked.contains_key(&d.id.to_ascii_uppercase())).count()
                };
                let mut now: HashSet<String> = unlocked.keys().map(|k| k.to_ascii_uppercase()).collect();
                // Steam only writes its stats files at sync time, so while a Steam game runs the public
                // profile is asked as well; that is what makes an unlock show up while you play.
                if let (Some(app), true) = (t.appid, is_running(&t.key)) {
                    if let Some(sid) = steam_id64(&w.files) {
                        if w.live_at.is_none_or(|x| x.elapsed().as_secs() >= 10) {
                            w.live_at = Some(Instant::now());
                            match fetch_profile_unlocks(sid, app) {
                                Ok(rows) => {
                                    if w.live_err.take().is_some() || w.live.is_none() {
                                        log(&format!("live unlocks for {}: {} unlocked on the profile", t.key, rows.len()));
                                    }
                                    w.live = Some(rows);
                                }
                                Err(e) => {
                                    if w.live_err.as_deref() != Some(e.as_str()) {
                                        log(&format!("live unlocks for {} unavailable: {e}", t.key));
                                        w.live_err = Some(e);
                                    }
                                }
                            }
                        }
                    }
                } else if w.live.is_some() || w.live_base {
                    w.live = None;
                    w.live_at = None;
                    w.live_base = false;
                }
                fold_live(&mut w.seen, w.live.as_deref(), &mut w.live_base, &mut now);
                if w.seen.is_none() {
                    log(&format!("baseline for {}: {} unlocked, not announced", t.key, now.len()));
                }
                if let Some(prev) = &w.seen {
                    let fresh: Vec<&String> = now.difference(prev).collect();
                    // Many at once means a file we had not seen before held old progress: not news.
                    if !fresh.is_empty() && (!NOTIFY.load(Ordering::Relaxed) || fresh.len() > 3) {
                        log(&format!("{} new unlock(s) in {} not announced ({})", fresh.len(), t.key, if fresh.len() > 3 { "more than 3 at once = old progress" } else { "notifications are off" }));
                    }
                    if NOTIFY.load(Ordering::Relaxed) && fresh.len() <= 3 {
                        for id in fresh {
                            let mut def = defs.iter().find(|d| d.id.eq_ignore_ascii_case(id)).cloned()
                                .or_else(|| w.live.iter().flatten().find(|(d, _)| d.id.eq_ignore_ascii_case(id)).map(|(d, _)| d.clone()))
                                .unwrap_or_else(|| Def { id: id.clone(), name: id.clone(), ..Default::default() });
                            // A schema from the game folder has no global percentage: take it from the download.
                            if def.percent.is_none() {
                                if let Some(app) = t.appid {
                                    // First unlock right after the very first download started: give it a moment.
                                    let mut waited = 0;
                                    while fetching(app) && waited < 40 {
                                        std::thread::sleep(std::time::Duration::from_millis(100));
                                        waited += 1;
                                    }
                                    fill_percent(&mut def, &cached_schema(app));
                                }
                            }
                            log(&format!("pop-up rarity for {}: {}", def.id, def.percent.map_or("none (no global percentage known)".to_string(), |p| format!("{p}%"))));
                            log(&format!("unlock {} in {} -> pop-up", def.id, t.key));
                            // Only an icon that is already on disk: nothing is downloaded while a game runs.
                            let icon = if def.icon.is_empty() { None } else { icon_cached(&def.icon) };
                            log(&format!(
                                "pop-up icon for {}: {}",
                                def.id,
                                match &icon {
                                    Some(p) => p.display().to_string(),
                                    None if def.icon.is_empty() => "none (the achievement has no icon url)".to_string(),
                                    None => format!("not downloaded yet ({})", def.icon),
                                }
                            ));
                            notify(&def, icon.as_deref(), crate::notify::achievement_sound());
                        }
                    }
                }
                if w.seen.as_ref().is_none_or(|p| !now.is_subset(p)) {
                    changed = true;
                }
                let mut keep = w.seen.take().unwrap_or_default();
                keep.extend(now);
                w.seen = Some(keep);
                if let Ok(mut m) = summaries().lock() {
                    let v = (done, defs.len());
                    if m.insert(t.key.clone(), v) != Some(v) {
                        changed = true;
                    }
                }
            }
            DONE_GEN.store(gen_at_start, Ordering::SeqCst);
            if changed {
                repaint();
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
}

#[cfg(test)]
mod tests {
    fn put(p: &std::path::Path, text: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn reads_steams_public_achievement_list() {
        let d = parse_game_achievements(5, r#"{"response":{"achievements":[{"internal_name":"Mintl","localized_name":"Mint","localized_desc":"x","icon":"a.jpg","player_percent_unlocked":"39.4"}]}}"#);
        assert_eq!((d[0].name.as_str(), d[0].percent), ("Mint", Some(39.4)));
        assert!(d[0].icon.ends_with("/apps/5/a.jpg") && !incomplete(&d));
    }

    #[test]
    fn linux_prefix_folders_are_matched_without_case() {
        let d = tempfile::tempdir().unwrap();
        let prefix = d.path();
        let users = prefix.join("pfx/drive_c/users");
        // Proton's user, with odd capitalisation, and the Public user.
        put(&users.join("steamuser/documents/ONLINEFIX/480/Stats/Achievements.ini"), b"[A]\r\nAchieved=1\r\nUnlockTime=5\r\n");
        put(&users.join("Public/Documents/Steam/codex/480/achievements.ini"), b"[B]\nAchieved=1\n");
        put(&users.join("steamuser/AppData/Roaming/GSE Saves/480/achievements.json"), br#"{"C":{"earned":true,"earned_time":7}}"#);
        put(&users.join("steamuser/AppData/Roaming/goldberg steamemu saves/480/achievements.json"), br#"{"D":{"earned":true,"earned_time":8}}"#);
        put(&users.join("steamuser/Documents/OnlineFix/999/Stats/Achievements.ini"), b"[X]\nAchieved=1\n");
        let files = discover(prefix, None, "", Some(480));
        assert_eq!(files.len(), 4, "{files:?}");
        let (un, _) = read_files(&files);
        assert_eq!(un.keys().cloned().collect::<Vec<_>>(), ["A", "B", "C", "D"]);
        assert_eq!(un["A"], 5);
        // Another app's folder is never picked up.
        assert!(!files.iter().any(|f| f.to_string_lossy().contains("999")));
    }

    #[test]
    fn plain_wine_prefix_without_pfx_works_too() {
        let d = tempfile::tempdir().unwrap();
        put(&d.path().join("drive_c/users/me/My Documents/OnlineFix/7/Stats/Achievements.ini"), b"[A]\nAchieved=1\n");
        assert_eq!(discover(d.path(), None, "", Some(7)).len(), 1);
    }

    #[test]
    fn symlinked_folders_are_followed() {
        let d = tempfile::tempdir().unwrap();
        let real = d.path().join("real");
        put(&real.join("sub/achievements.json"), br#"{"A":{"earned":true}}"#);
        let game = d.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        std::os::unix::fs::symlink(&real, game.join("link")).unwrap();
        let files = discover(&d.path().join("none"), Some(&game), "", None);
        assert_eq!(files.len(), 1, "{files:?}");
    }

    #[test]
    fn utf16_and_latin1_files_are_read() {
        let d = tempfile::tempdir().unwrap();
        let ini = "[A]\r\nAchieved=1\r\nUnlockTime=9\r\n";
        let mut b16 = vec![0xFF, 0xFE];
        for u in ini.encode_utf16() {
            b16.extend(u.to_le_bytes());
        }
        let f16 = d.path().join("a/achievements.ini");
        put(&f16, &b16);
        // A schema with a Latin-1 byte (\xE9) inside a name used to be dropped as "not text".
        let fj = d.path().join("b/achievements.json");
        put(&fj, b"[{\"name\":\"ACH\",\"displayName\":\"Caf\xE9\",\"description\":\"d\"}]");
        let (un, schema) = read_files(&[f16, fj]);
        assert_eq!(un.get("A"), Some(&9));
        assert_eq!(schema.len(), 1);
    }


    #[test]
    fn running_keys_skips_games_without_processes() {
        let mut g = crate::procs::Groups::new();
        g.insert("steam:1".into(), vec![crate::procs::Proc { pid: 5, stopped: false }]);
        g.insert("steam:2".into(), vec![crate::procs::Proc { pid: 6, stopped: true }]);
        g.insert("steam:3".into(), Vec::new());
        let k = running_keys(&g);
        assert!(k.contains("steam:1"));
        assert!(k.contains("steam:2"), "a frozen game still counts as running");
        assert!(!k.contains("steam:3"));
        assert_eq!(k.len(), 2);
    }

    #[test]
    fn pins_flip_and_clean_up() {
        let mut m = PinMap::new();
        assert!(flip_pin(&mut m, "steam:1", "ach_a"));
        assert!(m["steam:1"].contains("ACH_A"));
        assert!(!flip_pin(&mut m, "steam:1", "ACH_a"));
        assert!(m.is_empty());
    }
    use super::*;

    #[test]
    fn profile_xml_gives_the_unlocked_ones() {
        let xml = r#"<playerstats><achievements>
<achievement closed="1"><iconClosed><![CDATA[https://x/a.jpg]]></iconClosed><name><![CDATA[First &amp; Best]]></name><apiname><![CDATA[ACH_ONE]]></apiname><description><![CDATA[Do it]]></description><unlockTimestamp>1700000000</unlockTimestamp></achievement>
<achievement closed="0"><name><![CDATA[Nope]]></name><apiname><![CDATA[ACH_TWO]]></apiname></achievement>
</achievements></playerstats>"#;
        let r = parse_profile_xml(xml).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].0.id.as_str(), r[0].0.name.as_str(), r[0].1), ("ACH_ONE", "First & Best", 1_700_000_000));
        assert!(parse_profile_xml("<playerstats><privacyState>private</privacyState></playerstats>").is_err());
        assert_eq!(steam_id64(&[PathBuf::from("/s/UserGameStats_1234_5.bin")]), Some(76_561_197_960_265_728 + 1234));
    }

    #[test]
    fn goldberg_progress_and_schema() {
        let p = parse_progress_json(r#"{"ACH_A":{"earned":true,"earned_time":1700000000},"ACH_B":{"earned":false}}"#).unwrap();
        assert_eq!(p.get("ACH_A"), Some(&1_700_000_000));
        assert!(!p.contains_key("ACH_B"));
        let s = parse_schema_json(r#"[{"name":"ACH_A","displayName":{"english":"First"},"description":"d","hidden":"1","icon":"x.jpg"}]"#).unwrap();
        assert_eq!((s[0].name.as_str(), s[0].hidden), ("First", true));
        assert!(parse_schema_json(r#"{"ACH_A":{"earned":true}}"#).is_none());
    }

    #[test]
    fn ini_formats() {
        let m = parse_ini("[ACH_1]\nAchieved=1\nUnlockTime=1700000000\n[ACH_2]\nAchieved=0\n[ACH_3]\nachieved=true\ntimestamp=5\n");
        assert_eq!(m.len(), 2);
        assert_eq!(m["ACH_1"], 1_700_000_000);
        assert_eq!(m["ACH_3"], 5);
    }

    #[test]
    fn local_icons() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("images")).unwrap();
        std::fs::write(dir.path().join("images/a.jpg"), b"x").unwrap();
        let got = resolve_icon(dir.path(), "images\\a.jpg");
        assert!(got.ends_with("images/a.jpg") && Path::new(&got).is_file());
        assert_eq!(resolve_icon(dir.path(), "missing.png"), "missing.png");
        assert_eq!(resolve_icon(dir.path(), "https://x/y.jpg"), "https://x/y.jpg");
        assert!(icon_file("missing.png", || {}).is_none());
        assert!(icon_file(&got, || {}).is_some());
    }

    #[test]
    fn dates() {
        assert_eq!(date(1_700_000_000), "2023-11-14");
        assert_eq!(date(0), "");
    }

    #[test]
    fn stats_page_and_merge() {
        let html = r#"<div class="achieveRow "><div class="achieveImgHolder"><img src="https://cdn.x/a.jpg" alt=""></div>
<div class="achieveTxtHolder"><div class="achievePercent">62.5%</div><div class="achieveTxt"><h3>Tom &amp; Jerry</h3><h5>Say &quot;hi&quot;</h5></div></div></div>
<div class="achieveRow "><div class="achieveImgHolder"><img src="https://cdn.x/b.jpg"></div>
<div class="achieveTxtHolder"><div class="achievePercent">3.04%</div><div class="achieveTxt"><h3>Rare</h3><h5></h5></div></div></div>"#;
        let rows = parse_stats_page(html);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].name.as_str(), rows[0].desc.as_str()), ("Tom & Jerry", "Say \"hi\""));
        assert_eq!(rows[1].icon, "https://cdn.x/b.jpg");
        let defs = vec![
            Def { id: "RARE".into(), name: "RARE".into(), percent: Some(3.04), ..Default::default() },
            Def { id: "EASY".into(), name: "EASY".into(), percent: Some(62.5), ..Default::default() },
        ];
        let m = merge_stats_page(&defs, &rows).unwrap();
        assert_eq!((m[0].id.as_str(), m[0].name.as_str()), ("EASY", "Tom & Jerry"));
        assert_eq!((m[1].id.as_str(), m[1].icon.as_str()), ("RARE", "https://cdn.x/b.jpg"));
        assert!(merge_stats_page(&defs, &rows[..1]).is_none());
        let mut bad = rows.clone();
        bad[0].percent = 40.0;
        assert!(merge_stats_page(&defs, &bad).is_none());
    }

    fn row(id: &str) -> (Def, u64) {
        (Def { id: id.into(), name: id.into(), ..Default::default() }, 1)
    }

    #[test]
    fn first_unlock_after_an_empty_profile_is_announced() {
        // The game starts with nothing unlocked on the profile ...
        let mut seen = Some(HashSet::new());
        let mut base = false;
        let mut now = HashSet::new();
        fold_live(&mut seen, Some(&[]), &mut base, &mut now);
        assert!(base, "an empty first look is still the baseline");
        assert!(now.difference(seen.as_ref().unwrap()).next().is_none());
        // ... and the first unlock is news.
        let mut now = HashSet::new();
        fold_live(&mut seen, Some(&[row("ach_one")]), &mut base, &mut now);
        let fresh: Vec<&String> = now.difference(seen.as_ref().unwrap()).collect();
        assert_eq!(fresh, vec![&"ACH_ONE".to_string()]);
    }

    #[test]
    fn what_the_profile_already_had_is_not_news() {
        let mut seen = Some(HashSet::new());
        let mut base = false;
        let mut now = HashSet::new();
        fold_live(&mut seen, Some(&[row("a"), row("b")]), &mut base, &mut now);
        assert!(now.difference(seen.as_ref().unwrap()).next().is_none());
        let mut now = HashSet::new();
        fold_live(&mut seen, Some(&[row("a"), row("b"), row("c")]), &mut base, &mut now);
        assert_eq!(now.difference(seen.as_ref().unwrap()).count(), 1);
        // No profile answer (private, offline): nothing changes.
        let mut now = HashSet::new();
        fold_live(&mut seen, None, &mut base, &mut now);
        assert!(now.is_empty());
    }

    #[test]
    fn a_progress_file_that_appears_later_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("game");
        std::fs::create_dir_all(game.join("steam_settings")).unwrap();
        std::fs::write(game.join("steam_settings/achievements.json"), r#"[{"name":"ACH_A","displayName":"A","description":"d","icon":""}]"#).unwrap();
        let none = dir.path().join("none");
        assert_eq!(discover(&none, Some(&game), "", None).len(), 1);
        // The emulator writes the progress file next to the schema with the first unlock.
        std::fs::write(game.join("achievements.json"), r#"{"ACH_A":{"earned":true,"earned_time":1700000000}}"#).unwrap();
        let files = discover(&none, Some(&game), "", None);
        assert_eq!(files.len(), 2);
        let (unlocked, defs) = read_files(&files);
        assert_eq!(unlocked.get("ACH_A"), Some(&1_700_000_000));
        assert_eq!(defs.len(), 1);
    }

    #[test]
    fn steam_stats_written_mid_game_is_a_fresh_unlock() {
        let dir = tempfile::tempdir().unwrap();
        let mut sch = vec![0u8];
        sch.extend(b"480\0");
        sch.push(0); sch.extend(b"stats\0");
        sch.push(0); sch.extend(b"1\0");
        sch.push(0); sch.extend(b"bits\0");
        for (i, n) in ["ACH_A", "ACH_B"].iter().enumerate() {
            sch.push(0); sch.extend(format!("{i}\0").as_bytes());
            sch.push(1); sch.extend(b"name\0"); sch.extend(format!("{n}\0").as_bytes());
            sch.push(8);
        }
        sch.extend([8u8; 4]);
        let user = |mask: i32| {
            let mut u = vec![0u8];
            u.extend(b"cache\0");
            u.push(0); u.extend(b"1\0");
            u.push(2); u.extend(b"data\0"); u.extend(mask.to_le_bytes());
            u.extend([8u8; 3]);
            u
        };
        let (a, b) = (dir.path().join("UserGameStatsSchema_480.bin"), dir.path().join("UserGameStats_123_480.bin"));
        std::fs::write(&a, sch).unwrap();
        std::fs::write(&b, user(0b01)).unwrap();
        let files = vec![a, b.clone()];
        let before: HashSet<String> = read_files(&files).0.keys().cloned().collect();
        assert_eq!(before.len(), 1);
        // Steam writes the file again when the game stores a new unlock.
        std::fs::write(&b, user(0b11)).unwrap();
        let after: HashSet<String> = read_files(&files).0.keys().cloned().collect();
        let fresh: Vec<&String> = after.difference(&before).collect();
        assert_eq!(fresh, vec![&"ACH_B".to_string()]);
    }

    #[test]
    fn running_games_are_looked_at_more_often() {
        assert!(poll_gap(true) < poll_gap(false));
    }

    #[test]
    fn decode_entities() {
        assert_eq!(html_decode("a &#39;b&#x27; &lt;c&gt; &unknown; & d"), "a 'b' <c> &unknown; & d");
    }

    #[test]
    fn unlock_diff() {
        let mk = |ids: &[&str]| View {
            appid: Some(1),
            ra: None,
            files: vec![],
            defs: vec![Def { id: "A".into(), name: "A".into(), ..Default::default() }, Def { id: "B".into(), name: "B".into(), ..Default::default() }],
            unlocked: ids.iter().map(|i| (i.to_string(), 1)).collect(),
            progress: BTreeMap::new(),
            reloaded: Instant::now(),
        };
        let (a, b) = (mk(&["A"]), mk(&["A", "B"]));
        let n = new_unlocks(&a, &b);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].id, "B");
        assert!(new_unlocks(&b, &a).is_empty());
    }

    #[test]
    fn steam_stats_cache() {
        use crate::vdf::{Value, parse_binary};
        let _ = parse_binary; // (binary parsing is tested in vdf)
        let s = |x: &str| Value::Str(x.into());
        let m = |v: Vec<(&str, Value)>| Value::Map(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
        let schema = m(vec![("480", m(vec![("gameName", s("X")), ("stats", m(vec![("1", m(vec![("bits", m(vec![
            ("0", m(vec![("name", s("ACH_A")), ("display", m(vec![("name", m(vec![("english", s("First"))])), ("desc", m(vec![("english", s("Do it"))])), ("hidden", s("1")), ("icon", s("abc.jpg"))]))])),
            ("1", m(vec![("name", s("ACH_B")), ("display", m(vec![("name", s("Second"))]))])),
        ]))]))]))]))]);
        let defs = steam_schema_defs(&schema);
        assert_eq!(defs.len(), 2);
        assert_eq!((defs[0].1.name.as_str(), defs[0].1.desc.as_str(), defs[0].1.hidden), ("First", "Do it", true));
        assert_eq!(defs[0].1.icon, "https://cdn.cloudflare.steamstatic.com/steamcommunity/public/images/apps/480/abc.jpg");
        assert_eq!((defs[1].0.clone(), defs[1].1.name.as_str()), (("1".to_string(), 1), "Second"));
        let user = m(vec![("cache", m(vec![("crc", s("1")), ("1", m(vec![("data", s("3")), ("AchievementTimes", m(vec![("0", s("1700000000"))]))]))]))]);
        let got: BTreeMap<_, _> = steam_user_unlocks(&user).into_iter().collect();
        assert_eq!(got.get(&("1".to_string(), 0)), Some(&1_700_000_000));
        assert_eq!(got.get(&("1".to_string(), 1)), Some(&0)); // in the bitmask, no time recorded
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn steam_counters_come_from_the_stat_values() {
        use crate::vdf::Value;
        let s = |x: &str| Value::Str(x.into());
        let m = |v: Vec<(&str, Value)>| Value::Map(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
        let pr = |stat: &str, max: &str| m(vec![("progress", m(vec![("min_val", s("0")), ("max_val", s(max)), ("value", m(vec![("operand1", s(stat))]))]))]);
        let mut ach = vec![("name".to_string(), s("ACH_STONES")), ("display".to_string(), m(vec![("name", s("Leave No Stone Unturned"))]))];
        ach.extend(pr("STONES", "10").entries().iter().cloned());
        let a = Value::Map(ach);
        let schema = m(vec![("480", m(vec![("stats", m(vec![
            ("1", m(vec![("bits", m(vec![("0", a), ("1", m(vec![("name", s("ACH_PLAIN"))]))]))])),
            ("2", m(vec![("name", s("STONES")), ("type", s("1")), ("default", s("0"))])),
        ]))]))]);
        let user = m(vec![("cache", m(vec![("2", m(vec![("data", s("5"))]))]))]);
        let got = progress_from(&schema, &user);
        assert_eq!(got.get("ACH_STONES"), Some(&(5, 10)));
        assert_eq!(got.len(), 1);
        // a stat with no value yet counts from 0
        assert_eq!(progress_from(&schema, &m(vec![("cache", m(vec![]))])).get("ACH_STONES"), Some(&(0, 10)));
    }

    #[test]
    fn steam_files_are_recognised_and_read() {
        let dir = tempfile::tempdir().unwrap();
        let mut sch = vec![0u8];
        sch.extend(b"480\0");
        sch.push(0); sch.extend(b"stats\0");
        sch.push(0); sch.extend(b"1\0");
        sch.push(0); sch.extend(b"bits\0");
        sch.push(0); sch.extend(b"0\0");
        sch.push(1); sch.extend(b"name\0"); sch.extend(b"ACH_A\0");
        sch.extend([8u8; 6]);
        let mut usr = vec![0u8];
        usr.extend(b"cache\0");
        usr.push(0); usr.extend(b"1\0");
        usr.push(2); usr.extend(b"data\0"); usr.extend(1i32.to_le_bytes());
        usr.push(0); usr.extend(b"AchievementTimes\0");
        usr.push(2); usr.extend(b"0\0"); usr.extend(1_700_000_000i32.to_le_bytes());
        usr.extend([8u8; 4]);
        let (a, b) = (dir.path().join("UserGameStatsSchema_480.bin"), dir.path().join("UserGameStats_123_480.bin"));
        std::fs::write(&a, sch).unwrap();
        std::fs::write(&b, usr).unwrap();
        assert!(is_steam_stats(&a) && is_steam_stats(&b));
        assert!(!is_steam_stats(&dir.path().join("achievements.json")));
        let (unlocked, defs) = read_files(&[a, b]);
        assert_eq!(defs.len(), 1);
        assert_eq!(unlocked.get("ACH_A"), Some(&1_700_000_000));
    }

    #[test]
    fn one_def_gets_its_percentage_for_the_pop_up() {
        let mut d = Def { id: "ach_one".into(), ..Default::default() };
        fill_percent(&mut d, &[Def { id: "ACH_ONE".into(), percent: Some(4.2), ..Default::default() }]);
        assert_eq!(d.percent, Some(4.2));
        let mut keep = Def { id: "x".into(), percent: Some(1.0), ..Default::default() };
        fill_percent(&mut keep, &[Def { id: "x".into(), percent: Some(9.0), ..Default::default() }]);
        assert_eq!(keep.percent, Some(1.0));
    }

    #[test]
    fn percents_are_merged_by_id() {
        let mut defs = vec![Def { id: "a".into(), ..Default::default() }, Def { id: "B".into(), percent: Some(1.0), ..Default::default() }];
        let from = vec![Def { id: "A".into(), percent: Some(12.5), ..Default::default() }, Def { id: "B".into(), percent: Some(9.0), ..Default::default() }];
        merge_percents(&mut defs, &from);
        assert_eq!((defs[0].percent, defs[1].percent), (Some(12.5), Some(1.0)));
    }
}

#[cfg(test)]
mod protect_tests {
    use super::*;

    #[test]
    fn cached_unlocks_follow_the_switch_and_survive_an_empty_reading() {
        let p = std::env::temp_dir().join(format!("morpheus-kept-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let one = |id: &str| BTreeMap::from([(id.to_string(), 5u64)]);
        protect_at(&p, &mut one("A"), true);
        let mut b = one("B");
        protect_at(&p, &mut b, true);
        assert_eq!(b.len(), 2);
        let mut c = one("C");
        protect_at(&p, &mut c, false);
        assert_eq!(c.len(), 1);
        let mut none = BTreeMap::new();
        protect_at(&p, &mut none, false);
        assert!(none.contains_key("C"));
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn emulator_saves_replace_the_steam_account_stats() {
        let d = tempfile::tempdir().unwrap();
        let stats = d.path().join("steam/appcache/stats");
        std::fs::create_dir_all(&stats).unwrap();
        assert!(is_emulator_save(Path::new("/p/pfx/drive_c/users/Public/Documents/OnlineFix/710920/Stats/Achievements.ini")));
        assert!(is_emulator_save(Path::new("/p/AppData/Roaming/GSE Saves/7/achievements.json")));
        assert!(is_emulator_save(Path::new("/p/Documents/Steam/RUNE/7/achievements.ini")));
        assert!(!is_emulator_save(&stats.join("UserGameStats_1_7.bin")));
    }

    #[test]
    fn onlinefix_ini_names_another_app_id() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("OnlineFix.ini"), "[Main]\r\nRealAppId=710920\r\nFakeAppId=480\r\n").unwrap();
        assert_eq!(onlinefix_ids(&game), vec![710920, 480]);
        let f = d.path().join("pfx/drive_c/users/Public/Documents/OnlineFix/480/Stats/Achievements.ini");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, "[A]\nAchieved=1\n").unwrap();
        assert!(discover(d.path(), Some(&game), "", Some(710920)).contains(&f));
    }

    #[test]
    fn onlinefix_ini_variants_and_odd_documents_folders() {
        let m = parse_ini("[ACH_A]\r\nAchieved=1\r\nUnlockTime=5\r\n[ACH_B]\nAchieved=true\nTimeUnlocked=7\n[ACH_C]\nAchieved=0\n");
        assert_eq!(m.get("ACH_A"), Some(&5));
        assert_eq!(m.get("ACH_B"), Some(&7));
        assert!(!m.contains_key("ACH_C"));
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("pfx/drive_c/users/Public/Мои документы/OnlineFix/710920/Stats/Achievements.ini");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, "[X]\nAchieved=1\n").unwrap();
        assert!(discover(d.path(), None, "", Some(710920)).contains(&f));
    }
}
