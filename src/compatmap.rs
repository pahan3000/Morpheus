//! Steam's choice of compatibility tool, kept in `<Steam>/config/config.vdf` under
//! `InstallConfigStore/Software/Valve/Steam/CompatToolMapping`: entry "0" is "Run other titles with", every
//! other entry is one game (by app id) with its own choice.
//!
//! `force_all` makes the Morpheus tool the default and moves every game that is set to a Proton over to it.
//! Games set to something that is not a Proton (native runtimes) are left alone. Steam must be closed: it
//! rewrites this file when it exits, so `run_in_background` closes a running Steam, waits for it to exit,
//! changes the file and starts Steam again. The file is read and written back as a whole (values stay as they
//! were).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq)]
enum Node {
    S(String),
    M(Vec<(String, Node)>),
}
type Map = Vec<(String, Node)>;

enum Tok {
    Str(String),
    Open,
    Close,
}

fn next_tok(b: &[u8], i: &mut usize) -> Result<Option<Tok>, String> {
    loop {
        while *i < b.len() && b[*i].is_ascii_whitespace() {
            *i += 1;
        }
        if b[*i..].starts_with(b"//") {
            while *i < b.len() && b[*i] != b'\n' {
                *i += 1;
            }
            continue;
        }
        break;
    }
    if *i >= b.len() {
        return Ok(None);
    }
    match b[*i] {
        b'{' => {
            *i += 1;
            Ok(Some(Tok::Open))
        }
        b'}' => {
            *i += 1;
            Ok(Some(Tok::Close))
        }
        b'"' => {
            let start = *i + 1;
            let mut j = start;
            while j < b.len() && b[j] != b'"' {
                j += if b[j] == b'\\' { 2 } else { 1 };
            }
            if j >= b.len() {
                return Err("unterminated string".into());
            }
            *i = j + 1;
            Ok(Some(Tok::Str(String::from_utf8_lossy(&b[start..j]).into_owned())))
        }
        c => Err(format!("unexpected '{}'", c as char)),
    }
}

fn parse_map(b: &[u8], i: &mut usize, top: bool) -> Result<Map, String> {
    let mut out = Map::new();
    loop {
        match next_tok(b, i)? {
            None if top => return Ok(out),
            None => return Err("missing }".into()),
            Some(Tok::Close) if !top => return Ok(out),
            Some(Tok::Close) => return Err("stray }".into()),
            Some(Tok::Open) => return Err("{ without a name".into()),
            Some(Tok::Str(k)) => match next_tok(b, i)? {
                Some(Tok::Str(v)) => out.push((k, Node::S(v))),
                Some(Tok::Open) => out.push((k, Node::M(parse_map(b, i, false)?))),
                _ => return Err(format!("no value for \"{k}\"")),
            },
        }
    }
}

fn write_map(m: &Map, depth: usize, out: &mut String) {
    let tabs = "\t".repeat(depth);
    for (k, n) in m {
        match n {
            Node::S(v) => out.push_str(&format!("{tabs}\"{k}\"\t\t\"{v}\"\n")),
            Node::M(c) => {
                out.push_str(&format!("{tabs}\"{k}\"\n{tabs}{{\n"));
                write_map(c, depth + 1, out);
                out.push_str(&format!("{tabs}}}\n"));
            }
        }
    }
}

/// The sub-map called `key` (any letter case), made when it is missing.
fn sub<'a>(v: &'a mut Map, key: &str) -> &'a mut Map {
    let idx = match v.iter().position(|(k, n)| k.eq_ignore_ascii_case(key) && matches!(n, Node::M(_))) {
        Some(i) => i,
        None => {
            v.push((key.to_string(), Node::M(Vec::new())));
            v.len() - 1
        }
    };
    match &mut v[idx].1 {
        Node::M(m) => m,
        Node::S(_) => unreachable!("sub() only returns maps"),
    }
}

fn get_str(v: &Map, key: &str) -> Option<String> {
    v.iter().find_map(|(k, n)| match n {
        Node::S(s) if k == key => Some(s.clone()),
        _ => None,
    })
}

