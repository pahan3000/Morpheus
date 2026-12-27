//! In-game overlay: settings and the "fullscreen game" handling (Settings > Overlay).
//!
//! Same method as the Playnite Game Overlay extension for exclusive-fullscreen games: a window can never be
//! drawn over a game that owns the display, so for those games the overlay "steps the game aside". The game is
//! minimized (like Alt+Tab), the overlay opens over an opaque backdrop (the game's artwork, blurred, or plain
//! dark), the game is NOT frozen and is not kept on top, and it is brought back when the overlay closes.
//! Games that are only borderless / windowed keep the normal overlay: translucent, over the live game.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum StepAside {
    /// Step the game aside only when its window is fullscreen.
    #[default]
    Auto,
    /// Always (every game, fullscreen or not).
    Always,
    /// Never: the overlay is drawn over the game and the game is kept in place.
    Never,
}

impl StepAside {
    pub const ALL: [StepAside; 3] = [StepAside::Auto, StepAside::Always, StepAside::Never];
    pub fn label(self) -> &'static str {
        match self {
            StepAside::Auto => "Automatic",
            StepAside::Always => "Always",
            StepAside::Never => "Never",
        }
    }
}

/// Colour preset of the overlay: Darker Helium OLED (true black, neutral gray) is the only one.
/// Older settings files may name `Auto` or `SteamHelium`; both read as OLED.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum OverlayLook {
    #[default]
    #[serde(other)]
    Oled,
}

/// Layout of the achievement browser, in the overlay and in the Achievements window: the two presets of the
/// Playnite extension, the Desktop one drawn like Steam's dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AchStyle {
    /// Big cards: header with progress and trophy counts, rarity-tinted description pane.
    #[default]
    Console,
    /// Steam's achievements dialog: sections, 78 px rows with the date and the share of players.
    Desktop,
}

impl AchStyle {
    pub const ALL: [AchStyle; 2] = [AchStyle::Console, AchStyle::Desktop];
    pub fn label(self) -> &'static str {
        match self {
            AchStyle::Console => "Console (big cards)",
            AchStyle::Desktop => "Desktop (like Steam)",
        }
    }
}

/// How the game artwork fills the backdrop of a stepped-aside game (Playnite's "Image layout").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BackdropLayout {
    /// Wide artwork as a sharp banner, anything else cropped to fill.
    #[default]
    Auto,
    /// Sharp image across the width over a blurred fill of itself.
    Banner,
    /// Blurred image cropped to fill the screen.
    Fill,
    /// The whole image, sharp, over a blurred fill of itself.
    Fit,
    /// Blurred image stretched to the screen.
    Stretch,
}

impl BackdropLayout {
    pub const ALL: [BackdropLayout; 5] = [BackdropLayout::Auto, BackdropLayout::Banner, BackdropLayout::Fill, BackdropLayout::Fit, BackdropLayout::Stretch];
    pub fn label(self) -> &'static str {
        match self {
            BackdropLayout::Auto => "Auto (recommended)",
            BackdropLayout::Banner => "Banner (sharp + blurred fill)",
            BackdropLayout::Fill => "Fill screen (crop)",
            BackdropLayout::Fit => "Fit whole image",
            BackdropLayout::Stretch => "Stretch",
        }
    }
}

/// Which button symbols the overlay's hint bar shows (Playnite's "Button prompt style").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PromptStyle {
    /// PlayStation symbols when a DualShock / DualSense is the pad in use, Xbox labels otherwise.
    #[default]
    Auto,
    Xbox,
    PlayStation,
}

