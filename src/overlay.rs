//! In-game overlay, ported from the Playnite "Game Overlay 3000" extension (OverlayWindow.xaml).
//!
//! The original is a borderless, transparent, always-on-top window that covers the screen over the running
//! game: dimmed backdrop, a left column (Show Playnite / Suspend / Exit Game), the game title and cover,
//! a clock, and a volume panel. Morpheus opens the same kind of window (a second, undecorated, always-on-top
//! viewport) from the Show / hide hotkey while a game runs. This file has the non-UI helpers.

use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

// The overlay asks for the volume on every frame. Starting `wpctl` that often floods PipeWire (and the CPU)
// while a game runs, so the answer is cached, refreshed in the background about twice a second, and the
// setters return at once (the command runs on its own thread).
struct Audio {
    last: Option<(f32, bool)>,
    asked: Option<Instant>,
    busy: bool,
    /// Until then a background read must not overwrite what the user just set (it may have started before
    /// the change and carry the old value, which made the bar jump back while dragging).
    hold_until: Option<Instant>,
    /// The newest volume asked for and not yet sent; one worker sends only the latest, so a drag is a
    /// handful of `wpctl` calls instead of one process per percent (which arrived out of order).
    pending: Option<f32>,
    sending: bool,
}

fn audio() -> &'static Mutex<Audio> {
    static A: OnceLock<Mutex<Audio>> = OnceLock::new();
    A.get_or_init(|| Mutex::new(Audio { last: None, asked: None, busy: false, hold_until: None, pending: None, sending: false }))
}

fn read_volume() -> Option<(f32, bool)> {
    let out = Command::new("wpctl").args(["get-volume", "@DEFAULT_AUDIO_SINK@"]).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    parse_volume(&String::from_utf8_lossy(&out.stdout))
}

/// Master volume 0.0..=1.5 through PipeWire/WirePlumber (`wpctl`), or None when it is not available.
/// Never blocks: the first call returns None until the first background read has finished.
pub fn get_volume() -> Option<(f32, bool)> {
    let mut a = audio().lock().ok()?;
    let due = a.asked.is_none_or(|t| t.elapsed() >= Duration::from_millis(600));
    if due && !a.busy {
        a.busy = true;
        a.asked = Some(Instant::now());
        std::thread::spawn(|| {
            let v = read_volume();
            if let Ok(mut a) = audio().lock() {
                a.busy = false;
                let held = a.hold_until.is_some_and(|t| Instant::now() < t) || a.sending || a.pending.is_some();
                if v.is_some() && !held {
                    a.last = v;
                }
            }
        });
    }
    a.last
}

/// "Volume: 0.45" or "Volume: 0.45 [MUTED]".
pub fn parse_volume(s: &str) -> Option<(f32, bool)> {
    let v: f32 = s.split_whitespace().nth(1)?.parse().ok()?;
    Some((v, s.contains("[MUTED]")))
}

fn wpctl(args: Vec<String>) {
    std::thread::spawn(move || {
        let _ = Command::new("wpctl").args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    });
}

pub fn set_volume(v: f32) {
    let v = v.clamp(0.0, 1.5);
    let start_worker = {
        let Ok(mut a) = audio().lock() else { return };
        if let Some((_, m)) = a.last {
            a.last = Some((v, m)); // the bar follows the pointer at once
        }
        a.hold_until = Some(Instant::now() + Duration::from_millis(1200));
        a.pending = Some(v);
        !std::mem::replace(&mut a.sending, true)
    };
    if start_worker {
        std::thread::spawn(|| loop {
            let next = {
                let Ok(mut a) = audio().lock() else { return };
                match a.pending.take() {
                    Some(v) => v,
                    None => {
                        a.sending = false;
                        a.hold_until = Some(Instant::now() + Duration::from_millis(800));
                        return;
                    }
                }
            };
            let _ = Command::new("wpctl").args(["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{next:.2}")]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        });
    }
}