fn set_str(v: &mut Map, key: &str, val: &str) {
    for (k, n) in v.iter_mut() {
        if k == key && matches!(n, Node::S(_)) {
            *n = Node::S(val.to_string());
            return;
        }
    }
    v.push((key.to_string(), Node::S(val.to_string())));
}

/// Edits the text of a config.vdf: returns the new text and how many settings changed.
pub fn force_all_text(text: &str, tool: &str) -> Result<(String, usize), String> {
    let mut root = parse_map(text.as_bytes(), &mut 0, true)?;
    let store = sub(&mut root, "InstallConfigStore");
    let steam = sub(sub(sub(store, "Software"), "Valve"), "Steam");
    let map = sub(steam, "CompatToolMapping");
    let mut changed = 0;
    // "0" = Run other titles with
    let idx = map.iter().position(|(k, n)| k == "0" && matches!(n, Node::M(_)));
    match idx {
        Some(i) => {
            if let Node::M(e) = &mut map[i].1 {
                if get_str(e, "name").as_deref() != Some(tool) {
                    set_str(e, "name", tool);
                    changed += 1;
                }
            }
        }
        None => {
            let entry = vec![
                ("name".to_string(), Node::S(tool.to_string())),
                ("config".to_string(), Node::S(String::new())),
                ("priority".to_string(), Node::S("75".to_string())),
            ];
            map.insert(0, ("0".to_string(), Node::M(entry)));
            changed += 1;
        }
    }
    // games with their own choice: only the ones set to a Proton
    for (k, n) in map.iter_mut() {
        if k == "0" {
            continue;
        }
        if let Node::M(e) = n {
            let name = get_str(e, "name").unwrap_or_default();
            if name != tool && name.to_ascii_lowercase().contains("proton") {
                set_str(e, "name", tool);
                changed += 1;
            }
        }
    }
    let mut out = String::new();
    write_map(&root, 0, &mut out);
    Ok((out, changed))
}

/// Every Steam `config/config.vdf` that exists (a folder reached through two paths counts once).
pub fn config_files(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    for r in roots {
        let f = r.join("config/config.vdf");
        if f.is_file() {
            let real = std::fs::canonicalize(&f).unwrap_or(f);
            if !files.contains(&real) {
                files.push(real);
            }
        }
    }
    files
}

/// Applies `force_all_text` to each file (the first change keeps a copy as `config.vdf.morpheus-backup`).
/// Returns how many settings changed in all.
pub fn force_all(files: &[PathBuf], tool: &str) -> Result<usize, String> {
    let mut total = 0;
    for f in files {
        let text = std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?;
        let (out, n) = force_all_text(&text, tool).map_err(|e| format!("{}: {e}", f.display()))?;
        if n == 0 {
            continue;
        }
        write_with_backup(f, &out).map_err(|e| format!("{}: {e}", f.display()))?;
        total += n;
    }
    Ok(total)
}

