//! Launch timing log: `~/.local/share/morpheus/launch.log` (Settings → Advanced → Logs → "Game launch (timing)").
//!
//! Always on (a few dozen short lines per Play). It answers "why does my game take so long to start?" by
//! splitting the wait into the part that is Morpheus's (work done before the game process exists), the part
//! that is Proton's (prefix upgrade, container start, wineserver, ...) and the part that is the game's own
//! loading (CPU / disk use while it starts), and by recording the things that usually make it slow
//! (game folder on NTFS / a network share, debug variables inherited from the shell, a prefix that is
//! being upgraded).
//!
//! Read it top to bottom after one Play:
//!   * `+ total ms ( step ms )` lines: the time Morpheus itself spent before spawning. A step marked SLOW took 100 ms or more.
//!   * `watch` lines: what happened after the spawn, with the time since it. Each new process of the game is
//!     listed once (reaper, pv-bwrap, proton, wineserver, the game's .exe, ...), then every 5 s the CPU use and
//!     the disk read rate of all the game's processes.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub fn path() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/launch.log")
}

/// Above this the file is cut back to its newest part.
const MAX_BYTES: u64 = 256 * 1024;
/// A step slower than this is flagged.
const SLOW: Duration = Duration::from_millis(100);
/// How long a launched game is watched.
const WATCH_FOR: Duration = Duration::from_secs(240);

/// Adds one line (or several) to the launch log. Never fails the caller.
pub fn log(msg: &str) {
    if !crate::advanced::log_enabled("launch") {
        return;
    }
    let p = path();
    if let Some(d) = p.parent() {
        let _ = fs::create_dir_all(d);
    }
    if fs::metadata(&p).is_ok_and(|m| m.len() > MAX_BYTES) {
        if let Ok(t) = crate::advanced::tail(&p) {
            let _ = fs::write(&p, format!("{t}\n"));
        }
    }
    let stamp = crate::advanced::time_stamp();
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&p) {
        for line in msg.lines() {
            let _ = writeln!(f, "{stamp}  {line}");
        }
    }
}

/// Times the steps of one launch on the calling thread.
pub struct Timer {
    start: Instant,
    last: Instant,
}

impl Timer {
    pub fn new(header: &str) -> Timer {
        log(&format!("──── {header}"));
        inherited_env();
        let now = Instant::now();
        Timer { start: now, last: now }
    }

    /// Logs how long it has been since the start and since the previous step.
    pub fn step(&mut self, what: &str) {
        let now = Instant::now();
        let (total, d) = (now - self.start, now - self.last);
        self.last = now;
        let slow = if d >= SLOW { "   <-- SLOW" } else { "" };
        log(&format!("  +{:>6} ms ({:>5} ms)  {what}{slow}", total.as_millis(), d.as_millis()));
    }
}

/// Variables inherited from whatever started Morpheus that slow Proton / Wine down or change how it starts.
fn inherited_env() {
    const WATCHED: &[&str] = &[
        "PROTON_LOG", "WINEDEBUG", "PROTON_DUMP_DEBUG_COMMANDS", "DXVK_LOG_LEVEL", "DXVK_HUD", "VKD3D_DEBUG", "VKD3D_SHADER_DEBUG",
        "PROTON_NO_ESYNC", "PROTON_NO_FSYNC", "PROTON_USE_WINED3D", "PROTON_FORCE_LARGE_ADDRESS_AWARE", "RADV_DEBUG", "MESA_DEBUG",
        "MESA_SHADER_CACHE_DISABLE", "__GL_SHADER_DISK_CACHE", "DXVK_STATE_CACHE", "LD_PRELOAD", "WINEESYNC", "WINEFSYNC",
    ];
    let set: Vec<String> = WATCHED
        .iter()
        .filter_map(|k| std::env::var(k).ok().map(|v| format!("{k}={}", v.chars().take(80).collect::<String>())))
        .collect();
    if !set.is_empty() {
        log(&format!("  env inherited by the game: {}", set.join("  ")));
    }
}

