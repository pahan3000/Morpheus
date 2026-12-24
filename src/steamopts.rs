//! Puts the global launch options into Steam's own per-game "Launch Options", so Steam games
//! get them automatically. Steam keeps them in `userdata/<id>/config/localconfig.vdf` and
//! rewrites that file when it closes, so Morpheus only writes while Steam is not running and
//! catches up as soon as Steam is closed.
//!
//! It never overwrites options you set yourself: a game is only touched when its launch
//! options are empty or are exactly what Morpheus wrote last time (remembered in
//! `~/.config/morpheus/steam_applied.json`). The first change to a file saves a copy next to it
//! as `localconfig.vdf.morpheus-backup`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

// ---- editing localconfig.vdf in place (formatting and everything else stays as it was)

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Str,
    Open,
    Close,
}

struct Tok {
    kind: Kind,
    start: usize,
    end: usize,
    text: String,
}

fn scan(text: &str) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    let mut it = text.char_indices().peekable();
    while let Some(&(i, c)) = it.peek() {
        match c {
            c if c.is_whitespace() || c == '\u{feff}' => {
                it.next();
            }
            '/' if text[i..].starts_with("//") => {
                while let Some(&(_, n)) = it.peek() {
                    if n == '\n' {
                        break;
                    }
                    it.next();
                }
            }
            '{' | '}' => {
                it.next();
                out.push(Tok { kind: if c == '{' { Kind::Open } else { Kind::Close }, start: i, end: i + 1, text: String::new() });
            }
            '"' => {
                it.next();
                let mut s = String::new();
                let end = loop {
                    match it.next() {
                        None => return Err("unterminated string".into()),
                        Some((j, '"')) => break j + 1,
                        Some((_, '\\')) => match it.next() {
                            Some((_, 'n')) => s.push('\n'),
                            Some((_, 't')) => s.push('\t'),
                            Some((_, '\\')) => s.push('\\'),
                            Some((_, '"')) => s.push('"'),
                            Some((_, o)) => {
                                s.push('\\');
                                s.push(o);
                            }
                            None => return Err("unterminated string".into()),
                        },
                        Some((_, ch)) => s.push(ch),
                    }
                };
                out.push(Tok { kind: Kind::Str, start: i, end, text: s });
            }
            _ => {
                let mut end = i;
                let mut s = String::new();
                while let Some(&(j, n)) = it.peek() {
                    if n.is_whitespace() || n == '"' || n == '{' || n == '}' {
                        break;
                    }
                    s.push(n);
                    end = j + n.len_utf8();
                    it.next();
                }
                out.push(Tok { kind: Kind::Str, start: i, end, text: s });
            }
        }
    }
    Ok(out)
}

#[derive(Default)]
struct Found {
    /// Just after the `{` of `apps`.
    apps_open: Option<usize>,
    /// Just after the `{` of this game's block.
    block_open: Option<usize>,
    /// The value string (with its quotes) of this game's `LaunchOptions`.
    value: Option<(usize, usize, String)>,
}

fn locate(text: &str, appid: u32) -> Result<Found, String> {
    let toks = scan(text)?;
    let id = appid.to_string();
    let apps = ["userlocalconfigstore", "software", "valve", "steam", "apps"];
    let mut found = Found::default();
    let mut path: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    for t in &toks {
        match t.kind {
            Kind::Str => match pending.take() {
                Some(key) => {
                    if path.len() == 6 && path[..5].iter().zip(apps).all(|(a, b)| *a == b) && path[5] == id && key.eq_ignore_ascii_case("launchoptions") {
                        found.value = Some((t.start, t.end, t.text.clone()));
                    }
                }
                None => pending = Some(t.text.clone()),
            },
            Kind::Open => {
                path.push(pending.take().unwrap_or_default().to_lowercase());
                if path.len() == 5 && path.iter().zip(apps).all(|(a, b)| *a == b) {
                    found.apps_open = Some(t.end);
                }
                if path.len() == 6 && path[..5].iter().zip(apps).all(|(a, b)| *a == b) && path[5] == id {
                    found.block_open = Some(t.end);
                }
            }
            Kind::Close => {
                path.pop();
                pending = None;
            }
        }
    }
    Ok(found)
}

