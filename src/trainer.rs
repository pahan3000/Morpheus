//! Game trainers (FLiNG and the like), kept per game and started inside the game's own Proton prefix.
//!
//! "Download" fetches the newest trainer for the game from flingtrainer.com (only from there: look-alike
//! sites exist) and imports it; nothing is downloaded until you press it. A file you got yourself can
//! be imported too. A `.zip` /
//! `.rar` / `.7z` is unpacked into `~/.local/share/morpheus/trainers/<game>/` and the trainer program
//! inside it is picked; a bare `.exe` is copied there. Starting it is `launch::launch_trainer`.
//!
//! `<game>/trainer.cfg`:  `exe=<path inside the folder>`, `auto=0|1`, `delay=<seconds>`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// Seconds the trainer waits after Play when it starts with the game. Most trainers look for the
/// game's window, so they want the game to be up first.
pub const DEFAULT_DELAY: u32 = 12;
pub const MAX_DELAY: u32 = 180;

#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    /// The trainer program (inside the game's trainer folder).
    pub exe: PathBuf,
    /// Start it together with the game.
    pub auto: bool,
    pub delay_s: u32,
}

impl Info {
    /// The file name, for the details page.
    pub fn label(&self) -> String {
        self.exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

pub fn root() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/trainers")
}

/// `steam:620` -> `steam_620`: a folder name that is the same on every run and safe in a path.
fn safe(key: &str) -> String {
    key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

pub fn dir_for(key: &str) -> PathBuf {
    root().join(safe(key))
}

// ---------------------------------------------------------------------------------------------
// trainer.cfg
// ---------------------------------------------------------------------------------------------

fn render_cfg(rel_exe: &str, auto: bool, delay_s: u32) -> String {
    format!("exe={rel_exe}\nauto={}\ndelay={delay_s}\n", auto as u8)
}

/// (exe path inside the folder, auto, delay). None without a usable `exe=` line.
fn parse_cfg(text: &str) -> Option<(String, bool, u32)> {
    let (mut exe, mut auto, mut delay) = (None, false, DEFAULT_DELAY);
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match k.trim() {
            "exe" if !v.trim().is_empty() => exe = Some(v.trim().to_string()),
            "auto" => auto = v.trim() == "1",
            "delay" => delay = v.trim().parse().unwrap_or(DEFAULT_DELAY).min(MAX_DELAY),
            _ => {}
        }
    }
    let exe = exe?;
    // The path stays inside the folder: no "..", not absolute.
    if exe.starts_with('/') || exe.split('/').any(|p| p == "..") {
        return None;
    }
    Some((exe, auto, delay))
}

// ---------------------------------------------------------------------------------------------
// Reading and changing what a game has
// ---------------------------------------------------------------------------------------------

static CACHE: Mutex<Option<HashMap<String, Option<Info>>>> = Mutex::new(None);

fn forget_cached(key: &str) {
    if let Ok(mut g) = CACHE.lock() {
        if let Some(m) = g.as_mut() {
            m.remove(key);
        }
    }
}

fn read(key: &str) -> Option<Info> {
    let dir = dir_for(key);
    let (rel, auto, delay_s) = parse_cfg(&std::fs::read_to_string(dir.join("trainer.cfg")).ok()?)?;
    let exe = dir.join(rel);
    exe.is_file().then_some(Info { exe, auto, delay_s })
}

/// The game's trainer, if it has one. Cheap: the answer is kept until something changes it.
pub fn get(key: &str) -> Option<Info> {
    let mut g = CACHE.lock().ok()?;
    g.get_or_insert_with(HashMap::new).entry(key.to_string()).or_insert_with(|| read(key)).clone()
}

/// "Start with the game" on / off and its delay.
pub fn set_auto(key: &str, auto: bool, delay_s: u32) {
    let Some(info) = get(key) else { return };
    let dir = dir_for(key);
    if let Ok(rel) = info.exe.strip_prefix(&dir) {
        let _ = std::fs::write(dir.join("trainer.cfg"), render_cfg(&rel.to_string_lossy(), auto, delay_s.min(MAX_DELAY)));
    }
    forget_cached(key);
}

pub fn remove(key: &str) {
    let _ = std::fs::remove_dir_all(dir_for(key));
    crate::trainercheats::store_list(key, &[]);
    forget_cached(key);
}

/// Takes the file you downloaded: a bare `.exe`, or an archive with the trainer inside. The game's
/// earlier trainer is only replaced when the new one unpacked fine.
pub fn import(key: &str, src: &Path) -> Result<Info, String> {
    if !src.is_file() {
        return Err("that file is not there".into());
    }
    let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ext != "exe" && !is_archive(&ext) {
        return Err("pick the .exe or the .zip / .rar / .7z you downloaded".into());
    }
    let dir = dir_for(key);
    let tmp = root().join(format!("{}.new", safe(key)));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| format!("could not make {}: {e}", tmp.display()))?;
    let done = (|| -> Result<(String, PathBuf), String> {
        if ext == "exe" {
            let name = src.file_name().ok_or("no file name")?;
            std::fs::copy(src, tmp.join(name)).map_err(|e| format!("could not copy it: {e}"))?;
        } else {
            extract(src, &tmp, &ext)?;
        }
        let exe = find_exe(&tmp).ok_or("no program (.exe) found in it")?;
        let rel = exe.strip_prefix(&tmp).map_err(|e| e.to_string())?.to_string_lossy().into_owned();
        Ok((rel, exe))
    })();
    let (rel, _) = match done {
        Ok(v) => v,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(e);
        }
    };
    // Keep the "start with the game" choice of the trainer being replaced.
    let (auto, delay_s) = get(key).map(|i| (i.auto, i.delay_s)).unwrap_or((false, DEFAULT_DELAY));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::rename(&tmp, &dir).map_err(|e| format!("could not store it: {e}"))?;
    std::fs::write(dir.join("trainer.cfg"), render_cfg(&rel, auto, delay_s)).map_err(|e| format!("could not store it: {e}"))?;
    forget_cached(key);
    crate::trainercheats::store_list(key, &[]);
    get(key).ok_or_else(|| "the trainer was stored but could not be read back".to_string())
}

