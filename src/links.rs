//! Game links, ported from the Playnite overlay add-on's link feature: PCGamingWiki, GameBanana, Nexus Mods,
//! then the game's config and save folders, in that order (the add-on's fixed link order). Vortex,
//! SteamDB and the Steam store page are extra entries; which of them show is chosen in Settings → Links.
//!
//! The add-on writes them into Playnite's database; Morpheus has no such database, so they are worked out
//! when a game's details open. The wiki / mod sites are the add-on's own targets (Steam games go through
//! PCGamingWiki's AppID redirect, others through its search); the folders are looked up the add-on's way:
//! the per-user data folders (AppData Local / Roaming / LocalLow, Documents, My Games, Saved Games) are
//! scanned for a folder named like the game. Under Proton those folders live in the game's prefix.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::path::{Path, PathBuf};

/// Every link Morpheus knows. The order here is the order they appear in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    PcGamingWiki,
    ProtonDb,
    GameBanana,
    NexusMods,
    Vortex,
    SteamDb,
    SteamStore,
    Config,
    Save,
}

impl Kind {
    pub const ALL: [Kind; 9] = [Kind::PcGamingWiki, Kind::ProtonDb, Kind::GameBanana, Kind::NexusMods, Kind::Vortex, Kind::SteamDb, Kind::SteamStore, Kind::Config, Kind::Save];

    /// Key in the settings file. Never change one: it would forget the user's choice.
    pub fn id(self) -> &'static str {
        match self {
            Kind::PcGamingWiki => "pcgamingwiki",
            Kind::ProtonDb => "protondb",
            Kind::GameBanana => "gamebanana",
            Kind::NexusMods => "nexusmods",
            Kind::Vortex => "vortex",
            Kind::SteamDb => "steamdb",
            Kind::SteamStore => "steamstore",
            Kind::Config => "config",
            Kind::Save => "save",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::PcGamingWiki => "PCGamingWiki",
            Kind::ProtonDb => "ProtonDB",
            Kind::GameBanana => "GameBanana",
            Kind::NexusMods => "Nexus Mods",
            Kind::Vortex => "Vortex",
            Kind::SteamDb => "SteamDB",
            Kind::SteamStore => "Steam Store",
            Kind::Config => "Config location",
            Kind::Save => "Save location",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Kind::ProtonDb => "How well the game runs under Proton, named by its ProtonDB rating (needs a Steam app id)",
            Kind::PcGamingWiki => "Fixes, settings and save locations for the game",
            Kind::GameBanana => "The game's mods on GameBanana, shown only for games GameBanana has a page for",
            Kind::NexusMods => "Mods for the game on Nexus Mods (only for games Nexus lists)",
            Kind::Vortex => "Opens the Vortex mod manager, or its download page if it isn't installed (off until you tick it)",
            Kind::SteamDb => "The game on SteamDB (needs a Steam app id)",
            Kind::SteamStore => "The game's Steam store page (needs a Steam app id)",
            Kind::Config => "Opens the game's config folder, when one is found",
            Kind::Save => "Opens the game's save folder, when one is found",
        }
    }

    /// Shown until the user says otherwise.
    pub fn default_on(self) -> bool {
        !matches!(self, Kind::SteamDb | Kind::SteamStore | Kind::Vortex)
    }
}

/// Settings → Links: which links the game details show. Only choices the user made are stored,
/// so a link added in a later version follows its own default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LinksSettings {
    choice: BTreeMap<String, bool>,
    /// The "Your rating / Status / Notes" strip under the links (off until ticked).
    pub rating_strip: bool,
    /// Steam's Achievements block under the links (off until ticked).
    pub achievements_panel: bool,
}

impl LinksSettings {
    pub fn is_on(&self, k: Kind) -> bool {
        self.choice.get(k.id()).copied().unwrap_or_else(|| k.default_on())
    }

    pub fn set(&mut self, k: Kind, on: bool) {
        if on == k.default_on() {
            self.choice.remove(k.id());
        } else {
            self.choice.insert(k.id().to_string(), on);
        }
    }

    pub fn reset(&mut self) {
        self.choice.clear();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub kind: Kind,
    /// An https:// address or a folder path.
    pub target: String,
}

impl Link {
    pub fn is_folder(&self) -> bool {
        !self.target.starts_with("http")
    }

