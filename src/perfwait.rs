//! Extra readings for the diagnostics log, to tell what a freeze was waiting for: what the game's main threads
//! were doing (checked 20 times a second), the lowest graphics card clock and power in between, how slow the
//! disk was, whether the shader cache grew, and which Proton, Mesa and game build are in use.
//! A value the system doesn't offer is left out.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn read(p: impl AsRef<Path>) -> String {
    std::fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// What the fast checks saw since the last `take`.
#[derive(Default)]
struct Seen {
    /// thread name -> what it was doing -> how many checks
    threads: BTreeMap<String, BTreeMap<String, u32>>,
    min_clock: Option<u64>,
    min_power: Option<u64>,
    min_busy: Option<u64>,
}

fn low(a: &mut Option<u64>, b: Option<u64>) {
    if let Some(b) = b {
        *a = Some(a.map_or(b, |a| a.min(b)));
    }
}

fn main_thread(name: &str) -> bool {
    ["GameThread", "RenderThread", "RHI"].iter().any(|p| name.starts_with(p))
}

/// "running", or "waiting"/"disk" with the kernel function it waits in.
fn doing(stat: &str, wchan: &str) -> String {
    let state = stat.rfind(')').and_then(|i| stat[i + 1..].split_whitespace().next()).unwrap_or("?");
    let what = match state {
        "R" => return "running".into(),
        "D" => "disk",
        _ => "waiting",
    };
    if wchan.is_empty() || wchan == "0" { what.into() } else { format!("{what}:{wchan}") }
}

/// The card's folder and its sensor folder.
fn card() -> Option<(String, String)> {
    let d = (0..4).map(|i| format!("/sys/class/drm/card{i}/device")).find(|d| Path::new(&format!("{d}/gpu_busy_percent")).exists())?;
    let h = std::fs::read_dir(format!("{d}/hwmon")).ok().and_then(|r| r.flatten().next()).map(|e| e.path().to_string_lossy().into_owned()).unwrap_or_default();
    Some((d, h))
}

/// The fast checks, on a thread of their own until this is dropped.
pub struct Watch {
    pids: Arc<Mutex<Vec<u32>>>,
    seen: Arc<Mutex<Seen>>,
    stop: Arc<AtomicBool>,
}