// ---------------------------------------------------------------------------------------------
// Unpacking
// ---------------------------------------------------------------------------------------------

fn is_archive(ext: &str) -> bool {
    matches!(ext, "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "bz2" | "tgz")
}

/// The commands to try, in order, for an archive of this kind (program, arguments).
fn extract_attempts(ext: &str, src: &Path, dest: &Path) -> Vec<(&'static str, Vec<String>)> {
    let (s, d) = (src.to_string_lossy().into_owned(), dest.to_string_lossy().into_owned());
    let unzip = ("unzip", vec!["-oq".to_string(), s.clone(), "-d".to_string(), d.clone()]);
    let bsdtar = ("bsdtar", vec!["-xf".to_string(), s.clone(), "-C".to_string(), d.clone()]);
    let seven = |p: &'static str| (p, vec!["x".to_string(), "-y".to_string(), format!("-o{d}"), s.clone()]);
    let python = ("python3", vec!["-m".to_string(), "zipfile".to_string(), "-e".to_string(), s.clone(), d.clone()]);
    if ext == "zip" {
        vec![unzip, bsdtar, seven("7z"), seven("7zz"), seven("7za"), python]
    } else {
        vec![seven("7z"), seven("7zz"), seven("7za"), bsdtar]
    }
}

pub(crate) fn extract(src: &Path, dest: &Path, ext: &str) -> Result<(), String> {
    let mut tried = false;
    for (prog, args) in extract_attempts(ext, src, dest) {
        let Some(p) = crate::launch::find_in_path(prog) else { continue };
        tried = true;
        let status = Command::new(p).args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        // unzip exits 1 for "finished with warnings" and has then unpacked everything it could.
        let ok = status.map(|s| s.success() || (prog == "unzip" && s.code() == Some(1))).unwrap_or(false);
        if ok {
            return Ok(());
        }
    }
    Err(if tried {
        "could not open the archive (damaged, or password-protected?)".into()
    } else if ext == "zip" {
        "need unzip, bsdtar, 7z or python3 to open the .zip".into()
    } else {
        "need 7z (package 7zip) or bsdtar to open this archive".into()
    })
}

/// The trainer's program among everything that was unpacked.
fn find_exe(dir: &Path) -> Option<PathBuf> {
    fn walk(dir: &Path, depth: u32, out: &mut Vec<(PathBuf, u64)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            // symlink_metadata: a link inside an archive is never followed out of the folder
            let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
            if m.is_dir() {
                if depth < 4 && p.file_name().is_some_and(|n| n != "__MACOSX") {
                    walk(&p, depth + 1, out);
                }
            } else if m.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
                out.push((p, m.len()));
            }
        }
    }
    let mut found = Vec::new();
    walk(dir, 0, &mut found);
    pick_exe(&found)
}