    pub fn label(&self) -> &'static str {
        if self.kind == Kind::ProtonDb
            && let Some(tier) = self.target.rsplit('/').next().and_then(|id| id.parse().ok()).and_then(protondb_known)
        {
            return protondb_label(&tier);
        }
        self.kind.label()
    }
}

fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !"™®©".contains(*c)).collect::<String>().trim().to_string()
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Letters and digits only, lower case: "Hitman: Blood Money™" and "hitman bloodmoney" are the same.
fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// What follows a shared title is a sequel number: "hades" + "ii", "doom" + "2".
fn sequel_tail(rest: &str) -> bool {
    !rest.is_empty() && (rest.chars().all(|c| c.is_ascii_digit()) || rest.chars().all(|c| "ivx".contains(c)))
}

fn same_game(folder: &str, game: &str) -> bool {
    let (f, g) = (norm(folder), norm(game));
    if f.is_empty() || g.is_empty() {
        return false;
    }
    if f == g {
        return true;
    }
    let (short, long) = if f.len() <= g.len() { (&f, &g) } else { (&g, &f) };
    short.len() >= 5 && long.contains(short.as_str()) && !long.strip_prefix(short.as_str()).is_some_and(sequel_tail)
}

fn matching_child(parent: &Path, game: &str) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(parent)
        .ok()?
        .flatten()
        .filter(|e| e.path().is_dir() && same_game(&e.file_name().to_string_lossy(), game))
        .map(|e| e.path())
        .collect();
    found.sort_by_key(|p| (norm(&p.file_name().unwrap_or_default().to_string_lossy()) != norm(game), p.clone()));
    found.into_iter().next()
}

/// Folders of the user's data that are never a game's (and can hold hundreds of entries).
fn skip_folder(name: &str) -> bool {
    ["Microsoft", "Temp", "Packages", "Programs", "Comms", "ConnectedDevices", "Publishers", "My Music", "My Pictures", "My Videos"].iter().any(|s| s.eq_ignore_ascii_case(name))
}

/// A folder named like the game directly in `parent`, or one level down (a publisher's folder:
/// "THQ Nordic/Darksiders Genesis").
fn find_in(parent: &Path, game: &str) -> Option<PathBuf> {
    if let Some(p) = matching_child(parent, game) {
        return Some(p);
    }
    std::fs::read_dir(parent).ok()?.flatten().filter(|e| e.path().is_dir() && !skip_folder(&e.file_name().to_string_lossy())).find_map(|e| matching_child(&e.path(), game))
}

/// Where a game's files can be.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// Windows user folders inside Wine / Proton prefixes.
    pub users: Vec<PathBuf>,
    /// The Linux home, for native games.
    pub home: Option<PathBuf>,
    /// Steam's `userdata` folders (cloud saves).
    pub userdata: Vec<PathBuf>,
    /// Other names the game's folder may go by: its install folder, its program.
    pub names: Vec<String>,
}

fn sub_folder(base: &Path, choices: &[&str]) -> Option<PathBuf> {
    choices.iter().map(|c| base.join(c)).find(|p| p.is_dir())
}

/// (config folder, save folder) that exist right now. Only folders really found are returned: the
/// game's install folder is no config or save location, so it is never offered in their place.
/// Many games keep both in one folder; then both links open it.
pub fn locate(name: &str, appid: Option<u32>, places: &Places) -> (Option<PathBuf>, Option<PathBuf>) {
    let names: Vec<&str> = std::iter::once(name).chain(places.names.iter().map(String::as_str)).collect();
    let first = |bases: &[PathBuf]| {
        names.iter().find_map(|n| bases.iter().find_map(|b| matching_child(b, n)).or_else(|| bases.iter().find_map(|b| find_in(b, n))))
    };
    let (mut cfg, mut save) = (None, None);
    for u in &places.users {
        save = save.or_else(|| first(&["Saved Games", "Documents/My Games", "Documents", "AppData/LocalLow", "AppData/Roaming", "AppData/Local"].map(|d| u.join(d))));
        cfg = cfg.or_else(|| first(&["AppData/Local", "AppData/Roaming", "Documents/My Games", "AppData/LocalLow", "Documents"].map(|d| u.join(d))));
    }
    if let Some(h) = &places.home {
        save = save.or_else(|| first(&[h.join(".local/share"), h.join(".config/unity3d")]));
        cfg = cfg.or_else(|| first(&[h.join(".config"), h.join(".config/unity3d")]));
    }
    // One folder found serves for both; Unreal and others keep each in a folder of its own inside.
    let (c, s) = (cfg.clone().or_else(|| save.clone()), save.or(cfg));
    let cfg = c.map(|d| sub_folder(&d, &["Saved/Config", "Config", "config"]).unwrap_or(d));
    let save = s.map(|d| sub_folder(&d, &["Saved/SaveGames", "SaveGames", "Saves", "saves"]).unwrap_or(d));
    // Saves filed under the app id instead of the game's name: emulators and Steam Cloud.
    let save = save.or_else(|| {
        let id = appid?.to_string();
        let emulated = places.users.iter().flat_map(|u| {
            let public = u.parent().map(|p| p.join("Public/Documents/Steam")).unwrap_or_default();
            [u.join("AppData/Roaming/GSE Saves"), u.join("AppData/Roaming/Goldberg SteamEmu Saves"), public.join("CODEX"), public.join("RUNE")]
        });
        emulated.map(|d| d.join(&id)).chain(places.userdata.iter().map(|d| d.join(&id).join("remote"))).find(|p| p.is_dir())
    });
    (cfg, save)
}