impl Watch {
    pub fn start() -> Self {
        let w = Self { pids: Default::default(), seen: Default::default(), stop: Default::default() };
        let (pids, seen, stop) = (w.pids.clone(), w.seen.clone(), w.stop.clone());
        std::thread::spawn(move || {
            let card = card();
            let mut threads: Vec<(String, PathBuf)> = Vec::new();
            let mut n = 0u32;
            while !stop.load(Ordering::Relaxed) {
                // the list of threads is looked up once a second
                if n % 20 == 0 || threads.is_empty() {
                    threads.clear();
                    for p in pids.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                        for e in std::fs::read_dir(format!("/proc/{p}/task")).into_iter().flatten().flatten() {
                            let name = read(e.path().join("comm"));
                            if main_thread(&name) {
                                threads.push((name, e.path()));
                            }
                        }
                    }
                }
                n = n.wrapping_add(1);
                let now: Vec<(&String, String)> = threads
                    .iter()
                    .filter_map(|(name, p)| {
                        let stat = read(p.join("stat"));
                        (!stat.is_empty()).then(|| (name, doing(&stat, &read(p.join("wchan")))))
                    })
                    .collect();
                let mut s = seen.lock().unwrap_or_else(|e| e.into_inner());
                for (name, what) in now {
                    *s.threads.entry(name.clone()).or_default().entry(what).or_default() += 1;
                }
                if let Some((d, h)) = &card {
                    let num = |p: String| read(p).parse::<u64>().ok();
                    low(&mut s.min_busy, num(format!("{d}/gpu_busy_percent")));
                    low(&mut s.min_clock, num(format!("{h}/freq1_input")).map(|v| v / 1_000_000));
                    low(&mut s.min_power, num(format!("{h}/power1_average")).or_else(|| num(format!("{h}/power1_input"))).map(|v| v / 1_000_000));
                }
                drop(s);
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        w
    }

    pub fn set_pids(&self, pids: &[u32]) {
        *self.pids.lock().unwrap_or_else(|e| e.into_inner()) = pids.to_vec();
    }

    /// The lines about the time since the last call.
    pub fn take(&self) -> Vec<String> {
        let s = std::mem::take(&mut *self.seen.lock().unwrap_or_else(|e| e.into_inner()));
        lines(s)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn lines(s: Seen) -> Vec<String> {
    let mut out = Vec::new();
    for (name, what) in s.threads {
        let all: u32 = what.values().sum();
        let mut v: Vec<(String, u32)> = what.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        let top: Vec<String> = v.iter().take(4).map(|(w, n)| format!("{w}={}%", n * 100 / all.max(1))).collect();
        out.push(format!("{name}: {}", top.join(" ")));
    }
    let v = |x: Option<u64>| x.map_or("?".to_string(), |x| x.to_string());
    if s.min_busy.is_some() {
        out.push(format!("card lowest: busy={}% clock={}MHz power={}W", v(s.min_busy), v(s.min_clock), v(s.min_power)));
    }
    out
}

/// (reads finished, ms spent reading) of every physical disk.
fn disk_counters(diskstats: &str, real: impl Fn(&str) -> bool) -> BTreeMap<String, (u64, u64)> {
    diskstats
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let name = *w.get(2)?;
            real(name).then_some(())?;
            Some((name.to_string(), (w.get(3)?.parse().ok()?, w.get(6)?.parse().ok()?)))
        })
        .collect()
}

#[derive(Default)]
pub struct Disks(BTreeMap<String, (u64, u64)>);

impl Disks {
    /// How long one read took on average since the last call, for every disk that was read.
    pub fn sample(&mut self) -> Option<String> {
        // a device link means real hardware (not zram, loop or an encrypted mapping)
        let now = disk_counters(&read("/proc/diskstats"), |n| Path::new(&format!("/sys/block/{n}/device")).exists());
        let v: Vec<String> = now
            .iter()
            .filter_map(|(n, (reads, ms))| {
                let (r0, ms0) = self.0.get(n)?;
                let r = reads.saturating_sub(*r0);
                (r > 0).then(|| format!("{n} reads={r} avg_wait={:.1}ms", ms.saturating_sub(*ms0) as f64 / r as f64))
            })
            .collect();
        self.0 = now;
        (!v.is_empty()).then(|| format!("disk: {}", v.join(", ")))
    }
}

/// A variable of the game's processes.
fn env_of(envs: &[Vec<u8>], name: &str) -> Option<String> {
    envs.iter().flat_map(|e| e.split(|b| *b == 0)).find_map(|e| {
        let e = String::from_utf8_lossy(e);
        e.strip_prefix(name)?.strip_prefix('=').map(str::to_string)
    })
}

fn envs(pids: &[u32]) -> Vec<Vec<u8>> {
    pids.iter().filter_map(|p| std::fs::read(format!("/proc/{p}/environ")).ok()).collect()
}

fn size(dir: &Path, depth: u32) -> u64 {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() && depth > 0 => size(&e.path(), depth - 1),
            Ok(m) if m.is_file() => m.len(),
            _ => 0,
        })
        .sum()
}

/// Follows the size of the game's shader cache.
#[derive(Default)]
pub struct Shaders {
    dirs: Vec<PathBuf>,
    last: u64,
}

