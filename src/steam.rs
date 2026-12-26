//! Local Steam library discovery. Reads the files Steam already keeps on disk
//! (library folders and app manifests). No account access, no network, no sync.

use crate::vdf::{self, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct SteamGame {
    pub appid: u32,
    pub name: String,
    pub install_dir: PathBuf,
    pub size_on_disk: u64,
    pub last_played: u64,
    pub cover: Option<PathBuf>,
    /// False for games the account owns but that are not on disk (found locally, no sign-in).
    pub installed: bool,
}

#[derive(Debug, PartialEq)]
pub struct Manifest {
    pub appid: u32,
    pub name: String,
    pub installdir: String,
    pub state_flags: u32,
    pub size_on_disk: u64,
    pub last_played: u64,
}

/// Steam installations found for this user (native and Flatpak), de-duplicated.
pub fn steam_roots() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(data) = dirs::data_dir() {
        candidates.push(data.join("Steam"));
    }
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".steam/steam"));
        candidates.push(home.join(".steam/root"));
        candidates.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
    }
    let mut seen = HashSet::new();
    let mut roots = Vec::new();
    for c in candidates {
        if !c.join("steamapps").is_dir() {
            continue;
        }
        let canon = fs::canonicalize(&c).unwrap_or_else(|_| c.clone());
        if seen.insert(canon) {
            roots.push(c);
        }
    }
    roots
}

/// All `steamapps` directories of a Steam install: its own plus extra library folders.
pub fn library_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![root.join("steamapps")];
    if let Ok(text) = fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) {
        if let Ok(doc) = vdf::parse(&text) {
            if let Some(folders) = doc.get("libraryfolders") {
                for (key, val) in folders.entries() {
                    if key.is_empty() || !key.chars().all(|c| c.is_ascii_digit()) {
                        continue;
                    }
                    // New format: "0" { "path" "..." }, old format: "1" "/path"
                    let path = match val {
                        Value::Map(_) => val.str("path"),
                        Value::Str(s) => Some(s.as_str()),
                    };
                    if let Some(p) = path {
                        let d = PathBuf::from(p).join("steamapps");
                        if !dirs.contains(&d) {
                            dirs.push(d);
                        }
                    }
                }
            }
        }
    }
    dirs.retain(|d| d.is_dir());
    dirs
}

pub fn parse_manifest(text: &str) -> Option<Manifest> {
    let doc = vdf::parse(text).ok()?;
    let s = doc.get("AppState")?;
    let num = |k: &str| s.str(k).and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0);
    Some(Manifest {
        appid: s.str("appid")?.trim().parse().ok()?,
        name: s.str("name")?.to_string(),
        installdir: s.str("installdir").unwrap_or("").to_string(),
        state_flags: num("StateFlags") as u32,
        size_on_disk: num("SizeOnDisk"),
        last_played: num("LastPlayed"),
    })
}

/// A game Steam is installing right now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Downloading {
    pub done: u64,
    pub total: u64,
    /// Steam has made its `appmanifest` for it (the download is queued or running); false = the request was just sent.
    pub started: bool,
}

impl Downloading {
    /// 0..1 when Steam reported how much there is to download.
    pub fn frac(&self) -> Option<f32> {
        (self.started && self.total > 0 && self.done > 0).then(|| (self.done as f64 / self.total as f64).clamp(0.0, 1.0) as f32)
    }
}

