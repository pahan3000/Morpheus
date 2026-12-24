//! Hotkeys for ReShade and OptiScaler. Morpheus only writes them into the config files those tools
//! read themselves: `ReShade.ini` (`[INPUT]`, `KeyOverlay=36,0,0,0` = virtual-key code, then
//! ctrl, shift, alt) and `OptiScaler.ini` (`ShortcutKey=0x2D`). An empty field changes nothing.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Keybinds {
    /// ReShade: open the menu (default Home).
    #[serde(default)]
    pub rs_menu: String,
    /// ReShade: switch the effects on/off.
    #[serde(default)]
    pub rs_effects: String,
    /// ReShade: take a screenshot (default PrintScreen).
    #[serde(default)]
    pub rs_screenshot: String,
    /// ReShade: reload the effects.
    #[serde(default)]
    pub rs_reload: String,
    #[serde(default)]
    pub rs_next_preset: String,
    #[serde(default)]
    pub rs_prev_preset: String,
    /// OptiScaler: open the menu (default Insert).
    #[serde(default)]
    pub opti_menu: String,
    /// OptiScaler: frame generation on/off (default End).
    #[serde(default)]
    pub opti_fg: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Combo {
    pub vk: u32,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// The setting that switches a ReShade hotkey off.
pub const NONE: &str = "none";

pub fn is_none(text: &str) -> bool {
    text.trim().eq_ignore_ascii_case(NONE)
}

/// What goes into ReShade.ini: nothing for an empty field, all zeroes for "none".
fn reshade_setting(text: &str) -> Option<String> {
    if is_none(text) {
        return Some("0,0,0,0".into());
    }
    parse(text).map(|c| reshade_value(&c))
}

/// Names offered in the pick list.
pub const COMMON: &[&str] = &[
    "Insert", "Home", "End", "Delete", "PageUp", "PageDown", "Pause", "PrintScreen", "ScrollLock", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
];

const NAMED: &[(&str, u32)] = &[
    ("insert", 45),
    ("delete", 46),
    ("home", 36),
    ("end", 35),
    ("pageup", 33),
    ("pagedown", 34),
    ("pause", 19),
    ("printscreen", 44),
    ("scrolllock", 145),
    ("numlock", 144),
    ("capslock", 20),
    ("tab", 9),
    ("backspace", 8),
    ("space", 32),
    ("enter", 13),
    ("escape", 27),
    ("up", 38),
    ("down", 40),
    ("left", 37),
    ("right", 39),
    ("multiply", 106),
    ("add", 107),
    ("subtract", 109),
    ("decimal", 110),
    ("divide", 111),
];

fn alias(s: &str) -> &str {
    match s {
        "pgup" => "pageup",
        "pgdn" => "pagedown",
        "ins" => "insert",
        "del" => "delete",
        "prtsc" | "prtscr" | "print" | "printscr" | "sysrq" => "printscreen",
        "scroll" | "scrlk" => "scrolllock",
        "esc" => "escape",
        "return" => "enter",
        "caps" => "capslock",
        other => other,
    }
}

/// Windows virtual-key code for a key name (`Home`, `F9`, `a`, `Numpad5`, `0x24`).
pub fn key_vk(name: &str) -> Option<u32> {
    let n: String = name.trim().to_lowercase().chars().filter(|c| !c.is_whitespace() && *c != '_' && *c != '-').collect();
    if n.is_empty() {
        return None;
    }
    let a = alias(&n);
    if let Some((_, vk)) = NAMED.iter().find(|(k, _)| *k == a) {
        return Some(*vk);
    }
    if let Some(hex) = a.strip_prefix("0x") {
        return u32::from_str_radix(hex, 16).ok().filter(|v| (1..=0xFF).contains(v));
    }
    if let Some(rest) = a.strip_prefix('f') {
        if let Ok(k) = rest.parse::<u32>() {
            if (1..=24).contains(&k) {
                return Some(111 + k);
            }
        }
    }
    if let Some(rest) = a.strip_prefix("numpad").or_else(|| a.strip_prefix("num")) {
        if let Ok(d) = rest.parse::<u32>() {
            if d <= 9 {
                return Some(96 + d);
            }
        }
    }
    let mut chars = a.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_lowercase() {
            return Some(65 + (c as u32 - 'a' as u32));
        }
        if c.is_ascii_digit() {
            return Some(48 + (c as u32 - '0' as u32));
        }
    }
    None
}

/// `Home`, `ctrl+shift+F9`, `0x24`: the key and any modifiers. `None` when it is empty or unknown.
pub fn parse(text: &str) -> Option<Combo> {
    let mut c = Combo { vk: 0, ctrl: false, shift: false, alt: false };
    let mut key = None;
    for part in text.split('+') {
        match part.trim().to_lowercase().as_str() {
            "ctrl" | "control" => c.ctrl = true,
            "shift" => c.shift = true,
            "alt" => c.alt = true,
            "" => return None,
            other => {
                if key.is_some() {
                    return None;
                }
                key = Some(key_vk(other)?);
            }
        }
    }
    c.vk = key?;
    Some(c)
}