/// The game's current launch options (`None` when it has none).
pub fn get_launch_options(text: &str, appid: u32) -> Result<Option<String>, String> {
    Ok(locate(text, appid)?.value.map(|(_, _, v)| v))
}

fn vdf_quote(v: &str) -> String {
    format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\t', "\\t"))
}

/// Returns the text with this game's `LaunchOptions` set to `value`.
pub fn set_launch_options(text: &str, appid: u32, value: &str) -> Result<String, String> {
    let f = locate(text, appid)?;
    let q = vdf_quote(value);
    let mut out = text.to_string();
    if let Some((s, e, _)) = f.value {
        out.replace_range(s..e, &q);
    } else if let Some(at) = f.block_open {
        out.insert_str(at, &format!("\n\t\t\t\t\t\t\"LaunchOptions\"\t\t{q}"));
    } else if let Some(at) = f.apps_open {
        out.insert_str(at, &format!("\n\t\t\t\t\t\"{appid}\"\n\t\t\t\t\t{{\n\t\t\t\t\t\t\"LaunchOptions\"\t\t{q}\n\t\t\t\t\t}}"));
    } else {
        return Err("no apps section found".into());
    }
    Ok(out)
}

// ---- applying one launch line to many games at once (Settings → Advanced)

/// Every game block under `apps` with its `LaunchOptions` position, found in one pass.
fn locate_all(text: &str) -> Result<(Option<usize>, BTreeMap<u32, Found>), String> {
    let toks = scan(text)?;
    let apps = ["userlocalconfigstore", "software", "valve", "steam", "apps"];
    let mut apps_open = None;
    let mut map: BTreeMap<u32, Found> = BTreeMap::new();
    let mut path: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    for t in &toks {
        match t.kind {
            Kind::Str => match pending.take() {
                Some(key) => {
                    if path.len() == 6 && path[..5].iter().zip(apps).all(|(a, b)| *a == b) && key.eq_ignore_ascii_case("launchoptions") {
                        if let Ok(id) = path[5].parse::<u32>() {
                            map.entry(id).or_default().value = Some((t.start, t.end, t.text.clone()));
                        }
                    }
                }
                None => pending = Some(t.text.clone()),
            },
            Kind::Open => {
                path.push(pending.take().unwrap_or_default().to_lowercase());
                if path.len() == 5 && path.iter().zip(apps).all(|(a, b)| *a == b) {
                    apps_open = Some(t.end);
                }
                if path.len() == 6 && path[..5].iter().zip(apps).all(|(a, b)| *a == b) {
                    if let Ok(id) = path[5].parse::<u32>() {
                        map.entry(id).or_default().block_open = Some(t.end);
                    }
                }
            }
            Kind::Close => {
                path.pop();
                pending = None;
            }
        }
    }
    Ok((apps_open, map))
}

/// The ids of every game block in a `localconfig.vdf` (installed or not).
pub fn app_ids(text: &str) -> Result<Vec<u32>, String> {
    Ok(locate_all(text)?.1.keys().copied().collect())
}

enum Edit {
    Same,
    Skip,
    Set(String),
}