static ASKED: std::sync::Mutex<Vec<(u32, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
type SeenCache = std::sync::Mutex<std::collections::HashMap<u32, (std::time::Instant, Option<Downloading>)>>;
static SEEN: std::sync::OnceLock<SeenCache> = std::sync::OnceLock::new();

/// Remembers that Install was just pressed for this game: until Steam's manifest shows up (a few seconds, after the
/// install dialog is confirmed) the game counts as "starting to install" for two minutes.
pub fn note_install_requested(appid: u32) {
    let mut a = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    a.retain(|(i, _)| *i != appid);
    a.push((appid, std::time::Instant::now()));
    if let Some(c) = SEEN.get() {
        c.lock().unwrap_or_else(|e| e.into_inner()).remove(&appid);
    }
}

fn read_downloading(appid: u32) -> Option<Downloading> {
    for root in steam_roots() {
        for dir in library_dirs(&root) {
            let Ok(text) = fs::read_to_string(dir.join(format!("appmanifest_{appid}.acf"))) else { continue };
            let Ok(doc) = vdf::parse(&text) else { continue };
            let Some(s) = doc.get("AppState") else { continue };
            let num = |k: &str| s.str(k).and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0);
            if is_installed(num("StateFlags") as u32) {
                return None;
            }
            // Steam writes these rarely: take whichever of download and unpacking is further along
            let (mut done, mut total) = (num("BytesDownloaded"), num("BytesToDownload"));
            let (staged, to_stage) = (num("BytesStaged"), num("BytesToStage"));
            if to_stage > 0 && (total == 0 || staged as f64 / to_stage as f64 > done as f64 / total as f64) {
                (done, total) = (staged, to_stage);
            }
            return Some(Downloading { done, total, started: true });
        }
    }
    let recently = ASKED.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(i, t)| *i == appid && t.elapsed().as_secs() < 120);
    recently.then_some(Downloading { done: 0, total: 0, started: false })
}

/// Is Steam installing this game right now (and how far along)? Read from Steam's own `appmanifest` file, at most once
/// every two seconds per game.
pub fn downloading(appid: u32) -> Option<Downloading> {
    let cache = SEEN.get_or_init(Default::default);
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t, d)) = c.get(&appid) {
        if t.elapsed().as_secs() < 2 {
            return *d;
        }
    }
    drop(c);
    let d = read_downloading(appid);
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(appid, (std::time::Instant::now(), d));
    d
}

/// Proton, runtimes and redistributables are installed like games but aren't games.
pub fn is_tool(appid: u32, name: &str) -> bool {
    matches!(appid, 228980 | 1070560 | 1391110 | 1628350)
        || name == "Proton"
        || name.starts_with("Proton ")
        || name.starts_with("Proton-")
        || name.starts_with("Steam Linux Runtime")
        || name.starts_with("Steamworks Common")
}

/// Fully installed means the `StateFullyInstalled` bit (4) is set.
pub fn is_installed(flags: u32) -> bool {
    flags & 4 != 0
}

const COVER_PREFERENCE: &[&str] = &[
    "library_600x900.jpg",
    "library_capsule.jpg",
    "header.jpg",
    "library_header.jpg",
];

fn collect_files(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if depth > 0 {
                collect_files(&p, depth - 1, out);
            }
        } else {
            out.push(p);
        }
    }
}

/// Finds a cover image in Steam's own artwork cache, if Steam has downloaded one.
pub fn cover_for(root: &Path, appid: u32) -> Option<PathBuf> {
    let base = root.join("appcache/librarycache");
    let old = base.join(format!("{appid}_library_600x900.jpg"));
    if old.is_file() {
        return Some(old);
    }
    let mut files = Vec::new();
    collect_files(&base.join(appid.to_string()), 2, &mut files);
    for want in COVER_PREFERENCE {
        if let Some(f) = files.iter().find(|f| f.file_name().is_some_and(|n| n == *want)) {
            return Some(f.clone());
        }
    }
    None
}

/// Wide artwork for the banner, best first.
pub const HERO_PREFERENCE: &[&str] = &["library_hero.jpg", "library_header.jpg", "header.jpg"];

/// Finds wide banner art for a game in the same artwork cache its cover came from.
pub fn hero_for(cover: &Path, appid: u32) -> Option<PathBuf> {
    let base = cover.ancestors().find(|a| a.file_name().is_some_and(|n| n == "librarycache"))?;
    for want in HERO_PREFERENCE {
        let old = base.join(format!("{appid}_{want}"));
        if old.is_file() {
            return Some(old);
        }
    }
    let mut files = Vec::new();
    collect_files(&base.join(appid.to_string()), 2, &mut files);
    for want in HERO_PREFERENCE {
        if let Some(f) = files.iter().find(|f| f.file_name().is_some_and(|n| n == *want)) {
            return Some(f.clone());
        }
    }
    None
}

