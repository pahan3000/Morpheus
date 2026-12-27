//! Global "suspend / resume the running game" hotkey.
//!
//! Wayland offers no way to listen for keys while another window has focus, so this reads the
//! keyboards directly from /dev/input (needs the `input` group). The key press is not grabbed,
//! the game still receives it. Key codes are physical positions (the code for "Z" is the key
//! where Z sits on a US keyboard), which is what you want for a shortcut.
//!
//! The combos are read from `~/.config/morpheus/settings.json` (`suspend_hotkey`, `window_hotkey`,
//! `volume_up_hotkey`, `volume_down_hotkey`, `volume_mute_hotkey`) and can be changed while Morpheus runs
//! (Settings → Controls). The volume hotkeys change the system volume (wpctl) in steps of 10 %.
//! Controller hotkeys live in `pad.rs`.

use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use eframe::egui;

use crate::{library, procs, steam};

pub const DEFAULT: &str = "ctrl+alt+s";
/// Show / hide the in-game overlay (same default as the Playnite overlay extension: Alt + the key under Esc).
pub const DEFAULT_WINDOW: &str = "alt+grave";
/// The Guide button's tap opens / closes the in-game overlay while a game runs (mirrors the overlay setting;
/// the pad thread can't see the settings).
pub static GUIDE_OVERLAY_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static OVERLAY_OPENED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
static GUIDE_LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

static GUIDE_RESUMED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Guide just resumed a suspended game: no overlay may come up with that press.
pub fn note_guide_resume() {
    if let Ok(mut g) = GUIDE_RESUMED.lock() {
        *g = Some(std::time::Instant::now());
    }
}

pub fn guide_resumed_within(ms: u64) -> bool {
    GUIDE_RESUMED.lock().is_ok_and(|g| g.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(ms)))
}

/// The overlay was just opened (the Guide button may not close it again for a moment).
pub fn note_overlay_opened() {
    if let Ok(mut g) = OVERLAY_OPENED.lock() {
        *g = Some(std::time::Instant::now());
    }
}

pub fn overlay_opened_within(ms: u64) -> bool {
    OVERLAY_OPENED.lock().ok().and_then(|g| *g).is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(ms))
}

/// True for a Guide press that comes right after the last one (a double press counts once).
pub fn guide_bounced(ms: u64) -> bool {
    let Ok(mut g) = GUIDE_LAST.lock() else { return false };
    let bounced = g.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(ms));
    if !bounced {
        *g = Some(std::time::Instant::now());
    }
    bounced
}

/// A Guide open / close message is on its way to the window: the window must not overwrite `GUIDE_OVERLAY_OPEN` with
/// its (older) state before it has handled it, or the next press would be decided on a stale flag.
pub static GUIDE_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub static GUIDE_OVERLAY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Morpheus's main window has the keyboard focus right now (written by the window every frame). The Guide button
/// uses it: with Morpheus in front a press can only mean "go to the game", never "open the overlay".
pub static MAIN_FOCUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const EV_KEY: u16 = 1;

/// What a hotkey (keyboard or controller) can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotAction {
    /// Freeze / thaw the running game.
    Suspend,
    /// Bring Morpheus to the front, or minimize it when it already is.
    ToggleWindow,
    /// System volume +10 % / -10 % / mute toggle.
    VolUp,
    VolDown,
    VolMute,
}

/// What the hotkey threads tell the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotMsg {
    /// Something to show in the status bar (the result of a suspend).
    Toast(String),
    ToggleWindow,
    /// A volume hotkey went off: the new volume, for the status bar.
    Volume(String),
    /// Bring Morpheus to the front and never minimize it (the controller's Guide button, no game running).
    FocusWindow,
    /// The Guide button, game in front: open the in-game overlay (never a toggle, so a late or doubled message
    /// can't flip the state the wrong way). Never minimizes Morpheus's window.
    GuideOpen,
    /// The Guide button with the overlay up: close it.
    GuideClose,
}

#[derive(Clone, Copy, Default)]
struct Bindings {
    suspend: Option<Combo>,
    window: Option<Combo>,
    vol_up: Option<Combo>,
    vol_down: Option<Combo>,
    vol_mute: Option<Combo>,
}

