//! The readings behind the diagnostics log (`perflog.rs`): the machine, the game's memory and disk use, other
//! busy programs, frame times from the limiter layer, and the summary at the end of a session. Everything comes
//! from /proc and /sys; a value the system doesn't offer is left out.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};

fn read(p: &str) -> String {
    std::fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default()
}

fn num(p: &str) -> Option<u64> {
    read(p).parse().ok()
}

/// The first number after `key` in a "key value" text such as /proc/meminfo or /proc/vmstat.
fn field(text: &str, key: &str) -> u64 {
    text.lines()
        .find_map(|l| {
            let mut w = l.split_whitespace();
            (w.next()?.trim_end_matches(':') == key).then(|| w.next()?.parse().ok())?
        })
        .unwrap_or(0)
}

/// `some` or `full` avg10 of a /proc/pressure file: the share of the last 10 s that tasks stood waiting.
fn pressure(what: &str, kind: &str) -> Option<f64> {
    let t = read(&format!("/proc/pressure/{what}"));
    let l = t.lines().find(|l| l.starts_with(kind))?;
    l.split_whitespace().find_map(|w| w.strip_prefix("avg10="))?.parse().ok()
}

/// The first card that reports its load.
fn card() -> Option<String> {
    (0..4).map(|i| format!("/sys/class/drm/card{i}/device")).find(|d| std::path::Path::new(&format!("{d}/gpu_busy_percent")).exists())
}

fn hwmon(dir: &str) -> Option<String> {
    let e = std::fs::read_dir(format!("{dir}/hwmon")).ok()?.flatten().next()?;
    Some(e.path().to_string_lossy().into_owned())
}

/// The clock marked `*` in a pp_dpm_* table.
fn dpm(path: &str) -> Option<String> {
    let t = read(path);
    let l = t.lines().find(|l| l.contains('*'))?;
    Some(l.split_once(':')?.1.trim_end_matches('*').trim().to_string())
}

fn cpu_temp() -> Option<u64> {
    for e in std::fs::read_dir("/sys/class/hwmon").ok()?.flatten() {
        let d = e.path().to_string_lossy().into_owned();
        if matches!(read(&format!("{d}/name")).as_str(), "coretemp" | "k10temp" | "zenpower") {
            return (1..40).filter_map(|i| num(&format!("{d}/temp{i}_input"))).max().map(|t| t / 1000);
        }
    }
    None
}

/// Busy and total ticks of every logical CPU.
fn core_ticks() -> Vec<(u64, u64)> {
    read("/proc/stat")
        .lines()
        .filter(|l| l.starts_with("cpu") && !l.starts_with("cpu "))
        .map(|l| {
            let v: Vec<u64> = l.split_whitespace().skip(1).take(8).filter_map(|x| x.parse().ok()).collect();
            let total: u64 = v.iter().sum();
            (total - v.get(3).unwrap_or(&0) - v.get(4).unwrap_or(&0), total)
        })
        .collect()
}

/// (name, user + system ticks, major faults) from a /proc/.../stat line.
fn stat_line(stat: &str) -> Option<(String, u64, u64)> {
    let (open, close) = (stat.find('(')?, stat.rfind(')')?);
    let r: Vec<&str> = stat[close + 1..].split_whitespace().collect();
    let n = |i: usize| r.get(i).and_then(|x| x.parse::<u64>().ok());
    Some((stat[open + 1..close].to_string(), n(11)? + n(12)?, n(9)?))
}

/// What one sample found: the lines to write and the values the summary counts.
#[derive(Default)]
pub struct Sample {
    pub lines: Vec<String>,
    pub vram_pct: u64,
    pub gpu_temp: u64,
    pub cpu_temp: u64,
    pub swapped_in: u64,
    pub ram_free_mb: u64,
}

/// The previous values of every counter.
#[derive(Default)]
pub struct System {
    cores: Vec<(u64, u64)>,
    others: HashMap<u32, u64>,
    faults: u64,
    disk: u64,
    swap_in: u64,
    swap_out: u64,
    throttles: u64,
}