impl Shaders {
    /// Finds the cache folders in the game's variables. Returns the line with the size at the start.
    pub fn find(&mut self, pids: &[u32]) -> Option<String> {
        if !self.dirs.is_empty() {
            return None;
        }
        let e = envs(pids);
        let mut dirs: Vec<PathBuf> = ["MESA_SHADER_CACHE_DIR", "VKD3D_SHADER_CACHE_PATH", "DXVK_STATE_CACHE_PATH", "AMD_VK_PIPELINE_CACHE_PATH"]
            .iter()
            .filter_map(|v| env_of(&e, v))
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        // a folder inside another one is already counted
        dirs.dedup_by(|a, b| a.starts_with(b));
        if dirs.is_empty() {
            return None;
        }
        self.dirs = dirs;
        self.last = self.total();
        Some(format!("shader cache at start: {}MB in {}", self.last >> 20, self.dirs.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(", ")))
    }

    fn total(&self) -> u64 {
        self.dirs.iter().map(|d| size(d, 4)).sum()
    }

    /// Growth since the last call.
    pub fn sample(&mut self) -> Option<String> {
        if self.dirs.is_empty() {
            return None;
        }
        let now = self.total();
        let grew = now.saturating_sub(self.last) >> 10;
        self.last = now;
        Some(format!("shaders: cache grew {grew}KB, now {}MB", now >> 20))
    }
}

fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let o = std::process::Command::new(cmd).args(args).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
    let t = String::from_utf8_lossy(&o.stdout).trim().replace('\n', ", ");
    (o.status.success() && !t.is_empty()).then_some(t)
}

/// Mesa (from the distro's package manager), Proton and the game's Steam build.
pub fn versions(pids: &[u32]) -> Vec<String> {
    let mut v = Vec::new();
    let mesa = output("pacman", &["-Q", "mesa", "vulkan-radeon"])
        .or_else(|| output("rpm", &["-q", "mesa-vulkan-drivers"]))
        .or_else(|| output("dpkg-query", &["-W", "mesa-vulkan-drivers"]));
    v.extend(mesa.map(|m| format!("mesa: {m}")));
    let e = envs(pids);
    if let Some(tools) = env_of(&e, "STEAM_COMPAT_TOOL_PATHS") {
        let first = Path::new(tools.split(':').next().unwrap_or_default());
        let ver = read(first.join("version"));
        v.push(format!("proton: {} {ver}", first.file_name().unwrap_or_default().to_string_lossy()));
    }
    if let (Some(id), Some(dir)) = (env_of(&e, "STEAM_COMPAT_APP_ID"), env_of(&e, "STEAM_COMPAT_INSTALL_PATH")) {
        // <library>/steamapps/common/<game>
        if let Some(apps) = Path::new(&dir).parent().and_then(Path::parent) {
            let acf = read(apps.join(format!("appmanifest_{id}.acf")));
            if let Some(b) = acf.lines().find(|l| l.trim().starts_with("\"buildid\"")).and_then(|l| l.split('"').nth(3)) {
                v.push(format!("game build: {b}"));
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_states_are_named() {
        assert_eq!(doing("5 (a) b) R 1", "0"), "running");
        assert_eq!(doing("5 (GameThread) D 1", "folio_wait"), "disk:folio_wait");
        assert_eq!(doing("5 (GameThread) S 1", "0"), "waiting");
    }

    #[test]
    fn a_disk_line_is_read() {
        let d = disk_counters(" 8 0 sda 10 0 80 50 0 0 0 0\n 7 0 loop0 1 0 1 1", |n| n == "sda");
        assert_eq!(d.into_iter().collect::<Vec<_>>(), vec![("sda".to_string(), (10, 50))]);
    }

    #[test]
    fn the_watch_sees_a_game_thread() {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let t = std::thread::Builder::new().name("GameThread".into()).spawn(move || {
            while !s.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let w = Watch::start();
        w.set_pids(&[std::process::id()]);
        std::thread::sleep(Duration::from_millis(300));
        let out = w.take();
        stop.store(true, Ordering::Relaxed);
        t.unwrap().join().unwrap();
        assert!(out.iter().any(|l| l.starts_with("GameThread: ")), "{out:?}");
    }
}