/// Among several programs: not an uninstaller / redistributable; one named "trainer" first; else the biggest.
fn pick_exe(cands: &[(PathBuf, u64)]) -> Option<PathBuf> {
    const NOT: [&str; 7] = ["unins", "vcredist", "vc_redist", "dotnet", "directx", "dxsetup", "crashpad"];
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let good: Vec<&(PathBuf, u64)> = cands.iter().filter(|(p, _)| !NOT.iter().any(|n| name(p).contains(n))).collect();
    let pool: Vec<&(PathBuf, u64)> = if good.is_empty() { cands.iter().collect() } else { good };
    pool.iter().max_by_key(|(p, size)| (name(p).contains("trainer"), *size, std::cmp::Reverse(p.clone()))).map(|(p, _)| p.clone())
}

// ---------------------------------------------------------------------------------------------
// The website
// ---------------------------------------------------------------------------------------------

/// FLiNG's own site search for this game. (A normal WordPress search: `?s=`.)
pub fn search_url(game: &str) -> String {
    let name: String = game.chars().filter(|c| !matches!(c, '™' | '®' | '©')).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("https://flingtrainer.com/?s={}", url_encode(&name))
}

pub(crate) fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Downloading
// ---------------------------------------------------------------------------------------------

const SITE: &str = "https://flingtrainer.com/";

/// Downloads in progress (None) or finished and not yet reported (Some), by game key.
static JOBS: Mutex<Option<HashMap<String, Option<Result<String, String>>>>> = Mutex::new(None);

pub fn downloading(key: &str) -> bool {
    JOBS.lock().ok().is_some_and(|g| g.as_ref().is_some_and(|m| matches!(m.get(key), Some(None))))
}

pub fn any_job() -> bool {
    JOBS.lock().ok().is_some_and(|g| g.as_ref().is_some_and(|m| !m.is_empty()))
}

/// Finds, downloads and imports the game's trainer on a background thread.
pub fn start_download(key: &str, game: &str) {
    if downloading(key) {
        return;
    }
    let set = |key: &str, v| {
        if let Ok(mut g) = JOBS.lock() {
            g.get_or_insert_with(HashMap::new).insert(key.to_string(), v);
        }
    };
    set(key, None);
    let (key, game) = (key.to_string(), game.to_string());
    std::thread::spawn(move || {
        let r = download(&key, &game);
        set(&key, Some(r));
    });
}

/// The messages of the downloads that finished since the last call.
pub fn finished() -> Vec<Result<String, String>> {
    let Ok(mut g) = JOBS.lock() else { return Vec::new() };
    let Some(m) = g.as_mut() else { return Vec::new() };
    let done: Vec<String> = m.iter().filter(|(_, v)| v.is_some()).map(|(k, _)| k.clone()).collect();
    done.iter().filter_map(|k| m.remove(k).flatten()).collect()
}

