//! Everything Morpheus downloads or installs reports here, so the window can show what is going on:
//! a title, the current step, a progress bar when the percentage is known, how long it has been
//! running, and a Cancel button. Programs it runs (curl, flatpak, git ...) are read line by line and
//! their percentages are picked out of what they print.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct Snapshot {
    pub id: u64,
    pub title: String,
    pub stage: String,
    /// 0.0..=1.0 when known.
    pub frac: Option<f32>,
    pub elapsed: Duration,
    pub cancellable: bool,
}

struct Task {
    id: u64,
    title: String,
    stage: String,
    frac: Option<f32>,
    started: Instant,
    cancel: Arc<AtomicBool>,
}

static NEXT: AtomicU64 = AtomicU64::new(1);
static TASKS: Mutex<Vec<Task>> = Mutex::new(Vec::new());

/// A running job. Dropping it (or `finish`) removes it from the list.
pub struct Handle {
    pub id: u64,
    cancel: Arc<AtomicBool>,
}

pub fn begin(title: impl Into<String>) -> Handle {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut t) = TASKS.lock() {
        t.push(Task { id, title: title.into(), stage: "Starting…".into(), frac: None, started: Instant::now(), cancel: cancel.clone() });
    }
    Handle { id, cancel }
}

impl Handle {
    pub fn stage(&self, s: impl Into<String>) {
        let s = s.into();
        if let Ok(mut t) = TASKS.lock() {
            if let Some(x) = t.iter_mut().find(|x| x.id == self.id) {
                x.stage = s;
            }
        }
    }

    pub fn frac(&self, f: Option<f32>) {
        if let Ok(mut t) = TASKS.lock() {
            if let Some(x) = t.iter_mut().find(|x| x.id == self.id) {
                x.frac = f.map(|f| f.clamp(0.0, 1.0));
            }
        }
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if let Ok(mut t) = TASKS.lock() {
            t.retain(|x| x.id != self.id);
        }
    }
}

pub fn cancel(id: u64) {
    if let Ok(t) = TASKS.lock() {
        if let Some(x) = t.iter().find(|x| x.id == id) {
            x.cancel.store(true, Ordering::Relaxed);
        }
    }
}

pub fn snapshot(id: u64) -> Option<Snapshot> {
    all().into_iter().find(|s| s.id == id)
}

pub fn all() -> Vec<Snapshot> {
    let Ok(t) = TASKS.lock() else { return Vec::new() };
    t.iter()
        .map(|x| Snapshot { id: x.id, title: x.title.clone(), stage: x.stage.clone(), frac: x.frac, elapsed: x.started.elapsed(), cancellable: true })
        .collect()
}

pub fn any() -> bool {
    TASKS.lock().is_ok_and(|t| !t.is_empty())
}

pub fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

/// Removes colour codes and the block characters progress bars are drawn with.
fn clean(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // ESC [ ... letter
            if chars.peek() == Some(&'[') {
                chars.next();
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        if c.is_control() || matches!(c, '█' | '▓' | '▒' | '░' | '#' | '=' | '─' | '━') {
            if c == '#' || c == '=' {
                continue;
            }
            continue;
        }
        out.push(c);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "45%" or "45.2%" anywhere in a line.
pub fn percent_in(line: &str) -> Option<f32> {
    let b = line.as_bytes();
    let mut i = b.iter().position(|c| *c == b'%')?;
    loop {
        let mut j = i;
        while j > 0 && (b[j - 1].is_ascii_digit() || b[j - 1] == b'.') {
            j -= 1;
        }
        if j < i {
            if let Ok(v) = line[j..i].parse::<f32>() {
                if (0.0..=100.0).contains(&v) {
                    return Some(v / 100.0);
                }
            }
        }
        i = i + 1 + b[i + 1..].iter().position(|c| *c == b'%')?;
    }
}

fn pump<R: Read + Send + 'static>(mut r: R, tx: mpsc::Sender<String>) {
    std::thread::spawn(move || {
        let (mut buf, mut line) = ([0u8; 4096], Vec::<u8>::new());
        loop {
            match r.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    for &b in &buf[..n] {
                        if b == b'\n' || b == b'\r' {
                            if !line.is_empty() {
                                let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
                                line.clear();
                            }
                        } else {
                            line.push(b);
                        }
                    }
                }
            }
        }
        if !line.is_empty() {
            let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
        }
    });
}

/// Runs a program, feeding what it prints into the task. Err carries the last real message it gave.
/// Stops it when the task is cancelled, or when it prints nothing at all for `stall`.
pub fn run(h: &Handle, cmd: &mut Command, stall: Duration) -> Result<(), String> {
    let name = cmd.get_program().to_string_lossy().rsplit('/').next().unwrap_or("").to_string();
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { format!("{name} isn't installed") } else { format!("{name}: {e}") })?;
    let (tx, rx) = mpsc::channel();
    if let Some(o) = child.stdout.take() {
        pump(o, tx.clone());
    }
    if let Some(e) = child.stderr.take() {
        pump(e, tx.clone());
    }
    drop(tx);
    let mut last_msg = String::new();
    let mut last_output = Instant::now();
    let handle_line = |raw: String, last_msg: &mut String| {
        let line = clean(&raw);
        if line.is_empty() {
            return;
        }
        match percent_in(&line) {
            Some(p) => {
                h.frac(Some(p));
                // keep the words around the number ("Installing 3/5…"), not the bare number
                let words: String = line.split_whitespace().filter(|w| !w.ends_with('%')).collect::<Vec<_>>().join(" ");
                if !words.is_empty() {
                    h.stage(words.chars().take(110).collect::<String>());
                }
            }
            None => {
                h.stage(line.chars().take(110).collect::<String>());
                *last_msg = line;
            }
        }
    };
    loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(l) => {
                last_output = Instant::now();
                handle_line(l, &mut last_msg);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if h.cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("cancelled".into());
        }
        if last_output.elapsed() > stall {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{name} printed nothing for {} minutes, so it was stopped (no connection?)", stall.as_secs() / 60));
        }
    }
    let status = child.wait().map_err(|e| format!("{name}: {e}"))?;
    if status.success() {
        h.frac(Some(1.0));
        Ok(())
    } else if last_msg.is_empty() {
        Err(format!("{name} failed ({status})"))
    } else {
        Err(format!("{name} failed: {last_msg}"))
    }
}

/// Downloads a file with a live percentage. Written to `dest.part` first, so a stop never leaves half a file.
pub fn download(h: &Handle, url: &str, dest: &std::path::Path, what: &str) -> Result<(), String> {
    if let Some(d) = dest.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let part = dest.with_extension("part");
    h.stage(format!("Downloading {what}…"));
    h.frac(None);
    let r = run(
        h,
        Command::new("curl").args(["-fL", "--progress-bar", "--retry", "2", "--connect-timeout", "20", "-A", "Mozilla/5.0 (Morpheus)", "-o"]).arg(&part).arg(url),
        Duration::from_secs(120),
    );
    match r {
        Ok(()) => std::fs::rename(&part, dest).map_err(|e| e.to_string()),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(format!("{what}: {e}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_percentages() {
        assert_eq!(percent_in("######## 45.5%"), Some(0.455));
        assert_eq!(percent_in("Installing 3/5… 40%"), Some(0.40));
        assert_eq!(percent_in("no number"), None);
        assert_eq!(percent_in("100%"), Some(1.0));
    }

    #[test]
    fn cleans_bars() {
        assert_eq!(clean("\u{1b}[1mInstalling\u{1b}[0m ████░░ 40%"), "Installing 40%");
    }
}