/// Mutes the master output. Only for when no game is running (the mute hotkey); with a game, use `set_game_mute`.
pub fn set_mute(mute: bool) {
    if let Ok(mut a) = audio().lock() {
        if let Some((v, _)) = a.last {
            a.last = Some((v, mute));
        }
    }
    wpctl(vec!["set-mute".into(), "@DEFAULT_AUDIO_SINK@".into(), if mute { "1" } else { "0" }.into()]);
}

// ---- Muting the game only -----------------------------------------------------------------------
//
// The mute button must silence the running game and nothing else (music player, voice chat, the
// notification sounds). So it does not touch the default sink: it mutes the game's own audio streams
// (PipeWire's sink inputs, through `pactl`), found by the game's process ids. A stream the game opens
// later (a new level, a new video) is muted too while the mute is on.

struct GameMute {
    /// What the user asked for, per game key; removed when the game is no longer running.
    want: std::collections::HashMap<String, bool>,
    /// What the streams of the game looked like at the last read.
    seen: std::collections::HashMap<String, bool>,
    asked: Option<Instant>,
    busy: bool,
    /// The background thread that keeps the mute applied is running.
    watching: bool,
    /// The volume (0..1) the user set for each game, kept on the game's streams.
    vol_want: std::collections::HashMap<String, f32>,
    /// The volume the game's streams had at the last read.
    vol_seen: std::collections::HashMap<String, f32>,
    /// The title of each game by key (a sandboxed game's audio stream is named after it, nothing else).
    titles: std::collections::HashMap<String, String>,
}

fn game_mute() -> &'static Mutex<GameMute> {
    static G: OnceLock<Mutex<GameMute>> = OnceLock::new();
    G.get_or_init(|| Mutex::new(GameMute { want: Default::default(), seen: Default::default(), asked: None, busy: false, watching: false, vol_want: Default::default(), vol_seen: Default::default(), titles: Default::default() }))
}

/// One audio stream of an application.
#[derive(Debug, PartialEq)]
struct Stream {
    index: u64,
    muted: bool,
    /// The id the program reports about itself. Inside a container (Proton's pressure-vessel, Flatpak) it is the
    /// id in the container's own namespace, not the host's.
    pid: Option<u32>,
    /// The id as the audio server saw it on the socket (the host's), when the server tells.
    host_pid: Option<u32>,
    binary: String,
    /// The name the program gave its stream: under Wine it is the game's exe (`Game.exe`), while `binary` is
    /// only `wine64-preloader`.
    name: String,
    /// The stream's volume, 0..1 (the loudest channel).
    volume: Option<f32>,
}

/// The streams in the output of `pactl -f json list sink-inputs`.
fn parse_streams(json: &str) -> Vec<Stream> {
    let Ok(serde_json::Value::Array(list)) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    list.iter()
        .filter_map(|s| {
            let props = s.get("properties");
            let text = |k: &str| props.and_then(|p| p.get(k)).and_then(|v| v.as_str()).map(str::to_string);
            let num = |k: &str| text(k).and_then(|p| p.trim().parse::<u32>().ok());
            Some(Stream {
                index: s.get("index")?.as_u64()?,
                muted: s.get("mute").and_then(|m| m.as_bool()).unwrap_or(false),
                pid: num("application.process.id"),
                host_pid: num("pipewire.sec.pid"),
                binary: text("application.process.binary").unwrap_or_default(),
                name: text("application.name").unwrap_or_default(),
                volume: s.get("volume").and_then(|v| v.as_object()).and_then(|ch| {
                    ch.values()
                        .filter_map(|c| c.get("value_percent").and_then(|p| p.as_str()).and_then(|p| p.trim().trim_end_matches('%').parse::<f32>().ok()))
                        .reduce(f32::max)
                        .map(|p| p / 100.0)
                }),
            })
        })
        .collect()
}