/// `locate` for a single Windows user folder.
pub fn folders(name: &str, user: Option<&Path>) -> (Option<PathBuf>, Option<PathBuf>) {
    locate(name, None, &Places { users: user.map(Path::to_path_buf).into_iter().collect(), ..Default::default() })
}

/// The links of the game on screen, worked out on a background thread. `for_game` looks through a
/// whole Wine prefix (AppData, Documents, one level into every publisher folder), which is far too much
/// disk work for the frame that switches games: the window froze for a moment on every switch. This
/// returns what is known right now (nothing the first time, the older answer while a fresh one is
/// being made) and asks for a repaint when the new answer is in.
static CACHED: Mutex<Option<HashMap<String, (std::time::Instant, Vec<Link>)>>> = Mutex::new(None);
static REFRESHING: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn for_game_cached(key: &str, name: &str, steam_appid: Option<u32>, places: Places, ctx: &eframe::egui::Context) -> Vec<Link> {
    let max_age = std::time::Duration::from_secs(if pending() { 1 } else { 5 });
    let (known, fresh) = {
        let g = CACHED.lock().unwrap();
        match g.as_ref().and_then(|m| m.get(key)) {
            Some((at, l)) => (l.clone(), at.elapsed() < max_age),
            None => (Vec::new(), false),
        }
    };
    if fresh {
        return known;
    }
    {
        let mut busy = REFRESHING.lock().unwrap();
        if busy.iter().any(|k| k == key) {
            return known;
        }
        busy.push(key.to_string());
    }
    let (key, name, ctx) = (key.to_string(), name.to_string(), ctx.clone());
    std::thread::spawn(move || {
        let all = for_game_in(&name, steam_appid, &places);
        let changed = {
            let mut g = CACHED.lock().unwrap();
            let m = g.get_or_insert_with(HashMap::new);
            let changed = m.get(&key).map(|(_, old)| *old != all).unwrap_or(true);
            m.insert(key.clone(), (std::time::Instant::now(), all));
            changed
        };
        REFRESHING.lock().unwrap().retain(|k| *k != key);
        if changed {
            ctx.request_repaint();
        }
    });
    known
}

/// True while a GameBanana page is still being looked up (the caller repaints a little later).
pub fn pending() -> bool {
    !PDB_ASKING.lock().unwrap().is_empty() || !GB_ASKING.lock().unwrap().is_empty() || NEXUS_LOADING.load(std::sync::atomic::Ordering::Relaxed)
}

// ---- Nexus Mods: only offered for games Nexus has a page for (it used to be a keyword search for every game) ----

/// (game name, Nexus' short name for it) of every game Nexus lists. `None` = not read yet.
static NEXUS: Mutex<Option<Vec<(String, String)>>> = Mutex::new(None);
static NEXUS_LOADING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const NEXUS_LIST: &str = "https://data.nexusmods.com/file/nexus-data/games.json";
/// The list is fetched again after this long (new games get added to Nexus now and then).
const NEXUS_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 3600);

fn nexus_file() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/nexus_games.json")
}