pub struct Hotkey {
    /// One message per hotkey press, ready to show to the user.
    pub rx: Receiver<HotMsg>,
    /// Ok(number of keyboards watched) or why the hotkey can't work.
    pub status: Result<usize, String>,
    /// Display form of the suspend combo, like "Ctrl+Alt+S".
    pub label: String,
    /// Display form of the show/hide combo ("" = none).
    pub window_label: String,
    /// Why the last change in the settings was not applied (the old combo stays active).
    pub error: Option<String>,
    /// Why the last change of a volume hotkey was not applied.
    pub volume_error: Option<String>,
    bindings: Arc<Mutex<Bindings>>,
    applied: Option<(String, String)>,
    volume_applied: Option<(String, String, String)>,
}

impl Hotkey {
    /// Makes the combos in the settings the active ones. Cheap when nothing changed, so it can be
    /// called every frame. An empty suspend text means the default; an empty window text means none.
    pub fn apply(&mut self, suspend: &str, window: &str) {
        let key = (suspend.trim().to_string(), window.trim().to_string());
        if self.applied.as_ref() == Some(&key) {
            return;
        }
        self.applied = Some(key.clone());
        let mut err = None;
        let mut b = self.bindings.lock().map(|b| *b).unwrap_or_default();
        let s_text = if key.0.is_empty() { DEFAULT } else { key.0.as_str() };
        match parse(s_text) {
            Ok((c, label)) => {
                b.suspend = Some(c);
                self.label = label;
            }
            Err(e) => err = Some(format!("suspend hotkey: {e}")),
        }
        if key.1.is_empty() {
            b.window = None;
            self.window_label.clear();
        } else {
            match parse(&key.1) {
                Ok((c, label)) => {
                    b.window = Some(c);
                    self.window_label = label;
                }
                Err(e) => err = Some(format!("show/hide hotkey: {e}")),
            }
        }
        if let Ok(mut g) = self.bindings.lock() {
            *g = b;
        }
        self.error = err;
    }
}

impl Hotkey {
    /// Makes the volume combos in the settings the active ones (up, down, mute). Empty text = none.
    /// Cheap when nothing changed, so it can be called every frame.
    pub fn apply_volume(&mut self, up: &str, down: &str, mute: &str) {
        let key = (up.trim().to_string(), down.trim().to_string(), mute.trim().to_string());
        if self.volume_applied.as_ref() == Some(&key) {
            return;
        }
        self.volume_applied = Some(key.clone());
        let mut err = None;
        let mut one = |text: &str, what: &str| -> Option<Combo> {
            if text.is_empty() {
                return None;
            }
            match parse(text) {
                Ok((c, _)) => Some(c),
                Err(e) => {
                    err = Some(format!("{what} hotkey: {e}"));
                    None
                }
            }
        };
        let (u, d, m) = (one(&key.0, "volume up"), one(&key.1, "volume down"), one(&key.2, "mute"));
        if let Ok(mut g) = self.bindings.lock() {
            g.vol_up = u;
            g.vol_down = d;
            g.vol_mute = m;
        }
        self.volume_error = err;
    }
}

// ---------------------------------------------------------------- combo parsing

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Combo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
    pub code: u16,
}

fn key_code(name: &str) -> Option<u16> {
    let n = name.trim().to_ascii_lowercase();
    if n.chars().count() == 1 {
        let c = n.chars().next()?;
        if c == '`' || c == '~' {
            return Some(41);
        }
        if c == '\\' || c == '|' {
            return Some(43);
        }
        for (row, start) in [("qwertyuiop", 16u16), ("asdfghjkl", 30), ("zxcvbnm", 44), ("1234567890", 2)] {
            if let Some(i) = row.find(c) {
                return Some(start + i as u16);
            }
        }
        return None;
    }
    if let Some(num) = n.strip_prefix('f').and_then(|r| r.parse::<u16>().ok()) {
        return match num {
            1..=10 => Some(58 + num),
            11 => Some(87),
            12 => Some(88),
            _ => None,
        };
    }
    Some(match n.as_str() {
        "up" | "arrowup" => 103,
        "down" | "arrowdown" => 108,
        "left" | "arrowleft" => 105,
        "right" | "arrowright" => 106,
        "grave" | "tilde" | "backtick" | "oem3" | "oemtilde" | "quoteleft" => 41,
        "backslash" | "oem5" | "bar" => 43,
        "bracketleft" | "leftbracket" => 26,
        "bracketright" | "rightbracket" => 27,
        "semicolon" => 39,
        "apostrophe" | "quote" => 40,
        "comma" => 51,
        "period" | "dot" => 52,
        "slash" => 53,
        "minus" => 12,
        "equals" | "equal" | "plus" => 13,
        "volumeup" => 115,
        "volumedown" => 114,
        "mute" | "volumemute" => 113,
        "pause" => 119,
        "insert" => 110,
        "delete" => 111,
        "home" => 102,
        "end" => 107,
        "pageup" => 104,
        "pagedown" => 109,
        "scrolllock" => 70,
        "print" | "printscreen" => 99,
        "space" => 57,
        "tab" => 15,
        "backspace" => 14,
        "enter" => 28,
        _ => return None,
    })
}