/// What identifies the processes of a running game: their host ids, the ids they have inside a container
/// (`NSpid` in /proc/<pid>/status) and the names they go by.
#[derive(Default, Debug)]
struct GameIds {
    host: Vec<u32>,
    inner: Vec<u32>,
    names: Vec<String>,
    /// Only one game is running, so a Wine / Proton stream can only be that game's.
    sole: bool,
    /// The game's title, letters and digits only, lower case: Steam's runtime names the stream after it.
    title: String,
}

/// Names that every launcher / runtime process has; a stream with one of these says nothing about the game.
const GENERIC: &[&str] = &["bash", "sh", "env", "python", "python3", "steam", "reaper", "wine", "wine64", "wine-preloader", "wine64-preloader", "proton", "pv-bwrap", "bwrap", "pressure-vessel", "wineserver", "services", "explorer", "winedevice", "rpcss", "plugplay", "svchost", "conhost", "start", "cmd", "flatpak", "xdg-dbus-proxy", "mangohud", "gamemoderun", "gamescope"];

/// A name without the folder, the `.exe` and the case; cut to 15 characters like /proc/<pid>/comm.
fn norm_name(t: &str) -> String {
    let base = t.rsplit(['/', '\\']).next().unwrap_or("").trim().to_lowercase();
    let base = base.strip_suffix(".exe").unwrap_or(&base);
    base.chars().take(15).collect()
}

/// Letters and digits only, lower case.
fn alnum(t: &str) -> String {
    t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Tells the audio code a game's title (for matching its stream by name).
pub fn note_title(key: &str, title: &str) {
    if let Ok(mut g) = game_mute().lock() {
        if g.titles.get(key).is_none_or(|t| t != title) {
            g.titles.insert(key.to_string(), title.to_string());
        }
    }
}

/// The processes below `roots` in the process tree. `parents` is (pid, parent pid) for every process.
fn descendants(parents: &[(u32, u32)], roots: &[u32]) -> Vec<u32> {
    let mut all: Vec<u32> = roots.to_vec();
    let mut i = 0;
    while i < all.len() {
        let p = all[i];
        for (child, _) in parents.iter().filter(|(c, par)| *par == p && !all.contains(c)).copied().collect::<Vec<_>>() {
            all.push(child);
        }
        i += 1;
    }
    all.split_off(roots.len())
}

/// (pid, parent pid) of every process, from /proc/<pid>/stat.
fn process_parents() -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
        // "pid (name) S ppid ...": the name may hold spaces and ')', so count from the last ')'
        let Some(rest) = stat.rfind(')').map(|i| &stat[i + 1..]) else { continue };
        if let Some(ppid) = rest.split_whitespace().nth(1).and_then(|n| n.parse::<u32>().ok()) {
            out.push((pid, ppid));
        }
    }
    out
}

fn ids_of(pids: &[u32]) -> GameIds {
    let mut ids = GameIds { host: pids.to_vec(), ..Default::default() };
    // a helper the game started may have lost the environment marker that tells a game's processes apart
    let below = descendants(&process_parents(), pids);
    ids.host.extend(below.into_iter().filter(|p| !pids.contains(p)));
    let add_name = |names: &mut Vec<String>, t: &str| {
        let n = norm_name(t);
        if !n.is_empty() && !GENERIC.contains(&n.as_str()) && !names.contains(&n) {
            names.push(n);
        }
    };
    for p in pids {
        if let Ok(st) = std::fs::read_to_string(format!("/proc/{p}/status")) {
            if let Some(line) = st.lines().find_map(|l| l.strip_prefix("NSpid:")) {
                // "NSpid: 4242 87": the host's id first, then the id in each nested namespace
                ids.inner.extend(line.split_whitespace().skip(1).filter_map(|n| n.parse::<u32>().ok()));
            }
        }
        if let Ok(c) = std::fs::read_to_string(format!("/proc/{p}/comm")) {
            add_name(&mut ids.names, c.trim());
        }
        if let Ok(cmd) = std::fs::read(format!("/proc/{p}/cmdline")) {
            // the program itself, and (under Wine) the Windows path it was started with
            for arg in cmd.split(|b| *b == 0).take(2) {
                add_name(&mut ids.names, &String::from_utf8_lossy(arg));
            }
        }
        if let Ok(exe) = std::fs::read_link(format!("/proc/{p}/exe")) {
            add_name(&mut ids.names, &exe.to_string_lossy());
        }
    }
    ids.inner.sort_unstable();
    ids.inner.dedup();
    ids
}