/// ReShade's form: `36,0,0,0`.
pub fn reshade_value(c: &Combo) -> String {
    format!("{},{},{},{}", c.vk, c.ctrl as u8, c.shift as u8, c.alt as u8)
}

/// OptiScaler's form: `0x24` (it has no modifiers).
pub fn opti_value(c: &Combo) -> String {
    format!("0x{:02X}", c.vk)
}

// ---- the current bindings, so the code that writes the ini files needn't be handed them

fn cell() -> &'static Mutex<Keybinds> {
    static CUR: OnceLock<Mutex<Keybinds>> = OnceLock::new();
    CUR.get_or_init(|| Mutex::new(Keybinds::default()))
}

pub fn set_current(k: Keybinds) {
    if let Ok(mut g) = cell().lock() {
        *g = k;
    }
}

pub fn current() -> Keybinds {
    cell().lock().map(|g| g.clone()).unwrap_or_default()
}

// ---- writing them

fn patch(file: &Path, edits: &[(&str, &str, String)]) {
    let Ok(orig) = std::fs::read_to_string(file) else { return };
    let mut text = orig.clone();
    for (section, key, value) in edits {
        text = crate::reshade::ini_set_anywhere(&text, section, key, value);
    }
    if text != orig {
        let _ = std::fs::write(file, text);
    }
}

/// Puts the ReShade hotkeys into the game's `ReShade.ini` (only the ones that are set).
pub fn apply_reshade_ini(dir: &Path) {
    let k = current();
    let pairs = [
        ("KeyOverlay", k.rs_menu.as_str()),
        ("KeyEffects", k.rs_effects.as_str()),
        ("KeyScreenshot", k.rs_screenshot.as_str()),
        ("KeyReload", k.rs_reload.as_str()),
        ("KeyNextPreset", k.rs_next_preset.as_str()),
        ("KeyPreviousPreset", k.rs_prev_preset.as_str()),
    ];
    let edits: Vec<(&str, &str, String)> = pairs.iter().filter_map(|(key, v)| reshade_setting(v).map(|s| ("INPUT", *key, s))).collect();
    if !edits.is_empty() {
        patch(&dir.join("ReShade.ini"), &edits);
    }
}

pub(crate) fn find_named(dir: &Path, name: &str, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false); // symlinks are not followed
        if is_dir {
            if depth > 0 {
                find_named(&e.path(), name, depth - 1, out);
            }
        } else if e.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
            out.push(e.path());
        }
    }
}

/// Puts the OptiScaler hotkeys into GOverlay's global `OptiScaler.ini` and into any
/// `OptiScaler.ini` found in the game's folder (up to three levels down).
pub fn apply_opti_ini(install_dir: Option<&Path>) {
    let k = current();
    let mut edits: Vec<(&str, &str, String)> = Vec::new();
    if let Some(c) = parse(&k.opti_menu) {
        edits.push(("Menu", "ShortcutKey", opti_value(&c)));
    }
    if let Some(c) = parse(&k.opti_fg) {
        edits.push(("Menu", "FGShortcutKey", opti_value(&c)));
    }
    if edits.is_empty() {
        return;
    }
    let mut files: Vec<PathBuf> = Vec::new();
    if let Some(b) = crate::goverlay::base_dir() {
        let g = b.join("gameconfig/global/OptiScaler.ini");
        if g.is_file() {
            files.push(g);
        }
    }
    if let Some(d) = install_dir {
        find_named(d, "OptiScaler.ini", 3, &mut files);
    }
    for f in files {
        patch(&f, &edits);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_virtual_keys() {
        assert_eq!(key_vk("Home"), Some(36));
        assert_eq!(key_vk("insert"), Some(45));
        assert_eq!(key_vk("Print Screen"), Some(44));
        assert_eq!(key_vk("PgUp"), Some(33));
        assert_eq!(key_vk("F9"), Some(120));
        assert_eq!(key_vk("f12"), Some(123));
        assert_eq!(key_vk("a"), Some(65));
        assert_eq!(key_vk("5"), Some(53));
        assert_eq!(key_vk("Numpad5"), Some(101));
        assert_eq!(key_vk("0x24"), Some(36));
        assert_eq!(key_vk("banana"), None);
        assert_eq!(key_vk(""), None);
    }

    #[test]
    fn none_switches_a_reshade_key_off() {
        assert_eq!(reshade_setting("None").as_deref(), Some("0,0,0,0"));
        assert_eq!(reshade_setting(""), None);
    }

    #[test]
    fn combos_and_both_file_formats() {
        let c = parse("ctrl+Shift+F9").unwrap();
        assert_eq!(reshade_value(&c), "120,1,1,0");
        assert_eq!(reshade_value(&parse("Home").unwrap()), "36,0,0,0");
        assert_eq!(opti_value(&parse("Home").unwrap()), "0x24");
        assert_eq!(opti_value(&parse("Insert").unwrap()), "0x2D");
        assert!(parse("ctrl+").is_none() && parse("home+end").is_none() && parse("").is_none());
    }
}