fn pretty_key(name: &str) -> String {
    let n = name.to_ascii_lowercase();
    let is_fkey = n.len() > 1 && n.starts_with('f') && n[1..].chars().all(|c| c.is_ascii_digit());
    if n.chars().count() == 1 || is_fkey {
        n.to_ascii_uppercase()
    } else {
        let mut c = n.chars();
        c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
    }
}

/// "ctrl+alt+s" or a single key like "pause" -> combo + display label.
/// Single keys are allowed (Pause, F9, …). Modifiers are optional.
pub fn parse(text: &str) -> Result<(Combo, String), String> {
    let mut combo = Combo { ctrl: false, alt: false, shift: false, meta: false, code: 0 };
    let mut key: Option<String> = None;
    for part in text.split('+') {
        let p = part.trim().to_ascii_lowercase();
        match p.as_str() {
            "" => return Err(format!("empty part in '{text}'")),
            "ctrl" | "control" => combo.ctrl = true,
            "alt" => combo.alt = true,
            "shift" => combo.shift = true,
            "super" | "meta" | "win" | "windows" => combo.meta = true,
            _ => {
                if key.is_some() {
                    return Err(format!("'{text}' has more than one key"));
                }
                key = Some(p);
            }
        }
    }
    let key = key.ok_or_else(|| format!("'{text}' has no key"))?;
    combo.code = key_code(&key).ok_or_else(|| format!("unknown key '{key}'"))?;
    let mut parts = Vec::new();
    if combo.ctrl {
        parts.push("Ctrl".to_string());
    }
    if combo.alt {
        parts.push("Alt".to_string());
    }
    if combo.shift {
        parts.push("Shift".to_string());
    }
    if combo.meta {
        parts.push("Super".to_string());
    }
    parts.push(pretty_key(&key));
    Ok((combo, parts.join("+")))
}

/// A combo text ("backslash", "alt+grave", "shift+f12") as MangoHud writes it in `toggle_hud=` (X keysym names:
/// `Alt_L+grave`, `Shift_L+F12`). None for text Morpheus can't parse.
pub fn mangohud_keysym(text: &str) -> Option<String> {
    parse(text).ok()?;
    let mut out: Vec<String> = Vec::new();
    let mut key = String::new();
    for part in text.split('+') {
        let p = part.trim().to_ascii_lowercase();
        match p.as_str() {
            "ctrl" | "control" => out.push("Control_L".into()),
            "alt" => out.push("Alt_L".into()),
            "shift" => out.push("Shift_L".into()),
            "super" | "meta" | "win" | "windows" => out.push("Super_L".into()),
            "\\" | "|" | "bar" | "oem5" | "backslash" => key = "backslash".into(),
            "grave" | "comma" | "period" | "slash" | "semicolon" | "apostrophe" | "bracketleft" | "bracketright" | "minus" | "space" => key = p.clone(),
            "`" | "~" | "tilde" | "backtick" | "oem3" | "oemtilde" | "quoteleft" => key = "grave".into(),
            "," => key = "comma".into(),
            "." | "dot" => key = "period".into(),
            "/" => key = "slash".into(),
            ";" => key = "semicolon".into(),
            "'" | "quote" => key = "apostrophe".into(),
            "[" | "leftbracket" => key = "bracketleft".into(),
            "]" | "rightbracket" => key = "bracketright".into(),
            "up" | "arrowup" => key = "Up".into(),
            "down" | "arrowdown" => key = "Down".into(),
            "left" | "arrowleft" => key = "Left".into(),
            "right" | "arrowright" => key = "Right".into(),
            "pageup" => key = "Prior".into(),
            "pagedown" => key = "Next".into(),
            "enter" => key = "Return".into(),
            "backspace" => key = "BackSpace".into(),
            "print" | "printscreen" => key = "Print".into(),
            "scrolllock" => key = "Scroll_Lock".into(),
            "equals" | "equal" | "plus" => key = "equal".into(),
            n if n.starts_with('f') && n.len() > 1 && n[1..].chars().all(|c| c.is_ascii_digit()) => key = n.to_ascii_uppercase(),
            n if n.chars().count() > 1 => key = {
                let mut c = n.chars();
                c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
            },
            n => key = n.to_string(),
        }
    }
    if key.is_empty() {
        return None;
    }
    out.push(key);
    Some(out.join("+"))
}