/// Every game in the library that Steam keeps something about locally: installed games plus the
/// ones that are not installed (found in Steam's artwork cache and in each account's
/// `localconfig.vdf`). Proton, runtimes and redistributables are left out.
pub fn library_appids(roots: &[PathBuf], configs: &[PathBuf]) -> Vec<u32> {
    let mut ids: HashSet<u32> = HashSet::new();
    let mut tools: HashSet<u32> = HashSet::new();
    for root in roots {
        for lib in library_dirs(root) {
            let Ok(rd) = fs::read_dir(&lib) else { continue };
            for entry in rd.flatten() {
                let fname = entry.file_name().to_string_lossy().to_string();
                if !(fname.starts_with("appmanifest_") && fname.ends_with(".acf")) {
                    continue;
                }
                let Ok(text) = fs::read_to_string(entry.path()) else { continue };
                let Some(m) = parse_manifest(&text) else { continue };
                if is_tool(m.appid, &m.name) {
                    tools.insert(m.appid);
                } else {
                    ids.insert(m.appid);
                }
            }
        }
        if let Ok(rd) = fs::read_dir(root.join("appcache/librarycache")) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                let digits: String = name.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(id) = digits.parse::<u32>() {
                    ids.insert(id);
                }
            }
        }
    }
    for f in configs {
        if let Ok(text) = fs::read_to_string(f) {
            if let Ok(list) = crate::steamopts::app_ids(&text) {
                ids.extend(list);
            }
        }
    }
    ids.retain(|id| *id != 0 && !tools.contains(id) && !is_tool(*id, ""));
    let mut v: Vec<u32> = ids.into_iter().collect();
    v.sort_unstable();
    v
}

pub fn scan_roots(roots: &[PathBuf]) -> Vec<SteamGame> {
    let mut games = Vec::new();
    let mut seen = HashSet::new();
    for root in roots {
        for lib in library_dirs(root) {
            let Ok(rd) = fs::read_dir(&lib) else { continue };
            for entry in rd.flatten() {
                let fname = entry.file_name().to_string_lossy().to_string();
                if !(fname.starts_with("appmanifest_") && fname.ends_with(".acf")) {
                    continue;
                }
                let Ok(text) = fs::read_to_string(entry.path()) else { continue };
                let Some(m) = parse_manifest(&text) else { continue };
                if !is_installed(m.state_flags) || is_tool(m.appid, &m.name) || !seen.insert(m.appid) {
                    continue;
                }
                games.push(SteamGame {
                    appid: m.appid,
                    install_dir: lib.join("common").join(&m.installdir),
                    size_on_disk: m.size_on_disk,
                    last_played: m.last_played,
                    cover: cover_for(root, m.appid),
                    installed: true,
                    name: m.name,
                });
            }
        }
    }
    games.sort_by_key(|g| g.name.to_lowercase());
    games
}

// ---------------------------------------------------------------------------------------------
// Games that are not installed. Steam keeps names for them in `appcache/appinfo.vdf` (binary
// KeyValues, written by the Steam client for every app it has looked at). Read-only, no network.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct AppInfo {
    pub name: String,
    pub kind: String,
}

enum Bv {
    Str(String),
    Map(Vec<(String, Bv)>),
    Other,
}

struct Rd<'a> {
    b: &'a [u8],
    i: usize,
    table: Option<&'a [String]>,
}

impl<'a> Rd<'a> {
    fn u8(&mut self) -> Option<u8> {
        let v = *self.b.get(self.i)?;
        self.i += 1;
        Some(v)
    }
    fn u32(&mut self) -> Option<u32> {
        let s = self.b.get(self.i..self.i + 4)?;
        self.i += 4;
        Some(u32::from_le_bytes(s.try_into().ok()?))
    }
    fn cstr(&mut self) -> Option<String> {
        let rest = self.b.get(self.i..)?;
        let n = rest.iter().position(|c| *c == 0)?;
        self.i += n + 1;
        Some(String::from_utf8_lossy(&rest[..n]).into_owned())
    }
    fn key(&mut self) -> Option<String> {
        match self.table {
            Some(t) => {
                let idx = self.u32()? as usize;
                t.get(idx).cloned()
            }
            None => self.cstr(),
        }
    }
    /// Reads entries up to the matching end marker.
    fn map(&mut self, depth: u32) -> Option<Vec<(String, Bv)>> {
        if depth > 12 {
            return None;
        }
        let mut out = Vec::new();
        loop {
            let t = self.u8()?;
            if t == 8 {
                return Some(out);
            }
            let k = self.key()?;
            let v = match t {
                0 => Bv::Map(self.map(depth + 1)?),
                1 => Bv::Str(self.cstr()?),
                2 | 3 | 4 | 6 => {
                    self.i += 4;
                    Bv::Other
                }
                7 | 10 => {
                    self.i += 8;
                    Bv::Other
                }
                5 => {
                    // wide string: UTF-16 until a 16-bit zero
                    while self.b.get(self.i..self.i + 2)? != [0, 0] {
                        self.i += 2;
                    }
                    self.i += 2;
                    Bv::Other
                }
                _ => return None,
            };
            out.push((k, v));
        }
    }
}