impl PromptStyle {
    pub const ALL: [PromptStyle; 3] = [PromptStyle::Auto, PromptStyle::Xbox, PromptStyle::PlayStation];
    pub fn label(self) -> &'static str {
        match self {
            PromptStyle::Auto => "Auto (match the connected controller)",
            PromptStyle::Xbox => "Xbox (A B X Y, LB RB LT RT)",
            PromptStyle::PlayStation => "PlayStation (symbols, L1 R1 L2 R2)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlaySettings {
    /// Colour preset.
    pub look: OverlayLook,
    /// How fullscreen games are handled.
    pub step_aside: StepAside,
    /// Backdrop for a game that stepped aside: its artwork, blurred (otherwise plain dark).
    pub game_backdrop: bool,
    /// Blur of the backdrop artwork, 0..=100 (Playnite's "Blur amount").
    pub backdrop_blur: u8,
    /// Size of the sharp image in percent of the screen (Playnite's "Image size"), Banner / Fit layouts.
    pub backdrop_size: u8,
    /// How the artwork fills the backdrop (Playnite's "Image layout").
    pub backdrop_layout: BackdropLayout,
    /// Backdrop darkness in percent (both the live and the stepped-aside backdrop).
    pub darkness: u8,
    /// Bring the game back when the overlay closes.
    pub restore_game: bool,
    /// Hint bar with the controller buttons along the bottom.
    pub pad_prompts: bool,
    /// LB / RB and LT / RT work as in the Playnite Game Overlay extension (items and panels, not FPS and volume).
    pub extension_controls: bool,
    /// Which symbols the hint bar uses.
    pub prompt_style: PromptStyle,
    /// Bottom-left button that shows / hides the MangoHud performance overlay.
    pub stats_button: bool,
    /// Bottom-left button that opens Steam's friends list (only when Steam is installed).
    pub friends_button: bool,
    /// Recent-achievement card under the menu.
    pub achievement_card: bool,
    /// Trainer button.
    pub trainer_button: bool,
    /// Suspend button (Resume always shows for a suspended game).
    pub suspend_button: bool,
    /// FPS limiter panel.
    pub fps_panel: bool,
    /// Sound panel.
    pub sound_panel: bool,
    /// Battery beside the clock.
    pub battery: bool,
    /// "Show Morpheus" shortcut.
    pub morpheus_button: bool,
    /// Discord shortcut.
    pub discord_button: bool,
    /// Web browser shortcut.
    pub browser_button: bool,
    /// Screenshot folder shortcut.
    pub screenshots_button: bool,
    /// Layout of the achievement browser.
    pub achievement_style: AchStyle,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self { look: OverlayLook::Oled, step_aside: StepAside::Auto, game_backdrop: true, backdrop_blur: 30, backdrop_size: 100, backdrop_layout: BackdropLayout::Auto, darkness: 80, restore_game: true, pad_prompts: true, extension_controls: false, prompt_style: PromptStyle::Auto, stats_button: true, friends_button: true, achievement_card: true, trainer_button: true, suspend_button: true, fps_panel: true, sound_panel: true, battery: true, morpheus_button: true, discord_button: false, browser_button: false, screenshots_button: false, achievement_style: AchStyle::Console }
    }
}

impl OverlaySettings {
    pub fn clamped(mut self) -> Self {
        self.darkness = self.darkness.clamp(20, 98);
        self.backdrop_blur = self.backdrop_blur.min(100);
        self.backdrop_size = self.backdrop_size.clamp(30, 100);
        self
    }
    /// 0..=255 alpha of the black layer over the backdrop.
    pub fn dim_alpha(&self) -> u8 {
        ((self.darkness.clamp(20, 98) as f32 / 100.0) * 255.0).round() as u8
    }
}

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// True when one of the game's X11 / XWayland windows is fullscreen: it carries `_NET_WM_STATE_FULLSCREEN`,
/// or (like Playnite's "window covers the whole monitor" check) it simply covers the whole display, which is
/// how many Proton / Wine games do "fullscreen" without setting the state. Windows are found by process id,
/// and for Steam games also by window class (`steam_app_<id>`), because Wine windows often report another pid.
/// Needs `xdotool` and `xprop`; without them the answer is false (set "Always" in Settings instead).
pub fn game_is_fullscreen(pids: &[u32], key: &str) -> bool {
    let mut ids: Vec<String> = Vec::new();
    for p in pids {
        if let Some(out) = run("xdotool", &["search", "--onlyvisible", "--pid", &p.to_string()]) {
            ids.extend(out.split_whitespace().map(String::from));
        }
    }
    if let Some(id) = key.strip_prefix("steam:") {
        if let Some(out) = run("xdotool", &["search", "--onlyvisible", "--class", &format!("steam_app_{id}")]) {
            ids.extend(out.split_whitespace().map(String::from));
        }
    }
    ids.sort();
    ids.dedup();
    let display = run("xdotool", &["getdisplaygeometry"]).and_then(|t| {
        let mut it = t.split_whitespace().filter_map(|v| v.parse::<i64>().ok());
        Some((it.next()?, it.next()?))
    });
    for id in ids.iter().take(12) {
        if let Some(state) = run("xprop", &["-id", id.as_str(), "_NET_WM_STATE"]) {
            if state.contains("_NET_WM_STATE_FULLSCREEN") {
                return true;
            }
        }
        if let (Some((dw, dh)), Some(g)) = (display, run("xdotool", &["getwindowgeometry", "--shell", id.as_str()])) {
            let val = |k: &str| g.lines().find_map(|l| l.strip_prefix(k)).and_then(|v| v.trim().parse::<i64>().ok());
            // Covers the whole display (a multi-monitor desktop is wider than one window, so only the
            // single-screen case is caught here; the fullscreen state above covers the rest).
            if let (Some(w), Some(h)) = (val("WIDTH="), val("HEIGHT=")) {
                if w >= dw && h >= dh {
                    return true;
                }
            }
        }
    }
    false
}