impl System {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sample(&mut self, pids: &[u32], dt: f64, tck: f64) -> Sample {
        let mut s = Sample::default();

        let cores = core_ticks();
        let busy: Vec<f64> = cores.iter().zip(&self.cores).map(|(n, o)| 100.0 * n.0.saturating_sub(o.0) as f64 / n.1.saturating_sub(o.1).max(1) as f64).collect();
        self.cores = cores;
        let mhz: Vec<u64> = (0..self.cores.len()).filter_map(|i| num(&format!("/sys/devices/system/cpu/cpu{i}/cpufreq/scaling_cur_freq"))).map(|k| k / 1000).collect();
        let throttles: u64 = (0..self.cores.len()).filter_map(|i| num(&format!("/sys/devices/system/cpu/cpu{i}/thermal_throttle/core_throttle_count"))).sum();
        s.cpu_temp = cpu_temp().unwrap_or(0);
        s.lines.push(format!(
            "cpu_all: cores_busy={} max_core={:.0}% mhz={}-{} temp={}C new_throttles={} waiting_for_cpu={:.1}%",
            busy.iter().map(|b| format!("{b:.0}")).collect::<Vec<_>>().join(","),
            busy.iter().copied().fold(0.0, f64::max),
            mhz.iter().min().unwrap_or(&0),
            mhz.iter().max().unwrap_or(&0),
            s.cpu_temp,
            throttles.saturating_sub(self.throttles),
            pressure("cpu", "some").unwrap_or(0.0),
        ));
        self.throttles = throttles;

        if let Some(d) = card() {
            let (used, total) = (num(&format!("{d}/mem_info_vram_used")).unwrap_or(0), num(&format!("{d}/mem_info_vram_total")).unwrap_or(0));
            s.vram_pct = used * 100 / total.max(1);
            let h = hwmon(&d).unwrap_or_default();
            let hw = |f: &str, div: u64| num(&format!("{h}/{f}")).map_or("?".to_string(), |v| (v / div).to_string());
            s.gpu_temp = num(&format!("{h}/temp1_input")).unwrap_or(0) / 1000;
            let power = num(&format!("{h}/power1_average")).or_else(|| num(&format!("{h}/power1_input"))).map_or(0, |w| w / 1_000_000);
            s.lines.push(format!(
                "gpu_all: vram={}/{}MB({}%) gtt={}MB mem_busy={}% mclk={} temp={}C junction={}C mem_temp={}C power={power}/{}W fan={}rpm volt={}mV level={} pcie={}",
                used >> 20,
                total >> 20,
                s.vram_pct,
                num(&format!("{d}/mem_info_gtt_used")).unwrap_or(0) >> 20,
                read(&format!("{d}/mem_busy_percent")),
                dpm(&format!("{d}/pp_dpm_mclk")).unwrap_or_default(),
                s.gpu_temp,
                hw("temp2_input", 1000),
                hw("temp3_input", 1000),
                hw("power1_cap", 1_000_000),
                hw("fan1_input", 1),
                hw("in0_input", 1),
                read(&format!("{d}/power_dpm_force_performance_level")),
                dpm(&format!("{d}/pp_dpm_pcie")).unwrap_or_default(),
            ));
        }

        let (mem, vm) = (read("/proc/meminfo"), read("/proc/vmstat"));
        let (mut rss, mut faults, mut disk) = (0, 0, 0);
        for p in pids {
            rss += field(&read(&format!("/proc/{p}/status")), "VmRSS");
            faults += stat_line(&read(&format!("/proc/{p}/stat"))).map_or(0, |x| x.2);
            disk += field(&read(&format!("/proc/{p}/io")), "read_bytes");
        }
        let (si, so) = (field(&vm, "pswpin"), field(&vm, "pswpout"));
        s.swapped_in = si.saturating_sub(self.swap_in);
        s.ram_free_mb = field(&mem, "MemAvailable") >> 10;
        // pages are 4 KB
        s.lines.push(format!(
            "memory: game={}MB free={}MB swap_used={}MB swap_in={:.1}MB/s swap_out={:.1}MB/s major_faults={} game_disk_read={:.1}MB/s waiting_for_ram={:.1}% waiting_for_disk={:.1}%",
            rss >> 10,
            s.ram_free_mb,
            (field(&mem, "SwapTotal") - field(&mem, "SwapFree")) >> 10,
            s.swapped_in as f64 / 256.0 / dt,
            so.saturating_sub(self.swap_out) as f64 / 256.0 / dt,
            faults.saturating_sub(self.faults),
            disk.saturating_sub(self.disk) as f64 / 1048576.0 / dt,
            pressure("memory", "full").unwrap_or(0.0),
            pressure("io", "full").unwrap_or(0.0),
        ));
        (self.faults, self.disk, self.swap_in, self.swap_out) = (faults, disk, si, so);