/// Pure text edit: decides per game from its current launch options. Returns the new text and
/// how many games were changed, already right, or skipped.
fn edit_text(orig: &str, appids: &[u32], decide: &dyn Fn(&str) -> Edit) -> Result<(String, usize, usize, usize), String> {
    let (apps_open, map) = locate_all(orig)?;
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut fresh = String::new();
    let (mut changed, mut already, mut skipped) = (0, 0, 0);
    for &id in appids {
        let f = map.get(&id);
        let existing = f.and_then(|f| f.value.as_ref()).map(|(_, _, v)| v.clone()).unwrap_or_default();
        match decide(&existing) {
            Edit::Same => already += 1,
            Edit::Skip => skipped += 1,
            Edit::Set(v) => {
                let q = vdf_quote(&v);
                if let Some((s, e, _)) = f.and_then(|f| f.value.as_ref()) {
                    edits.push((*s, *e, q));
                } else if let Some(at) = f.and_then(|f| f.block_open) {
                    edits.push((at, at, format!("\n\t\t\t\t\t\t\"LaunchOptions\"\t\t{q}")));
                } else {
                    fresh.push_str(&format!("\n\t\t\t\t\t\"{id}\"\n\t\t\t\t\t{{\n\t\t\t\t\t\t\"LaunchOptions\"\t\t{q}\n\t\t\t\t\t}}"));
                }
                changed += 1;
            }
        }
    }
    if !fresh.is_empty() {
        let at = apps_open.ok_or_else(|| "no apps section found".to_string())?;
        edits.push((at, at, fresh));
    }
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut text = orig.to_string();
    for (s, e, r) in edits {
        text.replace_range(s..e, &r);
    }
    Ok((text, changed, already, skipped))
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ApplyReport {
    pub changed: usize,
    pub already: usize,
    /// Games with launch options of their own that were left as they are.
    pub skipped: usize,
    pub errors: Vec<String>,
    pub files: usize,
}

fn write_with_backup(file: &Path, text: &str) -> std::io::Result<()> {
    let backup = file.with_file_name("localconfig.vdf.morpheus-backup");
    if !backup.exists() {
        std::fs::copy(file, &backup)?;
    }
    let tmp = file.with_file_name("localconfig.vdf.morpheus-tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, file)
}

fn edit_all(files: &[PathBuf], appids: &[u32], decide: &dyn Fn(&str) -> Edit) -> ApplyReport {
    let mut rep = ApplyReport { files: files.len(), ..Default::default() };
    for file in files {
        let orig = match std::fs::read_to_string(file) {
            Ok(t) => t,
            Err(e) => {
                rep.errors.push(format!("{}: {e}", file.display()));
                continue;
            }
        };
        match edit_text(&orig, appids, decide) {
            Ok((text, changed, already, skipped)) => {
                if text != orig {
                    if let Err(e) = write_with_backup(file, &text) {
                        rep.errors.push(format!("{}: {e}", file.display()));
                        continue;
                    }
                }
                rep.changed += changed;
                rep.already += already;
                rep.skipped += skipped;
            }
            Err(e) => rep.errors.push(format!("{}: {e}", file.display())),
        }
    }
    rep
}

/// Sets `line` as the launch options of every given game in every account's `localconfig.vdf`.
/// Games that already have other options are skipped unless `overwrite` is set. The first
/// change to a file keeps a copy next to it as `localconfig.vdf.morpheus-backup`.
pub fn apply_all(files: &[PathBuf], appids: &[u32], line: &str, overwrite: bool) -> ApplyReport {
    edit_all(files, appids, &|existing| {
        if existing == line {
            Edit::Same
        } else if existing.is_empty() || overwrite {
            Edit::Set(line.to_string())
        } else {
            Edit::Skip
        }
    })
}

/// Clears the launch options of every game whose options are exactly `line`.
pub fn remove_all(files: &[PathBuf], appids: &[u32], line: &str) -> ApplyReport {
    edit_all(files, appids, &|existing| {
        if existing.is_empty() {
            Edit::Same
        } else if existing == line {
            Edit::Set(String::new())
        } else {
            Edit::Skip
        }
    })
}

/// Read-back check: per file, how many of the given games have exactly `line` as launch options.
pub fn count_with(files: &[PathBuf], appids: &[u32], line: &str) -> Vec<(PathBuf, usize)> {
    files
        .iter()
        .map(|f| {
            let n = std::fs::read_to_string(f)
                .ok()
                .and_then(|t| locate_all(&t).ok())
                .map(|(_, map)| appids.iter().filter(|id| map.get(id).and_then(|x| x.value.as_ref()).is_some_and(|(_, _, v)| v == line)).count())
                .unwrap_or(0);
            (f.clone(), n)
        })
        .collect()
}

// ---- finding the files and Steam itself

/// `localconfig.vdf` of every Steam account under the given Steam folders.
pub fn config_files(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for root in roots {
        let Ok(dir) = std::fs::read_dir(root.join("userdata")) else { continue };
        for user in dir.flatten() {
            if user.file_name().to_string_lossy().parse::<u64>().map(|n| n == 0).unwrap_or(true) {
                continue; // not an account folder
            }
            let f = user.path().join("config/localconfig.vdf");
            if f.is_file() {
                files.push(f);
            }
        }
    }
    files.sort();
    files.dedup();
    files
}

/// True when a process called `steam` runs (the client; games are not named that).
pub fn steam_running_in(proc_dir: &Path) -> bool {
    let Ok(dir) = std::fs::read_dir(proc_dir) else { return false };
    dir.flatten().any(|e| {
        e.file_name().to_str().is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
            && std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim() == "steam")
    })
}

pub fn steam_running() -> bool {
    steam_running_in(Path::new("/proc"))
}

// ---- what Morpheus wrote last time

/// App id -> the line Morpheus put there.
pub type Applied = BTreeMap<String, String>;

pub fn applied_path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/steam_applied.json")
}

