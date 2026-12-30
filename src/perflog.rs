//! Game diagnostics log (`perf.log`, Settings → Advanced → Logs → "Game performance"), for hunting problems like
//! a game that runs choppy after an Alt+Tab. Off by default; with the switch on, one sampler thread per running
//! game writes a few lines every second (the readings live in `perfsys.rs`):
//!
//! * game CPU use (all threads) and its busiest thread (a game stuck on one thread shows ~100% there),
//! * GPU busy % and shader clock (AMD sysfs; nothing is written when the GPU doesn't expose them),
//! * whether the game window has the focus, and every change of that,
//! * new lines of the game's `OptiScaler.log` that mention swapchains, resizes, fullscreen, focus or upscalers
//!   (found through the game's working directory),
//! * Morpheus's own focus nudges (see `windows.rs`).
//!
//! It costs a few small file reads per sample (and, on KDE, one KWin query to tell who has the focus), so it is
//! meant to be switched on for a test and off again.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::advanced::{perf_log, PERF_ON};
use crate::perfsys;
use crate::perfwait;

fn watched() -> &'static Mutex<HashSet<String>> {
    static M: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// Called with every poll of the running games. Starts the sampler of a game that has none.
pub fn watch(live: &[String], enabled: bool) {
    PERF_ON.store(enabled, Ordering::Relaxed);
    let mut set = watched().lock().unwrap_or_else(|e| e.into_inner());
    set.retain(|k| live.contains(k));
    if !enabled {
        return;
    }
    for key in live {
        if set.insert(key.clone()) {
            let key = key.clone();
            std::thread::spawn(move || {
                sampler(&key);
                watched().lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
            });
        }
    }
}

