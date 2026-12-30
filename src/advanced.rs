//! Settings → Advanced: the log files Morpheus (and its helper scripts) write, and shortcuts to the
//! folders it keeps things in.

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Only the end of a log is shown: this many bytes, then at most this many lines.
const TAIL_BYTES: u64 = 64 * 1024;
const TAIL_LINES: usize = 300;

fn base(d: Option<PathBuf>) -> PathBuf {
    d.unwrap_or_else(|| PathBuf::from(".")).join("morpheus")
}

/// (id, name, file). The id is what Settings → Advanced → Logs switches on and off; `PERF_ID` is the diagnostics
/// log, which has its own older setting.
pub fn logs() -> Vec<(&'static str, &'static str, PathBuf)> {
    let data = base(dirs::data_dir());
    vec![
        ("compat", "Proton-Morpheus compatibility tool", crate::compat::data_dir().join("compat.log")),
        ("gov", "Upscaler / tweaks launcher", data.join("morpheus-gov.log")),
        ("steam-direct", "Steam launch options", data.join("steam-direct.log")),
        ("launch", "Game launch (timing)", crate::launchlog::path()),
        ("trainer", "Trainer", crate::launch::trainer_log_path()),
        ("overlay", "In-game overlay", overlay_log_path()),
        (PERF_ID, "Game performance (diagnostics)", perf_log_path()),
        ("achievements", "Achievements", base(dirs::cache_dir()).join("achievements.log")),
        ("rcjit", "RCJIT build", crate::rcjit::build_dir().join("build.log")),
    ]
}

/// The id of the diagnostics log in `logs()`; its switch is `Settings::perf_log`.
pub const PERF_ID: &str = "perf";

// ---- which logs are switched off ----------------------------------------------------------------

fn off_set() -> &'static Mutex<HashSet<String>> {
    static M: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// Whether the log with this id may be written (all of them may, until Settings → Advanced switches one off).
pub fn log_enabled(id: &str) -> bool {
    !off_set().lock().map(|s| s.contains(id)).unwrap_or(false)
}

/// Where the switched-off logs leave a marker file, for the shell scripts that write their own log
/// (`morpheus-proton.sh`, `morpheus-gov.sh`): they skip their log when `<this folder>/<id>` exists.
pub fn off_marker_dir() -> PathBuf {
    base(dirs::data_dir()).join("logs-off")
}

/// Takes the list of switched-off log ids from the settings: the Rust writers check it in memory, the scripts
/// check the marker files. Safe to call again whenever the list changes.
pub fn apply_log_switches(off: &[String]) {
    if let Ok(mut s) = off_set().lock() {
        *s = off.iter().cloned().collect();
    }
    let dir = off_marker_dir();
    for (id, _, _) in logs() {
        let f = dir.join(id);
        if off.iter().any(|o| o == id) {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(&f, b"");
        } else {
            let _ = std::fs::remove_file(&f);
        }
    }
}

// ---- overlay log ------------------------------------------------------------------------------

/// What the in-game overlay did: when it opened and closed, which processes it counted as the game (and which it left
/// out as the trainer), and what KWin reported about the windows (fullscreen / above / active, the panel's place).
pub fn overlay_log_path() -> PathBuf {
    base(dirs::data_dir()).join("overlay.log")
}

/// Above this the file is cut back to its newest half.
const OVERLAY_LOG_MAX: u64 = 256 * 1024;

pub fn time_stamp() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    // SAFETY: localtime_r only writes into the tm we give it.
    unsafe {
        let t = now.as_secs() as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        format!("{:02}:{:02}:{:02}.{:03}", tm.tm_hour, tm.tm_min, tm.tm_sec, now.subsec_millis())
    }
}

/// The game diagnostics log (`perflog.rs`), written only while its switch is on.
pub fn perf_log_path() -> PathBuf {
    base(dirs::data_dir()).join("perf.log")
}

/// Where the frame limiter layer leaves frame times while the diagnostics log is on.
pub fn frames_dir() -> PathBuf {
    base(dirs::data_dir()).join("frames")
}

/// The diagnostics log is detailed (about 2 MB an hour); past this size it moves to `perf.log.old`.
const PERF_LOG_MAX: u64 = 16 * 1024 * 1024;

/// Whether the diagnostics log is switched on (Settings → Advanced → Logs).
pub static PERF_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Adds a line to the diagnostics log; does nothing while it is switched off.
pub fn perf_log(msg: &str) {
    use std::io::Write;
    if !PERF_ON.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let p = perf_log_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > PERF_LOG_MAX) {
        let _ = std::fs::rename(&p, p.with_extension("log.old"));
    }
    let stamp = time_stamp();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        for line in msg.lines() {
            let _ = writeln!(f, "{stamp}  {line}");
        }
    }
}

/// The controller log: what was pressed and what the window did with it.
pub fn pad_log_path() -> PathBuf {
    base(dirs::data_dir()).join("pad.log")
}