/// Nexus' games.json: a list of objects with `name` and `domain_name` (the page is nexusmods.com/<domain_name>).
fn nexus_parse(json: &str) -> Vec<(String, String)> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    let Some(list) = v.as_array() else { return Vec::new() };
    list.iter()
        .filter_map(|g| {
            let name = g.get("name")?.as_str()?.to_string();
            let domain = g
                .get("domain_name")
                .and_then(|d| d.as_str())
                .map(str::to_string)
                .or_else(|| g.get("nexusmods_url").and_then(|u| u.as_str()).and_then(|u| u.trim_end_matches('/').rsplit('/').next().map(str::to_string)))?;
            (!name.is_empty() && !domain.is_empty()).then_some((name, domain))
        })
        .collect()
}

/// Downloads the list in the background (curl). Only a list that parses is kept.
fn nexus_refresh() {
    if NEXUS_LOADING.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(|| {
        let out = std::process::Command::new("curl").args(["-s", "-L", "--max-time", "40", "-w", "\n%{http_code}", NEXUS_LIST]).output();
        let text = out.ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        if let Some((body, code)) = text.rsplit_once('\n') {
            let list = nexus_parse(body);
            if code.trim() == "200" && !list.is_empty() {
                let _ = std::fs::create_dir_all(nexus_file().parent().unwrap_or(Path::new(".")));
                let _ = std::fs::write(nexus_file(), body);
                *NEXUS.lock().unwrap() = Some(list);
            }
        }
        NEXUS_LOADING.store(false, std::sync::atomic::Ordering::Relaxed);
    });
}

/// The game's page on Nexus Mods, if Nexus lists the game. Until the list is known (first start, no
/// network) there is no link rather than a wrong one.
fn nexus_page(name: &str) -> Option<String> {
    let mut g = NEXUS.lock().unwrap();
    if g.is_none() {
        if let Ok(t) = std::fs::read_to_string(nexus_file()) {
            let list = nexus_parse(&t);
            if !list.is_empty() {
                *g = Some(list);
            }
        }
        let stale = std::fs::metadata(nexus_file()).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_none_or(|age| age > NEXUS_MAX_AGE);
        if g.is_none() || stale {
            nexus_refresh();
        }
    }
    let list = g.as_ref()?;
    // exact name only: a longer title that contains this name is another game
    let found = list.iter().find(|(n, _)| norm(n) == norm(name));
    found.map(|(_, d)| format!("https://www.nexusmods.com/{d}"))
}

/// Settings → Links → "Clean up": forgets everything the link rows remembered (GameBanana
/// answers, the Nexus list, the rows already worked out), so the next look uses the current rules.
pub fn clear_caches() {
    *GB.lock().unwrap() = None;
    *PDB.lock().unwrap() = None;
    *NEXUS.lock().unwrap() = None;
    *CACHED.lock().unwrap() = None;
    for f in [gb_file(), nexus_file(), pdb_file()] {
        let _ = std::fs::remove_file(f);
    }
}

// ---- ProtonDB: the link is named after the game's rating ----

/// app id → tier ("gold", …; "none" = no reports yet). Missing = not asked yet.
static PDB: Mutex<Option<HashMap<u32, String>>> = Mutex::new(None);
static PDB_ASKING: Mutex<Vec<u32>> = Mutex::new(Vec::new());
const PDB_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);

fn pdb_file() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/protondb_tiers.txt")
}

/// The saved answers, forgotten after a week so that ratings stay current.
fn pdb_load() -> HashMap<u32, String> {
    let fresh = std::fs::metadata(pdb_file()).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a < PDB_MAX_AGE);
    let text = if fresh { std::fs::read_to_string(pdb_file()).unwrap_or_default() } else { String::new() };
    text.lines().filter_map(|l| l.split_once('\t').and_then(|(k, v)| Some((k.parse().ok()?, v.to_string())))).collect()
}

fn protondb_label(tier: &str) -> &'static str {
    match tier {
        "platinum" => "Platinum",
        "gold" => "Gold",
        "silver" => "Silver",
        "bronze" => "Bronze",
        "borked" => "Borked",
        "pending" => "Pending",
        _ => "ProtonDB: no reports",
    }
}