        // other programs taking CPU time away from the game
        let mut now = HashMap::new();
        let mut top: Vec<(f64, String)> = Vec::new();
        for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Some(p) = e.file_name().to_str().and_then(|x| x.parse::<u32>().ok()) else { continue };
            if pids.contains(&p) {
                continue;
            }
            let Some((name, t, _)) = stat_line(&read(&format!("/proc/{p}/stat"))) else { continue };
            if let Some(old) = self.others.get(&p) {
                let pct = t.saturating_sub(*old) as f64 / tck / dt * 100.0;
                if pct >= 5.0 {
                    top.push((pct, name));
                }
            }
            now.insert(p, t);
        }
        self.others = now;
        top.sort_by(|a, b| b.0.total_cmp(&a.0));
        if !top.is_empty() {
            s.lines.push(format!("others: {}", top.iter().take(5).map(|(p, n)| format!("{n}({p:.0}%)")).collect::<Vec<_>>().join(" ")));
        }
        s
    }
}

/// One or more seconds of frame times.
#[derive(Debug, PartialEq, Default)]
pub struct FrameStats {
    pub frames: u64,
    pub avg: f64,
    pub p99: f64,
    pub worst: f64,
    pub slow: u64,
    pub present: f64,
}

impl FrameStats {
    pub fn text(&self) -> String {
        format!(
            "fps={:.0} avg={:.1}ms p99={:.1}ms worst={:.1}ms over_50ms={} in_present={:.1}ms",
            1000.0 / self.avg.max(0.001),
            self.avg,
            self.p99,
            self.worst,
            self.slow,
            self.present
        )
    }

    /// Adds one line written by the layer (see `frame_mark` in limiter.c).
    fn add(&mut self, line: &str) {
        let v: Vec<f64> = line.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        let [_, n, avg, p99, worst, slow, present] = v[..] else { return };
        if n < 1.0 {
            return;
        }
        let (old, all) = (self.frames as f64, self.frames as f64 + n);
        self.avg = (self.avg * old + avg * n) / all;
        self.present = (self.present * old + present * n) / all;
        self.p99 = self.p99.max(p99);
        self.worst = self.worst.max(worst);
        self.slow += slow as u64;
        self.frames += n as u64;
    }
}

/// Follows the files the layer writes, one per game process.
pub struct Frames {
    offsets: HashMap<u32, u64>,
    pub seen: bool,
}

impl Frames {
    pub fn new() -> Self {
        let dir = crate::advanced::frames_dir();
        let _ = std::fs::create_dir_all(&dir);
        // drop the files of earlier days
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a.as_secs() > 86_400)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        Self { offsets: HashMap::new(), seen: false }
    }

    pub fn read(&mut self, pids: &[u32]) -> Option<FrameStats> {
        let mut all = FrameStats::default();
        for &p in pids {
            let Ok(mut f) = std::fs::File::open(crate::advanced::frames_dir().join(p.to_string())) else { continue };
            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
            // a file seen for the first time may be left from an earlier run: only its end counts
            let off = self.offsets.entry(p).or_insert(len.saturating_sub(100));
            if len < *off {
                *off = 0;
            }
            let mut text = String::new();
            if f.seek(SeekFrom::Start(*off)).is_err() || f.read_to_string(&mut text).is_err() {
                continue;
            }
            let Some(end) = text.rfind('\n') else { continue };
            *off += end as u64 + 1;
            text[..end].lines().for_each(|l| all.add(l));
        }
        self.seen |= all.frames > 0;
        (all.frames > 0).then_some(all)
    }
}