pub fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// Whether this overlay opening should step the game aside.
pub fn should_step_aside(s: &OverlaySettings, pids: &[u32], key: &str) -> bool {
    match s.step_aside {
        StepAside::Always => true,
        StepAside::Never => false,
        // On Wayland no game owns the screen (XWayland only pretends), so the overlay can always be drawn over it.
        // X11 reports borderless and exclusive fullscreen alike, so there both step aside.
        StepAside::Auto => !wayland() && game_is_fullscreen(pids, key),
    }
}

/// Shows / hides MangoHud's HUD by pressing its hotkey, as the person would. Call it once the overlay is
/// closing: it waits for the game to have the keyboard again, because MangoHud only sees its own window's keys.
pub fn press_hud_key() {
    std::thread::spawn(|| {
        let text = crate::hotkey::mangohud_toggle_text();
        // MangoHud's own default when the setting is empty: right Shift + F12
        let codes: Vec<u16> = match &text {
            None => vec![54, 88],
            Some(_) => crate::hotkey::mangohud_toggle_codes().unwrap_or_else(|| vec![54, 88]),
        };
        std::thread::sleep(std::time::Duration::from_millis(700));
        if let Err(e) = uinput_press(&codes) {
            let keys = text.unwrap_or_else(|| "Shift_R+F12".into());
            let sent = Command::new("xdotool").args(["keydown", &keys, "sleep", "0.15", "keyup", &keys]).status().is_ok_and(|s| s.success());
            if !sent {
                crate::ui::note(format!("Couldn't press the MangoHud key: /dev/uinput: {e}, and xdotool failed"));
            }
        }
    });
}

/// Presses the keys together on a temporary virtual keyboard (Linux uinput).
pub fn uinput_press(codes: &[u16]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::fd::AsRawFd;
    const SET_EVBIT: libc::c_ulong = 0x4004_5564;
    const SET_KEYBIT: libc::c_ulong = 0x4004_5565;
    const DEV_SETUP: libc::c_ulong = 0x405c_5503;
    const DEV_CREATE: libc::c_ulong = 0x5501;
    let mut f = std::fs::OpenOptions::new().write(true).open("/dev/uinput")?;
    let fd = f.as_raw_fd();
    let ok = |r: libc::c_int| if r < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) };
    // struct uinput_setup: bus, vendor, product, version, name[80], ff_effects_max
    let mut setup = [0u8; 92];
    setup[0] = 3; // BUS_USB
    setup[8..25].copy_from_slice(b"Morpheus keyboard");
    // SAFETY: plain uinput ioctls on an open descriptor; `setup` has the size DEV_SETUP encodes.
    unsafe {
        ok(libc::ioctl(fd, SET_EVBIT as _, 1 as libc::c_int))?;
        // Declare a whole keyboard: udev doesn't class a device with only one or two keys as one, and a
        // desktop may then ignore its presses.
        for c in (1..128).chain(codes.iter().copied()) {
            ok(libc::ioctl(fd, SET_KEYBIT as _, c as libc::c_int))?;
        }
        ok(libc::ioctl(fd, DEV_SETUP as _, setup.as_ptr()))?;
        ok(libc::ioctl(fd, DEV_CREATE as _))?;
    }
    let pause = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
    pause(400); // the desktop needs a moment to pick the new keyboard up
    let mut emit = |kind: u16, code: u16, value: i32| -> std::io::Result<()> {
        // struct input_event: a zero timeval, then type, code, value
        let mut ev = vec![0u8; std::mem::size_of::<libc::timeval>()];
        ev.extend_from_slice(&kind.to_ne_bytes());
        ev.extend_from_slice(&code.to_ne_bytes());
        ev.extend_from_slice(&value.to_ne_bytes());
        f.write_all(&ev)
    };
    for &c in codes {
        emit(1, c, 1)?;
        emit(0, 0, 0)?;
    }
    pause(150); // MangoHud polls once per frame
    for &c in codes.iter().rev() {
        emit(1, c, 0)?;
        emit(0, 0, 0)?;
    }
    pause(100);
    Ok(()) // closing the file removes the keyboard
}