/// The MangoHud show / hide key from settings.json (`mangohud_hotkey`; default backslash, empty = leave MangoHud's own).
pub fn mangohud_toggle_text() -> Option<String> {
    let v: serde_json::Value = std::fs::read_to_string(settings_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let text = v["mangohud_hotkey"].as_str().unwrap_or(crate::settings::DEFAULT_MANGOHUD_HOTKEY).trim().to_string();
    if text.is_empty() { None } else { mangohud_keysym(&text) }
}

/// The evdev codes of the MangoHud key in settings.json, modifiers first.
/// Key codes (modifiers first) of a typed shortcut such as "Alt+F9".
pub fn shortcut_codes(text: &str) -> Option<Vec<u16>> {
    let (c, _) = parse(text.trim()).ok()?;
    let mut codes: Vec<u16> = [(c.ctrl, 29), (c.alt, 56), (c.shift, 42), (c.meta, 125)].iter().filter(|m| m.0).map(|m| m.1).collect();
    codes.push(c.code);
    Some(codes)
}

pub fn mangohud_toggle_codes() -> Option<Vec<u16>> {
    let v: serde_json::Value = std::fs::read_to_string(settings_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let (c, _) = parse(v["mangohud_hotkey"].as_str().unwrap_or(crate::settings::DEFAULT_MANGOHUD_HOTKEY).trim()).ok()?;
    let mut codes: Vec<u16> = [(c.ctrl, 29), (c.alt, 56), (c.shift, 42), (c.meta, 125)].iter().filter(|m| m.0).map(|m| m.1).collect();
    codes.push(c.code);
    Some(codes)
}

fn settings_path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/settings.json")
}

// ---------------------------------------------------------------- key events

/// Follows which modifiers are held and says when the combo's key goes down.
#[derive(Default)]
pub struct Tracker {
    held: [bool; 8],
}

fn modifier_slot(code: u16) -> Option<usize> {
    match code {
        29 => Some(0),  // left ctrl
        97 => Some(1),  // right ctrl
        56 => Some(2),  // left alt
        100 => Some(3), // right alt
        42 => Some(4),  // left shift
        54 => Some(5),  // right shift
        125 => Some(6), // left super
        126 => Some(7), // right super
        _ => None,
    }
}

impl Tracker {
    /// Records a modifier going down or up. True when the event was a modifier.
    fn track(&mut self, code: u16, value: i32) -> bool {
        if let Some(i) = modifier_slot(code) {
            self.held[i] = value != 0;
            return true;
        }
        false
    }

    fn matches(&self, combo: &Combo, code: u16, value: i32) -> bool {
        let h = &self.held;
        value == 1
            && code == combo.code
            && (h[0] || h[1]) == combo.ctrl
            && (h[2] || h[3]) == combo.alt
            && (h[4] || h[5]) == combo.shift
            && (h[6] || h[7]) == combo.meta
    }

    /// Feed one EV_KEY event (value 0 = release, 1 = press, 2 = auto-repeat).
    /// True exactly when the combo has just been pressed.
    #[cfg(test)]
    pub fn event(&mut self, combo: &Combo, code: u16, value: i32) -> bool {
        if self.track(code, value) {
            return false;
        }
        self.matches(combo, code, value)
    }

    /// Same, for several combos at once (they share the modifier state). Gives the index of the
    /// first combo that was just pressed.
    pub fn event_any(&mut self, combos: &[Option<Combo>], code: u16, value: i32) -> Option<usize> {
        if self.track(code, value) {
            return None;
        }
        combos.iter().position(|c| c.is_some_and(|c| self.matches(&c, code, value)))
    }
}

/// `struct input_event` is { timeval, u16 type, u16 code, i32 value }.
pub(crate) fn event_size() -> usize {
    std::mem::size_of::<libc::timeval>() + 8
}

pub(crate) fn parse_event(buf: &[u8]) -> Option<(u16, u16, i32)> {
    let o = std::mem::size_of::<libc::timeval>();
    if buf.len() < o + 8 {
        return None;
    }
    let ty = u16::from_ne_bytes([buf[o], buf[o + 1]]);
    let code = u16::from_ne_bytes([buf[o + 2], buf[o + 3]]);
    let value = i32::from_ne_bytes([buf[o + 4], buf[o + 5], buf[o + 6], buf[o + 7]]);
    Some((ty, code, value))
}

// ---------------------------------------------------------------- finding keyboards

/// Event device names (like "event3") of real keyboards in the text of /proc/bus/input/devices.
/// Mice and power buttons also have a "kbd" handler; only keyboards report auto-repeat (EV_REP).
pub fn keyboards_from_devices(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for block in text.split("\n\n") {
        let mut event = None;
        let mut is_kbd = false;
        let mut has_rep = false;
        for line in block.lines() {
            if let Some(h) = line.strip_prefix("H: Handlers=") {
                is_kbd = h.split_whitespace().any(|w| w == "kbd");
                event = h.split_whitespace().find(|w| w.starts_with("event")).map(String::from);
            } else if let Some(ev) = line.strip_prefix("B: EV=") {
                has_rep = u64::from_str_radix(ev.trim(), 16).map(|v| v & (1 << 20) != 0).unwrap_or(false);
            }
        }
        if let (true, true, Some(e)) = (is_kbd, has_rep, event) {
            found.push(e);
        }
    }
    found
}

fn open_keyboards() -> Result<Vec<File>, String> {
    let text = std::fs::read_to_string("/proc/bus/input/devices").map_err(|e| format!("can't list input devices: {e}"))?;
    let names = keyboards_from_devices(&text);
    if names.is_empty() {
        return Err("no keyboard found".into());
    }
    let mut files = Vec::new();
    let mut denied = false;
    let mut other = None;
    for name in names {
        match File::open(format!("/dev/input/{name}")) {
            Ok(f) => files.push(f),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => denied = true,
            Err(e) => other = Some(e.to_string()),
        }
    }
    if !files.is_empty() {
        Ok(files)
    } else if denied {
        Err("no access to /dev/input (run: sudo usermod -aG input $USER, then log out and in)".into())
    } else {
        Err(other.unwrap_or_else(|| "can't open the keyboards".into()))
    }
}

// ---------------------------------------------------------------- what a press does

fn display_name(key: &str) -> String {
    if let Some(id) = key.strip_prefix("local:") {
        if let Some(g) = library::LocalStore::load().games.iter().find(|g| g.id == id) {
            return g.name.clone();
        }
    } else if let Some(appid) = key.strip_prefix("steam:").and_then(|s| s.parse::<u32>().ok()) {
        if let Some(g) = steam::scan(false).into_iter().find(|g| g.appid == appid) {
            return g.name;
        }
    }
    key.to_string()
}

fn report(key: &str, want: bool, result: Result<procs::Report, String>) -> String {
    let name = display_name(key);
    match result {
        Ok(r) => format!(
            "{name}: {} ({} process{}){}",
            if want { "suspended" } else { "resumed" },
            r.count,
            if r.count == 1 { "" } else { "es" },
            r.window_note(want)
        ),
        Err(e) => format!("{name}: {e}"),
    }
}

/// `minimize_on_suspend` from the settings.json text (default on). Read on every press, so the
/// checkbox in Settings applies without restarting Morpheus.
fn minimize_from_settings(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text).ok().and_then(|v| v["minimize_on_suspend"].as_bool()).unwrap_or(true)
}