fn protondb_known(appid: u32) -> Option<String> {
    let known = PDB.lock().unwrap().get_or_insert_with(pdb_load).get(&appid).cloned();
    if known.is_none() {
        let mut asking = PDB_ASKING.lock().unwrap();
        // a failed request stays listed, so it is not repeated on every frame
        if !asking.contains(&appid) && !cfg!(test) {
            asking.push(appid);
            std::thread::spawn(move || pdb_ask(appid));
        }
    }
    known
}

fn pdb_ask(appid: u32) {
    let url = format!("https://www.protondb.com/api/v1/reports/summaries/{appid}.json");
    let out = std::process::Command::new("curl").args(["-s", "-L", "--max-time", "10", "-w", "\n%{http_code}", &url]).output();
    let text = out.ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let tier = text.rsplit_once('\n').and_then(|(body, code)| match code.trim() {
        "200" => serde_json::from_str::<serde_json::Value>(body).ok()?.get("tier")?.as_str().map(String::from),
        "404" => Some("none".to_string()),
        _ => None,
    });
    if let Some(t) = tier {
        let mut g = PDB.lock().unwrap();
        let m = g.get_or_insert_with(pdb_load);
        m.insert(appid, t);
        let lines: Vec<String> = m.iter().map(|(k, v)| format!("{k}\t{v}")).collect();
        let _ = std::fs::create_dir_all(pdb_file().parent().unwrap_or(Path::new(".")));
        let _ = std::fs::write(pdb_file(), lines.join("\n"));
        drop(g);
        PDB_ASKING.lock().unwrap().retain(|a| *a != appid);
    } else {
        // try again in a minute
        std::thread::sleep(std::time::Duration::from_secs(60));
        PDB_ASKING.lock().unwrap().retain(|a| *a != appid);
    }
}

// ---- GameBanana: only offered for games GameBanana has a page for ----

/// norm(game name) → GameBanana game id (0 = GameBanana has no such game). Missing = not asked yet.
static GB: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);
static GB_ASKING: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn gb_file() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/gamebanana_games_v2.txt")
}

/// The saved answers: one `name<TAB>id` per line.
fn gb_load() -> HashMap<String, u32> {
    std::fs::read_to_string(gb_file())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('\t').and_then(|(k, v)| Some((k.to_string(), v.trim().parse().ok()?))))
        .collect()
}

fn gb_save(m: &HashMap<String, u32>) {
    let mut lines: Vec<String> = m.iter().map(|(k, v)| format!("{k}\t{v}")).collect();
    lines.sort();
    let _ = std::fs::create_dir_all(gb_file().parent().unwrap_or(Path::new(".")));
    let _ = std::fs::write(gb_file(), lines.join("\n"));
}

/// The id of the game in GameBanana's `Util/Game/NameMatch` answer (`_aRecords`, each with `_idRow` and
/// `_sName`): the record named like the game, an exact name first. `None` when it names no such game.
fn gb_pick(json: &str, game: &str) -> Option<u32> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let recs = v.get("_aRecords")?.as_array()?;
    let named = |r: &serde_json::Value| -> Option<(u32, String)> { Some((r.get("_idRow")?.as_u64()? as u32, r.get("_sName")?.as_str()?.to_string())) };
    let all: Vec<(u32, String)> = recs.iter().filter_map(named).collect();
    // only a game named like this one: a longer title that merely contains the name ("Cairn" in some mod game) is another game
    all.iter().find(|(_, n)| norm(n) == norm(game)).map(|(id, _)| *id)
}

/// Asks GameBanana (curl, background thread) for the game. Only a clear answer is kept (a page that parses,
/// found or not): a network error asks again next time instead of hiding the link for good.
fn gb_ask(key: String, name: String) {
    {
        let mut asking = GB_ASKING.lock().unwrap();
        if asking.contains(&key) {
            return;
        }
        asking.push(key.clone());
    }
    std::thread::spawn(move || {
        let url = format!("https://gamebanana.com/apiv11/Util/Game/NameMatch?_sName={}", encode(&name));
        let out = std::process::Command::new("curl").args(["-s", "-L", "--max-time", "10", "-w", "\n%{http_code}", &url]).output();
        let text = out.ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        if let Some((body, code)) = text.rsplit_once('\n') {
            if code.trim() == "200" && serde_json::from_str::<serde_json::Value>(body).is_ok_and(|v| v.get("_aRecords").is_some()) {
                let id = gb_pick(body, &name).unwrap_or(0);
                let mut g = GB.lock().unwrap();
                let m = g.get_or_insert_with(gb_load);
                m.insert(key.clone(), id);
                gb_save(m);
            }
        }
        GB_ASKING.lock().unwrap().retain(|k| *k != key);
    });
}