/// Does the stream belong to the game, and why? By process id first (the audio server's own view, then the
/// program's), then by the id inside the game's container, then by name: a game in a container reports an id
/// that isn't the host's, and under Wine the program is `wine64-preloader` while the stream is named after the exe.
fn game_stream_reason(s: &Stream, ids: &GameIds, host_has: &dyn Fn(u32, &Stream) -> bool) -> Option<&'static str> {
    if s.host_pid.is_some_and(|p| ids.host.contains(&p)) {
        return Some("host pid");
    }
    if s.pid.is_some_and(|p| ids.host.contains(&p)) {
        return Some("pid");
    }
    // An id inside the container counts unless that number is, on the host, another program (the same number is
    // often in use there too, so the stream's own name is compared with that program's).
    if s.pid.is_some_and(|p| ids.inner.contains(&p) && !host_has(p, s)) {
        return Some("container pid");
    }
    let same = |t: &str| {
        let n = norm_name(t);
        !n.is_empty() && !GENERIC.contains(&n.as_str()) && ids.names.contains(&n)
    };
    if same(&s.name) {
        return Some("name");
    }
    if same(&s.binary) {
        return Some("program");
    }
    // Wine / Proton name their streams after the exe or the preloader. With one game running that is the game.
    let wine = |t: &str| {
        let t = t.to_ascii_lowercase();
        t.ends_with(".exe") || t.contains("wine") || t.contains("proton")
    };
    if ids.sole && (wine(&s.name) || wine(&s.binary)) {
        return Some("wine stream, the only game running");
    }
    // Steam's runtime (pressure-vessel) hides the process: the stream has no pid and no program, only the game's
    // title as its name.
    if !ids.title.is_empty() && alnum(&s.name) == ids.title {
        return Some("the game's title");
    }
    if ids.sole && s.pid.is_none() && s.host_pid.is_none() && s.binary.is_empty() {
        return Some("stream of a sandboxed program, the only game running");
    }
    None
}

#[cfg(test)]
fn is_game_stream(s: &Stream, ids: &GameIds) -> bool {
    game_stream_reason(s, ids, &|p, s| host_program_is_other(p, s)).is_some()
}

/// Is `pid`, on the host, a program other than the one that made the stream? False when nothing runs under that
/// number or when its name is the stream's own (a game outside a container).
fn host_program_is_other(pid: u32, s: &Stream) -> bool {
    let Ok(comm) = std::fs::read_to_string(format!("/proc/{pid}/comm")) else {
        return std::path::Path::new(&format!("/proc/{pid}")).exists();
    };
    let comm = norm_name(comm.trim());
    ![&s.binary, &s.name].iter().any(|t| !norm_name(t).is_empty() && norm_name(t) == comm)
}

fn pactl_streams() -> Option<Vec<Stream>> {
    let out = Command::new("pactl").args(["-f", "json", "list", "sink-inputs"]).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| parse_streams(&String::from_utf8_lossy(&out.stdout)))
}