/// The file system a path lives on. NTFS / exFAT / FAT / network shares are the classic cause of very
/// slow Proton starts and loads (no real permissions, slow small-file access, no fsync-friendly I/O).
pub fn fs_of(path: &Path) -> Option<(String, String, String)> {
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = fs::read_to_string("/proc/self/mountinfo").ok()?;
    let mut best: Option<(usize, String, String, String)> = None;
    for line in text.lines() {
        // 36 35 98:0 /root /mnt/games rw,noatime shared:1 - ext4 /dev/sda1 rw,errors=remount-ro
        let Some((left, right)) = line.split_once(" - ") else { continue };
        let l: Vec<&str> = left.split(' ').collect();
        let r: Vec<&str> = right.split(' ').collect();
        if l.len() < 6 || r.len() < 3 {
            continue;
        }
        let mount = l[4].replace("\\040", " ");
        if real.starts_with(&mount) && best.as_ref().is_none_or(|(n, ..)| mount.len() >= *n) {
            best = Some((mount.len(), mount, r[0].to_string(), r[1].to_string()));
        }
    }
    best.map(|(_, mount, fstype, dev)| (mount, fstype, dev))
}

/// Logs the file system of a folder, and warns for the ones that are known to be slow.
pub fn storage(what: &str, path: &Path) {
    match fs_of(path) {
        Some((mount, fstype, dev)) => {
            let warn = match fstype.as_str() {
                "ntfs" | "ntfs3" | "fuseblk" | "exfat" | "vfat" | "msdos" => "   <-- NTFS/exFAT/FAT: expect slow starts and loads, keep games and prefixes on ext4/btrfs/xfs",
                "nfs" | "nfs4" | "cifs" | "smb3" | "fuse.sshfs" | "9p" | "fuse.rclone" => "   <-- network file system: expect slow starts and loads",
                _ => "",
            };
            log(&format!("  {what}: {} on {dev} ({fstype}, mounted at {mount}){warn}", path.display()));
        }
        None => log(&format!("  {what}: {} (file system unknown)", path.display())),
    }
}

/// `CURRENT_PREFIX_VERSION = "..."` from Proton's `proton` script.
fn prefix_version_of(proton: &Path) -> Option<String> {
    let text = fs::read_to_string(proton.join("proton")).ok()?;
    text.lines().find_map(|l| {
        let rest = l.trim().strip_prefix("CURRENT_PREFIX_VERSION")?.trim_start().strip_prefix('=')?;
        let v = rest.trim().trim_matches(|c| c == '"' || c == '\'');
        if v.is_empty() { None } else { Some(v.to_string()) }
    })
}

/// A prefix that was made by an older Proton than the one starting now is upgraded on this launch (it
/// copies and rewrites a lot, and can take a minute). Logs which of the two it is.
pub fn prefix_state(data: &Path, proton: &Path) {
    let first = |p: PathBuf| fs::read_to_string(p).ok().and_then(|t| t.lines().next().map(|l| l.trim().to_string()));
    let have = first(data.join("version"));
    // The prefix's `version` file holds the prefix version constant of Proton's `proton` script
    // (CURRENT_PREFIX_VERSION), not the build id in Proton's own `version` file. Comparing it with the build id
    // always looked like "a different Proton" and logged a prefix upgrade that never happened.
    let want = prefix_version_of(proton).or_else(|| first(proton.join("version")));
    let pfx = data.join("pfx");
    let msg = match (&have, &want) {
        _ if !pfx.is_dir() => "no prefix yet: Proton creates it now (first start of this game under Proton: slow, once)".to_string(),
        (Some(h), Some(w)) if h == w => format!("prefix is current ({h})"),
        (Some(h), Some(w)) => format!("prefix was made by a different Proton ({h}) than the one starting now ({w}): Proton upgrades the prefix on this launch, which is slow"),
        (None, _) => "prefix has no version file: Proton may rebuild it".to_string(),
        (_, None) => "this Proton has no version file".to_string(),
    };
    log(&format!("  prefix {}: {msg}", data.display()));
    // pfx.lock stays in every prefix for good; it only matters while a process has it open
    let lock = data.join("pfx.lock");
    if lock.exists() {
        let holders = pids_with_open(&lock);
        if !holders.is_empty() {
            log(&format!("  prefix pfx.lock is open in process(es) {holders:?}: another Proton start is using this prefix, this launch waits for it"));
        }
    }
}

