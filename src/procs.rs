//! Finds a running game's processes in /proc and freezes (SIGSTOP) or thaws (SIGCONT) them.
//!
//! Local games are tagged by Morpheus with `MORPHEUS_GAME=local:<id>` when it starts them; Steam
//! games carry `SteamGameId=<appid>`. Both variables are inherited by every child process,
//! so Wine/Proton helpers, wrappers and launchers are all found. Only processes of the
//! current user can be read, which is exactly the set we are allowed to signal.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

/// Environment variable Morpheus sets on games it starts itself.
pub const MARKER: &str = "MORPHEUS_GAME";
const STEAM_VAR: &str = "SteamGameId";

#[derive(Debug, Clone, PartialEq)]
pub struct Proc {
    pub pid: u32,
    /// Process state is T (stopped by a signal).
    pub stopped: bool,
}

/// Game key (`local:<id>` / `steam:<appid>`, same as `Entry::key`) -> its processes.
pub type Groups = HashMap<String, Vec<Proc>>;

/// Which game a process belongs to, from the raw bytes of /proc/<pid>/environ.
/// Morpheus's own marker wins over Steam's variable.
pub fn key_from_environ(environ: &[u8]) -> Option<String> {
    let mut steam = None;
    for var in environ.split(|b| *b == 0) {
        let Ok(var) = std::str::from_utf8(var) else { continue };
        if let Some(v) = var.strip_prefix(MARKER).and_then(|r| r.strip_prefix('=')) {
            if !v.is_empty() {
                return Some(v.to_string());
            }
        } else if let Some(v) = var.strip_prefix(STEAM_VAR).and_then(|r| r.strip_prefix('=')) {
            if v.parse::<u32>().map(|n| n != 0).unwrap_or(false) {
                steam = Some(format!("steam:{v}"));
            }
        }
    }
    steam
}

/// Process state letter from the contents of /proc/<pid>/stat.
/// The command name is in parentheses and may itself contain spaces or ')', so look after the last ')'.
pub fn state_from_stat(stat: &str) -> Option<char> {
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.trim_start().chars().next()
}

/// Field 22 of /proc/<pid>/stat (start time in clock ticks): with the pid it tells one process from a later one
/// that reused the pid.
fn starttime_from_stat(stat: &str) -> Option<u64> {
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(19)?.parse().ok()
}

/// Processes already found to belong to no game (pid -> start time, when checked). Reading /proc/<pid>/environ of
/// every process every few seconds is the only real work Morpheus does while a game runs, so a process that is
/// known not to be a game is only looked at again after a minute.
fn not_games() -> &'static std::sync::Mutex<HashMap<u32, (u64, std::time::Instant)>> {
    static M: std::sync::OnceLock<std::sync::Mutex<HashMap<u32, (u64, std::time::Instant)>>> = std::sync::OnceLock::new();
    M.get_or_init(Default::default)
}

pub fn scan() -> Groups {
    let mut groups = Groups::new();
    let Ok(dir) = fs::read_dir("/proc") else { return groups };
    let me = std::process::id();
    let mut seen: HashSet<u32> = HashSet::new();
    let mut cache = not_games().lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    for entry in dir.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        if pid == me {
            continue;
        }
        seen.insert(pid);
        let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
        let Some(state) = state_from_stat(&stat) else { continue };
        if matches!(state, 'Z' | 'X' | 'x') {
            continue; // dead already, nothing to freeze
        }
        let start = starttime_from_stat(&stat).unwrap_or(0);
        if let Some((st, at)) = cache.get(&pid) {
            if *st == start && now.duration_since(*at) < std::time::Duration::from_secs(60) {
                continue;
            }
        }
        let Ok(environ) = fs::read(format!("/proc/{pid}/environ")) else { continue };
        let Some(key) = key_from_environ(&environ) else {
            cache.insert(pid, (start, now));
            continue;
        };
        cache.remove(&pid);
        groups.entry(key).or_default().push(Proc { pid, stopped: matches!(state, 'T' | 't') });
    }
    cache.retain(|pid, _| seen.contains(pid));
    drop(cache);
    for procs in groups.values_mut() {
        procs.sort_by_key(|p| p.pid);
    }
    groups
}

fn signal(pid: u32, sig: i32) -> bool {
    // SAFETY: kill(2) with a pid and a signal number has no memory-safety requirements.
    unsafe { libc::kill(pid as libc::pid_t, sig) == 0 }
}


/// Freezes (`want = true`) or thaws every process of the game. Returns how many were signalled.
/// Process ids of a running game's processes (empty when it isn't running).
pub fn game_pids(key: &str) -> Vec<u32> {
    scan().get(key).map(|p| p.iter().map(|p| p.pid).collect()).unwrap_or_default()
}