fn minimize_wanted() -> bool {
    std::fs::read_to_string(settings_path()).map(|t| minimize_from_settings(&t)).unwrap_or(true)
}

/// If any game is frozen, thaw it; otherwise freeze the most recently started running game.
pub fn toggle() -> String {
    let windows = minimize_wanted();
    let groups = procs::scan();
    // A game counts as frozen when ANY of its processes is stopped (a helper that started after the freeze, or one
    // that never got the signal, must not make a frozen game look running: that froze it a second time).
    let mut frozen: Vec<&String> = groups.iter().filter(|(_, p)| p.iter().any(|p| p.stopped)).map(|(k, _)| k).collect();
    frozen.sort();
    if !frozen.is_empty() {
        return frozen.iter().map(|k| report(k, false, procs::suspend_game(k, false, windows))).collect::<Vec<_>>().join("; ");
    }
    let newest = groups.iter().filter(|(_, p)| !p.is_empty()).max_by_key(|(_, p)| p.iter().map(|p| p.pid).min());
    match newest {
        Some((key, _)) => report(key, true, procs::suspend_game(key, true, windows)),
        None => "Suspend hotkey: no running game found".to_string(),
    }
}

/// A volume change as a desktop notification (see `notify.rs` for the user's switches).
pub(crate) fn notify_volume(msg: &str) {
    crate::notify::volume(msg);
}

/// The most recently started running game: the one the mute hotkey silences.
fn newest_game() -> Option<String> {
    procs::scan().into_iter().filter(|(_, p)| !p.is_empty()).max_by_key(|(_, p)| p.iter().map(|p| p.pid).min()).map(|(k, _)| k)
}