/// (thread id, name, user + system ticks) of every thread of a process.
fn thread_ticks(pid: u32) -> Vec<(u32, String, u64)> {
    let mut v = Vec::new();
    let Ok(rd) = std::fs::read_dir(format!("/proc/{pid}/task")) else { return v };
    for e in rd.flatten() {
        let Some(tid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/task/{tid}/stat")) else { continue };
        let (Some(open), Some(close)) = (stat.find('('), stat.rfind(')')) else { continue };
        let name = stat[open + 1..close].to_string();
        let rest: Vec<&str> = stat[close + 1..].split_whitespace().collect();
        let (Some(u), Some(s)) = (rest.get(11), rest.get(12)) else { continue };
        v.push((tid, name, u.parse::<u64>().unwrap_or(0) + s.parse::<u64>().unwrap_or(0)));
    }
    v
}

/// (GPU busy %, shader clock in MHz) of the first card that reports its load.
fn gpu() -> Option<(u32, Option<u32>)> {
    for i in 0..4 {
        let d = format!("/sys/class/drm/card{i}/device");
        let Ok(b) = std::fs::read_to_string(format!("{d}/gpu_busy_percent")) else { continue };
        let busy = b.trim().parse::<u32>().ok()?;
        let sclk = std::fs::read_to_string(format!("{d}/pp_dpm_sclk")).ok().and_then(|t| {
            let l = t.lines().find(|l| l.contains('*'))?;
            let m = l.split_whitespace().nth(1)?;
            m.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().ok()
        });
        return Some((busy, sclk));
    }
    None
}

/// The game's OptiScaler.log, found through the working directory of its processes (Proton starts the game in
/// its own folder).
fn find_opti_log(pids: &[u32]) -> Option<PathBuf> {
    for p in pids {
        let Ok(cwd) = std::fs::read_link(format!("/proc/{p}/cwd")) else { continue };
        let mut dirs = vec![cwd.clone(), cwd.join("OptiScaler")];
        if let Some(parent) = cwd.parent() {
            dirs.push(parent.to_path_buf());
        }
        for d in dirs {
            let f = d.join("OptiScaler.log");
            if f.is_file() {
                return Some(f);
            }
        }
    }
    None
}

const WORDS: [&str; 12] = ["swapchain", "resiz", "fullscreen", "focus", "upscaler", "fsr", "xess", "dlss", "recreat", "release", "reset", "mode"];

fn interesting(line: &str) -> bool {
    let l = line.to_ascii_lowercase();
    WORDS.iter().any(|w| l.contains(w))
}

/// The lines added to a log since `offset` that `interesting` accepts (at most the last 40).
fn new_lines(path: &PathBuf, offset: &mut u64) -> Vec<String> {
    let Ok(mut f) = std::fs::File::open(path) else { return Vec::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len < *offset {
        *offset = 0; // the file was started over
    }
    if len == *offset {
        return Vec::new();
    }
    const CAP: u64 = 256 * 1024;
    let start = if len - *offset > CAP { len - CAP } else { *offset };
    if f.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::new();
    let _ = Read::take(&mut f, CAP + 1).read_to_end(&mut buf);
    *offset = len;
    let mut out: Vec<String> = String::from_utf8_lossy(&buf).lines().filter(|l| interesting(l)).map(|l| l.trim().chars().take(200).collect()).collect();
    if out.len() > 40 {
        out.drain(..out.len() - 40);
    }
    out
}

fn sampler(key: &str) {
    let mut tck = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as f64;
    if tck <= 0.0 {
        tck = 100.0;
    }
    let mut prev: HashMap<(u32, u32), u64> = HashMap::new();
    let mut last = Instant::now();
    let mut gone = 0u32;
    let mut front: Option<Option<bool>> = None;
    let mut opti: Option<(PathBuf, u64)> = None;
    let mut opti_tries = 0u32;
    let mut tick = 0u32;
    let mut sys = perfsys::System::new();
    let mut frames = perfsys::Frames::new();
    let mut tally = perfsys::Tally::default();
    let mut libs = String::new();
    let watch = perfwait::Watch::start();
    let mut disks = perfwait::Disks::default();
    let mut shaders = perfwait::Shaders::default();
    let mut versions = false;
    perf_log(&format!(
        "[{key}] sampling starts (session {}, desktop {})",
        std::env::var("XDG_SESSION_TYPE").unwrap_or_default(),
        std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()
    ));
    for l in perfsys::header() {
        perf_log(&format!("[{key}] system: {l}"));
    }
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if !PERF_ON.load(Ordering::Relaxed) {
            return;
        }
        let (pids, _) = crate::procs::game_pids_split(key);
        if pids.is_empty() {
            gone += 1;
            if gone >= 15 {
                for l in tally.summary() {
                    perf_log(&format!("[{key}] summary: {l}"));
                }
                perf_log(&format!("[{key}] the game is gone, sampling ends"));
                return;
            }
            continue;
        }
        gone = 0;
        tick += 1;
        let dt = last.elapsed().as_secs_f64().max(0.001);
        last = Instant::now();
        let mut total = 0u64;
        let mut threads: Vec<(f64, String)> = Vec::new();
        let mut cur: HashMap<(u32, u32), u64> = HashMap::new();
        for &p in &pids {
            for (tid, name, t) in thread_ticks(p) {
                if let Some(old) = prev.get(&(p, tid)) {
                    let d = t.saturating_sub(*old);
                    total += d;
                    if d > 0 {
                        threads.push((d as f64 / tck / dt * 100.0, name));
                    }
                }
                cur.insert((p, tid), t);
            }
        }
        prev = cur;
        threads.sort_by(|a, b| b.0.total_cmp(&a.0));
        // asking who has the focus costs a KWin query, so only every third second
        if tick % 3 == 1 {
            let f = crate::windows::game_in_front(&pids);
            if front != Some(f) {
                perf_log(&format!("[{key}] focus: the game window is {}", match f { Some(true) => "IN FRONT", Some(false) => "NOT in front", None => "unknown (can't be told)" }));
                front = Some(f);
            }
        }
        // the first pass only takes the starting values of every counter
        let s = sys.sample(&pids, dt, tck);
        let fr = frames.read(&pids);
        watch.set_pids(&pids);
        let (waits, disk, grown) = (watch.take(), disks.sample(), shaders.sample());
        if tick > 1 {
            let cpu = total as f64 / tck / dt * 100.0;
            let g = match gpu() {
                Some((b, Some(c))) => format!(" gpu={b}% sclk={c}MHz"),
                Some((b, None)) => format!(" gpu={b}%"),
                None => String::new(),
            };
            let top = threads.first().map_or(0.0, |t| t.0);
            let list: Vec<String> = threads.iter().take(4).map(|(p, n)| format!("{n}({p:.0}%)")).collect();
            perf_log(&format!("[{key}] cpu={cpu:.0}% busiest_thread={}{g} procs={}", list.first().map_or("-", String::as_str), pids.len()));
            if let Some(f) = &fr {
                perf_log(&format!("[{key}] frames: {}", f.text()));
            }
            perf_log(&format!("[{key}] threads: {}", list.join(" ")));
            for l in &s.lines {
                perf_log(&format!("[{key}] {l}"));
            }
            // the details of a second with a freeze (or of every second when frame times are unknown)
            if fr.as_ref().is_none_or(|f| f.slow > 0) {
                for l in waits.iter().chain(&disk).chain(&grown) {
                    perf_log(&format!("[{key}] freeze: {l}"));
                }
            }
            tally.add(&s, fr.as_ref(), gpu().map(|g| g.0), top);
        }
        if tick == 15 && !frames.seen {
            perf_log(&format!("[{key}] frames: none. The frame time layer is not in this game (switch the log on before starting it; for Steam games close Steam once first)"));
        }
        if tick % 10 == 5 {
            let now = perfsys::game_setup(&pids);
            if now != libs {
                for l in now.lines() {
                    perf_log(&format!("[{key}] setup: {l}"));
                }
                libs = now;
            }
        }
        // the game's variables are only there once it has started for real
        if tick % 5 == 0 {
            if let Some(l) = shaders.find(&pids) {
                perf_log(&format!("[{key}] system: {l}"));
            }
            if !versions && tick >= 15 {
                versions = true;
                for l in perfwait::versions(&pids) {
                    perf_log(&format!("[{key}] system: {l}"));
                }
            }
        }
        if tick % 30 == 0 {
            for l in perfsys::kernel_errors(30) {
                perf_log(&format!("[{key}] kernel: {l}"));
            }
        }
        if opti.is_none() && opti_tries < 30 && tick % 3 == 0 {
            opti_tries += 1;
            if let Some(p) = find_opti_log(&pids) {
                perf_log(&format!("[{key}] OptiScaler log found: {}", p.display()));
                opti = Some((p, 0));
            } else if opti_tries == 30 {
                perf_log(&format!("[{key}] no OptiScaler.log next to the game (no OptiScaler, or it logs elsewhere)"));
            }
        }
        if let Some((p, off)) = opti.as_mut() {
            for l in new_lines(p, off) {
                perf_log(&format!("[{key}] optiscaler: {l}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_swapchain_style_lines_are_kept() {
        assert!(interesting("[12:00] Swapchain resized to 2560x1440"));
        assert!(interesting("FSR upscaler created"));
        assert!(!interesting("[12:00] Hooking vkQueueSubmit"));
    }

    #[test]
    fn new_lines_reads_only_what_was_added() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("OptiScaler.log");
        std::fs::write(&p, "boring\nswapchain created\n").unwrap();
        let mut off = 0;
        assert_eq!(new_lines(&p, &mut off), vec!["swapchain created".to_string()]);
        assert!(new_lines(&p, &mut off).is_empty());
        std::fs::write(&p, "boring\nswapchain created\nfullscreen lost\n").unwrap();
        assert_eq!(new_lines(&p, &mut off), vec!["fullscreen lost".to_string()]);
    }
}