/// True when a process's command line (`/proc/<pid>/cmdline`, NUL separated) runs the trainer program `exe_name`
/// (a file name, any case): `Z:\\home\\me\\trainer.exe` under Wine, or the full path in Proton's own command line.
pub fn cmdline_runs(cmdline: &[u8], exe_name: &str) -> bool {
    let want = exe_name.trim().to_ascii_lowercase();
    if want.is_empty() {
        return false;
    }
    let text = String::from_utf8_lossy(cmdline).to_ascii_lowercase().replace('\0', " ").replace('\\', "/");
    text.contains(&want)
}

/// Like `cmdline_runs`, but also true for a command line that names the trainer's folder (`folder`, lower case, with
/// `/`): Wine shortens the command line of a Windows program, so a long trainer name ("The Blood of Dawnwalker
/// v1.0-v1.2.x Plus 37 Trainer.exe") is not always all there, while the folder in front of it is. Only a program (a
/// `.exe`, Proton's `run`, or a Wine `Z:` path) counts for the folder, so a file manager that has the folder open is left alone.
pub fn cmdline_runs_trainer(cmdline: &[u8], exe_name: &str, folder: &str) -> bool {
    if cmdline_runs(cmdline, exe_name) {
        return true;
    }
    let folder = folder.trim().to_ascii_lowercase().replace('\\', "/");
    if folder.len() < 8 {
        return false;
    }
    let text = String::from_utf8_lossy(cmdline).to_ascii_lowercase().replace('\0', " ").replace('\\', "/");
    text.contains(&folder) && (text.contains(".exe") || text.contains(" run ") || text.contains("--verb=run") || text.contains(&format!("z:{folder}")))
}

/// Every process of this user that runs the trainer, found through its command line alone (not through the
/// game's environment marker, which a process of an older Morpheus run or a re-parented helper may lack).
/// Returns (pid, command line, in the game's group).
pub fn trainer_procs_wide(key: &str, exe_name: &str, folder: &Path) -> Vec<(u32, String)> {
    let Ok(dir) = fs::read_dir("/proc") else { return Vec::new() };
    let me = std::process::id();
    let folder = folder.to_string_lossy().into_owned();
    let mut out = Vec::new();
    for entry in dir.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        if pid == me {
            continue;
        }
        let Ok(c) = fs::read(format!("/proc/{pid}/cmdline")) else { continue };
        if c.is_empty() || !cmdline_runs_trainer(&c, exe_name, &folder) {
            continue;
        }
        if let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) {
            if matches!(state_from_stat(&stat), Some('Z' | 'X' | 'x') | None) {
                continue;
            }
        }
        let text: String = String::from_utf8_lossy(&c).replace('\0', " ").chars().take(180).collect();
        out.push((pid, text));
    }
    let _ = key;
    out.sort_by_key(|(p, _)| *p);
    out
}

/// Process ids of the game's trainer: its processes whose command line runs the trainer program `exe_name`.
pub fn trainer_pids(key: &str, exe_name: &str) -> Vec<u32> {
    game_pids(key).into_iter().filter(|p| fs::read(format!("/proc/{p}/cmdline")).is_ok_and(|c| cmdline_runs(&c, exe_name))).collect()
}

fn alive(pid: u32) -> bool {
    match fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => !matches!(state_from_stat(&stat), Some('Z' | 'X' | 'x') | None),
        Err(_) => false,
    }
}

/// True while the game itself runs: a process of the game (not its trainer) whose command line names `needle`
/// (lower case; the game's folder or program name). Wine's own helpers (wineserver, services.exe, ...) stay up as
/// long as the trainer does, so "any process of the game" cannot tell that the game has quit.
pub fn game_alive(key: &str, needle: &str, tools: &[String]) -> bool {
    let needle = needle.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return true; // nothing to tell it by: never claim it has quit
    }
    game_pids(key).into_iter().any(|p| {
        let Ok(c) = fs::read(format!("/proc/{p}/cmdline")) else { return false };
        let text = String::from_utf8_lossy(&c).to_ascii_lowercase().replace('\0', " ").replace('\\', "/");
        text.contains(&needle) && !tools.iter().any(|t| cmdline_runs(&c, t))
    })
}

/// Ends every earlier instance of the game's trainer (also ones left behind by a closed window) and waits
/// until they are gone. FLiNG / WeMod trainers refuse to start while an earlier instance still exists:
/// "Previous trainer instance did not exit properly or multiple instances of this trainer are running
/// simultaneously". Returns how many processes were ended.
pub fn stop_trainer(key: &str, exe_name: &str) -> usize {
    stop_trainer_noted(key, exe_name).0
}