/// Volume up (`delta` = 1) or down (-1) by 10 % (0..=100 %). With a game running it is that game's own volume
/// (nothing else changes); without one, the system volume. Going up also unmutes.
pub fn volume_step(delta: i32) -> String {
    if let Some(game) = newest_game() {
        let cur = crate::overlay::game_volume(&game).unwrap_or(1.0);
        let steps = ((cur * 10.0).round() as i32 + delta).clamp(0, 10);
        crate::overlay::set_game_volume(&game, steps as f32 / 10.0);
        if delta > 0 && crate::overlay::game_muted(&game) {
            crate::overlay::set_game_mute(&game, false);
            return format!("Game volume {}%", steps * 10);
        }
        return format!("Game volume {}%", steps * 10);
    }
    let Some((v, muted)) = crate::overlay::get_volume() else {
        return "Volume hotkeys need wpctl (PipeWire / WirePlumber)".to_string();
    };
    let steps = ((v * 10.0).round() as i32 + delta).clamp(0, 10);
    crate::overlay::set_volume(steps as f32 / 10.0);
    if delta > 0 && muted {
        crate::overlay::set_mute(false);
        return format!("Volume {}%", steps * 10);
    }
    format!("Volume {}%{}", steps * 10, if muted { " (muted)" } else { "" })
}

/// Mute on / off.
pub fn volume_mute_toggle() -> String {
    let Some((v, muted)) = crate::overlay::get_volume() else {
        return "Volume hotkeys need wpctl (PipeWire / WirePlumber)".to_string();
    };
    // Only the game is muted (not the music player or a call); with no game running, the master output is.
    if let Some(game) = newest_game() {
        let now = crate::overlay::game_muted(&game);
        crate::overlay::set_game_mute(&game, !now);
        return if now { "Game unmuted".to_string() } else { "Game muted".to_string() };
    }
    crate::overlay::set_mute(!muted);
    if muted {
        format!("Volume {}%", (v * 100.0).round() as i32)
    } else {
        "Muted".to_string()
    }
}

pub fn notify(msg: &str) {
    // Only when notifications are on in Settings and notify-send is installed.
    crate::notify::suspend(msg);
}

/// True when a hotkey may act: a game is running AND the game (or Morpheus itself, to bring it back) is in front.
/// A frozen game counts (its window is minimized, the same hotkey has to thaw it). When the focused window can't be
/// told (no kdotool / KWin / xdotool), a running game is enough.
fn in_game_context() -> bool {
    let groups = procs::scan();
    let running: Vec<&Vec<procs::Proc>> = groups.values().filter(|p| !p.is_empty()).collect();
    if running.is_empty() {
        return false;
    }
    if MAIN_FOCUSED.load(std::sync::atomic::Ordering::Relaxed) || running.iter().any(|p| p.iter().any(|p| p.stopped)) {
        return true;
    }
    let pids: Vec<u32> = running.iter().flat_map(|p| p.iter().map(|p| p.pid)).collect();
    crate::windows::game_in_front(&pids).unwrap_or(true)
}

