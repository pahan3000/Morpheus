//! Game controller support: moving around Morpheus with a pad, and controller hotkeys.
//!
//! The design follows the Playnite overlay's XInputPoller / ControllerHotkeys:
//!
//! * Every pad is reduced to one **button mask** (A B X Y LB RB LT RT Start Back Guide LS RS and the
//!   D-pad). All pads are OR-merged, so a pad that shows up twice (Steam Input's virtual pad next to
//!   the real one) still fires each press once.
//! * The left stick counts as the D-pad (dead zone, dominant axis). Held directions repeat after
//!   280 ms, then every 85 ms. Triggers have hysteresis (on at 47 %, off at 23 %).
//! * Start acts when it is **released**, and only if no other button was pressed meanwhile, so a combo
//!   with Start never also counts as a Start press.
//! * Hotkeys are combos like `Back+A` or `LB+RB+Y`. A combo fires when its last button goes down; if
//!   several complete at once, the one with the most buttons wins. Buttons of a combo that fired are
//!   not used for navigation until they are released.
//! * While Settings records a combo, navigation and hotkeys pause (`set_capture`).
//!
//! Pads are read straight from `/dev/input/event*` (like the keyboard hotkey), so nothing extra has to
//! be installed. Logged-in users normally get access to game controllers through logind; otherwise
//! `sudo usermod -aG input $USER` does it. A press is seen even while a game has the focus, which is
//! what the controller hotkeys need. Navigation only moves Morpheus's window while it has the focus.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::hotkey::{self, HotAction, HotMsg};
use crate::{procs, windows};

// ---------------------------------------------------------------- buttons

pub const A: u32 = 1 << 0; // Cross
pub const B: u32 = 1 << 1; // Circle
pub const X: u32 = 1 << 2; // Square
pub const Y: u32 = 1 << 3; // Triangle
pub const LB: u32 = 1 << 4;
pub const RB: u32 = 1 << 5;
pub const LT: u32 = 1 << 6;
pub const RT: u32 = 1 << 7;
pub const START: u32 = 1 << 8;
pub const BACK: u32 = 1 << 9;
pub const GUIDE: u32 = 1 << 10;
pub const LS: u32 = 1 << 11; // left stick click
pub const RS: u32 = 1 << 12; // right stick click
pub const DUP: u32 = 1 << 13;
pub const DDOWN: u32 = 1 << 14;
pub const DLEFT: u32 = 1 << 15;
pub const DRIGHT: u32 = 1 << 16;

const NAMES: [&str; 17] = ["A", "B", "X", "Y", "LB", "RB", "LT", "RT", "Start", "Back", "Guide", "LS", "RS", "DUp", "DDown", "DLeft", "DRight"];

/// Order buttons are written in a combo: Back / Start / Guide first, then the rest ("Back+X", not
/// "X+Back"). Values are indexes into `NAMES`.
const DISPLAY_ORDER: [usize; 17] = [9, 8, 10, 0, 1, 2, 3, 4, 5, 6, 7, 11, 12, 13, 14, 15, 16];

/// "Back+A" -> mask. 0 for an empty text or when any part is unknown (the binding is then unset).
pub fn parse(combo: &str) -> u32 {
    let mut mask = 0;
    for part in combo.split('+') {
        let n = part.trim();
        if n.is_empty() {
            continue;
        }
        match NAMES.iter().position(|name| name.eq_ignore_ascii_case(n)) {
            Some(i) => mask |= 1 << i,
            None => return 0,
        }
    }
    mask
}

/// Mask -> "Back+A" (the text stored in settings.json).
pub fn format(mask: u32) -> String {
    DISPLAY_ORDER.iter().filter(|&&i| mask & (1 << i) != 0).map(|&i| NAMES[i]).collect::<Vec<_>>().join("+")
}

/// Re-writes a saved combo in display order, so "X+Back" reads "Back+X" too.
pub fn normalize(combo: &str) -> String {
    match parse(combo) {
        0 => combo.trim().to_string(),
        m => format(m),
    }
}

/// What a combo looks like on a button: "Back + A", or "Not set".
pub fn label(combo: &str) -> String {
    match parse(combo) {
        0 => "Not set".to_string(),
        m => format(m).replace('+', " + "),
    }
}

/// Names of the face buttons for the pad in use.
pub fn face_names(sony: bool) -> [&'static str; 4] {
    if sony { ["Cross", "Circle", "Square", "Triangle"] } else { ["A", "B", "X", "Y"] }
}

// ---------------------------------------------------------------- what a pad does to the window

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// One thing the pad did, after edge detection and key repeat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadEvent {
    Dir(Dir),
    A,
    B,
    X,
    Y,
    /// Start was pressed and released on its own.
    Start,
    LB,
    RB,
    LT,
    RT,
}

/// What the pad thread sends to the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    Nav(PadEvent),
    Hot(HotMsg),
}

/// Stick deflection (0..1) from which the stick counts as a direction (22000 / 32768).
pub const STICK_ON: f32 = 0.67;
const REPEAT_DELAY: Duration = Duration::from_millis(280);
const REPEAT_INTERVAL: Duration = Duration::from_millis(85);
/// Triggers: pressed above ON, released only below OFF.
const TRIGGER_ON: f32 = 120.0 / 255.0;
const TRIGGER_OFF: f32 = 60.0 / 255.0;

#[derive(Default)]
struct Repeat {
    since: Option<Instant>,
    last: Option<Instant>,
}

impl Repeat {
    /// True when the direction should act now: at the first press, then after the delay at the interval.
    fn step(&mut self, down: bool, now: Instant) -> bool {
        if !down {
            *self = Repeat::default();
            return false;
        }
        match self.since {
            None => {
                self.since = Some(now);
                self.last = Some(now);
                true
            }
            Some(since) => {
                let last = self.last.unwrap_or(since);
                if now.duration_since(since) >= REPEAT_DELAY && now.duration_since(last) >= REPEAT_INTERVAL {
                    self.last = Some(now);
                    true
                } else {
                    false
                }
            }
        }
    }
}

/// Turns the merged pad state into navigation events.
#[derive(Default)]
pub struct Nav {
    prev: u32,
    reps: [Repeat; 4],
    start_used: bool,
}

/// Up, down, left, right from the stick: the dominant axis wins. `sy` is positive downwards.
fn stick_dirs(sx: f32, sy: f32) -> [bool; 4] {
    let (ax, ay) = (sx.abs(), sy.abs());
    if ax < STICK_ON && ay < STICK_ON {
        return [false; 4];
    }
    if ay >= ax { [sy < 0.0, sy > 0.0, false, false] } else { [false, false, sx < 0.0, sx > 0.0] }
}

impl Nav {
    /// Forget everything and treat `mask` as already held (nothing fires when it is released).
    pub fn reset(&mut self, mask: u32) {
        *self = Nav { prev: mask, ..Nav::default() };
    }