fn bget<'a>(m: &'a [(String, Bv)], key: &str) -> Option<&'a Bv> {
    m.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
}

/// Names and types of the wanted apps from the bytes of an `appinfo.vdf` (formats 39, 40 and 41).
pub fn parse_appinfo(data: &[u8], wanted: &HashSet<u32>) -> std::collections::HashMap<u32, AppInfo> {
    let mut out = std::collections::HashMap::new();
    if data.len() < 16 {
        return out;
    }
    let magic = u32::from_le_bytes(data[0..4].try_into().unwrap());
    let version = magic & 0xff;
    if magic >> 8 != 0x075644 || !(39..=41).contains(&version) {
        return out;
    }
    let mut start = 8usize;
    let mut table: Option<Vec<String>> = None;
    if version >= 41 {
        let off = i64::from_le_bytes(data[8..16].try_into().unwrap());
        start = 16;
        if off > 0 && (off as usize) + 4 <= data.len() {
            let mut r = Rd { b: data, i: off as usize, table: None };
            let n = r.u32().unwrap_or(0) as usize;
            let mut t = Vec::with_capacity(n.min(1 << 20));
            for _ in 0..n {
                match r.cstr() {
                    Some(s) => t.push(s),
                    None => break,
                }
            }
            table = Some(t);
        } else {
            return out;
        }
    }
    let fixed = if version >= 40 { 60 } else { 40 };
    let mut pos = start;
    while pos + 8 <= data.len() {
        let appid = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap());
        if appid == 0 {
            break;
        }
        let size = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = pos + 8;
        let end = body.saturating_add(size);
        if end > data.len() || size < fixed {
            break;
        }
        pos = end;
        if !wanted.contains(&appid) {
            continue;
        }
        let mut r = Rd { b: &data[..end], i: body + fixed, table: table.as_deref() };
        let Some(root) = r.map(0) else { continue };
        // The tree is "appinfo" { "common" { "name" ... "type" ... } } (some builds skip the wrapper).
        let common = match bget(&root, "appinfo") {
            Some(Bv::Map(m)) => bget(m, "common"),
            _ => bget(&root, "common"),
        };
        if let Some(Bv::Map(c)) = common {
            if let Some(Bv::Str(name)) = bget(c, "name") {
                let kind = match bget(c, "type") {
                    Some(Bv::Str(t)) => t.to_lowercase(),
                    _ => String::new(),
                };
                if !name.trim().is_empty() {
                    out.insert(appid, AppInfo { name: name.trim().to_string(), kind });
                }
            }
        }
    }
    out
}