fn watch(mut file: File, bindings: Arc<Mutex<Bindings>>, tx: Sender<HotMsg>, ctx: egui::Context) {
    let mut buf = vec![0u8; event_size()];
    let mut tracker = Tracker::default();
    while file.read_exact(&mut buf).is_ok() {
        let Some((ty, code, value)) = parse_event(&buf) else { continue };
        if ty != EV_KEY {
            continue;
        }
        // Read on every key, so a change in Settings applies at once.
        let b = bindings.lock().map(|b| *b).unwrap_or_default();
        let hit = tracker.event_any(&[b.suspend, b.window, b.vol_up, b.vol_down, b.vol_mute], code, value);
        // The hotkeys are for games only: ignored on the desktop and in other apps.
        // except show / hide while the overlay is open: it has the focus itself then, and the same key must close it
        let closing = hit == Some(1) && GUIDE_OVERLAY_OPEN.load(std::sync::atomic::Ordering::Relaxed);
        if hit.is_some() && !closing && !in_game_context() {
            continue;
        }
        match hit {
            Some(0) => {
                let msg = toggle();
                notify(&msg);
                if tx.send(HotMsg::Toast(msg)).is_err() {
                    return; // the window is gone
                }
                ctx.request_repaint();
            }
            Some(1) => {
                if tx.send(HotMsg::ToggleWindow).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            Some(n) => {
                let msg = match n {
                    2 => volume_step(1),
                    3 => volume_step(-1),
                    _ => volume_mute_toggle(),
                };
                notify_volume(&msg);
                if tx.send(HotMsg::Volume(msg)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            None => {}
        }
    }
}

pub fn start(ctx: egui::Context) -> Hotkey {
    let (tx, rx) = channel();
    let bindings = Arc::new(Mutex::new(Bindings::default()));
    let status = match open_keyboards() {
        Ok(files) => {
            let n = files.len();
            for f in files {
                let (tx, ctx, b) = (tx.clone(), ctx.clone(), bindings.clone());
                let _ = std::thread::Builder::new().name("morpheus-hotkey".into()).spawn(move || watch(f, b, tx, ctx));
            }
            Ok(n)
        }
        Err(e) => Err(e),
    };
    // The combos come from the settings; `App` applies them right after start.
    Hotkey { rx, status, label: String::new(), window_label: String::new(), error: None, volume_error: None, bindings, applied: None, volume_applied: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_combos() {
        let (c, label) = parse("ctrl+alt+s").unwrap();
        assert_eq!(c, Combo { ctrl: true, alt: true, shift: false, meta: false, code: 31 });
        assert_eq!(label, "Ctrl+Alt+S");
        let (c, label) = parse(" Super + F9 ").unwrap();
        assert!(c.meta && !c.ctrl && c.code == 67);
        assert_eq!(label, "Super+F9");
        assert_eq!(parse("ctrl+shift+pause").unwrap().1, "Ctrl+Shift+Pause");
        assert_eq!(parse("alt+1").unwrap().0.code, 2);
        assert_eq!(parse("alt+0").unwrap().0.code, 11);
        assert_eq!(parse("alt+f12").unwrap().0.code, 88);
    }

    #[test]
    fn parses_volume_keys() {
        assert_eq!(parse("ctrl+alt+pageup").unwrap().0.code, 104);
        assert_eq!(parse("alt+up").unwrap().0.code, 103);
        assert_eq!(parse("volumeup").unwrap().0.code, 115);
        assert!(parse(crate::settings::DEFAULT_VOL_UP).is_ok());
        assert!(parse(crate::settings::DEFAULT_VOL_DOWN).is_ok());
        assert!(parse(crate::settings::DEFAULT_VOL_MUTE).is_ok());
    }

    #[test]
    fn mangohud_keys_use_x_keysym_names() {
        assert_eq!(mangohud_keysym("backslash").as_deref(), Some("backslash"));
        assert_eq!(mangohud_keysym("\\").as_deref(), Some("backslash"));
        assert_eq!(mangohud_keysym("alt+grave").as_deref(), Some("Alt_L+grave"));
        assert_eq!(mangohud_keysym("ctrl+shift+f12").as_deref(), Some("Control_L+Shift_L+F12"));
        assert_eq!(mangohud_keysym("nonsense"), None);
        assert_eq!(parse("backslash").unwrap().0.code, 43);
    }

    #[test]
    fn rejects_bad_combos() {
        assert!(parse("pause").is_ok()); // single key allowed
        assert!(parse("s").is_ok());
        assert!(parse("shift+s").is_ok());
        assert!(parse("ctrl+alt").is_err()); // no key
        assert!(parse("ctrl+a+b").is_err()); // two keys
        assert!(parse("ctrl+nonsense").is_err());
        assert!(parse("ctrl++s").is_err());
    }

    #[test]
    fn minimize_setting_text() {
        assert!(minimize_from_settings(r#"{}"#));
        assert!(minimize_from_settings("garbage"));
        assert!(!minimize_from_settings(r#"{"minimize_on_suspend": false}"#));
    }

    #[test]
    fn tracker_fires_once_per_press_with_exact_modifiers() {
        let (combo, _) = parse("ctrl+alt+s").unwrap();
        let mut t = Tracker::default();
        assert!(!t.event(&combo, 31, 1)); // S alone
        t.event(&combo, 29, 1); // left ctrl down
        assert!(!t.event(&combo, 31, 1)); // ctrl+S only
        t.event(&combo, 100, 1); // right alt down
        assert!(t.event(&combo, 31, 1));
        assert!(!t.event(&combo, 31, 2)); // auto-repeat
        assert!(!t.event(&combo, 31, 0)); // release
        t.event(&combo, 42, 1); // shift is now also held: not an exact match
        assert!(!t.event(&combo, 31, 1));
        t.event(&combo, 42, 0);
        t.event(&combo, 29, 0); // ctrl released
        assert!(!t.event(&combo, 31, 1));
    }

    #[test]
    fn finds_only_real_keyboards() {
        let text = "I: Bus=0011 Vendor=0001 Product=0001 Version=ab41\n\
N: Name=\"AT Translated Set 2 keyboard\"\n\
H: Handlers=sysrq kbd event3 leds\n\
B: PROP=0\n\
B: EV=120013\n\
\n\
I: Bus=0003 Vendor=046d Product=c077 Version=0111\n\
N: Name=\"USB Optical Mouse\"\n\
H: Handlers=mouse0 event4\n\
B: EV=17\n\
\n\
I: Bus=0019 Vendor=0000 Product=0001 Version=0000\n\
N: Name=\"Power Button\"\n\
H: Handlers=kbd event0\n\
B: EV=3\n\
\n\
I: Bus=0003 Vendor=1b1c Product=1b2e Version=0111\n\
N: Name=\"Corsair Keyboard\"\n\
H: Handlers=sysrq kbd event7 leds\n\
B: EV=120013\n";
        assert_eq!(keyboards_from_devices(text), ["event3", "event7"]);
        assert!(keyboards_from_devices("").is_empty());
    }

    #[test]
    fn reads_raw_input_events() {
        let mut buf = vec![0u8; event_size()];
        let o = std::mem::size_of::<libc::timeval>();
        buf[o..o + 2].copy_from_slice(&EV_KEY.to_ne_bytes());
        buf[o + 2..o + 4].copy_from_slice(&31u16.to_ne_bytes());
        buf[o + 4..o + 8].copy_from_slice(&1i32.to_ne_bytes());
        assert_eq!(parse_event(&buf), Some((EV_KEY, 31, 1)));
        assert_eq!(parse_event(&buf[..4]), None);
    }

    fn idle_hotkey() -> Hotkey {
        let (_tx, rx) = channel();
        Hotkey {
            rx,
            status: Err("test".into()),
            label: String::new(),
            window_label: String::new(),
            error: None,
            volume_error: None,
            bindings: Arc::new(Mutex::new(Bindings::default())),
            applied: None,
            volume_applied: None,
        }
    }

    #[test]
    fn volume_combos_apply_live() {
        let mut h = idle_hotkey();
        h.apply_volume("ctrl+alt+pageup", "", "bogus+");
        let b = *h.bindings.lock().unwrap();
        assert!(b.vol_up.is_some() && b.vol_down.is_none() && b.vol_mute.is_none());
        assert!(h.volume_error.is_some());
        h.apply_volume("ctrl+alt+pageup", "ctrl+alt+pagedown", "ctrl+alt+m");
        assert!(h.volume_error.is_none());
        assert!(h.bindings.lock().unwrap().vol_mute.is_some());
    }

    #[test]
    fn apply_follows_the_settings_live() {
        let mut h = idle_hotkey();
        h.apply("", "");
        assert_eq!(h.label, "Ctrl+Alt+S"); // empty = default
        assert!(h.window_label.is_empty());
        assert!(h.bindings.lock().unwrap().window.is_none());
        h.apply("pause", "ctrl+alt+l");
        assert_eq!(h.label, "Pause");
        assert_eq!(h.window_label, "Ctrl+Alt+L");
        assert!(h.error.is_none());
        let b = *h.bindings.lock().unwrap();
        assert_eq!(b.suspend.unwrap().code, 119);
        assert_eq!(b.window.unwrap().code, 38);
        // a bad text keeps the old combo and says why
        h.apply("pause", "ctrl+nonsense");
        assert!(h.error.as_deref().unwrap().contains("show/hide"));
        assert_eq!(h.window_label, "Ctrl+Alt+L");
        // and turning it off works
        h.apply("pause", "");
        assert!(h.window_label.is_empty() && h.error.is_none());
        assert!(h.bindings.lock().unwrap().window.is_none());
    }

    #[test]
    fn event_any_picks_the_combo_and_shares_modifiers() {
        let (a, _) = parse("ctrl+alt+s").unwrap();
        let (b, _) = parse("ctrl+alt+l").unwrap();
        let combos = [Some(a), None, Some(b)];
        let mut t = Tracker::default();
        assert_eq!(t.event_any(&combos, 29, 1), None); // ctrl
        assert_eq!(t.event_any(&combos, 56, 1), None); // alt
        assert_eq!(t.event_any(&combos, 31, 1), Some(0)); // S
        assert_eq!(t.event_any(&combos, 38, 1), Some(2)); // L
        assert_eq!(t.event_any(&combos, 38, 2), None); // auto-repeat
        t.event_any(&combos, 56, 0); // alt up
        assert_eq!(t.event_any(&combos, 31, 1), None);
    }
}
