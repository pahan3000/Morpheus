//! Desktop notifications (`notify-send`) and what the user decides about them (Settings → Notifications).
//!
//! The hotkey and controller threads and the achievement watcher all send through here, so one master
//! switch, one switch per kind and the display time apply everywhere. The choices live in
//! `settings.json` (`notifications`); the window copies them in with `apply` every frame, which is cheap
//! when nothing changed. Messages inside Morpheus (the status bar) are not affected.

use std::process::{Command, Stdio};
use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

/// The preset of Morpheus's own pop-up: how it looks, moves and sounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ToastLook {
    #[default]
    Steamstation5,
    /// The "Steam Style" preset of Playnite Achievements: a small square slate card that slides up.
    Steam,
}

/// Which corner of the screen the achievement pop-up appears in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ToastCorner {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    #[default]
    BottomRight,
}

impl ToastCorner {
    pub const ALL: [ToastCorner; 6] =
        [ToastCorner::TopLeft, ToastCorner::TopCenter, ToastCorner::TopRight, ToastCorner::BottomLeft, ToastCorner::BottomCenter, ToastCorner::BottomRight];

    pub fn label(self) -> &'static str {
        match self {
            ToastCorner::TopLeft => "Top left",
            ToastCorner::TopCenter => "Top center",
            ToastCorner::TopRight => "Top right",
            ToastCorner::BottomLeft => "Bottom left",
            ToastCorner::BottomCenter => "Bottom center",
            ToastCorner::BottomRight => "Bottom right",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifySettings {
    /// Master switch for every desktop notification Morpheus sends.
    pub desktop: bool,
    /// Suspend / resume results (keyboard and controller hotkey).
    pub suspend: bool,
    /// Volume up / down / mute hotkeys.
    pub volume: bool,
    /// A new version of OptiScaler, ReShade or GE-Proton was found.
    pub updates: bool,
    /// Achievement unlocked: the pop-up.
    pub achievements: bool,
    /// Achievement unlocked: the sound.
    pub achievement_sound: bool,
    /// How long hotkey notifications stay up, in milliseconds.
    pub timeout_ms: u32,
    /// The look of an achievement unlock (default: the Steamstation 5 pop-up).
    /// The pop-up's preset.
    pub toast_look: ToastLook,
    /// Where the pop-up appears.
    pub toast_corner: ToastCorner,
    /// How long the pop-up stays, in milliseconds.
    pub achievement_ms: u32,
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self { desktop: true, suspend: true, volume: true, updates: true, achievements: true, achievement_sound: true, timeout_ms: 2000, toast_look: ToastLook::Steamstation5, toast_corner: ToastCorner::BottomRight, achievement_ms: 5000 }
    }
}

impl NotifySettings {
    /// Keeps a hand-edited settings.json inside what makes sense.
    pub fn clamped(mut self) -> Self {
        self.timeout_ms = self.timeout_ms.clamp(500, 10_000);
        self.achievement_ms = self.achievement_ms.clamp(2000, 15_000);
        self
    }
}

fn current() -> &'static RwLock<NotifySettings> {
    static C: OnceLock<RwLock<NotifySettings>> = OnceLock::new();
    C.get_or_init(|| RwLock::new(NotifySettings::default()))
}

/// Makes these the active choices. Cheap when nothing changed.
pub fn apply(s: &NotifySettings) {
    let s = s.clamped();
    // The achievement watcher keeps its own switch.
    // Achievement announcements have their own switch: the master "desktop notifications" one is not needed.
    crate::achievements::set_notify(s.achievements);
    if cfg() == s {
        return;
    }
    if let Ok(mut g) = current().write() {
        *g = s;
    }
}

pub fn cfg() -> NotifySettings {
    current().read().map(|g| *g).unwrap_or_default()
}

/// Whether achievement unlocks should be announced, and with a sound.
pub fn achievements_wanted() -> bool {
    cfg().achievements
}

pub fn achievement_sound() -> bool {
    cfg().achievement_sound
}

fn send(msg: &str, timeout_ms: u32, replace_id: Option<&str>) {
    let mut c = Command::new("notify-send");
    c.args(["-a", "Morpheus", "-t", &timeout_ms.to_string()]);
    if let Some(id) = replace_id {
        // Replaces the previous notification with this id instead of stacking up.
        c.args(["-h", &format!("string:x-canonical-private-synchronous:{id}")]);
    }
    let _ = c.args(["Morpheus", msg]).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// A suspend / resume result.
pub fn suspend(msg: &str) {
    let c = cfg();
    if c.desktop && c.suspend {
        send(msg, c.timeout_ms, None);
    }
}

/// A volume change; each one replaces the last so holding a key doesn't pile notifications up.
pub fn volume(msg: &str) {
    let c = cfg();
    if c.desktop && c.volume {
        send(msg, c.timeout_ms, Some("morpheus-volume"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_all_on() {
        let d = NotifySettings::default();
        assert!(d.desktop && d.suspend && d.volume && d.achievements && d.achievement_sound);
        assert_eq!(d.timeout_ms, 2000);
        assert_eq!(d.achievement_ms, 5000);
    }

    #[test]
    fn achievements_do_not_need_the_master_switch() {
        apply(&NotifySettings { desktop: false, achievements: true, ..Default::default() });
        assert!(achievements_wanted());
        apply(&NotifySettings { desktop: true, achievements: false, ..Default::default() });
        assert!(!achievements_wanted());
    }

    #[test]
    fn old_settings_files_get_defaults_and_timeout_is_clamped() {
        let s: NotifySettings = serde_json::from_str(r#"{"volume": false, "timeout_ms": 5}"#).unwrap();
        assert!(!s.volume && s.desktop && s.suspend);
        assert_eq!(s.clamped().timeout_ms, 500);
        assert_eq!(NotifySettings { timeout_ms: 999_999, ..Default::default() }.clamped().timeout_ms, 10_000);
    }
}