fn set_stream_volume(index: u64, volume: f32) {
    let _ = Command::new("pactl")
        .args(["set-sink-input-volume", &index.to_string(), &format!("{}%", (volume.clamp(0.0, 1.5) * 100.0).round() as i32)])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn set_stream_mute(index: u64, mute: bool) {
    let _ = Command::new("pactl")
        .args(["set-sink-input-mute", &index.to_string(), if mute { "1" } else { "0" }])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Reads the game's streams, keeps them muted (or not) as asked, and records what they look like.
/// `verbose` writes what was found and matched to the launch log (when the mute button was just pressed).
/// Returns (the game is running, at least one of its audio streams was found).
fn sync_game_mute(key: &str, verbose: bool) -> (bool, bool) {
    let pids = crate::procs::game_pids(key);
    let want = if pids.is_empty() {
        if let Ok(mut g) = game_mute().lock() {
            g.want.remove(key);
            g.seen.remove(key);
            g.vol_want.remove(key);
            g.vol_seen.remove(key);
        }
        if verbose {
            crate::launchlog::log(&format!("mute {key}: the game has no running processes"));
        }
        return (false, false);
    } else {
        game_mute().lock().ok().and_then(|g| g.want.get(key).copied())
    };
    let mut ids = ids_of(&pids);
    ids.title = game_mute().lock().ok().and_then(|g| g.titles.get(key).map(|t| alnum(t))).unwrap_or_default();
    ids.sole = crate::procs::scan().values().filter(|p| !p.is_empty()).count() <= 1;
    let Some(streams) = pactl_streams() else {
        if verbose {
            crate::launchlog::log(&format!("mute {key}: `pactl list sink-inputs` failed (is pactl / pipewire-pulse installed?)"));
        }
        return (true, false);
    };
    let host_has = |p: u32, s: &Stream| host_program_is_other(p, s);
    let matched: Vec<(&Stream, &'static str)> = streams.iter().filter_map(|s| game_stream_reason(s, &ids, &host_has).map(|r| (s, r))).collect();
    if verbose {
        crate::launchlog::log(&format!("mute {key}: want {want:?}; game pids {:?}, container pids {:?}, names {:?}", ids.host, ids.inner, ids.names));
        for s in &streams {
            let why = matched.iter().find(|(m, _)| m.index == s.index).map(|(_, r)| *r);
            crate::launchlog::log(&format!(
                "mute {key}:   stream {} pid {:?} host pid {:?} binary {:?} name {:?} muted {} -> {}",
                s.index,
                s.pid,
                s.host_pid,
                s.binary,
                s.name,
                s.muted,
                why.map_or("not the game's".to_string(), |r| format!("the game's ({r})")),
            ));
        }
        if matched.is_empty() {
            crate::launchlog::log(&format!("mute {key}: no audio stream matched (the game may not have opened one yet)"));
        }
    }
    if let Some(w) = want {
        for (s, _) in matched.iter().filter(|(s, _)| s.muted != w) {
            set_stream_mute(s.index, w);
            if verbose {
                crate::launchlog::log(&format!("mute {key}: set stream {} to {}", s.index, if w { "muted" } else { "unmuted" }));
            }
        }
    }
    // The volume the user set for this game is kept on its streams (a stream the game re-creates starts at 100 %).
    let vol_want = game_mute().lock().ok().and_then(|g| g.vol_want.get(key).copied());
    if let Some(v) = vol_want {
        for (s, _) in matched.iter().filter(|(s, _)| s.volume.is_none_or(|c| (c - v).abs() > 0.015)) {
            set_stream_volume(s.index, v);
        }
    }
    if let Some(cur) = matched.iter().filter_map(|(s, _)| s.volume).reduce(f32::max) {
        if let Ok(mut g) = game_mute().lock() {
            if !g.vol_want.contains_key(key) {
                g.vol_seen.insert(key.to_string(), cur);
            }
        }
    }
    let seen = if matched.is_empty() { want.unwrap_or(false) } else { want.unwrap_or_else(|| matched.iter().all(|(s, _)| s.muted)) };
    if let Ok(mut g) = game_mute().lock() {
        g.seen.insert(key.to_string(), seen);
    }
    (true, !matched.is_empty())
}

/// Is the game muted? Never blocks: the streams are read in the background about once a second.
pub fn game_muted(key: &str) -> bool {
    let Ok(mut g) = game_mute().lock() else { return false };
    let due = g.asked.is_none_or(|t| t.elapsed() >= Duration::from_millis(1000));
    if due && !g.busy {
        g.busy = true;
        g.asked = Some(Instant::now());
        let key = key.to_string();
        std::thread::spawn(move || {
            sync_game_mute(&key, false);
            if let Ok(mut g) = game_mute().lock() {
                g.busy = false;
            }
        });
    }
    g.want.get(key).copied().unwrap_or_else(|| g.seen.get(key).copied().unwrap_or(false))
}

/// Keeps every muted game muted while the overlay is closed. Games drop and re-create their audio stream when
/// the window loses or gets the focus (Alt+Tab, the overlay opening and closing), and a new stream starts
/// unmuted; without this the mute only held while the overlay was open. Ends when no game is muted any more.
fn start_mute_watcher() {
    {
        let Ok(mut g) = game_mute().lock() else { return };
        if g.watching {
            return;
        }
        g.watching = true;
    }
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_millis(500));
        let keys: Vec<String> = match game_mute().lock() {
            Ok(mut g) => {
                let mut keys: Vec<String> = g.want.iter().filter(|(_, w)| **w).map(|(k, _)| k.clone()).collect();
                for k in g.vol_want.keys() {
                    if !keys.contains(k) {
                        keys.push(k.clone());
                    }
                }
                if keys.is_empty() {
                    g.watching = false;
                    return;
                }
                keys
            }
            Err(_) => return,
        };
        for k in keys {
            sync_game_mute(&k, false);
        }
    });
}