/// Set from Settings → Controller.
pub static PAD_LOG_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn pad_log(msg: &str) {
    use std::io::Write;
    if cfg!(test) || !PAD_LOG_ON.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let p = pad_log_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > OVERLAY_LOG_MAX) {
        if let Ok(t) = tail(&p) {
            let _ = std::fs::write(&p, format!("{t}\n"));
        }
    }
    let stamp = time_stamp();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = writeln!(f, "{stamp}  {msg}");
    }
}

/// Adds one line (or several) to the overlay log. Never fails the caller.
pub fn overlay_log(msg: &str) {
    use std::io::Write;
    if !log_enabled("overlay") {
        return;
    }
    let p = overlay_log_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > OVERLAY_LOG_MAX) {
        if let Ok(t) = tail(&p) {
            let _ = std::fs::write(&p, format!("{t}\n"));
        }
    }
    let stamp = time_stamp();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        for line in msg.lines() {
            let _ = writeln!(f, "{stamp}  {line}");
        }
    }
}

/// The `morpheus-overlay:` lines KWin's scripts printed in the last `secs` seconds (the journal is where KWin puts a
/// script's `print`). Tries the user journal, then the system one; empty when `journalctl` can't be asked.
pub fn kwin_overlay_lines(secs: u32) -> Vec<String> {
    let since = format!("-{secs}s");
    let mut out: Vec<String> = Vec::new();
    for user in [true, false] {
        let mut c = std::process::Command::new("journalctl");
        if user {
            c.arg("--user");
        }
        c.args(["-b", "--since", &since, "-o", "cat", "--no-pager", "-q"]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let Ok(o) = c.output() else { continue };
        for l in String::from_utf8_lossy(&o.stdout).lines() {
            if let Some(i) = l.find("morpheus-overlay:") {
                let l = l[i..].to_string();
                if !out.contains(&l) {
                    out.push(l);
                }
            }
        }
    }
    out
}

/// Copies what KWin printed for the overlay into the log, or says that nothing could be read.
pub fn overlay_log_kwin(secs: u32) {
    let lines = kwin_overlay_lines(secs);
    if lines.is_empty() {
        overlay_log("KWin printed nothing for the overlay (not KDE, or journalctl can't be read)");
    } else {
        overlay_log(&lines.iter().map(|l| format!("kwin  {l}")).collect::<Vec<_>>().join("\n"));
    }
}

/// (name, folder)
pub fn folders() -> Vec<(&'static str, PathBuf)> {
    let data = base(dirs::data_dir());
    let mut v = vec![
        ("Settings", base(dirs::config_dir())),
        ("Data", data.clone()),
        ("Cache", base(dirs::cache_dir())),
        ("Game prefixes", data.join("prefixes")),
        ("Covers", data.join("covers")),
        ("Trainers", crate::trainer::root()),
        ("ReShade", data.join("reshade")),
        ("RCJIT", crate::rcjit::data_dir()),
        ("Compatibility tool data", crate::compat::data_dir()),
        ("Proton logs (PROTON_LOG=1)", proton_log_dir()),
    ];
    if let Some(d) = crate::compat::tool_dir() {
        v.push(("Proton-Morpheus in Steam", d));
    }
    if let Some(r) = crate::steam::steam_roots().into_iter().next() {
        v.push(("Steam", r.clone()));
        v.push(("Steam logs", r.join("logs")));
    }
    v
}

/// Where Proton writes its `steam-<appid>.log` (PROTON_LOG=1): `$PROTON_LOG_DIR`, else the home folder.
pub fn proton_log_dir() -> PathBuf {
    std::env::var_os("PROTON_LOG_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// A game's Proton log, when PROTON_LOG=1 has made one.
pub fn proton_log_file(appid: u32) -> PathBuf {
    proton_log_dir().join(format!("steam-{appid}.log"))
}

/// The last lines of a file. Bytes that are not UTF-8 are replaced, not refused.
pub fn tail(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let start = len.saturating_sub(TAIL_BYTES);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    f.take(TAIL_BYTES).read_to_end(&mut buf)?;
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<&str> = text.lines().collect();
    // starting mid-file, the first line is most likely cut off
    if start > 0 && lines.len() > 1 {
        lines.remove(0);
    }
    let skip = lines.len().saturating_sub(TAIL_LINES);
    Ok(lines[skip..].join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_keeps_the_last_lines() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.log");
        let text: String = (0..20_000).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&p, text).unwrap();
        let t = tail(&p).unwrap();
        assert_eq!(t.lines().count(), TAIL_LINES);
        assert!(t.ends_with("line 19999"));
        assert!(t.starts_with("line 19700"));
    }

    #[test]
    fn tail_of_a_missing_file_is_an_error() {
        assert!(tail(Path::new("/nonexistent/x.log")).is_err());
    }
}