pub fn load_applied(path: &Path) -> Applied {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save_applied(path: &Path, applied: &Applied) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(applied)?)?;
    std::fs::rename(tmp, path)
}

// ---- syncing

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Report {
    /// Games whose options were changed (or would be, when nothing was written).
    pub changed: Vec<u32>,
    /// Games that already have the right options.
    pub in_sync: Vec<u32>,
    /// Games with launch options of their own that Morpheus did not touch.
    pub left_alone: Vec<u32>,
    pub errors: Vec<String>,
    pub files: usize,
}

impl Report {
    pub fn state_of(&self, appid: u32) -> Option<GameState> {
        if self.changed.contains(&appid) {
            Some(GameState::Pending)
        } else if self.left_alone.contains(&appid) {
            Some(GameState::LeftAlone)
        } else if self.in_sync.contains(&appid) {
            Some(GameState::InSync)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GameState {
    InSync,
    Pending,
    LeftAlone,
}

/// Brings the launch options of the given games in every `localconfig.vdf` to the
/// per-app desired string (empty = remove what Morpheus wrote). With `write` false
/// nothing is changed; the report then says what would change.
///
/// `desired` is a map of appid string → launch-options line. Games not present in
/// the map (and not previously written by Morpheus) are left alone.
///
/// When `force` is true, Morpheus overwrites launch options even if the user (or
/// GOverlay) set them in Steam. A backup is still taken on the first write.
pub fn sync(
    files: &[PathBuf],
    desired: &BTreeMap<String, String>,
    applied: &mut Applied,
    write: bool,
    force: bool,
) -> Report {
    let mut report = Report {
        files: files.len(),
        ..Default::default()
    };
    let mut new_applied = applied.clone();
    // All appids we care about: current desired + anything we previously wrote.
    let mut appids: Vec<u32> = desired
        .keys()
        .chain(applied.keys())
        .filter_map(|s| s.parse().ok())
        .collect();
    appids.sort_unstable();
    appids.dedup();

    for file in files {
        let orig = match std::fs::read_to_string(file) {
            Ok(t) => t,
            Err(e) => {
                report.errors.push(format!("{}: {e}", file.display()));
                continue;
            }
        };
        let mut text = orig.clone();
        let mut file_failed = false;
        for &appid in &appids {
            let id = appid.to_string();
            let want = desired.get(&id).map(|s| s.as_str()).unwrap_or("");
            let last = applied.get(&id);
            if want.is_empty() && last.is_none() {
                continue; // nothing wanted, nothing of ours there
            }
            let existing = match get_launch_options(&text, appid) {
                Ok(v) => v.unwrap_or_default(),
                Err(e) => {
                    report.errors.push(format!("{}: {e}", file.display()));
                    file_failed = true;
                    break;
                }
            };
            // Foreign options: skip unless force is on.
            if !force
                && !existing.is_empty()
                && Some(existing.as_str()) != last.map(|s| s.as_str())
                && existing != want
            {
                report.left_alone.push(appid);
                continue;
            }
            if existing == want {
                report.in_sync.push(appid);
                if want.is_empty() {
                    new_applied.remove(&id);
                } else {
                    new_applied.insert(id, want.to_string());
                }
                continue;
            }
            match set_launch_options(&text, appid, want) {
                Ok(t) => {
                    text = t;
                    report.changed.push(appid);
                    if want.is_empty() {
                        new_applied.remove(&id);
                    } else {
                        new_applied.insert(id, want.to_string());
                    }
                }
                Err(e) => {
                    report.errors.push(format!("{}: {e}", file.display()));
                    file_failed = true;
                    break;
                }
            }
        }
        if write && !file_failed && text != orig {
            let backup = file.with_file_name("localconfig.vdf.morpheus-backup");
            let result = (|| -> std::io::Result<()> {
                if !backup.exists() {
                    std::fs::copy(file, &backup)?;
                }
                let tmp = file.with_file_name("localconfig.vdf.morpheus-tmp");
                std::fs::write(&tmp, &text)?;
                std::fs::rename(tmp, file)
            })();
            if let Err(e) = result {
                report.errors.push(format!("{}: {e}", file.display()));
            }
        }
    }
    for list in [
        &mut report.changed,
        &mut report.in_sync,
        &mut report.left_alone,
    ] {
        list.sort_unstable();
        list.dedup();
    }
    report.in_sync.retain(|a| !report.changed.contains(a));
    report.left_alone.retain(|a| !report.changed.contains(a));
    if write && report.errors.is_empty() {
        *applied = new_applied;
    }
    report
}

#[cfg(test)]
mod tests {
    #[test]
    fn read_back_counts_what_is_on_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("localconfig.vdf");
        std::fs::write(&f, "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\n\t\t\t\t{\n\t\t\t\t\t\"10\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"old\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n").unwrap();
        let files = vec![f.clone()];
        let ids = [10u32, 20, 30];
        assert_eq!(count_with(&files, &ids, "%command% -steamless 2")[0].1, 0);
        let rep = apply_all(&files, &ids, "%command% -steamless 2", true);
        assert_eq!((rep.changed, rep.errors.len()), (3, 0));
        assert_eq!(count_with(&files, &ids, "%command% -steamless 2")[0].1, 3);
        // without "replace", the game that has its own options is left alone
        let rep = apply_all(&files, &ids, "other", false);
        assert_eq!((rep.changed, rep.skipped), (0, 3));
    }

    use super::*;

    const SAMPLE: &str = "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\n\t\t\t\t{\n\t\t\t\t\t\"620\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"1700000000\"\n\t\t\t\t\t}\n\t\t\t\t\t\"730\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"-novid\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n\t\"friends\"\n\t{\n\t\t\"620\"\n\t\t{\n\t\t\t\"LaunchOptions\"\t\t\"not me\"\n\t\t}\n\t}\n}\n";

    #[test]
    fn reads_only_the_right_block() {
        assert_eq!(get_launch_options(SAMPLE, 730).unwrap().as_deref(), Some("-novid"));
        assert_eq!(get_launch_options(SAMPLE, 620).unwrap(), None); // the "friends" 620 block is not it
        assert_eq!(get_launch_options(SAMPLE, 999).unwrap(), None);
    }

    #[test]
    fn replaces_inserts_and_creates() {
        let t = set_launch_options(SAMPLE, 730, "FOO=1 %command% -x").unwrap();
        assert_eq!(get_launch_options(&t, 730).unwrap().as_deref(), Some("FOO=1 %command% -x"));
        assert_eq!(t.replace("FOO=1 %command% -x", "-novid"), SAMPLE); // nothing else moved

        let t = set_launch_options(SAMPLE, 620, "A=1 %command%").unwrap();
        assert_eq!(get_launch_options(&t, 620).unwrap().as_deref(), Some("A=1 %command%"));
        assert!(t.contains("\"LastPlayed\"\t\t\"1700000000\"")); // kept
        assert!(t.contains("\"not me\"")); // friends block untouched

        let t = set_launch_options(SAMPLE, 440, "-w").unwrap();
        assert_eq!(get_launch_options(&t, 440).unwrap().as_deref(), Some("-w"));
        assert_eq!(get_launch_options(&t, 730).unwrap().as_deref(), Some("-novid"));
        assert!(set_launch_options("\"X\"\n{\n}\n", 1, "a").is_err());
    }

    #[test]
    fn escapes_quotes_and_backslashes_and_reads_them_back() {
        let v = r#"WINEDLLOVERRIDES="a=n;b=b" C:\games\x %command%"#;
        let t = set_launch_options(SAMPLE, 730, v).unwrap();
        assert_eq!(get_launch_options(&t, 730).unwrap().as_deref(), Some(v));
    }

    #[test]
    fn applies_one_line_to_many_games_in_one_pass() {
        let ids = [620, 730, 999];
        let (t, changed, already, skipped) = edit_text(SAMPLE, &ids, &|e| if e.is_empty() { Edit::Set("%command% -steamless 2".into()) } else { Edit::Skip }).unwrap();
        assert_eq!((changed, already, skipped), (2, 0, 1));
        assert_eq!(get_launch_options(&t, 620).unwrap().as_deref(), Some("%command% -steamless 2"));
        assert_eq!(get_launch_options(&t, 999).unwrap().as_deref(), Some("%command% -steamless 2"));
        assert_eq!(get_launch_options(&t, 730).unwrap().as_deref(), Some("-novid"));
        assert!(t.contains("\"not me\"")); // friends block untouched
        let (t2, ch2, al2, _) = edit_text(&t, &ids, &|e| if e == "%command% -steamless 2" { Edit::Same } else { Edit::Skip }).unwrap();
        assert_eq!((ch2, al2), (0, 2));
        assert_eq!(t2, t);
        assert_eq!(app_ids(SAMPLE).unwrap(), vec![620, 730]);
    }

    fn setup(tmp: &Path) -> (Vec<PathBuf>, PathBuf) {
        let cfg = tmp.join("Steam/userdata/12345/config");
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::create_dir_all(tmp.join("Steam/userdata/0/config")).unwrap();
        std::fs::write(cfg.join("localconfig.vdf"), SAMPLE).unwrap();
        std::fs::write(tmp.join("Steam/userdata/0/config/localconfig.vdf"), SAMPLE).unwrap();
        let files = config_files(&[tmp.join("Steam")]);
        (files.clone(), files[0].clone())
    }

    #[test]
    fn finds_account_folders_only() {
        let tmp = tempfile::tempdir().unwrap();
        let (files, f) = setup(tmp.path());
        assert_eq!(files, [f]);
    }

    fn desired_map(appids: &[u32], line: &str) -> BTreeMap<String, String> {
        appids.iter().map(|&id| (id.to_string(), line.to_string())).collect()
    }

    #[test]
    fn sync_writes_backs_up_and_never_touches_the_users_own_options() {
        let tmp = tempfile::tempdir().unwrap();
        let (files, f) = setup(tmp.path());
        let mut applied = Applied::new();
        let line = "MANGOHUD=1 %command% -w";
        let want = desired_map(&[620, 730], line);

        // dry run: reports, changes nothing
        let r = sync(&files, &want, &mut applied, false, false);
        assert_eq!(r.changed, [620]);
        assert_eq!(r.left_alone, [730]); // has "-novid" of its own
        assert_eq!(std::fs::read_to_string(&f).unwrap(), SAMPLE);
        assert!(applied.is_empty());
        assert_eq!(r.state_of(620), Some(GameState::Pending));
        assert_eq!(r.state_of(730), Some(GameState::LeftAlone));

        let r = sync(&files, &want, &mut applied, true, false);
        assert_eq!(r.changed, [620]);
        let text = std::fs::read_to_string(&f).unwrap();
        assert_eq!(get_launch_options(&text, 620).unwrap().as_deref(), Some(line));
        assert_eq!(get_launch_options(&text, 730).unwrap().as_deref(), Some("-novid"));
        assert_eq!(std::fs::read_to_string(f.with_file_name("localconfig.vdf.morpheus-backup")).unwrap(), SAMPLE);
        assert_eq!(applied.get("620").map(String::as_str), Some(line));

        // again: nothing to do
        let r = sync(&files, &want, &mut applied, true, false);
        assert!(r.changed.is_empty());
        assert_eq!(r.in_sync, [620]);

        // new options replace what Morpheus wrote, but still not the user's
        let want_x = desired_map(&[620, 730], "-x");
        let r = sync(&files, &want_x, &mut applied, true, false);
        assert_eq!(r.changed, [620]);
        assert_eq!(get_launch_options(&std::fs::read_to_string(&f).unwrap(), 620).unwrap().as_deref(), Some("-x"));

        // the user edits it in Steam: hands off
        let edited = set_launch_options(&std::fs::read_to_string(&f).unwrap(), 620, "mine").unwrap();
        std::fs::write(&f, edited).unwrap();
        let want_y = desired_map(&[620], "-y");
        let r = sync(&files, &want_y, &mut applied, true, false);
        assert_eq!(r.left_alone, [620]);
        assert_eq!(get_launch_options(&std::fs::read_to_string(&f).unwrap(), 620).unwrap().as_deref(), Some("mine"));

        // force: overwrite the user's options
        let r = sync(&files, &want_y, &mut applied, true, true);
        assert_eq!(r.changed, [620]);
        assert!(r.left_alone.is_empty());
        assert_eq!(get_launch_options(&std::fs::read_to_string(&f).unwrap(), 620).unwrap().as_deref(), Some("-y"));
        assert_eq!(applied.get("620").map(String::as_str), Some("-y"));
    }

    #[test]
    fn clearing_the_options_removes_only_what_morpheus_wrote() {
        let tmp = tempfile::tempdir().unwrap();
        let (files, f) = setup(tmp.path());
        let mut applied = Applied::new();
        sync(&files, &desired_map(&[620, 730], "-w"), &mut applied, true, false);
        // empty desired map + previous applied → clear what we wrote
        let r = sync(&files, &BTreeMap::new(), &mut applied, true, false);
        assert_eq!(r.changed, [620]);
        let text = std::fs::read_to_string(&f).unwrap();
        assert_eq!(get_launch_options(&text, 620).unwrap().as_deref(), Some(""));
        assert_eq!(get_launch_options(&text, 730).unwrap().as_deref(), Some("-novid"));
        assert!(applied.is_empty());
        // with nothing wanted and nothing of ours, nothing is even read
        let r = sync(&files, &BTreeMap::new(), &mut applied, true, false);
        assert_eq!(r, Report { files: 1, ..Default::default() });
    }

    #[test]
    fn a_broken_file_is_reported_not_written() {
        let tmp = tempfile::tempdir().unwrap();
        let (files, f) = setup(tmp.path());
        std::fs::write(&f, "\"a\" { \"b").unwrap();
        let mut applied = Applied::new();
        let r = sync(&files, &desired_map(&[620], "-w"), &mut applied, true, false);
        assert_eq!(r.errors.len(), 1);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "\"a\" { \"b");
        assert!(applied.is_empty());
    }

    #[test]
    fn detects_a_running_steam_client() {
        let tmp = tempfile::tempdir().unwrap();
        let mk = |pid: &str, comm: &str| {
            std::fs::create_dir_all(tmp.path().join(pid)).unwrap();
            std::fs::write(tmp.path().join(pid).join("comm"), format!("{comm}\n")).unwrap();
        };
        mk("100", "bash");
        mk("101", "steamwebhelper");
        assert!(!steam_running_in(tmp.path()));
        mk("102", "steam");
        assert!(steam_running_in(tmp.path()));
        assert!(!steam_running_in(&tmp.path().join("nope")));
    }

    #[test]
    fn applied_state_round_trips() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("x/steam_applied.json");
        assert!(load_applied(&p).is_empty());
        let mut a = Applied::new();
        a.insert("620".into(), "-w".into());
        save_applied(&p, &a).unwrap();
        assert_eq!(load_applied(&p), a);
    }
}