/// The game's own volume (0..1), as of the last read of its streams; None while none has been found.
pub fn game_volume(key: &str) -> Option<f32> {
    let g = game_mute().lock().ok()?;
    g.vol_want.get(key).or_else(|| g.vol_seen.get(key)).copied()
}

/// Sets the volume of only this game's audio streams, and keeps it while the game runs.
pub fn set_game_volume(key: &str, volume: f32) {
    let v = volume.clamp(0.0, 1.0);
    if let Ok(mut g) = game_mute().lock() {
        g.vol_want.insert(key.to_string(), v);
        g.asked = None;
    }
    start_mute_watcher();
    let key = key.to_string();
    std::thread::spawn(move || {
        sync_game_mute(&key, false);
    });
}

/// Mutes or unmutes only the game `key`'s audio (no other program, not the master volume).
pub fn set_game_mute(key: &str, mute: bool) {
    if let Ok(mut g) = game_mute().lock() {
        g.want.insert(key.to_string(), mute);
        g.seen.insert(key.to_string(), mute);
        g.asked = None;
    }
    if mute {
        start_mute_watcher();
    }
    let key = key.to_string();
    std::thread::spawn(move || {
        let mut last = sync_game_mute(&key, true);
        // A stream that is still being set up (or one the first read missed) is caught a moment later.
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(700));
            last = sync_game_mute(&key, false);
        }
        // None of the game's streams could be found: never touch other programs' audio, and don't claim
        // "muted" while the game keeps playing (the overlay shows the truth again; launch.log has the details).
        if mute && last.0 && !last.1 {
            if let Ok(mut g) = game_mute().lock() {
                if g.want.get(&key) == Some(&true) {
                    g.want.remove(&key);
                    g.seen.insert(key.clone(), false);
                }
            }
            crate::launchlog::log(&format!("mute {key}: no audio stream of the game found, so nothing was muted (the other programs' audio is left alone)"));
            crate::notify::suspend("Could not find the game's audio stream to mute (see launch.log)");
        }
    });
}

/// Local time as HH:MM (the overlay's clock), via libc so no extra crate is needed.
pub fn clock() -> String {
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
    }
}

