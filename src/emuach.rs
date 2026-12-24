//! Trophies / achievements of emulators (RPCS3, shadPS4, Vita3K), read from their own files, plus the
//! emulator-log trigger for RetroAchievements. Formats follow the Playnite Achievements extension.
//!
//! An emulated game is described by a "spec" that travels as the achievement search's extra folder:
//! `files` turns it into the trophy files, `read` turns those into the list and the unlocks.

use crate::achievements::Def;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// (id, name, platform names, data folders below the home folder)
pub const EMULATORS: [(&str, &str, &[&str], &[&str]); 3] = [
    ("rpcs3", "RPCS3", &["Sony PlayStation 3"], &[".config/rpcs3", ".var/app/net.rpcs3.RPCS3/config/rpcs3"]),
    ("shadps4", "shadPS4", &["Sony PlayStation 4"], &[".local/share/shadPS4", ".var/app/net.shadps4.shadPS4/data/shadPS4"]),
    ("vita3k", "Vita3K", &["Sony PlayStation Vita", "PlayStation Vita"], &[".local/share/Vita3K/Vita3K", ".local/share/Vita3K"]),
];

/// Emulators whose log tells about a RetroAchievements unlock: (id, name, log files below the home folder).
pub const LOGS: [(&str, &str, &[&str]); 5] = [
    ("retroarch", "RetroArch", &[".config/retroarch/logs/retroarch.log", ".var/app/org.libretro.RetroArch/config/retroarch/logs/retroarch.log"]),
    ("dolphin", "Dolphin", &[".local/share/dolphin-emu/Logs/dolphin.log", ".var/app/org.DolphinEmu.dolphin-emu/data/dolphin-emu/Logs/dolphin.log"]),
    ("pcsx2", "PCSX2", &[".config/PCSX2/logs/emulog.txt", ".var/app/net.pcsx2.PCSX2/config/PCSX2/logs/emulog.txt"]),
    ("duckstation", "DuckStation", &[".local/share/duckstation/RACache/RALog.txt", ".var/app/org.duckstation.DuckStation/config/duckstation/RACache/RALog.txt"]),
    ("ppsspp", "PPSSPP", &[".config/ppsspp/PSP/SYSTEM/DUMP/log.txt", ".var/app/org.ppsspp.PPSSPP/config/ppsspp/PSP/SYSTEM/DUMP/log.txt"]),
];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Cfg {
    #[serde(default)]
    pub off: bool,
    /// Data folder picked by hand (empty = the usual places).
    #[serde(default)]
    pub path: String,
}

#[derive(Clone, Default)]
pub struct Config {
    pub emu: BTreeMap<String, Cfg>,
    pub logs: BTreeMap<String, String>,
    pub no_hash: bool,
    pub no_name: bool,
}

static CONFIG: Mutex<Option<Config>> = Mutex::new(None);

pub fn set_config(c: Config) {
    if let Ok(mut m) = CONFIG.lock() {
        *m = Some(c);
    }
}

pub fn config() -> Config {
    CONFIG.lock().ok().and_then(|m| m.clone()).unwrap_or_default()
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_default()
}

/// The data folders to look in for one emulator: the picked one, else the usual ones that exist.
pub fn roots(id: &str) -> Vec<PathBuf> {
    let picked = config().emu.get(id).map(|c| c.path.trim().to_string()).unwrap_or_default();
    if !picked.is_empty() {
        let p = crate::library::expand_tilde(&picked);
        // a program picked instead of a folder: its folder (portable builds keep their data beside it)
        let p = if p.is_file() { p.parent().map(Path::to_path_buf).unwrap_or(p) } else { p };
        return vec![p.join("user"), p.join("portable"), p];
    }
    EMULATORS.iter().filter(|e| e.0 == id).flat_map(|e| e.3.iter().map(|d| home().join(d))).filter(|p| p.is_dir()).collect()
}

/// The spec of an emulated game, `None` for other games and for emulators switched off.
pub fn spec(platform: &str, command: &str, args: &str, title: &str, save: &str) -> Option<String> {
    let line = format!("{command} {args}").to_ascii_lowercase();
    let id = EMULATORS.iter().find(|e| e.2.contains(&platform)).or_else(|| EMULATORS.iter().find(|e| line.contains(e.0)))?.0;
    if config().emu.get(id).is_some_and(|c| c.off) {
        return None;
    }
    let game = crate::retroach::rom_of_args(args).map(|p| p.display().to_string()).unwrap_or_else(|| command.to_string());
    let clean = |s: &str| s.replace(['\t', '\n'], " ");
    Some(format!("emu:{id}\t{}\t{}\t{}\t{}", clean(&game), clean(title), clean(save), clean(args)))
}