/// The game's page on GameBanana once known (`Some(0)`: it has none), `None` while it is being asked.
fn gb_known(name: &str) -> Option<u32> {
    let key = norm(name);
    let known = {
        let mut g = GB.lock().unwrap();
        g.get_or_insert_with(gb_load).get(&key).copied()
    };
    if known.is_none() && !key.is_empty() {
        gb_ask(key, name.to_string());
    }
    known
}

#[cfg(test)]
fn gb_set_for_test(name: &str, id: u32) {
    GB.lock().unwrap().get_or_insert_with(HashMap::new).insert(norm(name), id);
}

/// Every link that applies to a game, in `Kind::ALL` order. Which of them are shown is up to
/// `LinksSettings`; a link that can't be worked out (no app id, no folder found, no GameBanana page) is left out.
pub fn for_game(name: &str, steam_appid: Option<u32>, user: Option<&Path>) -> Vec<Link> {
    for_game_in(name, steam_appid, &Places { users: user.map(Path::to_path_buf).into_iter().collect(), ..Default::default() })
}

pub fn for_game_in(name: &str, steam_appid: Option<u32>, places: &Places) -> Vec<Link> {
    let clean = clean_name(name);
    let q = encode(&clean);
    let (cfg, save) = locate(&clean, steam_appid, places);
    let mut out = Vec::new();
    for kind in Kind::ALL {
        let target = match kind {
            Kind::PcGamingWiki => Some(match steam_appid {
                Some(id) => format!("https://www.pcgamingwiki.com/api/appid.php?appid={id}"),
                None => format!("https://www.pcgamingwiki.com/w/index.php?search={q}"),
            }),
            Kind::ProtonDb => steam_appid.filter(|&id| protondb_known(id).is_some()).map(|id| format!("https://www.protondb.com/app/{id}")),
            Kind::GameBanana => Some(gb_known(&clean).filter(|&id| id > 0)).flatten().map(|id| format!("https://gamebanana.com/games/{id}")),
            Kind::NexusMods => nexus_page(&clean),
            Kind::Vortex => Some(crate::vortex::DOWNLOAD_PAGE.to_string()),
            Kind::SteamDb => steam_appid.map(|id| format!("https://steamdb.info/app/{id}/")),
            Kind::SteamStore => steam_appid.map(crate::metadata::store_page),
            Kind::Config => cfg.as_ref().map(|c| c.to_string_lossy().into_owned()),
            Kind::Save => save.as_ref().map(|s| s.to_string_lossy().into_owned()),
        };
        if let Some(target) = target {
            out.push(Link { kind, target });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_blocks_under_the_links_are_off_until_ticked() {
        let l = LinksSettings::default();
        assert!(!l.rating_strip && !l.achievements_panel);
        let l: LinksSettings = serde_json::from_str("{}").unwrap();
        assert!(!l.rating_strip && !l.achievements_panel);
    }

    use super::*;

    #[test]
    fn steam_games_use_the_appid_redirect_and_others_the_search() {
        let l = for_game("Hades™", Some(1145360), None);
        assert_eq!(l[0].target, "https://www.pcgamingwiki.com/api/appid.php?appid=1145360");
        let l = for_game("My Game", None, None);
        assert_eq!(l[0].target, "https://www.pcgamingwiki.com/w/index.php?search=My%20Game");
        // GameBanana is left out until its page is known to exist
        assert_eq!(l.iter().map(|l| l.label()).collect::<Vec<_>>(), ["PCGamingWiki", "Vortex"]);
        gb_set_for_test("My Game", 4242);
        let l = for_game("My Game", None, None);
        assert_eq!(l.iter().find(|l| l.kind == Kind::GameBanana).unwrap().target, "https://gamebanana.com/games/4242");
        gb_set_for_test("My Game", 0);
        assert!(!for_game("My Game", None, None).iter().any(|l| l.kind == Kind::GameBanana));
    }

    #[test]
    fn config_and_save_are_both_offered() {
        let t = tempfile::tempdir().unwrap();
        let u = t.path().join("user");
        std::fs::create_dir_all(u.join("AppData/Local/DarksidersGenesis/Saved/Config")).unwrap();
        std::fs::create_dir_all(u.join("AppData/Local/DarksidersGenesis/Saved/SaveGames")).unwrap();
        let (cfg, save) = folders("Darksiders Genesis", Some(&u));
        assert!(cfg.unwrap().ends_with("Saved/Config"));
        assert!(save.unwrap().ends_with("Saved/SaveGames"));
        std::fs::create_dir_all(u.join("Documents/My Games/Cairn")).unwrap();
        let (cfg, save) = folders("Cairn", Some(&u));
        assert!(cfg.is_some() && cfg == save);
    }

    #[test]
    fn the_install_folder_is_never_offered_as_config_or_save() {
        let t = std::env::temp_dir().join(format!("morpheus-links-none-{}", std::process::id()));
        let u = t.join("user");
        std::fs::create_dir_all(u.join("AppData/Local/Other Game")).unwrap();
        assert_eq!(folders("Cool Game", Some(&u)), (None, None));
        let _ = std::fs::remove_dir_all(t);
    }

    #[test]
    fn a_publisher_folder_is_looked_into() {
        let t = std::env::temp_dir().join(format!("morpheus-links-pub-{}", std::process::id()));
        let u = t.join("user");
        std::fs::create_dir_all(u.join("AppData/Local/THQ Nordic/Darksiders Genesis")).unwrap();
        let (cfg, save) = folders("Darksiders Genesis", Some(&u));
        // one folder for both: both links open it
        assert!(save.as_ref().unwrap().ends_with("THQ Nordic/Darksiders Genesis"));
        assert_eq!(cfg, save);
        let _ = std::fs::remove_dir_all(t);
    }

    #[test]
    fn gamebanana_answer_is_matched_by_name() {
        let j = r#"{"_aRecords":[{"_idRow":1,"_sName":"Hades II"},{"_idRow":2,"_sName":"Hades"}]}"#;
        assert_eq!(gb_pick(j, "Hades™"), Some(2));
        assert_eq!(gb_pick(j, "Hades II"), Some(1));
        assert_eq!(gb_pick(j, "Celeste"), None);
        assert_eq!(gb_pick(r#"{"_aRecords":[]}"#, "Hades"), None);
        assert_eq!(gb_pick("not json", "Hades"), None);
    }

    #[test]
    fn steam_only_links_need_an_app_id() {
        let l = for_game("Hades", Some(1145360), None);
        let kinds: Vec<Kind> = l.iter().map(|l| l.kind).collect();
        assert!(kinds.contains(&Kind::SteamDb) && kinds.contains(&Kind::SteamStore));
        assert_eq!(l.iter().find(|l| l.kind == Kind::SteamDb).unwrap().target, "https://steamdb.info/app/1145360/");
    }

    #[test]
    fn only_choices_that_differ_from_the_default_are_stored() {
        let mut s = LinksSettings::default();
        assert!(s.is_on(Kind::NexusMods) && !s.is_on(Kind::SteamDb) && !s.is_on(Kind::Vortex));
        s.set(Kind::NexusMods, false);
        s.set(Kind::SteamDb, true);
        assert!(!s.is_on(Kind::NexusMods) && s.is_on(Kind::SteamDb));
        s.set(Kind::NexusMods, true);
        s.set(Kind::SteamDb, false);
        assert_eq!(s, LinksSettings::default());
    }

    #[test]
    fn folder_names_match_loosely() {
        assert!(same_game("HITMAN Blood Money", "Hitman: Blood Money™"));
        assert!(same_game("Darksiders Genesis", "Darksiders Genesis"));
        assert!(!same_game("Hades", "Hades II"));
    }

    #[test]
    fn save_and_config_come_from_the_user_folders() {
        let t = std::env::temp_dir().join(format!("morpheus-links-{}", std::process::id()));
        let u = t.join("user");
        std::fs::create_dir_all(u.join("Saved Games/Cool Game")).unwrap();
        std::fs::create_dir_all(u.join("AppData/Local/CoolGame")).unwrap();
        let (cfg, save) = folders("Cool Game", Some(&u));
        assert!(save.unwrap().ends_with("Saved Games/Cool Game"));
        assert!(cfg.unwrap().ends_with("AppData/Local/CoolGame"));
        let _ = std::fs::remove_dir_all(t);
    }
}