/// `stop_trainer`, and a note for trainer.log naming what was found and ended (empty when nothing was).
pub fn stop_trainer_noted(key: &str, exe_name: &str) -> (usize, String) {
    let mut pids = trainer_pids(key, exe_name);
    let wide = trainer_procs_wide(key, exe_name, &crate::trainer::dir_for(key));
    let mut note = String::new();
    for (p, cmd) in &wide {
        if !pids.contains(p) {
            pids.push(*p);
        }
        note.push_str(&format!("#   {p}: {cmd}\n"));
    }
    if pids.is_empty() {
        return (0, note);
    }
    let n = stop_pids(&pids);
    // A helper started by a dying instance can outlive it by a moment: look once more and end what is left.
    let left: Vec<u32> = trainer_procs_wide(key, exe_name, &crate::trainer::dir_for(key)).into_iter().map(|(p, _)| p).collect();
    if !left.is_empty() {
        note.push_str(&format!("# still there after the first round, ended too: {left:?}\n"));
        stop_pids(&left);
    }
    (n, note)
}

fn stop_pids(pids: &[u32]) -> usize {
    let pids: Vec<u32> = pids.to_vec();
    for &p in &pids {
        signal(p, libc::SIGCONT);
        signal(p, libc::SIGTERM);
    }
    for _ in 0..20 {
        if !pids.iter().any(|&p| alive(p)) {
            // the prefix's wineserver drops the dead instance's mutex a moment later
            std::thread::sleep(std::time::Duration::from_millis(700));
            return pids.len();
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    for &p in pids.iter().filter(|&&p| alive(p)) {
        signal(p, libc::SIGKILL);
    }
    for _ in 0..20 {
        if !pids.iter().any(|&p| alive(p)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // Give the prefix's wineserver a moment to drop the dead instance's mutex.
    std::thread::sleep(std::time::Duration::from_millis(500));
    pids.len()
}

/// (the game's processes without its trainer's, the trainer's processes). A trainer is started inside the game's
/// prefix with the same markers, so `game_pids` counts it too; for choosing which window to raise, focus or guard it
/// must stay out, or closing the overlay hands the focus to the trainer instead of the game.
pub fn game_pids_split(key: &str) -> (Vec<u32>, Vec<u32>) {
    let all = game_pids(key);
    let Some(t) = crate::trainer::get(key) else { return (all, Vec::new()) };
    let name = t.exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (trainer, keep): (Vec<u32>, Vec<u32>) = all.iter().copied().partition(|p| fs::read(format!("/proc/{p}/cmdline")).is_ok_and(|c| cmdline_runs(&c, &name)));
    if keep.is_empty() { (all, Vec::new()) } else { (keep, trainer) }
}

pub fn set_suspended(key: &str, want: bool) -> Result<usize, String> {
    let sig = if want { libc::SIGSTOP } else { libc::SIGCONT };
    let mut done: HashSet<u32> = HashSet::new();
    let mut count = 0;
    // The second pass catches processes that appeared while we were signalling.
    for pass in 0..2 {
        let groups = scan();
        let Some(procs) = groups.get(key) else {
            if pass == 0 {
                return Err("no running process found for this game".into());
            }
            break;
        };
        for p in procs {
            if done.insert(p.pid) && signal(p.pid, sig) {
                count += 1;
            }
        }
    }
    if count == 0 {
        Err("could not signal the game's processes".into())
    } else {
        Ok(count)
    }
}

/// Asks every process of the game to quit (SIGTERM; a frozen game is thawed first so it can act on it).
pub fn terminate(key: &str) -> Result<usize, String> {
    let groups = scan();
    let procs = groups.get(key).ok_or("no running process found for this game")?;
    let mut n = 0;
    for p in procs {
        if p.stopped {
            signal(p.pid, libc::SIGCONT);
        }
        if signal(p.pid, libc::SIGTERM) {
            n += 1;
        }
    }
    if n == 0 { Err("could not signal the game's processes".into()) } else { Ok(n) }
}

/// What a suspend / resume did besides signalling.
#[derive(Debug, PartialEq)]
pub struct Report {
    /// Processes signalled.
    pub count: usize,
    /// `None` when window handling was off; else the method used, or why it didn't work.
    pub window: Option<Result<&'static str, String>>,
}

impl Report {
    /// Short text for the status bar, e.g. ` · minimized (KWin)`.
    pub fn window_note(&self, want: bool) -> String {
        match &self.window {
            None => String::new(),
            Some(Ok(m)) => format!(" · {} ({m})", if want { "minimized" } else { "window restored" }),
            Some(Err(e)) => format!(" · couldn't {}: {e}", if want { "minimize" } else { "restore the window" }),
        }
    }
}

/// Suspends (`want = true`) or resumes the game. When suspending with `windows` on, the windows are
/// minimized *first*: once the processes are frozen nobody is left to react, and a frozen game
/// would stay on screen, covering everything. When resuming, the processes are thawed first and
/// the windows brought back after.
pub fn suspend_game(key: &str, want: bool, windows: bool) -> Result<Report, String> {
    let pids = |key: &str| -> Vec<u32> { scan().get(key).map(|p| p.iter().map(|p| p.pid).collect()).unwrap_or_default() };
    if want {
        // First: the overlay's guard would un-minimize the game, and its hidden panels must not outlive it.
        crate::windows::release_overlay();
        let window = if windows {
            let r = crate::windows::minimize(key, &pids(key));
            if r.is_ok() {
                std::thread::sleep(std::time::Duration::from_millis(250)); // let the window manager finish
            }
            Some(r)
        } else {
            None
        };
        let count = set_suspended(key, true)?;
        Ok(Report { count, window })
    } else {
        let count = set_suspended(key, false)?;
        let window = windows.then(|| crate::windows::restore(key, &pids(key)));
        crate::windows::restore_panels_if_idle();
        Ok(Report { count, window })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trainer_is_found_by_its_folder_when_the_name_is_cut_off() {
        let folder = "/home/me/.local/share/morpheus/trainers/steam_3751260";
        let name = "The Blood of Dawnwalker v1.0-v1.2.x Plus 37 Trainer.exe";
        let cut = b"Z:\\home\\me\\.local\\share\\morpheus\\trainers\\steam_3751260\\The Blood of Dawn\0";
        assert!(!cmdline_runs(cut, name));
        assert!(cmdline_runs_trainer(cut, name, folder));
        // a file manager that has the folder open is not the trainer
        assert!(!cmdline_runs_trainer(b"dolphin\0/home/me/.local/share/morpheus/trainers/steam_3751260\0", name, folder));
        // the whole name is still enough on its own
        assert!(cmdline_runs_trainer(b"Z:\\x\\The Blood of Dawnwalker v1.0-v1.2.x Plus 37 Trainer.exe\0", name, folder));
    }
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    #[test]
    fn environ_parsing() {
        assert_eq!(key_from_environ(b"A=1\0MORPHEUS_GAME=local:abc\0B=2\0"), Some("local:abc".into()));
        assert_eq!(key_from_environ(b"SteamGameId=620\0"), Some("steam:620".into()));
        // our marker beats Steam's variable, whichever comes first
        assert_eq!(key_from_environ(b"SteamGameId=620\0MORPHEUS_GAME=local:x\0"), Some("local:x".into()));
        assert_eq!(key_from_environ(b"MORPHEUS_GAME=local:x\0SteamGameId=620\0"), Some("local:x".into()));
        // not a game
        assert_eq!(key_from_environ(b"SteamGameId=0\0"), None);
        assert_eq!(key_from_environ(b"SteamGameId=abc\0"), None);
        assert_eq!(key_from_environ(b"MORPHEUS_GAMEX=1\0MORPHEUS_GAME=\0"), None);
        assert_eq!(key_from_environ(b""), None);
    }

    #[test]
    fn start_time_is_field_22() {
        let stat = "123 (my (odd) name) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 99999 20";
        assert_eq!(starttime_from_stat(stat), Some(99999));
    }

    #[test]
    fn stat_state_survives_odd_names() {
        assert_eq!(state_from_stat("123 (sleep) S 1 123"), Some('S'));
        assert_eq!(state_from_stat("123 (we ird) name) T 1 123"), Some('T'));
        assert_eq!(state_from_stat("garbage"), None);
    }

    #[test]
    fn freeze_and_thaw_a_real_process() {
        let key = format!("local:test-{}", std::process::id());
        let mut child = Command::new("sleep")
            .arg("30")
            .env(MARKER, &key)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("sleep");
        let wait_for = |stopped: bool| {
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(3) {
                if let Some(p) = scan().get(&key) {
                    if !p.is_empty() && p.iter().all(|p| p.stopped == stopped) {
                        return true;
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            false
        };
        assert!(wait_for(false), "game process not found");
        assert_eq!(set_suspended(&key, true), Ok(1));
        assert!(wait_for(true), "process did not stop");
        assert_eq!(set_suspended(&key, false), Ok(1));
        assert!(wait_for(false), "process did not resume");
        child.kill().ok();
        child.wait().ok();
        assert!(set_suspended(&key, true).is_err());
    }
}