/// Reads one file of the newer cache (format 42): Steam splits `appinfo.vdf` into
/// `appcache/appinfo/appinfo_00.vdf` ... `appinfo_ff.vdf`. A header of 11 `u32`, then the index, the
/// string table and the data.
pub fn parse_appinfo_shard(data: &[u8], wanted: &HashSet<u32>) -> std::collections::HashMap<u32, AppInfo> {
    let mut out = std::collections::HashMap::new();
    let u32_at = |i: usize| data.get(i..i.checked_add(4)?).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if u32_at(0) != Some(0x0756_442A) {
        return out;
    }
    let (Some(apps), Some(index_size), Some(strings), Some(table_size)) = (u32_at(16), u32_at(20), u32_at(24), u32_at(28)) else {
        return out;
    };
    let table_at = 44usize.saturating_add(index_size as usize);
    let data_at = table_at.saturating_add(table_size as usize);
    if data_at > data.len() {
        return out;
    }
    let mut r = Rd { b: &data[..data_at], i: table_at, table: None };
    let mut table = Vec::new();
    for _ in 0..strings {
        match r.cstr() {
            Some(s) => table.push(s),
            None => break,
        }
    }
    let mut pos = 44usize;
    for _ in 0..apps {
        // app id, data offset, data size, size of the rest of this index entry
        let (Some(appid), Some(off), Some(size), Some(rest)) = (u32_at(pos), u32_at(pos + 4), u32_at(pos + 8), u32_at(pos + 12)) else { break };
        pos = pos.saturating_add(16).saturating_add(rest as usize);
        if pos > table_at {
            break;
        }
        if !wanted.contains(&appid) {
            continue;
        }
        let start = data_at.saturating_add(off as usize);
        let end = start.saturating_add(size as usize);
        if end > data.len() || size <= 20 {
            continue;
        }
        // 20 bytes of checksum, then the same binary tree as in the single file.
        let mut r = Rd { b: &data[..end], i: start + 20, table: Some(&table) };
        let Some(root) = r.map(0) else { continue };
        if let Some(info) = app_info(&root) {
            out.insert(appid, info);
        }
    }
    out
}

fn app_info(root: &[(String, Bv)]) -> Option<AppInfo> {
    // The tree is "appinfo" { "common" { "name" ... "type" ... } } (some builds skip the wrapper).
    let common = match bget(root, "appinfo") {
        Some(Bv::Map(m)) => bget(m, "common"),
        _ => bget(root, "common"),
    };
    let Some(Bv::Map(c)) = common else { return None };
    let Some(Bv::Str(name)) = bget(c, "name") else { return None };
    let kind = match bget(c, "type") {
        Some(Bv::Str(t)) => t.to_lowercase(),
        _ => String::new(),
    };
    (!name.trim().is_empty()).then(|| AppInfo { name: name.trim().to_string(), kind })
}

/// Names and types from whatever cache this Steam keeps: the single file, the shard files, or both.
/// The shard files are the newer ones, so they win.
fn read_appinfo(root: &Path, wanted: &HashSet<u32>) -> std::collections::HashMap<u32, AppInfo> {
    let mut info = fs::read(root.join("appcache/appinfo.vdf")).map(|d| parse_appinfo(&d, wanted)).unwrap_or_default();
    for n in 0..256u32 {
        if let Ok(d) = fs::read(root.join(format!("appcache/appinfo/appinfo_{n:02x}.vdf"))) {
            info.extend(parse_appinfo_shard(&d, wanted));
        }
    }
    info
}

/// Steam games the account has but that are not installed, named from Steam's own cache.
/// Ids without a name or whose type is not a game (DLC, tools, soundtracks, videos) are left out.
pub fn uninstalled_games(roots: &[PathBuf], configs: &[PathBuf], installed: &HashSet<u32>) -> Vec<SteamGame> {
    let ids: HashSet<u32> = library_appids(roots, configs).into_iter().filter(|i| !installed.contains(i)).collect();
    if ids.is_empty() {
        return Vec::new();
    }
    let mut games = Vec::new();
    let mut seen = HashSet::new();
    for root in roots {
        let info = read_appinfo(root, &ids);
        let mut keys: Vec<_> = info.keys().copied().collect();
        keys.sort_unstable();
        for id in keys {
            let a = &info[&id];
            if a.kind != "game" || is_tool(id, &a.name) || !seen.insert(id) {
                continue;
            }
            games.push(SteamGame {
                appid: id,
                name: a.name.clone(),
                install_dir: PathBuf::new(),
                size_on_disk: 0,
                last_played: 0,
                cover: cover_for(root, id),
                installed: false,
            });
        }
    }
    games
}