/// Counts, over a session, how often each possible cause showed up.
#[derive(Default)]
pub struct Tally {
    samples: u64,
    gpu_limit: u64,
    cpu_thread: u64,
    vram_full: u64,
    low_ram: u64,
    swapping: u64,
    hot: u64,
    stutter: u64,
    worst: f64,
}

impl Tally {
    pub fn add(&mut self, s: &Sample, f: Option<&FrameStats>, gpu: Option<u32>, top_thread: f64) {
        self.samples += 1;
        self.gpu_limit += u64::from(gpu.is_some_and(|g| g >= 95));
        self.cpu_thread += u64::from(top_thread >= 90.0 && gpu.is_none_or(|g| g < 90));
        self.vram_full += u64::from(s.vram_pct >= 95);
        self.low_ram += u64::from(s.ram_free_mb < 1024);
        self.swapping += u64::from(s.swapped_in > 256);
        self.hot += u64::from(s.gpu_temp >= 85 || s.cpu_temp >= 90);
        if let Some(f) = f {
            self.stutter += u64::from(f.slow > 0);
            self.worst = self.worst.max(f.worst);
        }
    }

    pub fn summary(&self) -> Vec<String> {
        let pct = |n: u64| n * 100 / self.samples.max(1);
        vec![
            format!("{} seconds sampled (loading screens and menus included)", self.samples),
            format!("graphics card at its limit: {}% of the time", pct(self.gpu_limit)),
            format!("held back by one CPU thread: {}%", pct(self.cpu_thread)),
            format!("video memory full: {}%", pct(self.vram_full)),
            format!("less than 1 GB RAM free: {}%, reading from swap: {}%", pct(self.low_ram), pct(self.swapping)),
            format!("running hot: {}%", pct(self.hot)),
            format!("seconds with a frame over 50 ms: {}%, worst frame {:.0} ms", pct(self.stutter), self.worst),
        ]
    }
}

/// The machine, once at the start of a session.
pub fn header() -> Vec<String> {
    let cpu = read("/proc/cpuinfo").lines().find_map(|l| l.strip_prefix("model name").and_then(|r| r.split_once(':')).map(|x| x.1.trim().to_string())).unwrap_or_default();
    let mut v = vec![
        format!("cpu {cpu}, {} threads, governor {}", core_ticks().len(), read("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")),
        format!("kernel {}, RAM {} MB, swap {} MB", read("/proc/sys/kernel/osrelease"), field(&read("/proc/meminfo"), "MemTotal") >> 10, field(&read("/proc/meminfo"), "SwapTotal") >> 10),
    ];
    if let Some(d) = card() {
        v.push(format!(
            "gpu {}:{}, VRAM {} MB, pcie {} x{} (card maximum {} x{}), power profile: {}",
            read(&format!("{d}/vendor")),
            read(&format!("{d}/device")),
            num(&format!("{d}/mem_info_vram_total")).unwrap_or(0) >> 20,
            read(&format!("{d}/current_link_speed")),
            read(&format!("{d}/current_link_width")),
            read(&format!("{d}/max_link_speed")),
            read(&format!("{d}/max_link_width")),
            read(&format!("{d}/pp_power_profile_mode")).lines().find(|l| l.contains('*')).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" "),
        ));
    }
    // screens: resolution, refresh rate and VRR (KDE)
    if let Ok(o) = std::process::Command::new("kscreen-doctor").arg("-o").stdin(std::process::Stdio::null()).output() {
        let text = plain(&String::from_utf8_lossy(&o.stdout));
        v.extend(text.lines().map(str::trim).filter(|l| ["Output:", "Modes:", "Vrr:", "Scale:", "HDR:"].iter().any(|w| l.starts_with(w))).map(|l| match l.strip_prefix("Modes:") {
            // only the mode in use (marked *)
            Some(m) => format!("mode in use:{}", m.split_whitespace().filter(|x| x.contains('*')).map(|x| format!(" {x}")).collect::<String>()),
            None => l.to_string(),
        }));
    }
    v
}