fn clock_ticks() -> f64 {
    // SAFETY: sysconf has no memory-safety requirements.
    let t = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if t > 0 { t as f64 } else { 100.0 }
}

/// utime + stime of a process, in clock ticks (fields 14 and 15 of /proc/<pid>/stat).
fn cpu_ticks(pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &stat[stat.rfind(')')? + 1..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    Some(f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?)
}

/// `read_bytes` of /proc/<pid>/io: bytes the process made the disk read (page-cache hits don't count).
fn disk_read_bytes(pid: u32) -> Option<u64> {
    let io = fs::read_to_string(format!("/proc/{pid}/io")).ok()?;
    io.lines().find_map(|l| l.strip_prefix("read_bytes:")).and_then(|v| v.trim().parse().ok())
}

/// Processes that have `path` open right now.
fn pids_with_open(path: &Path) -> Vec<u32> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir("/proc") else { return out };
    for e in rd.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else { continue };
        if fds.flatten().any(|f| fs::read_link(f.path()).is_ok_and(|t| t == path)) {
            out.push(pid);
        }
    }
    out
}

/// What a process is blocked in: its state and kernel wait channel, and the lock files it has open.
fn stall_info(pid: u32) -> String {
    let state = fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|st| st.get(st.rfind(')')? + 2..)?.chars().next())
        .unwrap_or('?');
    let wchan = fs::read_to_string(format!("/proc/{pid}/wchan")).unwrap_or_default();
    let locks: Vec<String> = fs::read_dir(format!("/proc/{pid}/fd"))
        .map(|rd| {
            rd.flatten()
                .filter_map(|f| fs::read_link(f.path()).ok())
                .map(|t| t.display().to_string())
                .filter(|t| t.ends_with(".lock") || t.ends_with("/lock"))
                .collect()
        })
        .unwrap_or_default();
    let fds: Vec<String> = if comm(pid).starts_with("python") {
        fs::read_dir(format!("/proc/{pid}/fd"))
            .map(|rd| {
                rd.flatten()
                    .filter_map(|f| fs::read_link(f.path()).ok())
                    .map(|t| t.display().to_string())
                    .filter(|t| t.starts_with("socket:") || t.starts_with("/home") || t.starts_with("/tmp") || t.starts_with("/run"))
                    .take(10)
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let fds = if fds.is_empty() { String::new() } else { format!(", open: {}", fds.join(" ")) };
    format!("state {state}, waiting in {}{fds}{}", if wchan.trim().is_empty() || wchan.trim() == "0" { "-" } else { wchan.trim() }, if locks.is_empty() { String::new() } else { format!(", has open {}", locks.join(", ")) })
}

fn comm(pid: u32) -> String {
    fs::read_to_string(format!("/proc/{pid}/comm")).map(|c| c.trim().to_string()).unwrap_or_default()
}

fn cmdline(pid: u32) -> String {
    let raw = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let text = String::from_utf8_lossy(&raw).replace('\0', " ");
    let text = text.trim();
    if text.chars().count() > 160 { format!("{}…", text.chars().take(160).collect::<String>()) } else { text.to_string() }
}

/// Watches a game that was just started and logs what happens to it: every new process of the game (with the time
/// since the spawn), the first process that runs the game's own program, the CPU use and disk reads every 5 s, and
/// when the last process ends. `exe_name` is the game's program file name, when known (Instant Play).
pub fn watch(key: String, name: String, spawned: Instant, exe_name: Option<String>, how: &str) {
    let how = how.to_string();
    std::thread::spawn(move || {
        log(&format!("watch {name} ({key}, {how}): started"));
        let want = exe_name.map(|e| e.to_ascii_lowercase()).filter(|e| !e.is_empty());
        let mut known: HashSet<u32> = HashSet::new();
        let mut shown = 0usize;
        let mut first_seen = false;
        let mut exe_seen = false;
        let mut warned_none = false;
        let mut prev: HashMap<u32, (u64, u64)> = HashMap::new(); // pid -> (cpu ticks, disk bytes)
        let mut last_report = Instant::now();
        let mut stall_dumps = 0u32;
        let mut last_dump_slot = u64::MAX;
        let ticks = clock_ticks();
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let since = spawned.elapsed();
            let at = format!("{:>6.2} s", since.as_secs_f64());
            if since > WATCH_FOR {
                log(&format!("watch {name}: {at}  stopped watching ({} s passed)", WATCH_FOR.as_secs()));
                return;
            }
            let pids = crate::procs::game_pids(&key);
            if pids.is_empty() {
                if first_seen {
                    log(&format!("watch {name}: {at}  all processes of the game have ended"));
                    return;
                }
                if !warned_none && since > Duration::from_secs(30) {
                    warned_none = true;
                    log(&format!("watch {name}: {at}  still no process of the game after 30 s (Steam is starting it, or it never started)"));
                }
                continue;
            }
            if !first_seen {
                first_seen = true;
                log(&format!("watch {name}: {at}  first process of the game appeared"));
            }
            for &pid in &pids {
                if !known.insert(pid) {
                    continue;
                }
                let (c, cl) = (comm(pid), cmdline(pid));
                if shown < 60 {
                    shown += 1;
                    log(&format!("watch {name}: {at}  process {pid} {c}: {cl}"));
                }
                // Proton's own command line names the exe too: it is the game only once Wine runs it
                let launcher = ["/proton ", "pressure-vessel", "morpheus-gov", "bgmod", "_v2-entry-point", "gamemoderun"].iter().any(|m| cl.contains(m));
                if !exe_seen && !launcher && want.as_ref().is_some_and(|w| cl.to_ascii_lowercase().replace('\\', "/").contains(w.as_str())) {
                    exe_seen = true;
                    log(&format!("watch {name}: {at}  >>> the game's own program is running now (everything before this was start-up)"));
                }
            }
            if last_report.elapsed() >= Duration::from_secs(5) && since < Duration::from_secs(150) {
                let dt = last_report.elapsed().as_secs_f64();
                last_report = Instant::now();
                let (mut cpu, mut disk) = (0u64, 0u64);
                let mut now: HashMap<u32, (u64, u64)> = HashMap::new();
                for &pid in &pids {
                    let (t, b) = (cpu_ticks(pid).unwrap_or(0), disk_read_bytes(pid).unwrap_or(0));
                    let (pt, pb) = prev.get(&pid).copied().unwrap_or((t, b));
                    cpu += t.saturating_sub(pt);
                    disk += b.saturating_sub(pb);
                    now.insert(pid, (t, b));
                }
                prev = now;
                let cpu_pct = cpu as f64 / ticks / dt * 100.0;
                log(&format!(
                    "watch {name}: {at}  {} processes, CPU {:.0}% of one core, disk reads {:.1} MB/s",
                    pids.len(),
                    cpu_pct,
                    disk as f64 / 1_048_576.0 / dt
                ));
                // Start-up that sits idle: say what each process is blocked in (every 10 s of idling, at most 4 times)
                if !exe_seen && cpu_pct < 3.0 && since > Duration::from_secs(9) && stall_dumps < 4 && since.as_secs() / 10 != last_dump_slot {
                    stall_dumps += 1;
                    last_dump_slot = since.as_secs() / 10;
                    log(&format!("watch {name}: {at}  start-up is idle, what the processes wait for:"));
                    for &pid in pids.iter().filter(|&&p| comm(p) != "sleep") {
                        log(&format!("watch {name}:     {pid} {}: {}  [{}]", comm(pid), cmdline(pid).chars().take(90).collect::<String>(), stall_info(pid)));
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_system_of_a_folder_is_found() {
        let (mount, fstype, _) = fs_of(Path::new("/")).expect("/ is mounted");
        assert_eq!(mount, "/");
        assert!(!fstype.is_empty());
        // the longest mount point wins
        let (m2, ..) = fs_of(Path::new("/proc")).unwrap();
        assert!(m2.len() >= 1);
    }

    #[test]
    fn a_process_can_be_measured() {
        let me = std::process::id();
        assert!(cpu_ticks(me).is_some());
        assert!(!comm(me).is_empty());
    }
}