fn curl(url: &str, referer: &str, out: &Path) -> Result<(), String> {
    let curl = crate::launch::find_in_path("curl").ok_or("curl isn't installed")?;
    let status = Command::new(curl)
        .args(["-fsSL", "--proto", "=https", "--proto-redir", "=https", "--connect-timeout", "15", "--max-time", "180"])
        .args(["--max-filesize", "200000000", "-A", "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0"])
        .args(["-e", referer, "-o"])
        .arg(out)
        .arg(url)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("curl: {e}"))?;
    match status.code() {
        Some(0) => Ok(()),
        Some(22) => Err("FLiNG refused the request. Use Find on FLiNG and Import instead".into()),
        c => Err(format!("could not reach FLiNG (curl exit {})", c.unwrap_or(-1))),
    }
}

fn download(key: &str, game: &str) -> Result<String, String> {
    let work = root().join(format!("{}.dl", safe(key)));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| format!("could not make {}: {e}", work.display()))?;
    let done = (|| {
        let html = work.join("page.html");
        let search = search_url(game);
        curl(&search, SITE, &html)?;
        let page = find_page(&String::from_utf8_lossy(&std::fs::read(&html).map_err(|e| e.to_string())?), game)
            .ok_or_else(|| format!("no FLiNG trainer named exactly “{game}”. Try Find on FLiNG"))?;
        curl(&page, &search, &html)?;
        let options = crate::trainercheats::parse_options(&String::from_utf8_lossy(&std::fs::read(&html).map_err(|e| e.to_string())?));
        let (link, name) = newest_download(&String::from_utf8_lossy(&std::fs::read(&html).map_err(|e| e.to_string())?))
            .ok_or("no download on FLiNG's page. Use Find on FLiNG and Import instead")?;
        let raw = work.join("file");
        curl(&link, &page, &raw)?;
        let mut head = [0u8; 8];
        let n = std::fs::File::open(&raw).and_then(|mut f| std::io::Read::read(&mut f, &mut head)).map_err(|e| e.to_string())?;
        let ext = kind_of(&head[..n]).ok_or("FLiNG sent a web page instead of the file. Use Find on FLiNG and Import instead")?;
        let file = work.join(format!("{}.{ext}", file_stem(&name)));
        std::fs::rename(&raw, &file).map_err(|e| e.to_string())?;
        import(key, &file).map(|i| {
            crate::trainercheats::store_list(key, &options);
            format!("Trainer ready for {game}: {}", i.label())
        })
    })();
    let _ = std::fs::remove_dir_all(&work);
    done.map_err(|e: String| format!("Trainer: {e}"))
}

/// What a downloaded file really is, by its first bytes.
fn kind_of(head: &[u8]) -> Option<&'static str> {
    [(&b"PK\x03\x04"[..], "zip"), (&b"Rar!"[..], "rar"), (&b"7z\xbc\xaf"[..], "7z"), (&b"MZ"[..], "exe")]
        .into_iter()
        .find(|(magic, _)| head.starts_with(magic))
        .map(|(_, ext)| ext)
}

fn file_stem(name: &str) -> String {
    let s: String = name.chars().take(120).map(|c| if c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '-' | '_') { c } else { '_' }).collect();
    let s = s.trim_matches([' ', '.']).to_string();
    if s.is_empty() { "trainer".into() } else { s }
}