    pub fn step(&mut self, now: Instant, mask: u32, sx: f32, sy: f32) -> Vec<PadEvent> {
        let mut out = Vec::new();
        let s = stick_dirs(sx, sy);
        let mut up = mask & DUP != 0 || s[0];
        let mut down = mask & DDOWN != 0 || s[1];
        let mut left = mask & DLEFT != 0 || s[2];
        let mut right = mask & DRIGHT != 0 || s[3];
        if up && down {
            up = false;
            down = false;
        }
        if left && right {
            left = false;
            right = false;
        }
        for (i, (down, dir)) in [(up, Dir::Up), (down, Dir::Down), (left, Dir::Left), (right, Dir::Right)].into_iter().enumerate() {
            if self.reps[i].step(down, now) {
                out.push(PadEvent::Dir(dir));
            }
        }
        let pressed = |b: u32| mask & b != 0 && self.prev & b == 0;
        for (b, ev) in [(A, PadEvent::A), (B, PadEvent::B), (X, PadEvent::X), (Y, PadEvent::Y), (LB, PadEvent::LB), (RB, PadEvent::RB), (LT, PadEvent::LT), (RT, PadEvent::RT)] {
            if pressed(b) {
                out.push(ev);
            }
        }
        // Start acts on release, unless something else was pressed while it was held.
        let start_down = mask & START != 0;
        if start_down && mask & !START != 0 {
            self.start_used = true;
        }
        if !start_down {
            if self.prev & START != 0 && !self.start_used {
                out.push(PadEvent::Start);
            }
            self.start_used = false;
        }
        self.prev = mask;
        out
    }
}

/// The Guide button, as in the Playnite overlay extension: it acts the moment it is pressed (the rising edge),
/// once per press, whatever else is held. (A controller hotkey that itself uses Guide switches this off, see below.)
#[derive(Default)]
pub struct GuideTap {
    held: bool,
}

impl GuideTap {
    pub fn reset(&mut self) {
        *self = GuideTap::default();
    }

    /// True on the frame Guide goes down.
    pub fn step(&mut self, mask: u32) -> bool {
        let down = mask & GUIDE != 0;
        let fire = down && !self.held;
        self.held = down;
        fire
    }
}

/// What one Guide press does with a game running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideAct {
    /// A press right after the overlay opened: not a close.
    Ignore,
    Close,
    Open,
    FocusGame,
}

/// The whole Guide rule in one place. `game_front` is `None` when the window manager can't say.
/// Morpheus's own window in front (or the game not known to be in front) always means "bring the game forward":
/// the overlay only ever opens over a game that is already on screen, so the first press is never an overlay.
pub fn guide_decision(overlay_on: bool, open: bool, opened_recently: bool, morpheus_front: bool, game_front: Option<bool>) -> GuideAct {
    if !overlay_on {
        return GuideAct::FocusGame;
    }
    if open {
        return if opened_recently { GuideAct::Ignore } else { GuideAct::Close };
    }
    if morpheus_front {
        return GuideAct::FocusGame;
    }
    if game_front == Some(true) {
        GuideAct::Open
    } else {
        GuideAct::FocusGame
    }
}

/// Guide: with a game running, bring its window to the front (or open / close the overlay over it); otherwise bring
/// Morpheus's. Runs on its own thread (asking the window manager takes a moment). Every decision is written to the
/// overlay log (`guide: ...`) so a wrong one can be read back.
fn guide_focus(tx: Sender<Msg>, ctx: egui::Context) {
    use std::sync::atomic::Ordering::Relaxed;
    if crate::hotkey::guide_bounced(400) {
        return; // the same press twice
    }
    let log = |m: &str| crate::advanced::overlay_log(&format!("guide: {m}"));
    let groups = procs::scan();
    let newest = groups.iter().filter(|(_, p)| !p.is_empty()).max_by_key(|(_, p)| p.iter().map(|p| p.pid).min());
    match newest {
        Some((key, list)) => {
            let pids: Vec<u32> = list.iter().map(|p| p.pid).collect();
            // Like the overlay extension: a suspended game is only resumed and brought back, no overlay
            // (opening it over a frozen process was what hung games there).
            // ANY stopped process means the game is frozen: a helper that started after the freeze (or never got the
            // signal) used to make a frozen game look like a running one, so Guide never resumed it.
            if list.iter().any(|p| p.stopped) {
                crate::hotkey::GUIDE_OVERLAY_OPEN.store(false, Relaxed);
                // Close an overlay left over from before the suspend, and block any other path from opening one.
                crate::hotkey::note_guide_resume();
                let _ = tx.send(Msg::Hot(HotMsg::GuideClose));
                ctx.request_repaint();
                let msg = crate::hotkey::toggle(); // thaws the frozen games
                std::thread::sleep(Duration::from_millis(120)); // the windows need a moment after the thaw
                let how = windows::restore(key, &pids);
                // Once more a little later: a game that was minimized with its processes frozen maps its window again
                // only after it has run for a moment, and the first request can come too early.
                std::thread::sleep(Duration::from_millis(350));
                let pids2 = procs::game_pids(key);
                let how2 = windows::restore(key, if pids2.is_empty() { &pids } else { &pids2 });
                log(&format!("game {key} was suspended ({} of {} processes stopped): resumed and focused ({how:?}, {how2:?})", list.iter().filter(|p| p.stopped).count(), list.len()));
                let _ = tx.send(Msg::Hot(HotMsg::Toast(msg)));
                ctx.request_repaint();
                return;
            }
            let overlay_on = crate::hotkey::GUIDE_OVERLAY.load(Relaxed);
            let open = crate::hotkey::GUIDE_OVERLAY_OPEN.load(Relaxed);
            let recently = crate::hotkey::overlay_opened_within(500);
            let morpheus_front = crate::hotkey::MAIN_FOCUSED.load(Relaxed);
            // Only asked when it can change the answer (it takes a moment).
            let game_front = if overlay_on && !open && !morpheus_front { windows::game_in_front(&pids) } else { None };
            let act = guide_decision(overlay_on, open, recently, morpheus_front, game_front);
            log(&format!("game {key}: overlay_on={overlay_on} open={open} just_opened={recently} morpheus_focused={morpheus_front} game_in_front={game_front:?} -> {act:?}"));
            match act {
                GuideAct::Ignore => {}
                GuideAct::Close => {
                    crate::hotkey::GUIDE_PENDING.store(true, Relaxed);
                    crate::hotkey::GUIDE_OVERLAY_OPEN.store(false, Relaxed);
                    let _ = tx.send(Msg::Hot(HotMsg::GuideClose));
                    ctx.request_repaint();
                    // If the window did not handle it (no frame came), say so in the log and let go of the flag.
                    let ctx2 = ctx.clone();
                    let _ = std::thread::Builder::new().name("morpheus-pad-guide-watch".into()).spawn(move || {
                        for _ in 0..6 {
                            std::thread::sleep(Duration::from_millis(100));
                            if !crate::hotkey::GUIDE_PENDING.load(Relaxed) {
                                return;
                            }
                            ctx2.request_repaint();
                        }
                        crate::advanced::overlay_log("guide: the window did not handle the close message within 600 ms");
                        crate::hotkey::GUIDE_PENDING.store(false, Relaxed);
                    });
                }
                GuideAct::Open => {
                    crate::hotkey::GUIDE_PENDING.store(true, Relaxed);
                    crate::hotkey::GUIDE_OVERLAY_OPEN.store(true, Relaxed);
                    crate::hotkey::note_overlay_opened();
                    let _ = tx.send(Msg::Hot(HotMsg::GuideOpen));
                    ctx.request_repaint();
                    let ctx2 = ctx.clone();
                    let _ = std::thread::Builder::new().name("morpheus-pad-guide-watch".into()).spawn(move || {
                        for _ in 0..6 {
                            std::thread::sleep(Duration::from_millis(100));
                            if !crate::hotkey::GUIDE_PENDING.load(Relaxed) {
                                return;
                            }
                            ctx2.request_repaint();
                        }
                        crate::advanced::overlay_log("guide: the window did not handle the open message within 600 ms");
                        crate::hotkey::GUIDE_PENDING.store(false, Relaxed);
                    });
                }
                GuideAct::FocusGame => match windows::restore(key, &pids) {
                    Ok(how) => log(&format!("asked {how} to focus the game")),
                    Err(e) => {
                        log(&format!("couldn't focus the game: {e}"));
                        let _ = tx.send(Msg::Hot(HotMsg::Toast(format!("Guide: couldn't focus the game: {e}"))));
                    }
                },
            }
        }
        None => {
            // No game: Morpheus comes forward. Through the window manager first (works on Wayland, where a window
            // can't focus itself; also takes it out of the tray), then the window's own request.
            crate::windows::USER_WANTS_MORPHEUS.store(true, Relaxed);
            let _ = windows::set_morpheus_hidden(false);
            let how = windows::restore("morpheus:self", &[std::process::id()]);
            log(&format!("no game running: focusing Morpheus ({how:?})"));
            let _ = tx.send(Msg::Hot(HotMsg::FocusWindow));
            ctx.request_repaint();
            // The window may still be mapping after being taken out of the tray / minimized state: ask once more.
            std::thread::sleep(Duration::from_millis(250));
            let _ = windows::set_morpheus_hidden(false);
            let how2 = windows::restore("morpheus:self", &[std::process::id()]);
            log(&format!("no game running: asked KWin again ({how2:?})"));
        }
    }
    ctx.request_repaint();
}