/// Text without terminal colour codes.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut esc = false;
    for c in s.chars() {
        if c == '\u{1b}' {
            esc = true;
        } else if esc {
            esc = !c.is_ascii_alphabetic();
        } else {
            out.push(c);
        }
    }
    out
}

/// What is loaded into the game (translation layers, overlays) and the variables that change how it performs.
pub fn game_setup(pids: &[u32]) -> String {
    const LIBS: [(&str, &str); 13] = [
        ("d3d12core.dll", "DirectX 12 (vkd3d)"),
        ("d3d11.dll", "DirectX 11"),
        ("d3d9.dll", "DirectX 9"),
        ("nvngx", "DLSS files"),
        ("amd_fidelityfx", "FSR files"),
        ("optiscaler", "OptiScaler"),
        ("mangohud", "MangoHud"),
        ("vkbasalt", "vkBasalt"),
        ("reshade", "ReShade"),
        ("gameoverlayrenderer", "Steam overlay"),
        ("obs-vkcapture", "OBS capture"),
        ("morpheus_limiter", "Morpheus frame limiter"),
        ("libgamemode", "GameMode"),
    ];
    const VARS: [&str; 12] = ["PROTON_", "DXVK_", "VKD3D_", "RADV_", "MESA_", "AMD_", "WINEFSYNC", "WINEESYNC", "WINEDLLOVERRIDES", "MANGOHUD", "vblank_mode", "MORPHEUS_UPSCALER"];
    let (mut maps, mut vars) = (String::new(), Vec::new());
    for p in pids {
        maps.push_str(&read(&format!("/proc/{p}/maps")).to_ascii_lowercase());
        for e in std::fs::read(format!("/proc/{p}/environ")).unwrap_or_default().split(|b| *b == 0) {
            let e = String::from_utf8_lossy(e).into_owned();
            if VARS.iter().any(|v| e.starts_with(v)) {
                vars.push(e.chars().take(160).collect::<String>());
            }
        }
    }
    vars.sort();
    vars.dedup();
    let loaded: Vec<&str> = LIBS.iter().filter(|(f, _)| maps.contains(f)).map(|x| x.1).collect();
    format!("loaded: {}\nvariables: {}", loaded.join(", "), vars.join(" "))
}

/// Driver, out-of-memory, overheating and disk errors the kernel reported in the last `secs` seconds (empty
/// when the journal can't be read).
pub fn kernel_errors(secs: u32) -> Vec<String> {
    let since = format!("-{secs}s");
    let Ok(o) = std::process::Command::new("journalctl").args(["-k", "-q", "-o", "cat", "--no-pager", "--since", &since]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter(|l| {
            let l = l.to_ascii_lowercase();
            ["amdgpu", "gpu reset", "out of memory", "oom-kill", "throttl", "i/o error", "hung task", "segfault"].iter().any(|w| l.contains(w))
        })
        .take(20)
        .map(|l| l.chars().take(200).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_lines_add_up() {
        let mut f = FrameStats::default();
        f.add("100 60 10.0 12.0 15.0 0 2.0");
        f.add("101 20 30.0 80.0 90.0 3 4.0");
        f.add("half a li");
        assert_eq!((f.frames, f.avg, f.p99, f.worst, f.slow, f.present), (80, 15.0, 80.0, 90.0, 3, 2.5));
    }

    #[test]
    fn counters_are_found_by_name() {
        assert_eq!(field("MemTotal:  100 kB\nMemAvailable: 7 kB", "MemAvailable"), 7);
        let s = stat_line("1 (a b) S 1 1 1 0 -1 0 5 0 9 0 11 4 0 0").unwrap();
        assert_eq!((s.0.as_str(), s.1, s.2), ("a b", 15, 9));
    }

    #[test]
    fn a_sample_reads_this_machine() {
        let mut s = System::new();
        s.sample(&[std::process::id()], 1.0, 100.0);
        let out = s.sample(&[std::process::id()], 1.0, 100.0);
        assert!(out.lines.iter().any(|l| l.starts_with("memory: game=")));
    }
}