fn write_with_backup(file: &Path, text: &str) -> std::io::Result<()> {
    let backup = file.with_file_name("config.vdf.morpheus-backup");
    if !backup.exists() {
        std::fs::copy(file, &backup)?;
    }
    let tmp = file.with_file_name("config.vdf.morpheus-tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, file)
}

// ---- doing it for the user: close Steam, change the file, start Steam again

static BUSY: AtomicBool = AtomicBool::new(false);
static RESULT: Mutex<Option<String>> = Mutex::new(None);

/// The message of a finished `run_in_background`, once.
pub fn take_result() -> Option<String> {
    RESULT.lock().ok().and_then(|mut r| r.take())
}

fn in_path(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

/// The command that talks to Steam: `steam`, or the Flatpak when the settings file is the Flatpak's.
fn steam_command(files: &[PathBuf], arg: Option<&str>) -> Command {
    let flatpak = files.iter().any(|f| f.to_string_lossy().contains("com.valvesoftware.Steam")) && in_path("flatpak");
    let mut c = if flatpak && !in_path("steam") {
        let mut c = Command::new("flatpak");
        c.args(["run", "com.valvesoftware.Steam"]);
        c
    } else {
        Command::new("steam")
    };
    if let Some(a) = arg {
        c.arg(a);
    }
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c
}

/// Closes Steam when it runs (waits up to 40 s), makes the change, and starts Steam again if it was running.
/// Runs on its own thread; `done` is called when the message is ready (`take_result`). False when a run is
/// already going.
pub fn run_in_background(files: Vec<PathBuf>, tool: &'static str, done: impl Fn() + Send + 'static) -> bool {
    let steam = files.clone();
    in_background(steam, move || match force_all(&files, tool) {
        Ok(0) => format!("Steam already runs every game through {tool}."),
        Ok(n) => format!("{n} setting(s) now use {tool}."),
        Err(e) => format!("Could not change Steam's compatibility settings: {e}."),
    }, done)
}

/// True while Steam is being closed, changed and started again.
pub fn busy() -> bool {
    BUSY.load(Ordering::SeqCst)
}

/// Runs `work` with Steam closed: closes it when it is open, and starts it again only if it was.
pub fn in_background(files: Vec<PathBuf>, work: impl FnOnce() -> String + Send + 'static, done: impl Fn() + Send + 'static) -> bool {
    if BUSY.swap(true, Ordering::SeqCst) {
        return false;
    }
    std::thread::spawn(move || {
        let msg = run(&files, work);
        if let Ok(mut r) = RESULT.lock() {
            *r = Some(msg);
        }
        BUSY.store(false, Ordering::SeqCst);
        done();
    });
    true
}

fn run(files: &[PathBuf], work: impl FnOnce() -> String) -> String {
    let was_running = crate::steamopts::steam_running();
    if was_running {
        let _ = steam_command(files, Some("-shutdown")).spawn();
        let start = Instant::now();
        while crate::steamopts::steam_running() {
            if start.elapsed() > Duration::from_secs(40) {
                return "Steam did not close in time, so nothing was changed. Close Steam and press the button again".into();
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        std::thread::sleep(Duration::from_secs(1)); // let it finish writing its files
    }
    let msg = work();
    if was_running {
        let _ = steam_command(files, None).spawn();
        format!("{msg} Steam is starting again.")
    } else {
        msg
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"BaseInstallFolder_1\"\t\t\"/mnt/games\\\\x\"\n\t\t\t\t\"CompatToolMapping\"\n\t\t\t\t{\n\t\t\t\t\t\"0\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"proton_9\"\n\t\t\t\t\t\t\"config\"\t\t\"\"\n\t\t\t\t\t\t\"priority\"\t\t\"75\"\n\t\t\t\t\t}\n\t\t\t\t\t\"1245620\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"GE-Proton9-20\"\n\t\t\t\t\t\t\"config\"\t\t\"\"\n\t\t\t\t\t\t\"priority\"\t\t\"250\"\n\t\t\t\t\t}\n\t\t\t\t\t\"440\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"steamlinuxruntime_soldier\"\n\t\t\t\t\t\t\"config\"\t\t\"\"\n\t\t\t\t\t\t\"priority\"\t\t\"250\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n";

    #[test]
    fn switches_default_and_proton_games_only() {
        let (out, n) = force_all_text(SAMPLE, "Proton-Morpheus").unwrap();
        assert_eq!(n, 2);
        assert_eq!(out.matches("\"Proton-Morpheus\"").count(), 2);
        assert!(out.contains("\"steamlinuxruntime_soldier\"")); // native runtime untouched
        assert!(out.contains("/mnt/games\\\\x")); // other values kept as they were
        let (again, n2) = force_all_text(&out, "Proton-Morpheus").unwrap();
        assert_eq!(n2, 0);
        assert_eq!(again, out);
    }

    #[test]
    fn creates_the_mapping_when_missing() {
        let (out, n) = force_all_text("\"InstallConfigStore\"\n{\n}\n", "Proton-Morpheus").unwrap();
        assert_eq!(n, 1);
        assert!(out.contains("CompatToolMapping") && out.contains("\"name\"\t\t\"Proton-Morpheus\""));
        assert!(force_all_text("\"a\" {", "x").is_err());
    }
}