/// Edge-detects the controller hotkeys.
#[derive(Default)]
pub struct Combos {
    prev: u32,
}

impl Combos {
    pub fn reset(&mut self, mask: u32) {
        self.prev = mask;
    }

    /// The action whose combo just became fully held. When several complete at once, the one with the
    /// most buttons wins.
    pub fn update(&mut self, mask: u32, bindings: &[(HotAction, u32)]) -> Option<HotAction> {
        let prev = std::mem::replace(&mut self.prev, mask);
        if mask == 0 || mask == prev {
            return None;
        }
        let mut best: Option<(HotAction, u32)> = None;
        for &(action, m) in bindings {
            if m == 0 || mask & m != m || prev & m == m {
                continue;
            }
            let bits = m.count_ones();
            if best.is_none_or(|(_, b)| bits > b) {
                best = Some((action, bits));
            }
        }
        best.map(|(a, _)| a)
    }
}

// ---------------------------------------------------------------- one pad (evdev)

const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;

const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_Z: u16 = 0x02;
const ABS_RZ: u16 = 0x05;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT0Y: u16 = 0x11;
const BTN_SOUTH: u16 = 0x130;

const VENDOR_SONY: u16 = 0x054c;
const VENDOR_NINTENDO: u16 = 0x057e;
const VENDOR_VALVE: u16 = 0x28de;

#[derive(Debug, Clone, Copy, PartialEq)]
struct AbsInfo {
    value: i32,
    min: i32,
    max: i32,
}

impl AbsInfo {
    /// Position on the axis: -1.0 .. 1.0 around the middle.
    fn centered(&self, v: i32) -> f32 {
        let half = (self.max - self.min) as f32 / 2.0;
        if half <= 0.0 {
            return 0.0;
        }
        ((v as f32 - (self.min + self.max) as f32 / 2.0) / half).clamp(-1.0, 1.0)
    }

    /// Position on the axis: 0.0 .. 1.0 from the low end.
    fn fraction(&self, v: i32) -> f32 {
        let span = (self.max - self.min) as f32;
        if span <= 0.0 {
            return 0.0;
        }
        ((v - self.min) as f32 / span).clamp(0.0, 1.0)
    }

    /// An analog trigger rests at its low end; a stick (which may use the same axis number on some
    /// pads) rests in the middle.
    fn rests_low(&self) -> bool {
        self.fraction(self.value) <= 0.25
    }
}

/// What the kernel told us about a pad when it was opened.
#[derive(Debug, Clone)]
struct Probe {
    name: String,
    /// Left action button = X (Sony, Nintendo, Valve drivers follow the kernel's gamepad layout). The
    /// Xbox driver reports its X as BTN_NORTH and Y as BTN_WEST instead.
    spec_xy: bool,
    sony: bool,
    x: AbsInfo,
    y: AbsInfo,
    lt: Option<AbsInfo>,
    rt: Option<AbsInfo>,
    hat_x: Option<AbsInfo>,
    hat_y: Option<AbsInfo>,
}

fn is_sony(vendor: u16, name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    vendor == VENDOR_SONY || n.contains("dualsense") || n.contains("dualshock") || n.contains("playstation") || n.contains("wireless controller")
}

/// Linux button code -> our button.
fn code_to_bit(code: u16, spec_xy: bool) -> Option<u32> {
    Some(match code {
        0x130 => A,                           // BTN_SOUTH
        0x131 => B,                           // BTN_EAST
        0x133 => if spec_xy { Y } else { X }, // BTN_NORTH
        0x134 => if spec_xy { X } else { Y }, // BTN_WEST
        0x136 => LB,                          // BTN_TL
        0x137 => RB,                          // BTN_TR
        0x138 => LT,                          // BTN_TL2
        0x139 => RT,                          // BTN_TR2
        0x13a => BACK,                        // BTN_SELECT
        0x13b => START,
        0x13c => GUIDE, // BTN_MODE
        0x13d => LS,    // BTN_THUMBL
        0x13e => RS,    // BTN_THUMBR
        0x220 => DUP,
        0x221 => DDOWN,
        0x222 => DLEFT,
        0x223 => DRIGHT,
        _ => return None,
    })
}

/// The live state of one pad.
struct Dev {
    probe: Probe,
    keys: u32,
    hat: (i32, i32),
    stick: (f32, f32),
    lt: bool,
    rt: bool,
}

impl Dev {
    fn new(probe: Probe) -> Self {
        Dev { probe, keys: 0, hat: (0, 0), stick: (0.0, 0.0), lt: false, rt: false }
    }