/// The text of every `<a>` pointing under `prefix`, with its address, in page order.
fn links(html: &str, prefix: &str) -> Vec<(String, String)> {
    let pattern = format!(r#"(?is)<a\s[^>]*?href=["']({}[^"'<>\s]+)["'][^>]*>(.*?)</a>"#, regex::escape(prefix));
    let (Ok(a), Ok(tag)) = (regex::Regex::new(&pattern), regex::Regex::new("<[^>]*>")) else { return Vec::new() };
    a.captures_iter(html)
        .map(|c| (c[1].to_string(), unescape(tag.replace_all(&c[2], "").trim())))
        .filter(|(_, text)| !text.is_empty())
        .collect()
}

fn unescape(s: &str) -> String {
    let s = s.replace("&#8217;", "'").replace("&#039;", "'").replace("&#8211;", "-").replace("&#038;", "&");
    s.replace("&amp;", "&")
}

/// A game or trainer name reduced to what has to match.
fn plain(name: &str) -> String {
    let s = name.to_lowercase().replace('&', " and ").replace(['\'', '’', '™', '®', '©'], "");
    let words: Vec<&str> = s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.join(" ")
}

/// The trainer page in the search results that is for exactly this game. A near miss (a sequel, say)
/// is refused: the wrong game's trainer is worse than none.
fn find_page(html: &str, game: &str) -> Option<String> {
    let found = links(html, "https://flingtrainer.com/trainer/");
    let want = plain(game);
    let mut wanted = vec![want.clone()];
    for edition in [" deluxe edition", " definitive edition", " complete edition", " ultimate edition", " game of the year edition", " goty edition"] {
        wanted.extend(want.strip_suffix(edition).map(str::to_string));
    }
    wanted.iter().find_map(|w| {
        found.iter().find(|(_, text)| plain(text).strip_suffix(" trainer") == Some(w.as_str())).map(|(url, _)| url.clone())
    })
}

/// The first file of the page's download table, which FLiNG keeps newest first.
fn newest_download(html: &str) -> Option<(String, String)> {
    links(html, "https://flingtrainer.com/downloads/").into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe(p: &str, size: u64) -> (PathBuf, u64) {
        (PathBuf::from(p), size)
    }

    #[test]
    fn folder_names_are_stable_and_safe() {
        assert_eq!(safe("steam:1145360"), "steam_1145360");
        assert_eq!(safe("local:ab-12"), "local_ab-12");
        assert_eq!(safe("../../etc"), "______etc");
    }

    #[test]
    fn cfg_roundtrips_and_clamps() {
        let t = render_cfg("Game Trainer/Hades.exe", true, 20);
        assert_eq!(parse_cfg(&t), Some(("Game Trainer/Hades.exe".to_string(), true, 20)));
        assert_eq!(parse_cfg("exe=a.exe\n"), Some(("a.exe".to_string(), false, DEFAULT_DELAY)));
        assert_eq!(parse_cfg("exe=a.exe\ndelay=99999\n").unwrap().2, MAX_DELAY);
        assert_eq!(parse_cfg("exe=a.exe\ndelay=oops\n").unwrap().2, DEFAULT_DELAY);
        assert_eq!(parse_cfg("auto=1\n"), None);
    }

    #[test]
    fn cfg_cannot_point_outside_the_folder() {
        assert_eq!(parse_cfg("exe=/usr/bin/sh\n"), None);
        assert_eq!(parse_cfg("exe=../../x.exe\n"), None);
        assert_eq!(parse_cfg("exe=a/../../x.exe\n"), None);
    }

    #[test]
    fn picks_the_trainer_among_several_programs() {
        // one program: that one
        assert_eq!(pick_exe(&[exe("/t/Hades Trainer.exe", 5)]), Some(PathBuf::from("/t/Hades Trainer.exe")));
        // "trainer" in the name beats a bigger file
        assert_eq!(pick_exe(&[exe("/t/helper.exe", 9_000_000), exe("/t/Hades.Trainer.exe", 800_000)]), Some(PathBuf::from("/t/Hades.Trainer.exe")));
        // no "trainer" in any name: the biggest
        assert_eq!(pick_exe(&[exe("/t/a.exe", 10), exe("/t/b.exe", 20)]), Some(PathBuf::from("/t/b.exe")));
        // installers' leftovers are skipped even when big
        assert_eq!(pick_exe(&[exe("/t/unins000.exe", 9_000_000), exe("/t/vcredist_x64.exe", 9_000_000), exe("/t/go.exe", 10)]), Some(PathBuf::from("/t/go.exe")));
        // only such files: still something rather than nothing
        assert_eq!(pick_exe(&[exe("/t/unins000.exe", 1)]), Some(PathBuf::from("/t/unins000.exe")));
        assert_eq!(pick_exe(&[]), None);
    }

    #[test]
    fn finds_only_the_games_own_page() {
        let html = r#"<a href="https://flingtrainer.com/trainer/other-trainer/">Other Trainer</a>
            <a href="https://flingtrainer.com/trainer/x-2/"><img src="a.jpg"></a>
            <h2><a href="https://flingtrainer.com/trainer/x-2/" rel="bookmark">Baldur&#8217;s Gate 3 Trainer</a></h2>"#;
        assert_eq!(find_page(html, "Baldur's Gate 3™").as_deref(), Some("https://flingtrainer.com/trainer/x-2/"));
        assert!(find_page(html, "Baldur's Gate 3 Deluxe Edition").is_some());
        assert_eq!(find_page(html, "Baldur's Gate"), None);
        assert_eq!(find_page(r#"<a href="https://flingtrainer.io/trainer/a/">A Trainer</a>"#, "A"), None);
    }

    #[test]
    fn takes_the_newest_file_and_only_from_the_site() {
        let html = r#"<a href="https://evil.example/downloads/0">bad</a>
            <a class="x" href="https://flingtrainer.com/downloads/AbC,," title="t">Game.v1.2.Trainer-FLiNG</a>
            <a href="https://flingtrainer.com/downloads/old,,">Game.v1.0.Trainer-FLiNG</a>"#;
        assert_eq!(newest_download(html), Some(("https://flingtrainer.com/downloads/AbC,,".into(), "Game.v1.2.Trainer-FLiNG".into())));
        assert_eq!(kind_of(b"PK\x03\x04...."), Some("zip"));
        assert_eq!(kind_of(b"MZ\x90"), Some("exe"));
        assert_eq!(kind_of(b"<!DOCTYPE"), None);
        assert_eq!(file_stem("../a/b"), "_a_b");
    }

    #[test]
    fn search_url_is_encoded() {
        assert_eq!(search_url("Hades"), "https://flingtrainer.com/?s=Hades");
        assert_eq!(search_url("Cyberpunk 2077™"), "https://flingtrainer.com/?s=Cyberpunk+2077");
        assert_eq!(search_url("Baldur's Gate 3"), "https://flingtrainer.com/?s=Baldur%27s+Gate+3");
        assert_eq!(search_url("Ys: Ōkami"), "https://flingtrainer.com/?s=Ys%3A+%C5%8Ckami");
        assert_eq!(search_url("A&B=C#"), "https://flingtrainer.com/?s=A%26B%3DC%23");
    }

    #[test]
    fn archive_commands_fit_the_kind() {
        let a = extract_attempts("zip", Path::new("/d/t.zip"), Path::new("/o"));
        assert_eq!(a[0].0, "unzip");
        assert_eq!(a[0].1, ["-oq", "/d/t.zip", "-d", "/o"]);
        assert!(a.iter().any(|(p, _)| *p == "python3"));
        let r = extract_attempts("rar", Path::new("/d/t.rar"), Path::new("/o"));
        assert_eq!(r[0].0, "7z");
        assert_eq!(r[0].1, ["x", "-y", "-o/o", "/d/t.rar"]);
        assert!(r.iter().all(|(p, _)| *p != "unzip"));
        assert!(is_archive("zip") && is_archive("7z") && !is_archive("exe") && !is_archive("txt"));
    }

    #[test]
    fn refused_imports_touch_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let down = tmp.path().join("Hades Trainer.exe");
        std::fs::write(&down, b"MZ....").unwrap();
        let notes = tmp.path().join("readme.txt");
        std::fs::write(&notes, "hi").unwrap();
        // the file type is checked before anything is created
        assert!(import("test:nope", &notes).is_err());
        assert!(import("test:nope", &tmp.path().join("missing.exe")).is_err());
        assert!(get("test:nope").is_none());
    }
}