/// Battery charge 0..=100 and whether it is charging, from /sys/class/power_supply (None on a desktop).
pub fn battery() -> Option<(u32, bool)> {
    for e in std::fs::read_dir("/sys/class/power_supply").ok()?.flatten() {
        let d = e.path();
        if std::fs::read_to_string(d.join("type")).ok()?.trim() != "Battery" {
            continue;
        }
        let cap = std::fs::read_to_string(d.join("capacity")).ok()?.trim().parse::<u32>().ok()?;
        let charging = std::fs::read_to_string(d.join("status")).map(|t| t.trim() == "Charging").unwrap_or(false);
        return Some((cap.min(100), charging));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sandboxed_stream_is_found_by_the_game_title() {
        let ids = GameIds { host: vec![10], title: alnum("Darksiders: Genesis"), ..Default::default() };
        let s = Stream { index: 1, muted: false, pid: None, host_pid: None, binary: String::new(), name: "Darksiders: Genesis".into(), volume: Some(1.0) };
        assert!(is_game_stream(&s, &ids));
        let firefox = Stream { index: 2, muted: false, pid: Some(6964), host_pid: None, binary: "firefox".into(), name: "Firefox".into(), volume: Some(0.5) };
        assert!(!is_game_stream(&firefox, &ids));
        let js = r#"[{"index":5,"mute":false,"volume":{"front-left":{"value":32768,"value_percent":"50%"},"front-right":{"value":32768,"value_percent":"50%"}},"properties":{"application.name":"X"}}]"#;
        assert_eq!(parse_streams(js)[0].volume, Some(0.5));
    }

    #[test]
    fn finds_the_games_streams() {
        let json = r#"[
          {"index": 7, "mute": false, "properties": {"application.process.id": "4242", "application.process.binary": "pcsx2-qt"}},
          {"index": 9, "mute": true, "properties": {"application.process.id": "100", "application.process.binary": "spotify"}},
          {"index": 11, "mute": false, "properties": {"application.name": "no pid"}}
        ]"#;
        let streams = parse_streams(json);
        assert_eq!(streams.len(), 3);
        assert_eq!(streams[0], Stream { index: 7, muted: false, pid: Some(4242), host_pid: None, binary: "pcsx2-qt".into(), name: String::new(), volume: None });
        let ids = GameIds { host: vec![4242], inner: vec![], names: vec!["pcsx2-qt".into()], sole: false, title: String::new() };
        let mine: Vec<u64> = streams.iter().filter(|s| is_game_stream(s, &ids)).map(|s| s.index).collect();
        assert_eq!(mine, [7]);
        // by name when the id is not the host's
        let boxed = Stream { index: 1, muted: false, pid: Some(2), host_pid: None, binary: "/usr/bin/pcsx2-qt".into(), name: String::new(), volume: None };
        assert!(is_game_stream(&boxed, &ids));
        assert!(!is_game_stream(&streams[1], &ids));
    }

    #[test]
    fn finds_a_wine_game_in_a_container() {
        // Proton: the id is the container's, the program is wine64-preloader, the stream is named after the exe.
        let json = r#"[
          {"index": 3, "mute": false, "properties": {"application.process.id": "87", "application.process.binary": "wine64-preloader", "application.name": "Dynasty Warriors.exe"}},
          {"index": 4, "mute": false, "properties": {"application.process.id": "900", "application.process.binary": "firefox", "application.name": "Firefox"}}
        ]"#;
        let streams = parse_streams(json);
        let ids = GameIds { host: vec![5000], inner: vec![87], names: vec!["dynasty warrior".into()], sole: false, title: String::new() };
        let no_other = |_: u32, _: &Stream| false;
        assert_eq!(game_stream_reason(&streams[0], &ids, &no_other), Some("container pid"));
        // the same number belongs to a program on the host: only the name can say
        assert_eq!(game_stream_reason(&streams[0], &ids, &|_, _| true), Some("name"));
        assert_eq!(game_stream_reason(&streams[1], &ids, &no_other), None);
        // the audio server's view of the id wins
        let host = Stream { index: 5, muted: false, pid: Some(1), host_pid: Some(5000), binary: String::new(), name: String::new(), volume: None };
        assert_eq!(game_stream_reason(&host, &ids, &|_, _| true), Some("host pid"));
        // nothing else matches, but a Wine stream is the game's when it is the only game running
        let odd = Stream { index: 6, muted: false, pid: Some(33), host_pid: None, binary: "wine64-preloader".into(), name: "Something Else".into(), volume: None };
        assert_eq!(game_stream_reason(&odd, &ids, &|_, _| true), None);
        let alone = GameIds { host: vec![5000], inner: vec![], names: vec![], sole: true, title: String::new() };
        assert!(game_stream_reason(&odd, &alone, &|_, _| true).is_some());
        assert!(game_stream_reason(&streams[1], &alone, &|_, _| true).is_none()); // Firefox stays untouched
    }

    #[test]
    fn names_are_compared_loosely() {
        assert_eq!(norm_name("Z:\\games\\Dynasty Warriors.EXE"), "dynasty warrior");
        assert_eq!(norm_name("/usr/bin/pcsx2-qt"), "pcsx2-qt");
    }

    #[test]
    fn parses_volume() {
        assert_eq!(parse_volume("Volume: 0.45\n"), Some((0.45, false)));
        assert_eq!(parse_volume("Volume: 1.00 [MUTED]"), Some((1.0, true)));
        assert_eq!(parse_volume("garbage"), None);
    }

    #[test]
    fn finds_the_processes_below_the_game() {
        // 10 -> 11 -> 12, 10 -> 13, 20 -> 21 (another tree)
        let parents = [(10, 1), (11, 10), (12, 11), (13, 10), (20, 1), (21, 20)];
        let mut got = descendants(&parents, &[10]);
        got.sort_unstable();
        assert_eq!(got, vec![11, 12, 13]);
        assert!(descendants(&parents, &[12]).is_empty());
        assert_eq!(descendants(&parents, &[10, 20]).len(), 4);
    }
}