fn subdirs(p: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(p).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default();
    v.sort();
    v
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// One trophy set: its id (NPWR.. / title id), title and files (definitions first, then progress).
pub struct Set {
    pub id: String,
    pub title: String,
    pub files: Vec<PathBuf>,
}

fn xml_title(p: &Path) -> String {
    std::fs::read_to_string(p).ok().and_then(|t| tag(&t, "title-name")).unwrap_or_default()
}

pub fn sets(id: &str, root: &Path) -> Vec<Set> {
    let mut out = Vec::new();
    let mut add = |id: String, conf: PathBuf, progress: Option<PathBuf>| {
        if conf.is_file() {
            let title = xml_title(&conf);
            out.push(Set { id, title, files: [Some(conf), progress.filter(|p| p.is_file())].into_iter().flatten().collect() });
        }
    };
    match id {
        "rpcs3" => {
            for user in subdirs(&root.join("dev_hdd0/home")) {
                for d in subdirs(&user.join("trophy")) {
                    add(name_of(&d), d.join("TROPCONF.SFM"), Some(d.join("TROPUSR.DAT")));
                }
            }
        }
        "vita3k" => {
            for user in subdirs(&root.join("ux0/user")) {
                for d in subdirs(&user.join("trophy/conf")) {
                    add(name_of(&d), d.join("TROPCONF.SFM"), Some(user.join("trophy/data").join(name_of(&d)).join("TROPUSR.DAT")));
                }
            }
        }
        "shadps4" => {
            let users = subdirs(&root.join("home"));
            for d in subdirs(&root.join("trophy")) {
                let progress = users.iter().map(|u| u.join("trophy").join(format!("{}.xml", name_of(&d)))).find(|p| p.is_file());
                add(name_of(&d), d.join("Xml/TROP.XML"), progress);
            }
            for d in subdirs(&root.join("game_data")).into_iter().chain(subdirs(&root.join("user/game_data"))) {
                add(name_of(&d), d.join("trophyfiles/trophy00/Xml/TROP.XML"), None);
            }
        }
        _ => {}
    }
    out
}

/// Trophy set ids the game's own files name (folder names, or `npbind.dat`).
fn game_ids(game: &Path, args: &str, roots: &[PathBuf]) -> Vec<String> {
    let Ok(re) = Regex::new(r"NPWR\d{5}_\d{2}") else { return Vec::new() };
    let mut dirs: Vec<PathBuf> = game.ancestors().skip(1).take(3).map(Path::to_path_buf).collect();
    // an installed Vita game is started by its title id, not by a path
    for w in args.split_whitespace().filter(|w| w.len() == 9 && w.starts_with("PCS")) {
        dirs.extend(roots.iter().map(|r| r.join("ux0/app").join(w)));
    }
    let mut ids = Vec::new();
    for d in dirs {
        for sub in ["TROPDIR", "PS3_GAME/TROPDIR", "sce_sys/trophy"] {
            ids.extend(subdirs(&d.join(sub)).iter().map(|p| name_of(p)).filter(|n| re.is_match(n)));
        }
        if let Ok(b) = std::fs::read(d.join("sce_sys/npbind.dat")) {
            ids.extend(re.find_iter(&String::from_utf8_lossy(&b)).map(|m| m.as_str().to_string()));
        }
        if !ids.is_empty() {
            break;
        }
    }
    ids
}

/// The trophy files of the game a spec describes. Found by the id in the game's files, else by the title.
pub fn files(spec: &str) -> Vec<PathBuf> {
    let mut f = spec.strip_prefix("emu:").unwrap_or(spec).split('\t');
    let mut next = || f.next().unwrap_or_default();
    let (id, game, title, save, args) = (next(), next(), next(), next(), next());
    if !save.trim().is_empty() {
        // a folder (or file) picked in Manage Achievements is the trophy set itself
        let p = crate::library::expand_tilde(save.trim());
        if p.is_file() {
            return vec![p];
        }
        let conf = ["TROPCONF.SFM", "Xml/TROP.XML"].iter().map(|n| p.join(n)).find(|c| c.is_file());
        return conf.map(|c| [Some(c), Some(p.join("TROPUSR.DAT")).filter(|x| x.is_file())].into_iter().flatten().collect()).unwrap_or_default();
    }
    let roots = roots(id);
    let mut all: Vec<Set> = roots.iter().flat_map(|r| sets(id, r)).collect();
    let ids = game_ids(Path::new(game), args, &roots);
    let want = crate::retroach::norm_title(title);
    let at = all.iter().position(|s| ids.contains(&s.id)).or_else(|| all.iter().position(|s| !want.is_empty() && crate::retroach::norm_title(&s.title) == want));
    at.map(|i| all.swap_remove(i).files).unwrap_or_default()
}

// ---- reading ----

#[derive(Debug, Clone, Default)]
pub struct Trophy {
    pub def: Def,
    /// Unix seconds of the unlock (0 = unlocked, time unknown).
    pub unlocked: Option<u64>,
}

fn unescape(s: &str) -> String {
    crate::achievements::html_decode(s.trim())
}

fn tag(text: &str, name: &str) -> Option<String> {
    let re = Regex::new(&format!(r"(?s)<{name}[^>]*>(.*?)</{name}>")).ok()?;
    re.captures(text).map(|c| unescape(&c[1]))
}

fn attr(attrs: &str, name: &str) -> Option<String> {
    let re = Regex::new(&format!(r#"\b{name}="([^"]*)""#)).ok()?;
    re.captures(attrs).map(|c| c[1].to_string())
}

/// `<trophy>` elements of a TROPCONF / TROP.XML: (attributes, inner text).
fn trophy_elements(xml: &str) -> Vec<(String, String)> {
    let Ok(re) = Regex::new(r"(?s)<trophy\b([^>]*?)(?:/>|>(.*?)</trophy>)") else { return Vec::new() };
    re.captures_iter(xml).map(|c| (c[1].to_string(), c.get(2).map(|m| m.as_str().to_string()).unwrap_or_default())).collect()
}

fn number(id: &str) -> String {
    id.trim().parse::<u32>().map(|n| n.to_string()).unwrap_or_else(|_| id.trim().to_string())
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(((be32(b, at)? as u64) << 32) | be32(b, at + 4)? as u64)
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    be32(b, at).map(u32::swap_bytes)
}

/// Seconds from year 1 to 1970.
const EPOCH_1: u64 = 62_135_596_800;

/// RPCS3's and Vita3K's TROPUSR.DAT (told apart by the magic): trophy number -> unlock time.
pub fn parse_tropusr(b: &[u8]) -> HashMap<u32, u64> {
    let mut out = HashMap::new();
    if le32(b, 0) == Some(0x12D5_819A) {
        // Vita3K: a bit per trophy at 0x04, the count at 0x28, unix times from 0x70
        for id in 0..le32(b, 0x28).unwrap_or(0).min(128) {
            let word = le32(b, 4 + (id as usize / 32) * 4).unwrap_or(0);
            if word & (1 << (id % 32)) != 0 {
                let at = 0x70 + id as usize * 8;
                let secs = le32(b, at).unwrap_or(0) as u64 | (le32(b, at + 4).unwrap_or(0) as u64) << 32;
                out.insert(id, secs);
            }
        }
    } else if be32(b, 0) == Some(0x818F_54AD) {
        // RPCS3: tables at 0x30; table type 6 holds one state per trophy
        for t in 0..be32(b, 8).unwrap_or(0).min(64) as usize {
            let at = 0x30 + t * 0x20;
            if be32(b, at) != Some(6) {
                continue;
            }
            let (size, count) = (be32(b, at + 4).unwrap_or(0) as usize + 0x10, be32(b, at + 12).unwrap_or(0).min(1024) as usize);
            let start = be64(b, at + 16).unwrap_or(0) as usize;
            for i in 0..count {
                let Some(e) = i.checked_mul(size).and_then(|x| x.checked_add(start)).filter(|e| *e < b.len()) else { break };
                if let (Some(id), Some(state)) = (be32(b, e + 16), be32(b, e + 20))
                    && state != 0
                {
                    let micros = be64(b, e + 40).unwrap_or(0);
                    out.insert(id, (micros / 1_000_000).saturating_sub(EPOCH_1));
                }
            }
        }
    }
    out
}

/// shadPS4's timestamp: unix seconds, or microseconds since 2008.
fn shad_time(s: &str) -> u64 {
    match s.trim().parse::<u64>() {
        Ok(0) | Err(_) => 0,
        Ok(n) if n <= 4_102_444_800 => n,
        Ok(n) => 1_199_145_600 + n / 1_000_000,
    }
}

fn xml_trophies(conf: &Path, progress: Option<&Path>) -> Vec<Trophy> {
    let Ok(xml) = std::fs::read_to_string(conf) else { return Vec::new() };
    let dir = conf.parent().unwrap_or(Path::new("."));
    // shadPS4's base file has no text: the English one beside it does
    let text = std::fs::read_to_string(dir.join("TROP_01.XML")).ok().map(|t| trophy_elements(&t)).unwrap_or_default();
    let text: HashMap<String, String> = text.into_iter().filter_map(|(a, inner)| Some((number(&attr(&a, "id")?), inner))).collect();
    let usr = progress.and_then(|p| std::fs::read(p).ok());
    let binary = usr.as_deref().filter(|b| b.first() != Some(&b'<')).map(parse_tropusr).unwrap_or_default();
    // shadPS4 keeps unlocks in a per-user copy of the XML (older versions in the file itself)
    let state_xml = usr.filter(|b| b.first() == Some(&b'<')).map(|b| String::from_utf8_lossy(&b).into_owned());
    let states: HashMap<String, u64> = trophy_elements(state_xml.as_deref().unwrap_or(&xml))
        .into_iter()
        .filter(|(a, _)| attr(a, "unlockstate").is_some_and(|v| v.eq_ignore_ascii_case("true")))
        .filter_map(|(a, _)| Some((number(&attr(&a, "id")?), shad_time(&attr(&a, "timestamp").unwrap_or_default()))))
        .collect();
    trophy_elements(&xml)
        .into_iter()
        .filter_map(|(a, inner)| {
            let raw = attr(&a, "id")?;
            let id = number(&raw);
            let body = text.get(&id).map(String::as_str).unwrap_or(&inner);
            let n: u32 = id.parse().unwrap_or(0);
            let file = format!("TROP{n:03}.PNG");
            let icon = [dir.join(&file), dir.join("../Icons").join(&file)].into_iter().find(|p| p.is_file()).map(|p| p.display().to_string()).unwrap_or_default();
            let def = Def { name: tag(body, "name").unwrap_or_else(|| format!("Trophy {id}")), desc: tag(body, "detail").unwrap_or_default(), hidden: attr(&a, "hidden").is_some_and(|v| v == "yes"), icon, percent: None, id: id.clone() };
            Some(Trophy { unlocked: binary.get(&n).copied().or_else(|| states.get(&id).copied()), def })
        })
        .collect()
}

/// Unlocks and list from emulator trophy files, `None` when the files are something else.
pub fn read(files: &[PathBuf]) -> Option<(BTreeMap<String, u64>, Vec<Def>)> {
    let first = files.first()?;
    let n = name_of(first).to_ascii_uppercase();
    let trophies = if n == "TROPCONF.SFM" || n == "TROP.XML" {
        xml_trophies(first, files.get(1).map(PathBuf::as_path))
    } else {
        return None;
    };
    let unlocked = trophies.iter().filter_map(|t| Some((t.def.id.to_ascii_uppercase(), t.unlocked?))).collect();
    Some((unlocked, trophies.into_iter().map(|t| t.def).collect()))
}

// ---- instant RetroAchievements unlocks from the emulator's log ----

/// The log of one emulator: the picked file, else the first usual one that exists.
pub fn log_path(id: &str) -> Option<PathBuf> {
    let picked = config().logs.get(id).map(|s| s.trim().to_string()).unwrap_or_default();
    if !picked.is_empty() {
        return Some(crate::library::expand_tilde(&picked));
    }
    LOGS.iter().filter(|l| l.0 == id).flat_map(|l| l.2.iter().map(|p| home().join(p))).find(|p| p.is_file())
}

/// Did the log gain an unlock line since `seen`? The first look only remembers where the log ends.
fn gained(path: &Path, seen: &mut HashMap<PathBuf, u64>) -> bool {
    use std::io::{Read, Seek};
    let Ok(len) = path.metadata().map(|m| m.len()) else { return false };
    let Some(at) = seen.insert(path.to_path_buf(), len) else { return false };
    let at = if len < at { 0 } else { at }; // a new log after a restart
    let at = at.max(len.saturating_sub(256 * 1024));
    let mut text = Vec::new();
    let ok = std::fs::File::open(path).and_then(|mut f| {
        f.seek(std::io::SeekFrom::Start(at))?;
        f.take(len - at).read_to_end(&mut text)
    });
    ok.is_ok() && String::from_utf8_lossy(&text).to_ascii_lowercase().contains("awarding achievement")
}

/// True when any emulator log reports a fresh unlock.
pub fn log_unlocked() -> bool {
    static SEEN: Mutex<Option<HashMap<PathBuf, u64>>> = Mutex::new(None);
    let Ok(mut s) = SEEN.lock() else { return false };
    let seen = s.get_or_insert_with(HashMap::new);
    LOGS.iter().filter_map(|l| log_path(l.0)).fold(false, |any, p| gained(&p, seen) | any)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpcs3_set_is_found_by_the_games_own_id_and_read() {
        let tmp = tempfile::tempdir().unwrap();
        let set = tmp.path().join("rpcs3/dev_hdd0/home/00000001/trophy/NPWR00001_00");
        std::fs::create_dir_all(&set).unwrap();
        std::fs::write(set.join("TROPCONF.SFM"), r#"<trophyconf><title-name>G</title-name><trophy id="000" hidden="no"><name>A &amp; B</name><detail>d</detail></trophy><trophy id="001" hidden="yes"><name>C</name><detail>e</detail></trophy></trophyconf>"#).unwrap();
        let mut usr = vec![0u8; 0x50 + 0x70];
        let mut put = |at: usize, v: &[u8]| usr[at..at + v.len()].copy_from_slice(v);
        put(0, &0x818F_54ADu32.to_be_bytes());
        put(8, &1u32.to_be_bytes());
        put(0x30, &6u32.to_be_bytes());
        put(0x34, &0x60u32.to_be_bytes());
        put(0x3C, &1u32.to_be_bytes());
        put(0x40, &0x50u64.to_be_bytes());
        put(0x50 + 20, &1u32.to_be_bytes());
        put(0x50 + 40, &((EPOCH_1 + 1000) * 1_000_000).to_be_bytes());
        std::fs::write(set.join("TROPUSR.DAT"), &usr).unwrap();
        let found = sets("rpcs3", &tmp.path().join("rpcs3"));
        assert_eq!((found.len(), found[0].id.as_str(), found[0].title.as_str()), (1, "NPWR00001_00", "G"));
        let (unlocked, defs) = read(&found[0].files).unwrap();
        assert_eq!((defs.len(), defs[0].name.as_str(), defs[1].hidden), (2, "A & B", true));
        assert_eq!(unlocked, BTreeMap::from([("0".to_string(), 1000)]));
        std::fs::create_dir_all(tmp.path().join("game/PS3_GAME/TROPDIR/NPWR00001_00")).unwrap();
        assert_eq!(game_ids(&tmp.path().join("game/x.iso"), "", &[]), ["NPWR00001_00"]);
    }

    #[test]
    fn vita_and_shad_unlocks() {
        let mut b = vec![0u8; 0x670];
        b[0..4].copy_from_slice(&0x12D5_819Au32.to_le_bytes());
        b[4] = 0b10;
        b[0x28] = 3;
        b[0x78] = 77;
        assert_eq!(parse_tropusr(&b), HashMap::from([(1, 77)]));
        assert_eq!(shad_time("1700000000"), 1_700_000_000);
        assert_eq!(shad_time("5000000000000000"), 1_199_145_600 + 5_000_000_000);
    }

    #[test]
    fn only_new_unlock_lines_count() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("l.log");
        std::fs::write(&log, "Awarding achievement 1\n").unwrap();
        let mut seen = HashMap::new();
        assert!(!gained(&log, &mut seen));
        assert!(!gained(&log, &mut seen));
        std::fs::write(&log, "Awarding achievement 1\nAwarding achievement 2\n").unwrap();
        assert!(gained(&log, &mut seen));
    }
}