/// Opens Steam's friends list (the Steam client handles the `steam://` link).
pub fn open_friends() {
    let spawn = |cmd: &str, args: &[&str]| {
        Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
    };
    if !spawn("xdg-open", &["steam://open/friends"]) {
        let _ = spawn("steam", &["steam://open/friends"]);
    }
}

/// True when the Steam client is installed (the friends button is only shown then).
pub fn steam_installed() -> bool {
    crate::launch::find_in_path("steam").is_some()
}

pub fn tools_found() -> (bool, bool) {
    (crate::launch::find_in_path("xdotool").is_some(), crate::launch::find_in_path("xprop").is_some())
}

/// What the overlay paints for a stepped-aside game.
#[derive(Debug, Clone)]
pub struct Backdrop {
    /// Blurred copy (cropped or stretched to 16:9), always the bottom layer.
    pub blurred: PathBuf,
    /// The original artwork, drawn sharp on top for Banner / Fit.
    pub sharp: PathBuf,
    /// Width / height of the original.
    pub aspect: f32,
    /// The layout after Auto was resolved.
    pub layout: BackdropLayout,
}

/// Builds the backdrop of `src` for these settings (blurred copy cached on disk).
pub fn backdrop(src: &Path, s: &OverlaySettings) -> Option<Backdrop> {
    let (w, h) = image::image_dimensions(src).ok()?;
    let aspect = w as f32 / h.max(1) as f32;
    let layout = match s.backdrop_layout {
        BackdropLayout::Auto if aspect >= 1.5 => BackdropLayout::Banner,
        BackdropLayout::Auto => BackdropLayout::Fill,
        l => l,
    };
    let blurred = blurred_backdrop(src, s.backdrop_blur.min(100), layout == BackdropLayout::Stretch)?;
    Some(Backdrop { blurred, sharp: src.to_path_buf(), aspect, layout })
}

/// A soft copy of `src` (small, so the GPU's smooth scaling does the rest), cached on disk.
/// `blur` 0..=100 (30 is the old fixed look); `stretch` squeezes the whole image instead of cropping it.
pub fn blurred_backdrop(src: &Path, blur: u8, stretch: bool) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let meta = std::fs::metadata(src).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut h);
    meta.len().hash(&mut h);
    if let Ok(t) = meta.modified() {
        t.hash(&mut h);
    }
    blur.hash(&mut h);
    stretch.hash(&mut h);
    let dir = dirs::cache_dir()?.join("morpheus").join("overlay");
    let out = dir.join(format!("bd2-{:016x}.png", h.finish()));
    if out.is_file() {
        return Some(out);
    }
    std::fs::create_dir_all(&dir).ok()?;
    let img = image::open(src).ok()?;
    let small = if stretch {
        img.resize_exact(480, 270, image::imageops::FilterType::Triangle)
    } else {
        img.resize_to_fill(480, 270, image::imageops::FilterType::Triangle)
    };
    let soft = if blur == 0 { small } else { small.blur(blur as f32 * 0.3) };
    soft.save(&out).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_clamp() {
        let d = OverlaySettings::default();
        assert!(d.restore_game && d.game_backdrop);
        assert_eq!(d.step_aside, StepAside::Auto);
        let c = OverlaySettings { darkness: 255, ..d }.clamped();
        assert_eq!(c.darkness, 98);
        assert_eq!(OverlaySettings { darkness: 80, ..d }.dim_alpha(), 204);
    }

    #[test]
    fn modes_without_tools() {
        let s = OverlaySettings { step_aside: StepAside::Always, ..Default::default() };
        assert!(should_step_aside(&s, &[], "local:x"));
        let n = OverlaySettings { step_aside: StepAside::Never, ..Default::default() };
        assert!(!should_step_aside(&n, &[1], "local:x"));
    }

    #[test]
    fn old_settings_files_load() {
        let s: OverlaySettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, OverlaySettings::default());
        let s: OverlaySettings = serde_json::from_str(r#"{"step_aside":"Never","darkness":50}"#).unwrap();
        assert_eq!(s.step_aside, StepAside::Never);
        assert_eq!(s.darkness, 50);
        assert_eq!(s.look, OverlayLook::Oled);
        let s: OverlaySettings = serde_json::from_str(r#"{"look":"Oled"}"#).unwrap();
        assert_eq!(s.look, OverlayLook::Oled);
    }
}