/// The audio outputs as (id, name, is default), from `wpctl status`. Read at most every two seconds.
pub fn outputs() -> Vec<(u32, String, bool)> {
    static CACHE: std::sync::Mutex<Option<(std::time::Instant, Vec<(u32, String, bool)>)>> = std::sync::Mutex::new(None);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t, v)) = c.as_ref().filter(|(t, _)| t.elapsed().as_secs() < 2) {
        let _ = t;
        return v.clone();
    }
    let out = Command::new("wpctl").arg("status").stdin(Stdio::null()).stderr(Stdio::null()).output().ok();
    let list = out.map(|o| parse_outputs(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default();
    *c = Some((std::time::Instant::now(), list.clone()));
    list
}

fn parse_outputs(status: &str) -> Vec<(u32, String, bool)> {
    status
        .lines()
        .skip_while(|l| *l != "Audio")
        .skip_while(|l| !l.contains("Sinks:"))
        .skip(1)
        .map(|l| l.trim_start_matches([' ', '│', '├', '└', '─']))
        .take_while(|l| !l.is_empty())
        .filter_map(|l| {
            let def = l.starts_with('*');
            let (id, rest) = l.trim_start_matches(['*', ' ']).split_once(". ")?;
            let name = rest.split(" [vol").next()?.trim();
            Some((id.parse().ok()?, name.to_string(), def))
        })
        .collect()
}

/// Makes this output the default one.
pub fn set_output(id: u32) {
    wpctl(vec!["set-default".into(), id.to_string()]);
}

#[cfg(test)]
mod output_tests {
    #[test]
    fn sinks_are_read_from_wpctl_status() {
        let s = "Audio\n ├─ Devices:\n │      40. Card [alsa]\n │  \n ├─ Sinks:\n │  *   52. Speakers [vol: 0.40]\n │      60. HDMI Output [vol: 1.00 MUTED]\n │  \n ├─ Sources:\n";
        assert_eq!(super::parse_outputs(s), [(52, "Speakers".to_string(), true), (60, "HDMI Output".to_string(), false)]);
    }
}