/// `with_uninstalled`: also list the games the account has but that are not on disk (Settings → Library).
pub fn scan(with_uninstalled: bool) -> Vec<SteamGame> {
    let roots = steam_roots();
    let mut games = scan_roots(&roots);
    if with_uninstalled {
        let have: HashSet<u32> = games.iter().map(|g| g.appid).collect();
        let configs = crate::steamopts::config_files(&roots);
        games.extend(uninstalled_games(&roots, &configs, &have));
    }
    games.sort_by_key(|g| g.name.to_lowercase());
    games
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_sharded_appinfo_of_newer_steam() {
        // key names: 0 appinfo, 1 common, 2 name, 3 type
        let table = b"appinfo\0common\0name\0type\0";
        let mut tree = vec![0u8; 20]; // checksum
        tree.extend([0, 0, 0, 0, 0, 0, 1, 0, 0, 0]);
        tree.extend([1, 2, 0, 0, 0]);
        tree.extend(b"Hades\0");
        tree.extend([1, 3, 0, 0, 0]);
        tree.extend(b"Game\0");
        tree.extend([8, 8, 8]);
        let mut index = Vec::new();
        for v in [1145360u32, 0, tree.len() as u32, 3] {
            index.extend(v.to_le_bytes());
        }
        index.extend([9, 9, 9]); // rest of the entry, skipped by its size
        let mut file = Vec::new();
        for v in [0x0756_442Au32, 1, 0, 256, 1, index.len() as u32, 4, table.len() as u32, tree.len() as u32, 0, 0] {
            file.extend(v.to_le_bytes());
        }
        file.extend(index);
        file.extend(table);
        file.extend(tree);
        let got = parse_appinfo_shard(&file, &HashSet::from([1145360]));
        assert_eq!(got[&1145360].name, "Hades");
        assert_eq!(got[&1145360].kind, "game");
        assert!(parse_appinfo_shard(&file[..60], &HashSet::from([1145360])).is_empty());
    }

    const ACF: &str = r#""AppState"
{
	"appid"		"1145360"
	"Universe"		"1"
	"name"		"Hades"
	"StateFlags"		"4"
	"installdir"		"Hades"
	"LastPlayed"		"1700000000"
	"SizeOnDisk"		"9876543210"
}"#;

    fn write(p: &Path, text: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn manifest(appid: u32, name: &str, flags: u32) -> String {
        format!(
            "\"AppState\"\n{{\n\"appid\" \"{appid}\"\n\"name\" \"{name}\"\n\"StateFlags\" \"{flags}\"\n\"installdir\" \"{name}\"\n}}\n"
        )
    }

    #[test]
    fn parses_manifest() {
        let m = parse_manifest(ACF).unwrap();
        assert_eq!(m.appid, 1145360);
        assert_eq!(m.name, "Hades");
        assert_eq!(m.state_flags, 4);
        assert_eq!(m.size_on_disk, 9876543210);
        assert_eq!(m.last_played, 1700000000);
        assert!(parse_manifest("\"Other\" { }").is_none());
        assert!(parse_manifest("garbage {{").is_none());
    }

    #[test]
    fn filters_tools_and_install_state() {
        assert!(is_tool(0, "Proton 9.0 (Beta)"));
        assert!(is_tool(0, "Proton Experimental"));
        assert!(is_tool(0, "Steam Linux Runtime 3.0 (sniper)"));
        assert!(is_tool(228980, "Steamworks Common Redistributables"));
        assert!(!is_tool(1, "Protonwar"));
        assert!(is_installed(4) && is_installed(6) && !is_installed(1026));
    }

    #[test]
    fn scans_multiple_libraries_and_dedupes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Steam");
        let extra = tmp.path().join("games_disk");
        write(&root.join("steamapps/appmanifest_1145360.acf"), ACF);
        write(&root.join("steamapps/appmanifest_228980.acf"), &manifest(228980, "Steamworks Common Redistributables", 4));
        write(&root.join("steamapps/appmanifest_5.acf"), &manifest(5, "Half Installed", 1026));
        write(&extra.join("steamapps/appmanifest_620.acf"), &manifest(620, "Portal 2", 4));
        write(&extra.join("steamapps/appmanifest_1145360.acf"), ACF); // duplicate appid
        write(
            &root.join("steamapps/libraryfolders.vdf"),
            &format!(
                "\"libraryfolders\"\n{{\n\"0\" {{ \"path\" \"{}\" }}\n\"1\" {{ \"path\" \"{}\" \"label\" \"\" }}\n}}\n",
                root.display(),
                extra.display()
            ),
        );
        // artwork: new layout (hashed subfolder)
        write(&root.join("appcache/librarycache/620/abc123/library_600x900.jpg"), "x");
        write(&root.join("appcache/librarycache/620/header.jpg"), "x");
        // artwork: old layout
        write(&root.join("appcache/librarycache/1145360_library_600x900.jpg"), "x");

        let games = scan_roots(&[root.clone()]);
        let names: Vec<_> = games.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Hades", "Portal 2"]);
        let portal = &games[1];
        assert_eq!(portal.install_dir, extra.join("steamapps/common/Portal 2"));
        assert!(portal.cover.as_ref().unwrap().ends_with("abc123/library_600x900.jpg"));
        assert!(games[0].cover.as_ref().unwrap().ends_with("1145360_library_600x900.jpg"));
    }

    #[test]
    fn supports_old_libraryfolders_format_and_missing_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Steam");
        let extra = tmp.path().join("old");
        fs::create_dir_all(extra.join("steamapps")).unwrap();
        write(
            &root.join("steamapps/libraryfolders.vdf"),
            &format!(
                "\"LibraryFolders\"\n{{\n\"TimeNextStatsReport\" \"123\"\n\"1\" \"{}\"\n\"2\" \"/does/not/exist\"\n}}\n",
                extra.display()
            ),
        );
        let libs = library_dirs(&root);
        assert_eq!(libs, vec![root.join("steamapps"), extra.join("steamapps")]);
    }

    #[test]
    fn no_cover_when_cache_missing() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(cover_for(tmp.path(), 42).is_none());
    }

    fn appinfo_entry(appid: u32, name: &str, kind: &str) -> Vec<u8> {
        let mut body = vec![0u8; 60];
        body.push(0);
        body.extend(b"appinfo\0");
        body.push(0);
        body.extend(b"common\0");
        body.push(1);
        body.extend(b"name\0");
        body.extend(name.as_bytes());
        body.push(0);
        body.push(1);
        body.extend(b"type\0");
        body.extend(kind.as_bytes());
        body.push(0);
        body.push(2);
        body.extend(b"steam_deck_compatibility\0");
        body.extend(&3u32.to_le_bytes());
        body.extend([8, 8, 8]);
        let mut e = appid.to_le_bytes().to_vec();
        e.extend((body.len() as u32).to_le_bytes());
        e.extend(body);
        e
    }

    #[test]
    fn reads_names_from_appinfo_v40() {
        let mut f = 0x07564428u32.to_le_bytes().to_vec();
        f.extend(1u32.to_le_bytes());
        f.extend(appinfo_entry(620, "Portal 2", "Game"));
        f.extend(appinfo_entry(1, "Some Soundtrack", "Music"));
        f.extend(appinfo_entry(2, "Unwanted", "Game"));
        f.extend(0u32.to_le_bytes());
        let want: HashSet<u32> = [620, 1].into_iter().collect();
        let m = parse_appinfo(&f, &want);
        assert_eq!(m.len(), 2);
        assert_eq!(m[&620], AppInfo { name: "Portal 2".into(), kind: "game".into() });
        assert_eq!(m[&1].kind, "music");
        assert!(parse_appinfo(b"nonsense nonsense", &want).is_empty());
    }

    #[test]
    fn uninstalled_games_come_from_cache_and_appinfo() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Steam");
        write(&root.join("steamapps/appmanifest_1145360.acf"), ACF);
        write(&root.join("appcache/librarycache/620/header.jpg"), "x");
        write(&root.join("appcache/librarycache/1145360/header.jpg"), "x");
        write(&root.join("appcache/librarycache/77/header.jpg"), "x");
        let mut f = 0x07564428u32.to_le_bytes().to_vec();
        f.extend(1u32.to_le_bytes());
        f.extend(appinfo_entry(620, "Portal 2", "Game"));
        f.extend(appinfo_entry(77, "Some DLC", "DLC"));
        f.extend(0u32.to_le_bytes());
        fs::create_dir_all(root.join("appcache")).unwrap();
        fs::write(root.join("appcache/appinfo.vdf"), f).unwrap();
        let installed: HashSet<u32> = [1145360].into_iter().collect();
        let g = uninstalled_games(&[root], &[], &installed);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].name, "Portal 2");
        assert!(!g[0].installed && g[0].cover.is_some());
    }
}