    /// Feed one input event (type, code, value).
    fn apply(&mut self, ty: u16, code: u16, value: i32) {
        match ty {
            EV_KEY => {
                if let Some(bit) = code_to_bit(code, self.probe.spec_xy) {
                    if value != 0 {
                        self.keys |= bit;
                    } else {
                        self.keys &= !bit;
                    }
                }
            }
            EV_ABS => match code {
                ABS_X => self.stick.0 = self.probe.x.centered(value),
                ABS_Y => self.stick.1 = self.probe.y.centered(value),
                ABS_HAT0X => self.hat.0 = self.probe.hat_x.map_or(value, |i| sign_around(i, value)),
                ABS_HAT0Y => self.hat.1 = self.probe.hat_y.map_or(value, |i| sign_around(i, value)),
                ABS_Z => {
                    if let Some(i) = self.probe.lt {
                        self.lt = trigger(self.lt, i.fraction(value));
                    }
                }
                ABS_RZ => {
                    if let Some(i) = self.probe.rt {
                        self.rt = trigger(self.rt, i.fraction(value));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn mask(&self) -> u32 {
        let mut m = self.keys;
        if self.hat.0 < 0 {
            m |= DLEFT;
        } else if self.hat.0 > 0 {
            m |= DRIGHT;
        }
        if self.hat.1 < 0 {
            m |= DUP;
        } else if self.hat.1 > 0 {
            m |= DDOWN;
        }
        if self.lt {
            m |= LT;
        }
        if self.rt {
            m |= RT;
        }
        m
    }
}

fn sign_around(i: AbsInfo, v: i32) -> i32 {
    let mid = (i.min + i.max) / 2;
    (v - mid).signum()
}

fn trigger(was_down: bool, fraction: f32) -> bool {
    fraction >= if was_down { TRIGGER_OFF } else { TRIGGER_ON }
}

// ---- ioctl (linux/input.h), the same layout on x86_64, aarch64, arm and riscv

const fn ioc_read(ty: u8, nr: u8, size: usize) -> libc::c_ulong {
    ((2u32 << 30) | ((size as u32) << 16) | ((ty as u32) << 8) | nr as u32) as libc::c_ulong
}

fn ioctl_read(file: &File, request: libc::c_ulong, buf: &mut [u8]) -> bool {
    // SAFETY: `buf` is valid for the size encoded in the request, and the fd is open.
    unsafe { libc::ioctl(file.as_raw_fd(), request as _, buf.as_mut_ptr()) >= 0 }
}

fn test_bit(bits: &[u8], n: usize) -> bool {
    bits.get(n / 8).is_some_and(|b| b & (1 << (n % 8)) != 0)
}

fn read_abs(file: &File, axis: u16) -> Option<AbsInfo> {
    // struct input_absinfo { s32 value, minimum, maximum, fuzz, flat, resolution }
    let mut buf = [0u8; 24];
    if !ioctl_read(file, ioc_read(b'E', 0x40 + axis as u8, 24), &mut buf) {
        return None;
    }
    let n = |i: usize| i32::from_ne_bytes([buf[i * 4], buf[i * 4 + 1], buf[i * 4 + 2], buf[i * 4 + 3]]);
    Some(AbsInfo { value: n(0), min: n(1), max: n(2) })
}

/// Is this event device a game pad? Needs the face buttons and a left stick.
fn probe(file: &File) -> Option<Probe> {
    let mut types = [0u8; 4];
    if !ioctl_read(file, ioc_read(b'E', 0x20, 4), &mut types) || !test_bit(&types, EV_KEY as usize) || !test_bit(&types, EV_ABS as usize) {
        return None;
    }
    let mut keys = [0u8; 96]; // KEY_MAX = 0x2ff
    if !ioctl_read(file, ioc_read(b'E', 0x20 + EV_KEY as u8, 96), &mut keys) || !test_bit(&keys, BTN_SOUTH as usize) {
        return None;
    }
    let mut axes = [0u8; 8]; // ABS_MAX = 0x3f
    if !ioctl_read(file, ioc_read(b'E', 0x20 + EV_ABS as u8, 8), &mut axes) || !test_bit(&axes, ABS_X as usize) || !test_bit(&axes, ABS_Y as usize) {
        return None;
    }
    let mut id = [0u8; 8]; // struct input_id { u16 bustype, vendor, product, version }
    let vendor = if ioctl_read(file, ioc_read(b'E', 0x02, 8), &mut id) { u16::from_ne_bytes([id[2], id[3]]) } else { 0 };
    let mut name_buf = [0u8; 256];
    let name = if ioctl_read(file, ioc_read(b'E', 0x06, 256), &mut name_buf) {
        let end = name_buf.iter().position(|&b| b == 0).unwrap_or(name_buf.len());
        String::from_utf8_lossy(&name_buf[..end]).into_owned()
    } else {
        String::new()
    };
    let has = |axis: u16| test_bit(&axes, axis as usize).then(|| read_abs(file, axis)).flatten();
    Some(Probe {
        spec_xy: matches!(vendor, VENDOR_SONY | VENDOR_NINTENDO | VENDOR_VALVE),
        sony: is_sony(vendor, &name),
        name,
        x: has(ABS_X)?,
        y: has(ABS_Y)?,
        // A trigger axis rests at its low end. (Some pads put the right stick on these axes.)
        lt: has(ABS_Z).filter(AbsInfo::rests_low),
        rt: has(ABS_RZ).filter(AbsInfo::rests_low),
        hat_x: has(ABS_HAT0X),
        hat_y: has(ABS_HAT0Y),
    })
}

// ---------------------------------------------------------------- finding pads

/// An event device that might be a pad, from /proc/bus/input/devices.
#[derive(Debug, PartialEq, Eq)]
struct Candidate {
    event: String,
    name: String,
}

/// Event devices that have keys and axes (so they could be a pad) in the text of
/// /proc/bus/input/devices. The real check is `probe`.
fn candidates_from_devices(text: &str) -> Vec<Candidate> {
    let mut found = Vec::new();
    for block in text.split("\n\n") {
        let (mut event, mut name, mut ev_bits) = (None, String::new(), 0u64);
        for line in block.lines() {
            if let Some(h) = line.strip_prefix("H: Handlers=") {
                event = h.split_whitespace().find(|w| w.starts_with("event")).map(String::from);
            } else if let Some(n) = line.strip_prefix("N: Name=") {
                name = n.trim().trim_matches('"').to_string();
            } else if let Some(ev) = line.strip_prefix("B: EV=") {
                ev_bits = u64::from_str_radix(ev.trim(), 16).unwrap_or(0);
            }
        }
        let wanted = (1u64 << EV_KEY) | (1u64 << EV_ABS);
        if let (Some(event), true) = (event, ev_bits & wanted == wanted) {
            found.push(Candidate { event, name });
        }
    }
    found
}

// ---------------------------------------------------------------- shared state and the pad thread

#[derive(Clone)]
struct Snapshot {
    name: String,
    mask: u32,
    stick: (f32, f32),
    sony: bool,
    last_active: Instant,
}

#[derive(Default)]
struct Shared {
    devs: Mutex<HashMap<String, Snapshot>>,
    /// Event devices that have a reader thread.
    active: Mutex<HashSet<String>>,
    capture: AtomicBool,
    /// A second handle on every pad that has a reader, to take / give back the exclusive grab while the overlay is up.
    grab_files: Mutex<HashMap<String, File>>,
    mask: AtomicU32,
    connected: AtomicUsize,
    sony: AtomicBool,
    bindings: Mutex<Vec<(HotAction, u32)>>,
    denied: AtomicBool,
    names: Mutex<Vec<String>>,
}

pub struct Pad {
    /// Navigation presses and hotkey results.
    pub rx: Receiver<Msg>,
    shared: Arc<Shared>,
    applied: Option<[String; 5]>,
}

impl Pad {
    pub fn start(ctx: egui::Context) -> Pad {
        let (tx, rx) = channel();
        let shared = Arc::new(Shared::default());
        {
            let shared = shared.clone();
            let _ = std::thread::Builder::new().name("morpheus-pad".into()).spawn(move || hub(ctx, tx, shared));
        }
        Pad { rx, shared, applied: None }
    }

    /// Makes the combos from the settings the active ones. Cheap when nothing changed.
    pub fn set_hotkeys(&mut self, suspend: &str, window: &str, vol_up: &str, vol_down: &str, vol_mute: &str) {
        let key = [normalize(suspend), normalize(window), normalize(vol_up), normalize(vol_down), normalize(vol_mute)];
        if self.applied.as_ref() == Some(&key) {
            return;
        }
        let list = vec![
            (HotAction::Suspend, parse(&key[0])),
            (HotAction::ToggleWindow, parse(&key[1])),
            (HotAction::VolUp, parse(&key[2])),
            (HotAction::VolDown, parse(&key[3])),
            (HotAction::VolMute, parse(&key[4])),
        ];
        if let Ok(mut b) = self.shared.bindings.lock() {
            *b = list;
        }
        self.applied = Some(key);
    }

    /// While on, the pad only reports what is held (see `held`): no navigation, no hotkeys.
    pub fn set_capture(&self, on: bool) {
        self.shared.capture.store(on, Ordering::Relaxed);
    }

    /// Buttons held right now on all pads.
    pub fn held(&self) -> u32 {
        self.shared.mask.load(Ordering::Relaxed)
    }

    pub fn connected(&self) -> usize {
        self.shared.connected.load(Ordering::Relaxed)
    }

    /// True while the pad in use is a DualShock / DualSense (button names change).
    pub fn sony(&self) -> bool {
        self.shared.sony.load(Ordering::Relaxed)
    }

    pub fn names(&self) -> Vec<String> {
        self.shared.names.lock().map(|n| n.clone()).unwrap_or_default()
    }

    /// Set when a pad was found but could not be opened.
    pub fn no_access(&self) -> bool {
        self.shared.denied.load(Ordering::Relaxed)
    }
}

/// Reads one pad until it is unplugged.
fn run_device(path: String, file: File, probe: Probe, shared: Arc<Shared>) {
    let mut file = file;
    let mut buf = vec![0u8; hotkey::event_size()];
    let (name, sony) = (probe.name.clone(), probe.sony);
    let mut dev = Dev::new(probe);
    while file.read_exact(&mut buf).is_ok() {
        let Some((ty, code, value)) = hotkey::parse_event(&buf) else { continue };
        dev.apply(ty, code, value);
        // Publish once per report (SYN_REPORT), not per event.
        if ty == 0 && code == SYN_REPORT {
            let mask = dev.mask();
            if let Ok(mut devs) = shared.devs.lock() {
                let now = Instant::now();
                let busy = mask != 0 || dev.stick.0.abs() > 0.3 || dev.stick.1.abs() > 0.3;
                let last_active = if busy { now } else { devs.get(&path).map_or(now, |s| s.last_active) };
                devs.insert(path.clone(), Snapshot { name: name.clone(), mask, stick: dev.stick, sony, last_active });
            }
        }
    }
    // Unplugged (or read error): forget the pad; the scan picks it up again when it comes back.
    if let Ok(mut devs) = shared.devs.lock() {
        devs.remove(&path);
    }
    if let Ok(mut active) = shared.active.lock() {
        active.remove(&path);
    }
    if let Ok(mut g) = shared.grab_files.lock() {
        g.remove(&path);
    }
}

/// EVIOCGRAB = _IOW('E', 0x90, int): while grabbed, only this process gets the pad's events.
const EVIOCGRAB: libc::c_ulong = 0x4004_4590;

fn set_grab(file: &File, on: bool) -> bool {
    // SAFETY: plain ioctl on an open evdev fd with an integer argument.
    unsafe { libc::ioctl(file.as_raw_fd(), EVIOCGRAB, libc::c_ulong::from(on)) == 0 }
}

/// While the overlay is up the pads are grabbed, so the game does not also react to what is pressed to move
/// around the overlay (Morpheus reads the pads from /dev/input itself, so without the grab both see every press).
/// The grab is taken once nothing is held or pushed (a game that saw a button go down must also see it go up) and given
/// back at once when the overlay closes. The kernel drops a grab with the fd, so a crash can't leave a pad stuck.
fn apply_grab(shared: &Shared, want: bool, idle: bool, grabbed: &mut HashSet<String>, failed: &mut HashSet<String>) {
    let Ok(files) = shared.grab_files.lock() else { return };
    grabbed.retain(|p| files.contains_key(p));
    failed.retain(|p| files.contains_key(p));
    for (path, file) in files.iter() {
        if want && !grabbed.contains(path) && !failed.contains(path) && idle {
            if set_grab(file, true) {
                grabbed.insert(path.clone());
                crate::advanced::overlay_log(&format!("pad grabbed for the overlay: {path}"));
            } else {
                failed.insert(path.clone());
                crate::advanced::overlay_log(&format!("pad grab failed (another program holds it?): {path}"));
            }
        } else if !want {
            failed.remove(path);
            if grabbed.remove(path) {
                set_grab(file, false);
                crate::advanced::overlay_log(&format!("pad given back to the game: {path}"));
            }
        }
    }
}

/// Starts a reader for every pad that has none yet. `ignored` remembers devices that are not pads.
fn scan(shared: &Arc<Shared>, ignored: &mut HashSet<String>) {
    let Ok(text) = std::fs::read_to_string("/proc/bus/input/devices") else { return };
    let mut denied = false;
    for c in candidates_from_devices(&text) {
        let path = format!("/dev/input/{}", c.event);
        let sig = format!("{path}:{}", c.name);
        if ignored.contains(&sig) || shared.active.lock().map(|a| a.contains(&path)).unwrap_or(true) {
            continue;
        }
        match File::open(&path) {
            Ok(file) => match probe(&file) {
                Some(p) => {
                    if let Ok(mut a) = shared.active.lock() {
                        a.insert(path.clone());
                    }
                    if let (Ok(dup), Ok(mut g)) = (file.try_clone(), shared.grab_files.lock()) {
                        g.insert(path.clone(), dup);
                    }
                    let for_thread = shared.clone();
                    let spawned = std::thread::Builder::new().name("morpheus-pad-dev".into()).spawn({
                        let path = path.clone();
                        move || run_device(path, file, p, for_thread)
                    });
                    if spawned.is_err() {
                        if let Ok(mut a) = shared.active.lock() {
                            a.remove(&path);
                        }
                        if let Ok(mut g) = shared.grab_files.lock() {
                            g.remove(&path);
                        }
                    }
                }
                None => {
                    ignored.insert(sig);
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => denied = true,
            Err(_) => {}
        }
    }
    shared.denied.store(denied, Ordering::Relaxed);
}

/// All pads in one state: buttons OR-merged, the stick that is pushed furthest, and the family of the
/// pad touched last.
fn merge(devs: &HashMap<String, Snapshot>) -> (u32, (f32, f32), bool) {
    let mut mask = 0;
    let mut stick = (0.0f32, 0.0f32);
    let mut newest: Option<&Snapshot> = None;
    for s in devs.values() {
        mask |= s.mask;
        if s.stick.0.hypot(s.stick.1) > stick.0.hypot(stick.1) {
            stick = s.stick;
        }
        if newest.is_none_or(|n| s.last_active > n.last_active) {
            newest = Some(s);
        }
    }
    (mask, stick, newest.is_some_and(|s| s.sony))
}

/// The one thread that turns pad state into events (the overlay's 16 ms poll).
fn hub(ctx: egui::Context, tx: Sender<Msg>, shared: Arc<Shared>) {
    let mut nav = Nav::default();
    let mut combos = Combos::default();
    let mut guide = GuideTap::default();
    let mut last_mask = 0u32;
    let mut last_logged = 0u32;
    let mut suppress = 0u32; // buttons of a combo that fired, held back from navigation until released
    let mut ignored = HashSet::new();
    let mut grabbed: HashSet<String> = HashSet::new();
    let mut grab_failed: HashSet<String> = HashSet::new();
    let mut last_scan: Option<Instant> = None;
    loop {
        if last_scan.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
            scan(&shared, &mut ignored);
            last_scan = Some(Instant::now());
        }
        let (mask, (sx, sy), sony, count, names) = {
            let Ok(devs) = shared.devs.lock() else { return };
            let (mask, stick, sony) = merge(&devs);
            let mut names: Vec<String> = devs.values().map(|s| s.name.clone()).collect();
            names.sort();
            (mask, stick, sony, devs.len(), names)
        };
        shared.mask.store(mask, Ordering::Relaxed);
        if mask != 0 || sx.abs() > 0.5 || sy.abs() > 0.5 {
            crate::cursor::note_pad(); // the pointer over a game hides while the pad is in use
        }
        apply_grab(&shared, crate::hotkey::GUIDE_OVERLAY_OPEN.load(Ordering::Relaxed), mask == 0 && sx.abs() < 0.2 && sy.abs() < 0.2, &mut grabbed, &mut grab_failed);
        shared.sony.store(sony, Ordering::Relaxed);
        shared.connected.store(count, Ordering::Relaxed);
        if let Ok(mut n) = shared.names.lock() {
            if *n != names {
                crate::advanced::pad_log(&format!("controllers connected: {names:?}"));
                ctx.request_repaint(); // the window reacts to a pad coming or going
                *n = names;
            }
        }
        if count == 0 {
            nav.reset(0);
            combos.reset(0);
            guide.reset();
            suppress = 0;
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        if shared.capture.load(Ordering::Relaxed) {
            // Settings is recording a combo: swallow everything, so nothing fires when it ends.
            nav.reset(mask);
            combos.reset(mask);
            guide.reset();
            suppress = mask;
            std::thread::sleep(Duration::from_millis(16));
            continue;
        }

        let mut woke = false;
        let mut bindings = shared.bindings.lock().map(|b| b.clone()).unwrap_or_default();
        // "Guide" alone bound to show / hide is the old way of getting what the Guide button does now, and it is
        // smarter: it resumes a frozen game, focuses the game, opens / closes the overlay and, with no game, brings
        // Morpheus forward (that combo only toggled the overlay or minimized Morpheus). Leave that one to the Guide logic.
        bindings.retain(|(a, m)| !(*a == HotAction::ToggleWindow && *m == GUIDE));
        if let Some(action) = combos.update(mask, &bindings) {
            suppress |= mask;
            woke = true;
            match action {
                HotAction::Suspend => {
                    // Freezing can take a moment (minimizing the window): not on this thread.
                    let (tx, ctx) = (tx.clone(), ctx.clone());
                    let _ = std::thread::Builder::new().name("morpheus-pad-suspend".into()).spawn(move || {
                        let msg = hotkey::toggle();
                        hotkey::notify(&msg);
                        let _ = tx.send(Msg::Hot(HotMsg::Toast(msg)));
                        ctx.request_repaint();
                    });
                }
                HotAction::ToggleWindow => {
                    // A frozen game is resumed and focused instead (the overlay over a frozen process is what hung games).
                    let (tx2, ctx2) = (tx.clone(), ctx.clone());
                    let _ = std::thread::Builder::new().name("morpheus-pad-window".into()).spawn(move || {
                        let groups = procs::scan();
                        let frozen = groups.iter().find(|(_, p)| p.iter().any(|p| p.stopped)).map(|(k, p)| (k.clone(), p.iter().map(|p| p.pid).collect::<Vec<u32>>()));
                        if let Some((key, pids)) = frozen {
                            let msg = crate::hotkey::toggle();
                            std::thread::sleep(Duration::from_millis(120));
                            let how = windows::restore(&key, &pids);
                            crate::advanced::overlay_log(&format!("hotkey: game {key} was suspended: resumed and focused ({how:?})"));
                            let _ = tx2.send(Msg::Hot(HotMsg::Toast(msg)));
                        } else {
                            let _ = tx2.send(Msg::Hot(HotMsg::ToggleWindow));
                        }
                        ctx2.request_repaint();
                    });
                }
                HotAction::VolUp | HotAction::VolDown | HotAction::VolMute => {
                    // wpctl and notify-send take a moment: not on this thread.
                    let (tx, ctx) = (tx.clone(), ctx.clone());
                    let _ = std::thread::Builder::new().name("morpheus-pad-volume".into()).spawn(move || {
                        let msg = match action {
                            HotAction::VolUp => hotkey::volume_step(1),
                            HotAction::VolDown => hotkey::volume_step(-1),
                            _ => hotkey::volume_mute_toggle(),
                        };
                        hotkey::notify_volume(&msg);
                        let _ = tx.send(Msg::Hot(HotMsg::Volume(msg)));
                        ctx.request_repaint();
                    });
                }
            }
        }
        if mask != last_logged {
            crate::advanced::pad_log(&format!("buttons {last_logged:#x} -> {mask:#x}"));
            last_logged = mask;
        }
        // A Guide press (on press, like the Playnite overlay) focuses the game / opens the overlay / focuses Morpheus, unless a controller hotkey uses Guide itself.
        // Diagnostics: every change of the merged buttons, to catch a button that stays stuck down.
        if mask != last_mask && (crate::hotkey::GUIDE_OVERLAY_OPEN.load(Ordering::Relaxed) || (mask ^ last_mask) & GUIDE != 0) {
            crate::advanced::overlay_log(&format!("pad buttons: {last_mask:#x} -> {mask:#x} ({count} pads)"));
            last_mask = mask;
        }
        if guide.step(mask) && !bindings.iter().any(|(_, m)| m & GUIDE != 0) {
            woke = true;
            let (tx, ctx) = (tx.clone(), ctx.clone());
            let _ = std::thread::Builder::new().name("morpheus-pad-guide".into()).spawn(move || guide_focus(tx, ctx));
        }
        let nav_mask = mask & !suppress;
        suppress &= mask;
        for ev in nav.step(Instant::now(), nav_mask, sx, sy) {
            woke = true;
            if tx.send(Msg::Nav(ev)).is_err() {
                return; // the window is gone
            }
        }
        if woke {
            ctx.request_repaint();
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t0() -> Instant {
        Instant::now()
    }

    #[test]
    fn guide_rule() {
        use GuideAct::*;
        // overlay off: always the game
        assert_eq!(guide_decision(false, false, false, false, Some(true)), FocusGame);
        // overlay up: a close, unless it only just opened
        assert_eq!(guide_decision(true, true, false, false, None), Close);
        assert_eq!(guide_decision(true, true, false, true, None), Close);
        assert_eq!(guide_decision(true, true, true, false, None), Ignore);
        // Morpheus in front: the first press is never an overlay, even if the window manager says "game"
        assert_eq!(guide_decision(true, false, false, true, Some(true)), FocusGame);
        // game known in front: overlay; behind or unknown: bring it forward
        assert_eq!(guide_decision(true, false, false, false, Some(true)), Open);
        assert_eq!(guide_decision(true, false, false, false, Some(false)), FocusGame);
        assert_eq!(guide_decision(true, false, false, false, None), FocusGame);
    }

    #[test]
    fn combos_parse_and_format_in_display_order() {
        assert_eq!(parse("Back+A"), BACK | A);
        assert_eq!(parse(" back + a "), BACK | A);
        assert_eq!(parse("LB+RB+Y"), LB | RB | Y);
        assert_eq!(parse(""), 0);
        assert_eq!(parse("A+Nonsense"), 0); // an unknown part unsets the binding
        assert_eq!(format(A | BACK), "Back+A");
        assert_eq!(format(Y | LB | START), "Start+Y+LB");
        assert_eq!(normalize("X+Back"), "Back+X");
        assert_eq!(normalize(""), "");
        assert_eq!(label("x+back"), "Back + X");
        assert_eq!(label(""), "Not set");
        // every name round-trips
        for (i, n) in NAMES.iter().enumerate() {
            assert_eq!(parse(n), 1 << i);
            assert_eq!(format(1 << i), *n);
        }
    }

    #[test]
    fn directions_fire_once_then_repeat() {
        let mut nav = Nav::default();
        let t = t0();
        assert_eq!(nav.step(t, DDOWN, 0.0, 0.0), [PadEvent::Dir(Dir::Down)]);
        // held, before the delay: nothing
        assert!(nav.step(t + Duration::from_millis(100), DDOWN, 0.0, 0.0).is_empty());
        assert!(nav.step(t + Duration::from_millis(270), DDOWN, 0.0, 0.0).is_empty());
        // after the delay: a step, then one every 85 ms
        assert_eq!(nav.step(t + Duration::from_millis(285), DDOWN, 0.0, 0.0), [PadEvent::Dir(Dir::Down)]);
        assert!(nav.step(t + Duration::from_millis(300), DDOWN, 0.0, 0.0).is_empty());
        assert_eq!(nav.step(t + Duration::from_millis(371), DDOWN, 0.0, 0.0), [PadEvent::Dir(Dir::Down)]);
        // let go and press again: immediate
        assert!(nav.step(t + Duration::from_millis(400), 0, 0.0, 0.0).is_empty());
        assert_eq!(nav.step(t + Duration::from_millis(410), DDOWN, 0.0, 0.0), [PadEvent::Dir(Dir::Down)]);
    }

    #[test]
    fn stick_is_a_dpad_with_a_dead_zone() {
        let mut nav = Nav::default();
        let t = t0();
        assert!(nav.step(t, 0, 0.5, 0.0).is_empty()); // inside the dead zone
        assert_eq!(nav.step(t, 0, 0.9, 0.2), [PadEvent::Dir(Dir::Right)]); // dominant axis
        nav.step(t, 0, 0.0, 0.0);
        assert_eq!(nav.step(t, 0, 0.1, -0.9), [PadEvent::Dir(Dir::Up)]); // up is negative y
        nav.step(t, 0, 0.0, 0.0);
        assert_eq!(nav.step(t, 0, -0.8, 0.7), [PadEvent::Dir(Dir::Left)]);
        // stick and d-pad together are still one direction
        nav.step(t, 0, 0.0, 0.0);
        assert_eq!(nav.step(t, DLEFT, -0.9, 0.0), [PadEvent::Dir(Dir::Left)]);
        // opposite directions cancel
        let mut nav = Nav::default();
        assert!(nav.step(t, DLEFT | DRIGHT, 0.0, 0.0).is_empty());
    }

    #[test]
    fn guide_acts_on_press_once_per_press() {
        let mut g = GuideTap::default();
        assert!(g.step(GUIDE));
        assert!(!g.step(GUIDE)); // held: no repeat
        assert!(!g.step(GUIDE | A));
        assert!(!g.step(0));
        assert!(g.step(GUIDE)); // the next press fires again
        assert!(!g.step(0));
        // pressed while another button is held: still a press
        assert!(!g.step(A));
        assert!(g.step(A | GUIDE));
    }

    #[test]
    fn buttons_fire_on_the_edge() {
        let mut nav = Nav::default();
        let t = t0();
        assert_eq!(nav.step(t, A, 0.0, 0.0), [PadEvent::A]);
        assert!(nav.step(t, A, 0.0, 0.0).is_empty()); // still held
        assert!(nav.step(t, 0, 0.0, 0.0).is_empty());
        assert_eq!(nav.step(t, B | LB, 0.0, 0.0), [PadEvent::B, PadEvent::LB]);
        assert_eq!(nav.step(t, X | Y | RT, 0.0, 0.0), [PadEvent::X, PadEvent::Y, PadEvent::RT]);
    }

    #[test]
    fn start_acts_on_release_and_never_with_a_combo() {
        let t = t0();
        let mut nav = Nav::default();
        assert!(nav.step(t, START, 0.0, 0.0).is_empty()); // not yet
        assert_eq!(nav.step(t, 0, 0.0, 0.0), [PadEvent::Start]);
        // Start + Back (the overlay shortcut) is not a Start press
        let mut nav = Nav::default();
        nav.step(t, START, 0.0, 0.0);
        nav.step(t, START | BACK, 0.0, 0.0);
        nav.step(t, BACK, 0.0, 0.0);
        assert!(nav.step(t, 0, 0.0, 0.0).is_empty());
        // and the next plain press works again
        nav.step(t, START, 0.0, 0.0);
        assert_eq!(nav.step(t, 0, 0.0, 0.0), [PadEvent::Start]);
    }

    #[test]
    fn reset_swallows_what_is_held() {
        let mut nav = Nav::default();
        nav.reset(A | START);
        let t = t0();
        assert!(nav.step(t, A | START, 0.0, 0.0).is_empty());
        assert!(nav.step(t, 0, 0.0, 0.0).is_empty()); // Start released after a reset: no press
    }

    #[test]
    fn hotkey_fires_when_the_last_button_goes_down() {
        let mut c = Combos::default();
        let b = [(HotAction::Suspend, BACK | A), (HotAction::ToggleWindow, 0)];
        assert_eq!(c.update(BACK, &b), None);
        assert_eq!(c.update(BACK | A, &b), Some(HotAction::Suspend));
        assert_eq!(c.update(BACK | A, &b), None); // held
        assert_eq!(c.update(BACK, &b), None);
        assert_eq!(c.update(BACK | A, &b), Some(HotAction::Suspend)); // again after releasing A
        assert_eq!(c.update(0, &b), None);
        // order of pressing doesn't matter
        assert_eq!(c.update(A, &b), None);
        assert_eq!(c.update(A | BACK, &b), Some(HotAction::Suspend));
    }

    #[test]
    fn the_bigger_combo_wins() {
        let b = [(HotAction::ToggleWindow, BACK | START), (HotAction::Suspend, BACK | START | A)];
        let mut c = Combos::default();
        assert_eq!(c.update(BACK | START | A, &b), Some(HotAction::Suspend)); // both complete at once
        let mut c = Combos::default();
        assert_eq!(c.update(BACK | START, &b), Some(HotAction::ToggleWindow));
        // the small combo already fired; adding A completes only the big one
        assert_eq!(c.update(BACK | START | A, &b), Some(HotAction::Suspend));
    }

    fn xbox() -> Probe {
        let stick = AbsInfo { value: 0, min: -32768, max: 32767 };
        Probe {
            name: "Microsoft X-Box 360 pad".into(),
            spec_xy: false,
            sony: false,
            x: stick,
            y: stick,
            lt: Some(AbsInfo { value: 0, min: 0, max: 255 }),
            rt: Some(AbsInfo { value: 0, min: 0, max: 255 }),
            hat_x: Some(AbsInfo { value: 0, min: -1, max: 1 }),
            hat_y: Some(AbsInfo { value: 0, min: -1, max: 1 }),
        }
    }

    #[test]
    fn evdev_buttons_map_to_ours() {
        let mut d = Dev::new(xbox());
        for (code, want) in [(0x130, A), (0x131, B), (0x136, LB), (0x137, RB), (0x13a, BACK), (0x13b, START), (0x13c, GUIDE), (0x13d, LS), (0x13e, RS)] {
            d.apply(EV_KEY, code, 1);
            assert_eq!(d.mask(), want, "code {code:#x}");
            d.apply(EV_KEY, code, 0);
            assert_eq!(d.mask(), 0);
        }
        // unknown codes are ignored
        d.apply(EV_KEY, 0x2c0, 1);
        assert_eq!(d.mask(), 0);
    }

    #[test]
    fn xbox_and_sony_name_the_face_buttons_differently() {
        // The Xbox driver reports its X (left) as BTN_NORTH; the Sony driver reports Square (left) as BTN_WEST.
        let mut xb = Dev::new(xbox());
        xb.apply(EV_KEY, 0x133, 1);
        assert_eq!(xb.mask(), X);
        xb.apply(EV_KEY, 0x133, 0);
        xb.apply(EV_KEY, 0x134, 1);
        assert_eq!(xb.mask(), Y);

        let mut ps = Dev::new(Probe { spec_xy: true, sony: true, ..xbox() });
        ps.apply(EV_KEY, 0x134, 1);
        assert_eq!(ps.mask(), X);
        ps.apply(EV_KEY, 0x134, 0);
        ps.apply(EV_KEY, 0x133, 1);
        assert_eq!(ps.mask(), Y);
    }

    #[test]
    fn hat_and_dpad_buttons_both_work() {
        let mut d = Dev::new(xbox());
        d.apply(EV_ABS, ABS_HAT0X, -1);
        d.apply(EV_ABS, ABS_HAT0Y, 1);
        assert_eq!(d.mask(), DLEFT | DDOWN);
        d.apply(EV_ABS, ABS_HAT0X, 0);
        d.apply(EV_ABS, ABS_HAT0Y, 0);
        assert_eq!(d.mask(), 0);
        d.apply(EV_KEY, 0x220, 1);
        assert_eq!(d.mask(), DUP);
    }

    #[test]
    fn sticks_are_centered_and_scaled() {
        let mut d = Dev::new(xbox());
        d.apply(EV_ABS, ABS_X, 32767);
        d.apply(EV_ABS, ABS_Y, -32768);
        assert!(d.stick.0 > 0.99 && d.stick.1 < -0.99);
        // a 0..255 stick (DualShock) rests at 128
        let s = AbsInfo { value: 128, min: 0, max: 255 };
        let mut d = Dev::new(Probe { x: s, y: s, ..xbox() });
        d.apply(EV_ABS, ABS_X, 128);
        assert!(d.stick.0.abs() < 0.01);
        d.apply(EV_ABS, ABS_X, 255);
        assert!(d.stick.0 > 0.99);
        d.apply(EV_ABS, ABS_Y, 0);
        assert!(d.stick.1 < -0.99);
    }

    #[test]
    fn analog_triggers_have_hysteresis() {
        let mut d = Dev::new(xbox());
        d.apply(EV_ABS, ABS_Z, 100); // 39 %: below ON
        assert_eq!(d.mask(), 0);
        d.apply(EV_ABS, ABS_Z, 130);
        assert_eq!(d.mask(), LT);
        d.apply(EV_ABS, ABS_Z, 100); // still above OFF: stays pressed
        assert_eq!(d.mask(), LT);
        d.apply(EV_ABS, ABS_Z, 50);
        assert_eq!(d.mask(), 0);
        d.apply(EV_ABS, ABS_RZ, 255);
        assert_eq!(d.mask(), RT);
        // a pad whose triggers are plain buttons
        d.apply(EV_ABS, ABS_RZ, 0);
        d.apply(EV_KEY, 0x138, 1);
        assert_eq!(d.mask(), LT);
    }

    #[test]
    fn a_stick_on_the_trigger_axes_is_not_a_trigger() {
        // Some pads put the right stick on ABS_Z / ABS_RZ: rests in the middle, so never "pressed".
        let mid = AbsInfo { value: 128, min: 0, max: 255 };
        let low = AbsInfo { value: 0, min: 0, max: 1023 };
        assert!(!mid.rests_low());
        assert!(low.rests_low());
        assert!(AbsInfo { value: -32768, min: -32768, max: 32767 }.rests_low());
    }

    #[test]
    fn recognises_sony_pads() {
        assert!(is_sony(VENDOR_SONY, ""));
        assert!(is_sony(0, "Sony Interactive Entertainment DualSense Wireless Controller"));
        assert!(is_sony(0, "Wireless Controller"));
        assert!(!is_sony(0x045e, "Microsoft X-Box 360 pad"));
    }

    #[test]
    fn finds_devices_that_could_be_pads() {
        let text = "I: Bus=0003 Vendor=045e Product=028e Version=0110\n\
N: Name=\"Microsoft X-Box 360 pad\"\n\
H: Handlers=event5 js0\n\
B: EV=20000b\n\
\n\
I: Bus=0011 Vendor=0001 Product=0001 Version=ab41\n\
N: Name=\"AT Translated Set 2 keyboard\"\n\
H: Handlers=sysrq kbd event3 leds\n\
B: EV=120013\n\
\n\
I: Bus=0003 Vendor=054c Product=09cc Version=8111\n\
N: Name=\"Wireless Controller\"\n\
H: Handlers=event7 js1\n\
B: EV=1b\n\
\n\
I: Bus=0003 Vendor=046d Product=c077 Version=0111\n\
N: Name=\"USB Optical Mouse\"\n\
H: Handlers=mouse0 event4\n\
B: EV=17\n";
        let found = candidates_from_devices(text);
        let events: Vec<&str> = found.iter().map(|c| c.event.as_str()).collect();
        // the keyboard has no axes and the mouse has relative axes only (EV_ABS bit missing)
        assert_eq!(events, ["event5", "event7"]);
        assert_eq!(found[1].name, "Wireless Controller");
        assert!(candidates_from_devices("").is_empty());
    }

    #[test]
    fn eviocgrab_matches_linux_input_h() {
        // _IOW('E', 0x90, int)
        assert_eq!(EVIOCGRAB, ioc_write_int(b'E', 0x90));
    }

    const fn ioc_write_int(ty: u8, nr: u8) -> libc::c_ulong {
        (1 << 30) | (4 << 16) | ((ty as libc::c_ulong) << 8) | nr as libc::c_ulong
    }

    #[test]
    fn ioctl_numbers_match_linux_input_h() {
        // EVIOCGBIT(EV_KEY, 96) = 0x80604521, EVIOCGNAME(256) = 0x81004506, EVIOCGABS(0) = 0x80184540
        assert_eq!(ioc_read(b'E', 0x20 + 1, 96), 0x8060_4521);
        assert_eq!(ioc_read(b'E', 0x06, 256), 0x8100_4506);
        assert_eq!(ioc_read(b'E', 0x40, 24), 0x8018_4540);
        assert_eq!(ioc_read(b'E', 0x02, 8), 0x8008_4502);
    }

    #[test]
    fn merging_pads_ors_buttons_and_picks_the_strongest_stick() {
        let now = Instant::now();
        let snap = |mask, stick, sony, age_ms| Snapshot { name: String::new(), mask, stick, sony, last_active: now - Duration::from_millis(age_ms) };
        let mut devs = HashMap::new();
        devs.insert("a".to_string(), snap(A, (0.2, 0.0), false, 500));
        devs.insert("b".to_string(), snap(A | START, (0.0, -0.9), true, 10));
        let (mask, stick, sony) = merge(&devs);
        assert_eq!(mask, A | START); // the same A from two pads is one A
        assert_eq!(stick, (0.0, -0.9));
        assert!(sony); // b was touched last
        assert_eq!(merge(&HashMap::new()), (0, (0.0, 0.0), false));
    }

    #[test]
    fn face_button_names() {
        assert_eq!(face_names(false), ["A", "B", "X", "Y"]);
        assert_eq!(face_names(true)[0], "Cross");
    }
}
