//! Per-game `OptiScaler.ini` options, ported from the Playnite OptiScalerInjector extension
//! (its Upscaler / Sharpness / Quality ratio / Frame generation / Latency & V-Sync pages).
//!
//! Morpheus does not inject OptiScaler (GOverlay's bgmod does). This only edits keys in the
//! `OptiScaler.ini` that already sits in the game folder, in place: comments, spacing and every
//! other key stay as they are.
//!
//! * `None` for an option means "leave whatever the ini says".
//! * Morpheus only writes a key when you change that option in Morpheus, and only the keys of options that are
//!   set in Morpheus. A value you change afterwards in OptiScaler's own menu is never overwritten.
//! * Every key Morpheus writes is remembered together with the value it replaced
//!   (`~/.local/share/morpheus/opti-ini-state.json`). Set an option back to "Default" and the next
//!   apply puts the original value back (or removes the key if it was not there; a key changed in the
//!   menu since stays as it is), so Morpheus never leaves overrides behind that you can no longer see.
//! * Only the game's own ini is edited, never GOverlay's global one: `sync_steam` runs
//!   `goverlay::prepare` for every Steam game in a row, so a per-game value written to a shared
//!   file would just be whichever game came last.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn is_none<T>(o: &Option<T>) -> bool {
    o.is_none()
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OptiIni {
    /// Upscaler family (`dlss`, `xess`, `fsr21`, `fsr22`, `fsr31`, `fsr4`); written to the DX11,
    /// DX12 and Vulkan keys with the spelling each of them wants.
    /// OptiScaler's proxy DLL name (`dxgi.dll`, `winmm.dll` ...). Not an ini key: the wrapper writes it
    /// as `DLL=` into GOverlay's bgmod.conf when the game starts.
    #[serde(default, skip_serializing_if = "is_none")]
    pub proxy_dll: Option<String>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub upscaler: Option<String>,
    /// Which OptiScaler build GOverlay deploys: `stable` or `nightly` (GOverlay's "bleeding edge"). Not an ini
    /// key: the wrapper writes it as `OPT_CHANNEL=` into GOverlay's bgmod.conf when the game starts.
    #[serde(default, skip_serializing_if = "is_none")]
    pub opti_channel: Option<String>,
    /// Upscaler add-on over OptiScaler (Stable or Nightly): `standard` (HLX FSR 4), `full` (HLX FSR 4 Full),
    /// `dlss` (Helix DLSS) or `dittosr` (DittoSR as a custom upscaler). The ini half (upscaler names + INT8 for
    /// FSR 4, DLSS hook for Helix DLSS, `DittoSR` as the upscaler) is written here; the DLL copy is done by the
    /// wrapper (see `hlx.rs`, `dittosr.rs`).
    #[serde(default, skip_serializing_if = "is_none")]
    pub hlx_fsr4: Option<String>,
    /// Set at launch for DittoSR on the HelixSR type: its DLL is swapped in as OptiScaler's FidelityFX upscaler
    /// (HelixSR Scaler has no custom upscalers), so the ini selects FSR instead of `DittoSR`.
    #[serde(skip)]
    pub ditto_swap: bool,
    /// HelixSR type: "false" keeps HelixSR's DLSS as the default next to an add-on ("Use the add-on as the default
    /// upscaler" unticked); the add-on's DLL is swapped in all the same, to be picked in OptiScaler's menu.
    #[serde(default, skip_serializing_if = "is_none")]
    pub helix_int8: Option<String>,
    /// `[HelixSR]` Int8, "Speed boost" in HelixSR's menu: `auto` / `on` / `off`.
    #[serde(default, skip_serializing_if = "is_none")]
    pub hlx_boost: Option<String>,
    /// `[HelixSR]` WaveSize, "GPU mode" in HelixSR's menu: `auto` / `64` / `32`.
    #[serde(default, skip_serializing_if = "is_none")]
    pub hlx_wave: Option<String>,
    /// `[Sharpness]` OverrideSharpness=true + Sharpness (0.0 - 1.0).
    #[serde(default, skip_serializing_if = "is_none")]
    pub sharpness: Option<f64>,
    /// Quality, Balanced, Performance, Ultra Performance ratios (1.0 - 10.0).
    #[serde(default, skip_serializing_if = "is_none")]
    pub ratios: Option<[f64; 4]>,
    /// `[FrameGen]` Enabled: "true" / "false".
    #[serde(default, skip_serializing_if = "is_none")]
    pub fg_enabled: Option<String>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub fg_input: Option<String>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub fg_output: Option<String>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub fg_nvngx: Option<String>,
    /// `[Framerate]` FramerateLimit (0 = none).
    #[serde(default, skip_serializing_if = "is_none")]
    pub fps_limit: Option<f64>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub ll_input: Option<String>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub ll_output: Option<String>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub force_reflex: Option<String>,
    /// `[V-Sync]` OverrideVsync: "true" / "false".
    #[serde(default, skip_serializing_if = "is_none")]
    pub vsync_override: Option<String>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub vsync_force: Option<String>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub sync_interval: Option<String>,
    /// `[V-Sync]` VulkanPresentMode: the V-Sync control that Vulkan games (and D3D games on DXVK / vkd3d-proton)
    /// actually use; ForceVsync / SyncInterval only touch the DXGI present of D3D games.
    #[serde(default, skip_serializing_if = "is_none")]
    pub vk_present_mode: Option<String>,
    /// `[V-Sync]` VsyncThroughVulkan: "true" / "false".
    #[serde(default, skip_serializing_if = "is_none")]
    pub vsync_via_vk: Option<String>,
    /// `[Menu]` DisableSplash: "true" / "false".
    #[serde(default, skip_serializing_if = "is_none")]
    pub disable_splash: Option<String>,
    /// `[Log]` LogToFile / LogLevel / LogToConsole / LogToNGX / OpenConsole / SingleFile.
    #[serde(default, skip_serializing_if = "is_none")]
    pub log_to_file: Option<String>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub log_level: Option<String>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub log_console: Option<String>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub log_ngx: Option<String>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub log_window: Option<String>,
    #[serde(default, skip_serializing_if = "is_none")]
    pub log_single: Option<String>,
    /// `[Log]` CreateDumps: OptiScaler writes a dump next to its log when the game crashes.
    #[serde(default, skip_serializing_if = "is_none")]
    pub log_dumps: Option<String>,
    /// OptiPatcher (an ASI plugin): "true" loads it (`[Plugins] LoadAsiPlugins`, and the wrapper copies
    /// `OptiPatcher.asi` in if missing), "false" makes the wrapper remove the deployed copy.
    #[serde(default, skip_serializing_if = "is_none")]
    pub optipatcher: Option<String>,
    /// `[Spoofing]` Dxgi: "true" / "false".
    #[serde(default, skip_serializing_if = "is_none")]
    pub dxgi_spoof: Option<String>,
    /// `[Spoofing]` Vulkan: "true" / "false" (report an NVIDIA GPU to Vulkan games).
    #[serde(default, skip_serializing_if = "is_none")]
    pub vk_spoof: Option<String>,
    /// `[Spoofing]` VulkanExtensionSpoofing: "true" / "false".
    #[serde(default, skip_serializing_if = "is_none")]
    pub vk_ext_spoof: Option<String>,
}

impl OptiIni {
    pub fn is_empty(&self) -> bool {
        *self == OptiIni::default()
    }

    /// How many options are overridden.
    pub fn count(&self) -> usize {
        [
            self.proxy_dll.is_some(),
            self.opti_channel.is_some(),
            self.upscaler.is_some(),
            self.hlx_fsr4.is_some(),
            self.helix_int8.is_some(),
            self.hlx_boost.is_some(),
            self.hlx_wave.is_some(),
            self.sharpness.is_some(),
            self.ratios.is_some(),
            self.fg_enabled.is_some(),
            self.fg_input.is_some(),
            self.fg_output.is_some(),
            self.fg_nvngx.is_some(),
            self.fps_limit.is_some(),
            self.ll_input.is_some(),
            self.ll_output.is_some(),
            self.force_reflex.is_some(),
            self.vsync_override.is_some(),
            self.vsync_force.is_some(),
            self.sync_interval.is_some(),
            self.vk_present_mode.is_some(),
            self.vsync_via_vk.is_some(),
            self.disable_splash.is_some(),
            self.log_to_file.is_some(),
            self.log_level.is_some(),
            self.log_console.is_some(),
            self.log_ngx.is_some(),
            self.log_window.is_some(),
            self.log_single.is_some(),
            self.log_dumps.is_some(),
            self.optipatcher.is_some(),
            self.dxgi_spoof.is_some(),
            self.vk_spoof.is_some(),
            self.vk_ext_spoof.is_some(),
        ]
        .iter()
        .filter(|b| **b)
        .count()
    }
}

// ---- the choices, in the extension's wording (label, ini value) ----

pub type Choices = &'static [(&'static str, &'static str)];

pub const UPSCALERS: Choices = &[
    ("DLSS", "dlss"),
    ("XeSS", "xess"),
    ("FSR 2.1", "fsr21"),
    ("FSR 2.2", "fsr22"),
    ("FSR 3.1", "fsr31"),
    ("FSR 4", "fsr4"),
];
pub const HLX_FSR4: Choices = &[
    ("HLX FSR 4", crate::hlx::STANDARD),
    ("HLX FSR 4 Full", crate::hlx::FULL),
    ("Helix DLSS", crate::hlx::DLSS),
    ("DittoSR", crate::dittosr::MODE),
    // Off, even when the global options have an add-on set ("Default" would inherit it).
    ("None", "none"),
];
/// The add-ons offered with the HelixSR type.
pub const HLX_FSR4_HELIXSR: Choices = &[
    ("HLX FSR 4", crate::hlx::STANDARD),
    ("HLX FSR 4 Full", crate::hlx::FULL),
    ("DittoSR", crate::dittosr::MODE),
    ("None", "none"),
];
pub const OPTI_CHANNEL: Choices = &[("Stable", "stable"), ("Nightly (bleeding edge)", "nightly")];

/// GOverlay's `OPT_CHANNEL` for a channel choice (0 = stable, 1 = edge); `None` = leave what GOverlay has.
pub fn channel_number(v: &Option<String>) -> Option<i32> {
    match v.as_deref().map(str::trim) {
        Some(c) if c.eq_ignore_ascii_case("nightly") => Some(1),
        Some(c) if c.eq_ignore_ascii_case("stable") => Some(0),
        _ => None,
    }
}
pub const PROXY_DLLS: Choices = &[
    ("dxgi.dll", "dxgi.dll"),
    ("winmm.dll", "winmm.dll"),
    ("version.dll", "version.dll"),
    ("dbghelp.dll", "dbghelp.dll"),
    ("wininet.dll", "wininet.dll"),
    ("winhttp.dll", "winhttp.dll"),
    ("d3d12.dll", "d3d12.dll"),
];
pub const ON_OFF: Choices = &[("On", "true"), ("Off", "false")];
pub const FG_INPUT: Choices = &[
    ("auto", "auto"),
    ("nofg", "nofg"),
    ("dlssg", "dlssg"),
    ("nvngxfg", "nvngxfg"),
    ("fsrfg", "fsrfg"),
    ("upscaler", "upscaler"),
    ("fsrfg30", "fsrfg30"),
    ("xefg", "xefg"),
];
pub const FG_OUTPUT: Choices = &[("auto", "auto"), ("nofg", "nofg"), ("fsrfg", "fsrfg"), ("xefg", "xefg"), ("dlssg", "dlssg"), ("flipmeter", "flipmeter")];
pub const HLX_BOOST: Choices = &[("Auto", "auto"), ("On", "on"), ("Off", "off")];
pub const HLX_WAVE: Choices = &[("Auto", "auto"), ("64", "64"), ("32", "32")];
pub const FG_NVNGX: Choices = &[
    ("auto", "auto"),
    ("None", "None"),
    ("Nukems", "Nukems"),
    ("Arturs", "Arturs"),
    ("FFX", "FFX"),
    ("Combo", "Combo"),
    ("HelixSR", "HelixSR"),
    ("HelixSR-FG", "HelixSR-FG"),
    ("Apex Neural Rendering FG", "Apex Neural Rendering FG"),
];
pub const LL_INPUT: Choices = &[("Auto", "auto"), ("AntiLag 2", "2"), ("Reflex", "3"), ("XeLL", "4"), ("UE low latency", "5")];
pub const LL_OUTPUT: Choices = &[
    ("Auto", "auto"),
    ("LatencyFlex", "2"),
    ("AntiLag 2", "3"),
    ("XeLL", "4"),
    ("Reflex (NVIDIA)", "6"),
    ("FPS limiter only", "7"),
    ("LatencyFleX 2", "8"),
];
pub const FORCE_REFLEX: Choices = &[("Follow game", "0"), ("Force disable", "1"), ("Force enable", "2")];
pub const FORCE_VSYNC: Choices = &[("Don't force", "auto"), ("Force V-Sync on", "true"), ("Force V-Sync off", "false")];
/// VkPresentModeKHR values OptiScaler accepts for `[V-Sync] VulkanPresentMode`.
pub const VK_PRESENT_MODE: Choices = &[
    ("Immediate (V-Sync off)", "0"),
    ("Mailbox", "1"),
    ("FIFO (V-Sync on)", "2"),
    ("FIFO Relaxed", "3"),
    ("FIFO Latest Ready", "1000361000"),
];
pub const SYNC_INTERVAL: Choices = &[("Auto", "auto"), ("0", "0"), ("1", "1"), ("2", "2"), ("3", "3")];

pub const LOG_LEVEL: Choices = &[("0 · Trace", "0"), ("1 · Debug", "1"), ("2 · Info", "2"), ("3 · Warning", "3"), ("4 · Error", "4")];

/// GOverlay's copy of `OptiPatcher.asi` (or one put in `~/.local/share/morpheus/`).
pub fn find_optipatcher(goverlay: Option<&Path>) -> Option<PathBuf> {
    let own = dirs::data_dir().map(|d| d.join("morpheus/OptiPatcher.asi"));
    let gov = goverlay.into_iter().flat_map(|b| {
        ["optiscaler-stable", "optiscaler-edge", "optiscaler", "bgmod"].map(|d| b.join(d).join("plugins/OptiPatcher.asi"))
    });
    own.into_iter().chain(gov).find(|p| p.is_file())
}

pub fn label_of(choices: Choices, value: &str) -> String {
    choices.iter().find(|(_, v)| v.eq_ignore_ascii_case(value)).map(|(l, _)| l.to_string()).unwrap_or_else(|| value.to_string())
}

// ---- strict ini access: section + key, comments / CRLF / everything else kept ----

fn nl_of(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

fn header(line: &str) -> Option<&str> {
    let t = line.trim();
    (t.starts_with('[') && t.ends_with(']') && t.len() >= 2).then(|| t[1..t.len() - 1].trim())
}

fn key_of(line: &str) -> Option<&str> {
    let t = line.trim();
    if t.is_empty() || t.starts_with(';') || t.starts_with('#') {
        return None;
    }
    t.split_once('=').map(|(k, _)| k.trim())
}

/// Index range `(header, end)` of a section: `end` is the next header or the line count.
fn section_range(lines: &[&str], section: &str) -> Option<(usize, usize)> {
    let start = lines.iter().position(|l| header(l).is_some_and(|h| h.eq_ignore_ascii_case(section)))?;
    let end = lines[start + 1..].iter().position(|l| header(l).is_some()).map(|p| start + 1 + p).unwrap_or(lines.len());
    Some((start, end))
}

pub fn get(text: &str, section: &str, key: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let (s, e) = section_range(&lines, section)?;
    lines[s + 1..e]
        .iter()
        .find(|l| key_of(l).is_some_and(|k| k.eq_ignore_ascii_case(key)))
        .and_then(|l| l.split_once('=').map(|(_, v)| v.trim().to_string()))
}

pub fn set(text: &str, section: &str, key: &str, value: &str) -> String {
    let nl = nl_of(text);
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let view: Vec<&str> = lines.iter().map(|s| s.as_str()).collect();
    match section_range(&view, section) {
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("[{section}]"));
            lines.push(format!("{key}={value}"));
        }
        Some((s, e)) => {
            let hit = (s + 1..e).find(|&i| key_of(&lines[i]).is_some_and(|k| k.eq_ignore_ascii_case(key)));
            if let Some(i) = hit {
                let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
                lines[i] = format!("{indent}{key}={value}");
            } else {
                let at = (s + 1..e).rev().find(|&i| !lines[i].trim().is_empty()).map(|i| i + 1).unwrap_or(s + 1);
                lines.insert(at, format!("{key}={value}"));
            }
        }
    }
    lines.join(nl) + nl
}

pub fn remove(text: &str, section: &str, key: &str) -> String {
    let nl = nl_of(text);
    let lines: Vec<&str> = text.lines().collect();
    let Some((s, e)) = section_range(&lines, section) else { return text.to_string() };
    let Some(i) = (s + 1..e).find(|&i| key_of(lines[i]).is_some_and(|k| k.eq_ignore_ascii_case(key))) else {
        return text.to_string();
    };
    let mut out = lines;
    out.remove(i);
    out.join(nl) + nl
}

pub fn has_section(text: &str, section: &str) -> bool {
    text.lines().any(|l| header(l).is_some_and(|h| h.eq_ignore_ascii_case(section)))
}

/// Section that already holds `key` (anywhere in the file), for keys whose home differs between builds.
fn section_holding(text: &str, key: &str) -> Option<String> {
    let mut cur: Option<String> = None;
    for l in text.lines() {
        if let Some(h) = header(l) {
            cur = Some(h.to_string());
        } else if key_of(l).is_some_and(|k| k.eq_ignore_ascii_case(key)) {
            return cur;
        }
    }
    None
}

/// Newer OptiScaler builds call the combined FSR 3.1 / FSR 4 entry `ffx` instead of `fsr31`; each
/// ini lists the names it accepts in a comment, new ones mention `ffx (`.
fn uses_ffx_names(text: &str) -> bool {
    text.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with(';') && t.to_ascii_lowercase().contains("ffx (")
    })
}

/// OptiScaler 0.9.5+ writes `Fsr4ForceEnableInt8` as a number (0 = Disabled, 1 = Force INT8, ...), older
/// builds as true / false. A missing key is written as a boolean.
fn int8_key_is_numeric(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    for (i, l) in lines.iter().enumerate() {
        let Some((k, v)) = l.trim().split_once('=') else { continue };
        if l.trim_start().starts_with(';') || !k.trim().eq_ignore_ascii_case("Fsr4ForceEnableInt8") {
            continue;
        }
        let v = v.trim();
        if v.parse::<i64>().is_ok() {
            return true;
        }
        if v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("false") {
            return false;
        }
        // "auto" and friends: the comment above the key says which kind it is
        for c in lines[..i].iter().rev() {
            let c = c.trim();
            if !c.starts_with(';') {
                break;
            }
            let c = c.to_ascii_lowercase();
            if c.contains("0 = disabled") || c.contains("force int8") {
                return true;
            }
        }
        return false;
    }
    false
}

/// (DX11, DX12, Vulkan) spelling of an upscaler family.
fn upscaler_values(family: &str, ffx: bool) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match family.to_ascii_lowercase().as_str() {
        "dlss" => ("dlss", "dlss", "dlss"),
        "xess" => ("xess", "xess", "xess"),
        "fsr21" => ("fsr21_12", "fsr21", "fsr21"), // DX11 has no native fsr21; bridged through dx11on12
        "fsr22" => ("fsr22", "fsr22", "fsr22"),
        "fsr31" if ffx => ("ffx_12", "ffx", "ffx_12"),
        "fsr31" => ("fsr31", "fsr31", "fsr31"),
        "fsr4" => ("ffx_12", "ffx", "ffx_12"),
        _ => return None,
    })
}

fn num(v: f64, min_dec: usize, max_dec: usize) -> String {
    let s = format!("{:.*}", max_dec, v);
    let Some((int, frac)) = s.split_once('.') else { return s };
    let keep = frac.trim_end_matches('0').len().max(min_dec);
    if keep == 0 { int.to_string() } else { format!("{int}.{}", &frac[..keep]) }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub section: String,
    pub key: &'static str,
    pub value: String,
}

fn e(section: &str, key: &'static str, value: impl Into<String>) -> Edit {
    Edit { section: section.into(), key, value: value.into() }
}

/// The key edits for `o` against this ini's text (the text decides the `ffx` spelling and where
/// the quality-ratio keys live).
pub fn edits(o: &OptiIni, text: &str) -> Vec<Edit> {
    let mut v = Vec::new();
    if let Some((d11, d12, vk)) = o.upscaler.as_deref().and_then(|f| upscaler_values(f, uses_ffx_names(text))) {
        v.push(e("Upscalers", "Dx11Upscaler", d11));
        v.push(e("Upscalers", "Dx12Upscaler", d12));
        v.push(e("Upscalers", "VulkanUpscaler", vk));
    }
    let pick_add_on = o.helix_int8.as_deref() != Some("false");
    if o.ditto_swap && !pick_add_on {
        // HelixSR's DLSS stays selected.
    } else if o.ditto_swap && crate::dittosr::wants(&o.hlx_fsr4) {
        // HelixSR type: DittoSR sits where OptiScaler's FSR DLL was, so FSR is what gets selected.
        let ffx = uses_ffx_names(text);
        v.retain(|x| x.section != "Upscalers");
        v.push(e("Upscalers", "Dx11Upscaler", if ffx { "ffx_12" } else { "fsr31_12" }));
        v.push(e("Upscalers", "Dx12Upscaler", if ffx { "ffx" } else { "fsr31" }));
        v.push(e("Upscalers", "VulkanUpscaler", if ffx { "ffx_12" } else { "fsr31_12" }));
    } else if crate::dittosr::wants(&o.hlx_fsr4) {
        // DittoSR: an OptiScaler v10 custom upscaler, selected by its folder's name on every API. It replaces a
        // generic upscaler choice. OptiScaler's own sharpness override below drives its sharpness.
        v.retain(|x| x.section != "Upscalers");
        v.push(e("Upscalers", "Dx11Upscaler", crate::dittosr::NAME));
        v.push(e("Upscalers", "Dx12Upscaler", crate::dittosr::NAME));
        v.push(e("Upscalers", "VulkanUpscaler", crate::dittosr::NAME));
    } else if crate::hlx::wants_dlss(&o.hlx_fsr4) {
        // Helix DLSS: the DLSS upscaler stays selected and OptiScaler's DLSS library is HelixSR's (the
        // `NvngxDlssPath` half needs the game folder, so the wrapper writes that one).
        v.retain(|x| x.section != "Upscalers");
        if let Some((d11, d12, vk)) = upscaler_values("dlss", uses_ffx_names(text)) {
            v.push(e("Upscalers", "Dx11Upscaler", d11));
            v.push(e("Upscalers", "Dx12Upscaler", d12));
            v.push(e("Upscalers", "VulkanUpscaler", vk));
        }
        v.push(e("DLSS", "Enabled", "true"));
    } else if crate::hlx::fsr_mode(&o.hlx_fsr4).is_some() {
        // Same routing as every FSR 4 INT8 DLL (the injector's Fsr4Int8Toggler.ApplyInt8Settings), with the
        // INT8 force on: HLX FSR 4 is an INT8 build. It replaces a generic upscaler choice.
        let ffx = uses_ffx_names(text);
        if pick_add_on {
            v.retain(|x| x.section != "Upscalers");
            v.push(e("Upscalers", "Dx11Upscaler", if ffx { "ffx_12" } else { "fsr31_12" }));
            v.push(e("Upscalers", "Dx12Upscaler", if ffx { "ffx" } else { "fsr31" }));
            v.push(e("Upscalers", "VulkanUpscaler", if ffx { "ffx_12" } else { "fsr31_12" }));
        }
        if get(text, "FSR", "Fsr4GpuSupport").is_some() {
            // OptiScaler v10 renamed the keys: Fsr4GpuSupport (2 = INT8) replaces Fsr4ForceEnableInt8 and
            // Fsr4Model replaces Fsr4ForceModel. Writing the old names does nothing there.
            v.push(e("FSR", "Fsr4GpuSupport", "2"));
            if get(text, "FSR", "Fsr4Model").is_some() {
                v.push(e("FSR", "Fsr4Model", "auto"));
            }
        } else {
            v.push(e("FSR", "Fsr4ForceEnableInt8", if int8_key_is_numeric(text) { "1" } else { "true" }));
            if get(text, "FSR", "Fsr4ForceModel").is_some() {
                v.push(e("FSR", "Fsr4ForceModel", "auto"));
            }
        }
    }
    if let Some(s) = o.sharpness {
        v.push(e("Sharpness", "OverrideSharpness", "true"));
        v.push(e("Sharpness", "Sharpness", num(s.clamp(0.0, 1.0), 1, 3)));
    }
    if let Some(r) = o.ratios {
        const KEYS: [&str; 5] =
            ["QualityRatioOverrideEnabled", "QualityRatioQuality", "QualityRatioBalanced", "QualityRatioPerformance", "QualityRatioUltraPerformance"];
        let sec = |k: &str| section_holding(text, k).unwrap_or_else(|| "QualityOverrides".into());
        v.push(e(&sec(KEYS[0]), KEYS[0], "true"));
        for (i, ratio) in r.iter().enumerate() {
            v.push(e(&sec(KEYS[i + 1]), KEYS[i + 1], num(ratio.clamp(1.0, 10.0), 1, 4)));
        }
    }
    let mut s = |section: &str, key: &'static str, val: &Option<String>| {
        if let Some(x) = val.as_deref().filter(|x| !x.trim().is_empty()) {
            v.push(e(section, key, x.trim()));
        }
    };
    s("HelixSR", "Int8", &o.hlx_boost);
    s("HelixSR", "WaveSize", &o.hlx_wave);
    s("FrameGen", "Enabled", &o.fg_enabled);
    s("FrameGen", "FGInput", &o.fg_input);
    s("FrameGen", "FGOutput", &o.fg_output);
    s("FrameGen", "FGNvngxReplacement", &o.fg_nvngx);
    s("fakenvapi", "LowLatencyInput", &o.ll_input);
    s("fakenvapi", "LowLatencyOutput", &o.ll_output);
    s("fakenvapi", "ForceReflex", &o.force_reflex);
    s("V-Sync", "OverrideVsync", &o.vsync_override);
    s("V-Sync", "ForceVsync", &o.vsync_force);
    s("V-Sync", "SyncInterval", &o.sync_interval);
    s("V-Sync", "VulkanPresentMode", &o.vk_present_mode);
    s("V-Sync", "VsyncThroughVulkan", &o.vsync_via_vk);
    s("Menu", "DisableSplash", &o.disable_splash);
    s("Log", "LogToFile", &o.log_to_file);
    s("Log", "LogLevel", &o.log_level);
    s("Log", "LogToConsole", &o.log_console);
    s("Log", "LogToNGX", &o.log_ngx);
    s("Log", "OpenConsole", &o.log_window);
    s("Log", "SingleFile", &o.log_single);
    s("Log", "CreateDumps", &o.log_dumps);
    s("Spoofing", "Dxgi", &o.dxgi_spoof);
    s("Spoofing", "Vulkan", &o.vk_spoof);
    s("Spoofing", "VulkanExtensionSpoofing", &o.vk_ext_spoof);
    if o.optipatcher.as_deref() == Some("true") {
        v.push(e("Plugins", "LoadAsiPlugins", "true"));
    }
    if let Some(f) = o.fps_limit {
        v.push(e("Framerate", "FramerateLimit", num(f.clamp(0.0, 1000.0), 0, 3)));
    }
    v
}

// ---- remembering what Morpheus changed ----
//
// Morpheus only writes a key when YOU changed that option in Morpheus. What it asked for last time is
// remembered per game (`requested`); a key whose wanted value is still the same is left alone, so a value
// changed afterwards in OptiScaler's own menu survives every apply and every launch. Only the keys of
// options set in Morpheus are ever touched, never the rest of the file.

/// What Morpheus did to one key of one ini.
#[derive(Debug, Clone, Default, Serialize)]
struct Track {
    /// the value before Morpheus first touched it (`None` = the key was not there)
    orig: Option<String>,
    /// the value Morpheus wrote last (`None` = unknown, state from an older Morpheus)
    applied: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TrackRepr {
    New {
        #[serde(default)]
        orig: Option<String>,
        #[serde(default)]
        applied: Option<String>,
    },
    Old(Option<String>),
}

impl<'de> Deserialize<'de> for Track {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match TrackRepr::deserialize(d)? {
            TrackRepr::New { orig, applied } => Track { orig, applied },
            TrackRepr::Old(orig) => Track { orig, applied: None },
        })
    }
}

/// file -> (\"Section\tKey\" -> what Morpheus did to it)
type Tracked = BTreeMap<String, Track>;

/// What Morpheus remembers about one game folder.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct GameMem {
    /// option key -> the value Morpheus asked for the last time it ran
    #[serde(default)]
    requested: BTreeMap<String, String>,
    /// option key -> its value in the ini that bgmod deploys (`None` = not there); the launch wrapper only
    /// writes a key into an ini that still has this value
    #[serde(default)]
    stock: BTreeMap<String, Option<String>>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    files: BTreeMap<String, Tracked>,
    #[serde(default)]
    games: BTreeMap<String, GameMem>,
}

fn state_path() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("morpheus/opti-ini-state.json"))
}

fn load_state(p: &Path) -> State {
    std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save_state(p: &Path, s: &State) {
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(t) = serde_json::to_string_pretty(s) {
        let _ = std::fs::write(p, t);
    }
}

fn write_keep_mode(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("ini.morpheus.tmp");
    std::fs::write(&tmp, text)?;
    if let Ok(m) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&tmp, m.permissions());
    }
    std::fs::rename(&tmp, path)
}

fn id(section: &str, key: &str) -> String {
    format!("{}\t{}", section.to_ascii_lowercase(), key.to_ascii_lowercase())
}

/// Identity of an option across builds: the quality-ratio keys live in different sections in different
/// OptiScaler builds, so those are told apart by key alone.
fn norm_id(section: &str, key: &str) -> String {
    if key.to_ascii_lowercase().starts_with("qualityratio") {
        key.to_ascii_lowercase()
    } else {
        id(section, key)
    }
}

fn norm_tid(tid: &str) -> String {
    match tid.split_once('\t') {
        Some((sec, key)) => norm_id(sec, key),
        None => tid.to_string(),
    }
}

fn same_value(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// What the options ask for, by option identity. The spelling of the values does not matter here (it is
/// only compared with what was asked for last time), so the text is empty.
fn wanted_now(o: &OptiIni) -> BTreeMap<String, String> {
    edits(o, "").into_iter().map(|x| (norm_id(&x.section, x.key), x.value)).collect()
}

/// Options a global change would alter (`old` -> `new`) but whose value in this game's OptiScaler.ini was
/// edited by hand go back to `old` in `new`, so that they are never written over it.
pub fn keep_hand_edits(old: &OptiIni, new: &mut OptiIni, dir: &Path) {
    let mut inis = Vec::new();
    crate::keys::find_named(dir, "OptiScaler.ini", 3, &mut inis);
    let texts: Vec<String> = inis.iter().filter_map(|f| std::fs::read_to_string(f).ok()).collect();
    let (Ok(serde_json::Value::Object(a)), Ok(serde_json::Value::Object(mut b))) = (serde_json::to_value(old), serde_json::to_value(&*new)) else { return };
    let names: std::collections::BTreeSet<String> = a.keys().chain(b.keys()).cloned().collect();
    for name in names {
        if a.get(&name) == b.get(&name) {
            continue;
        }
        // the ini keys this one option stands for, with the old and with the new value
        let one = |v: Option<&serde_json::Value>| -> OptiIni {
            let m = v.map(|v| (name.clone(), v.clone())).into_iter().collect();
            serde_json::from_value(serde_json::Value::Object(m)).unwrap_or_default()
        };
        let (before, after) = (one(a.get(&name)), one(b.get(&name)));
        let edited = texts.iter().any(|t| {
            let asked = edits(&before, t);
            asked.iter().chain(edits(&after, t).iter()).any(|x| {
                get(t, &x.section, x.key).is_some_and(|cur| {
                    !cur.is_empty()
                        && !cur.eq_ignore_ascii_case("auto")
                        && !cur.eq_ignore_ascii_case(&x.value)
                        && !asked.iter().any(|y| y.key == x.key && y.section == x.section && y.value.eq_ignore_ascii_case(&cur))
                })
            })
        });
        if edited {
            match a.get(&name) {
                Some(v) => b.insert(name, v.clone()),
                None => b.remove(&name),
            };
        }
    }
    if let Ok(kept) = serde_json::from_value(serde_json::Value::Object(b)) {
        *new = kept;
    }
}

/// Brings one ini in line with the options that changed in Morpheus. `dirty` are the options changed since
/// the last run: only those are written. `want` is everything currently asked for: what Morpheus wrote before
/// and is no longer asked for goes back to the original value, unless it was changed again since.
/// `gone` are options dropped in Morpheus (option -> (value Morpheus asked for, value of the stock ini)) for the
/// case that this ini has no record of them. Returns whether the file changed.
fn sync_file(
    path: &Path,
    o: &OptiIni,
    tracked: &mut Tracked,
    dirty: &std::collections::HashSet<String>,
    want: &BTreeMap<String, String>,
    gone: &BTreeMap<String, (String, Option<Option<String>>)>,
) -> std::io::Result<bool> {
    let orig = std::fs::read_to_string(path)?;
    let mut text = orig.clone();

    // 1. give back what is no longer overridden (not what was changed in the menu since)
    for tid in tracked.keys().cloned().collect::<Vec<_>>() {
        if want.contains_key(&norm_tid(&tid)) {
            continue;
        }
        let tr = tracked.remove(&tid).unwrap_or_default();
        if let Some((sec, key)) = tid.split_once('\t') {
            let still_ours = match (&tr.applied, get(&text, sec, key)) {
                (Some(a), Some(cur)) => same_value(a, &cur),
                (Some(_), None) => false,
                (None, _) => true,
            };
            if still_ours {
                match tr.orig {
                    Some(v) => text = set(&text, sec, key, &v),
                    None => text = remove(&text, sec, key),
                }
            }
        }
    }
    for (gid, (requested, stock)) in gone {
        let Some((sec, key)) = gid.split_once('\t') else { continue };
        if want.contains_key(gid) {
            continue;
        }
        if get(&text, sec, key).is_some_and(|cur| same_value(&cur, requested)) {
            match stock {
                Some(Some(v)) => text = set(&text, sec, key, v),
                Some(None) => text = remove(&text, sec, key),
                None => {}
            }
        }
    }
    // 2. write only the options changed in Morpheus, remembering the first value seen
    for x in edits(o, &orig) {
        if !dirty.contains(&norm_id(&x.section, x.key)) {
            continue;
        }
        let t = tracked.entry(id(&x.section, x.key)).or_insert_with(|| Track { orig: get(&text, &x.section, x.key), applied: None });
        t.applied = Some(x.value.clone());
        text = set(&text, &x.section, x.key, &x.value);
    }
    if text == orig {
        return Ok(false);
    }
    write_keep_mode(path, &text)?;
    Ok(true)
}

/// Applies the options changed in Morpheus to the `OptiScaler.ini` files in `install_dir`. Cheap when there is
/// nothing to do. `seed` is the ini text bgmod deploys at game start (its values are the "stock" ones).
/// Returns messages worth showing.
pub fn apply(o: &OptiIni, install_dir: Option<&Path>, seed: Option<&str>) -> Vec<String> {
    apply_with(o, install_dir, state_path().as_deref(), seed)
}

fn apply_with(o: &OptiIni, install_dir: Option<&Path>, state_file: Option<&Path>, seed: Option<&str>) -> Vec<String> {
    let mut notes = Vec::new();
    let (Some(dir), Some(sp)) = (install_dir, state_file) else { return notes };
    let mut state = load_state(sp);
    let dir_s = dir.to_string_lossy().into_owned();
    let remembered: Vec<String> = state.files.keys().filter(|f| Path::new(f.as_str()).starts_with(&dir_s)).cloned().collect();
    let known_game = state.games.contains_key(&dir_s);
    if o.is_empty() && remembered.is_empty() && !known_game {
        return notes;
    }
    let want = wanted_now(o);
    let mut mem = state.games.remove(&dir_s).unwrap_or_default();
    if !known_game && !remembered.is_empty() {
        // state from an older Morpheus: what is in the ini now was put there by Morpheus, so it is not "new"
        mem.requested = want.clone();
        for f in &remembered {
            for (tid, tr) in state.files.get(f).into_iter().flatten() {
                mem.stock.entry(norm_tid(tid)).or_insert_with(|| tr.orig.clone());
            }
        }
    }
    let dirty: std::collections::HashSet<String> = want
        .iter()
        .filter(|(k, v)| mem.requested.get(*k) != Some(*v)).map(|(k, _)| k.clone()).collect();
    let gone: BTreeMap<String, (String, Option<Option<String>>)> = mem
        .requested
        .iter()
        .filter(|(k, _)| !want.contains_key(*k))
        .map(|(k, v)| (k.clone(), (v.clone(), mem.stock.get(k).cloned())))
        .collect();

    let mut files: Vec<PathBuf> = remembered.iter().map(PathBuf::from).collect();
    if !o.is_empty() || !gone.is_empty() {
        let mut found = Vec::new();
        crate::keys::find_named(dir, "OptiScaler.ini", 3, &mut found);
        for f in found {
            if !files.contains(&f) {
                files.push(f);
            }
        }
        if files.is_empty() && !o.is_empty() {
            notes.push("OptiScaler.ini isn't in the game folder yet: start the game once with the upscaler on, then the OptiScaler options apply".into());
        }
    }
    // the stock value of each option: the ini bgmod deploys when known, else the first ini seen (before Morpheus writes to it)
    if let Some(sd) = seed {
        for x in edits(o, sd) {
            mem.stock.insert(norm_id(&x.section, x.key), get(sd, &x.section, x.key));
        }
    }
    for f in files {
        if !f.is_file() {
            state.files.remove(&f.to_string_lossy().into_owned());
            continue;
        }
        if let Ok(t) = std::fs::read_to_string(&f) {
            for x in edits(o, &t) {
                mem.stock.entry(norm_id(&x.section, x.key)).or_insert_with(|| get(&t, &x.section, x.key));
            }
        }
        let key = f.to_string_lossy().into_owned();
        let mut tr = state.files.remove(&key).unwrap_or_default();
        match sync_file(&f, o, &mut tr, &dirty, &want, &gone) {
            Ok(_) => {}
            Err(e) => notes.push(format!("OptiScaler.ini ({}): {e}", f.display())),
        }
        if !tr.is_empty() {
            state.files.insert(key, tr);
        }
    }
    mem.requested = want.clone();
    mem.stock.retain(|k, _| want.contains_key(k));
    if !want.is_empty() {
        state.games.insert(dir_s, mem);
    }
    save_state(sp, &state);
    notes
}

/// Points `[Libraries] NvngxDlssPath` back at `auto` when it still points into a HelixSR folder (Helix DLSS was
/// switched off). Any other value, and every other key, stays. Returns whether the file changed.
pub fn reset_helix_dlss_path(ini: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(ini) else { return false };
    let hooked = get(&text, "Libraries", "NvngxDlssPath").is_some_and(|v| v.to_ascii_lowercase().contains("helixsr"));
    hooked && write_keep_mode(ini, &set(&text, "Libraries", "NvngxDlssPath", "auto")).is_ok()
}

// ---- overrides for the launch wrapper ----
//
// GOverlay's bgmod deploys a fresh `OptiScaler.ini` into the game folder when the game starts, which
// throws away whatever `apply` wrote beforehand (and any change made in OptiScaler's own menu). So Morpheus
// also writes the resolved key edits to `~/.local/share/morpheus/opti-overrides/<appid>.tsv`; the
// `morpheus-gov` wrapper re-applies them right after bgmod has deployed, before the game reads the ini.
//
// Format, one record per line, tab separated:  `file<TAB>path`  (known ini locations)
//                                              `set<TAB>Section<TAB>Key<TAB>Value`
//                                              `hlx<TAB>path`  (HLX FSR 4 DLL to copy over the game's FidelityFX upscaler DLL)
//                                              `helixdlss<TAB>path`  (helixsr.dll to copy to HelixSR/ and hook in as the DLSS library)
//                                              `dittosr<TAB>path`  (DittoSR's DLL to copy to custom/DittoSR/ffx/)

pub fn overrides_path(appid: u32) -> Option<PathBuf> {
    Some(dirs::data_dir()?.join(format!("morpheus/opti-overrides/{appid}.tsv")))
}

/// Writes (or, with nothing to override, deletes) the wrapper's override file for a Steam game.
/// `seed` is the ini text bgmod will deploy, used to pick the key spelling when the game folder has no ini yet.
/// `hlx` is the HLX FSR 4 DLL the wrapper copies over the game's FidelityFX upscaler DLL, `helix_dlss` the
/// `helixsr.dll` it copies next to the ini and hooks in as OptiScaler's DLSS library (see `hlx.rs`), `dittosr`
/// the DittoSR DLL it copies into the game's `custom/DittoSR/ffx/` folder (see `dittosr.rs`).
pub fn write_overrides(o: &OptiIni, install_dir: Option<&Path>, appid: Option<u32>, seed: Option<&str>, files: OverrideFiles) {
    let Some(p) = appid.and_then(overrides_path) else { return };
    let stock = install_dir
        .zip(state_path())
        .and_then(|(d, sp)| load_state(&sp).games.remove(d.to_string_lossy().as_ref()))
        .map(|m| m.stock)
        .unwrap_or_default();
    write_overrides_to(o, install_dir, seed, files, &stock, &p);
}

/// The DLLs the wrapper deploys for an add-on (see `write_overrides`).
#[derive(Clone, Copy, Default)]
pub struct OverrideFiles<'a> {
    pub hlx: Option<&'a Path>,
    pub helix_dlss: Option<&'a Path>,
    pub dittosr: Option<&'a Path>,
    /// `OptiPatcher.asi` to copy into the plugins folder.
    pub optipatcher: Option<&'a Path>,
}

fn write_overrides_to(o: &OptiIni, install_dir: Option<&Path>, seed: Option<&str>, files_to_copy: OverrideFiles, stock: &BTreeMap<String, Option<String>>, out: &Path) {
    let OverrideFiles { hlx, helix_dlss, dittosr, optipatcher } = files_to_copy;
    let drop_patcher = o.optipatcher.as_deref() == Some("false");
    let mut files = Vec::new();
    if let Some(d) = install_dir {
        crate::keys::find_named(d, "OptiScaler.ini", 3, &mut files);
    }
    let text = files.iter().find_map(|f| std::fs::read_to_string(f).ok()).or_else(|| seed.map(String::from)).unwrap_or_default();
    let ed = edits(o, &text);
    if ed.is_empty() && hlx.is_none() && helix_dlss.is_none() && dittosr.is_none() && optipatcher.is_none() && !drop_patcher {
        let _ = std::fs::remove_file(out);
        return;
    }
    let mut body = String::new();
    for f in &files {
        body.push_str(&format!("file\t{}\n", f.display()));
    }
    if let Some(h) = hlx {
        body.push_str(&format!("hlx\t{}\n", h.display()));
    }
    if let Some(h) = helix_dlss {
        body.push_str(&format!("helixdlss\t{}\n", h.display()));
    }
    if let Some(h) = dittosr {
        body.push_str(&format!("dittosr\t{}\n", h.display()));
    }
    if let Some(h) = optipatcher {
        body.push_str(&format!("optipatcher\t{}\n", h.display()));
    } else if drop_patcher {
        body.push_str("nooptipatcher\t-\n");
    }
    for x in &ed {
        // the wrapper writes the key only into an ini that still has the stock value: a fresh deploy gets
        // the Morpheus value, a value changed in OptiScaler's menu is left alone (`*` = stock value unknown)
        // bgmod rewrites the [Log] keys on every launch, so their stock value can't be relied on: always write them.
        let guard = match stock.get(&norm_id(&x.section, x.key)).filter(|_| x.section != "Log") {
            Some(Some(v)) => format!("={v}"),
            Some(None) => "=".to_string(),
            None => "*".to_string(),
        };
        body.push_str(&format!("set\t{}\t{}\t{}\t{}\n", x.section, x.key, x.value, guard));
    }
    if let Some(d) = out.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if std::fs::read_to_string(out).ok().as_deref() != Some(body.as_str()) {
        let _ = std::fs::write(out, body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logging_spoofing_and_optipatcher_keys() {
        let o = OptiIni { log_to_file: Some("true".into()), log_level: Some("1".into()), dxgi_spoof: Some("false".into()), optipatcher: Some("true".into()), ..Default::default() };
        assert_eq!(o.count(), 4);
        let mut t = String::from("[Log]\nLogToFile=auto\n");
        for x in edits(&o, &t.clone()) {
            t = set(&t, &x.section, x.key, &x.value);
        }
        assert_eq!(get(&t, "Log", "LogToFile").as_deref(), Some("true"));
        assert_eq!(get(&t, "Log", "LogLevel").as_deref(), Some("1"));
        assert_eq!(get(&t, "Spoofing", "Dxgi").as_deref(), Some("false"));
        assert_eq!(get(&t, "Plugins", "LoadAsiPlugins").as_deref(), Some("true"));
    }

    const INI: &str = "[Upscalers]\n; Dx12Upscaler: ffx (FSR 3.1/4), xess, dlss\nDx12Upscaler=auto\nDx11Upscaler=auto\nVulkanUpscaler=auto\n\n[FrameGen]\nEnabled=auto\nFGInput=auto\n\n[DLSS]\nEnabled=auto\n\n[Menu]\nShortcutKey=0x2D\n";

    #[test]
    fn same_key_name_in_two_sections_is_not_confused() {
        let t = set(INI, "FrameGen", "Enabled", "true");
        assert_eq!(get(&t, "FrameGen", "Enabled").as_deref(), Some("true"));
        assert_eq!(get(&t, "DLSS", "Enabled").as_deref(), Some("auto"));
    }

    #[test]
    fn set_get_remove_keep_the_rest_and_crlf() {
        let crlf = INI.replace('\n', "\r\n");
        let t = set(&crlf, "Menu", "DisableSplash", "true");
        assert!(t.contains("[Menu]\r\nShortcutKey=0x2D\r\nDisableSplash=true\r\n"));
        assert!(!t.replace("\r\n", "").contains('\n'));
        let t = remove(&t, "Menu", "DisableSplash");
        assert_eq!(t, crlf);
        // a missing section is added at the end
        let t = set(INI, "Sharpness", "Sharpness", "0.5");
        assert!(t.ends_with("[Menu]\nShortcutKey=0x2D\n\n[Sharpness]\nSharpness=0.5\n"));
        // comments are not keys
        let t = set("[A]\n; K=1\n", "A", "K", "2");
        assert_eq!(t, "[A]\n; K=1\nK=2\n");
    }

    #[test]
    fn upscaler_family_uses_the_spelling_of_the_build() {
        let o = OptiIni { upscaler: Some("fsr31".into()), ..Default::default() };
        let new_style: Vec<_> = edits(&o, INI).into_iter().map(|x| (x.key, x.value)).collect();
        assert_eq!(new_style, [("Dx11Upscaler", "ffx_12".to_string()), ("Dx12Upscaler", "ffx".into()), ("VulkanUpscaler", "ffx_12".into())]);
        let old = INI.replace("ffx (", "fsr31 (");
        assert_eq!(edits(&o, &old)[1].value, "fsr31");
        let o = OptiIni { upscaler: Some("fsr21".into()), ..Default::default() };
        assert_eq!(edits(&o, INI)[0].value, "fsr21_12");
    }

    #[test]
    fn numbers_and_ratios() {
        assert_eq!(num(0.5, 1, 3), "0.5");
        assert_eq!(num(1.0, 1, 3), "1.0");
        assert_eq!(num(0.125, 1, 3), "0.125");
        assert_eq!(num(60.0, 0, 3), "60");
        assert_eq!(num(59.94, 0, 3), "59.94");
        let o = OptiIni { ratios: Some([1.5, 1.7, 2.0, 3.0]), sharpness: Some(2.0), ..Default::default() };
        let ed = edits(&o, "[Other]\nQualityRatioBalanced=1.7\n");
        let bal = ed.iter().find(|x| x.key == "QualityRatioBalanced").unwrap();
        assert_eq!(bal.section, "Other"); // stays where the build keeps it
        let q = ed.iter().find(|x| x.key == "QualityRatioQuality").unwrap();
        assert_eq!((q.section.as_str(), q.value.as_str()), ("QualityOverrides", "1.5"));
        assert_eq!(ed.iter().find(|x| x.key == "Sharpness").unwrap().value, "1.0"); // clamped
    }

    #[test]
    fn defaults_give_the_original_values_back() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game/bin");
        std::fs::create_dir_all(&game).unwrap();
        let ini = game.join("OptiScaler.ini");
        std::fs::write(&ini, INI).unwrap();
        let sp = tmp.path().join("state.json");
        let root = tmp.path().join("game");

        let on = OptiIni {
            upscaler: Some("dlss".into()),
            fg_enabled: Some("true".into()),
            sharpness: Some(0.4),
            ..Default::default()
        };
        assert!(apply_with(&on, Some(&root), Some(&sp), None).is_empty());
        let t = std::fs::read_to_string(&ini).unwrap();
        assert_eq!(get(&t, "Upscalers", "Dx12Upscaler").as_deref(), Some("dlss"));
        assert_eq!(get(&t, "FrameGen", "Enabled").as_deref(), Some("true"));
        assert_eq!(get(&t, "DLSS", "Enabled").as_deref(), Some("auto"));
        assert_eq!(get(&t, "Sharpness", "Sharpness").as_deref(), Some("0.4"));

        // a second apply changes nothing and does not lose the remembered originals
        apply_with(&on, Some(&root), Some(&sp), None);
        assert_eq!(std::fs::read_to_string(&ini).unwrap(), t);

        // drop the sharpness override only: that key goes (it was not there), the rest stays
        let on2 = OptiIni { sharpness: None, ..on.clone() };
        apply_with(&on2, Some(&root), Some(&sp), None);
        let t = std::fs::read_to_string(&ini).unwrap();
        assert_eq!(get(&t, "Sharpness", "Sharpness"), None);
        assert_eq!(get(&t, "Sharpness", "OverrideSharpness"), None);
        assert_eq!(get(&t, "Upscalers", "Dx12Upscaler").as_deref(), Some("dlss"));

        // everything back to default: the file is what it was at the start
        apply_with(&OptiIni::default(), Some(&root), Some(&sp), None);
        let t = std::fs::read_to_string(&ini).unwrap();
        assert_eq!(get(&t, "Upscalers", "Dx12Upscaler").as_deref(), Some("auto"));
        assert_eq!(get(&t, "FrameGen", "Enabled").as_deref(), Some("auto"));
        assert_eq!(get(&t, "Menu", "ShortcutKey").as_deref(), Some("0x2D"));
        assert!(load_state(&sp).files.is_empty());
        // and with nothing to do, nothing is read or written
        assert!(apply_with(&OptiIni::default(), Some(&root), Some(&sp), None).is_empty());
    }

    #[test]
    fn no_ini_yet_is_reported_not_created() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("game");
        std::fs::create_dir_all(&root).unwrap();
        let o = OptiIni { disable_splash: Some("true".into()), ..Default::default() };
        let notes = apply_with(&o, Some(&root), Some(&tmp.path().join("s.json")), None);
        assert_eq!(notes.len(), 1);
        assert!(!root.join("OptiScaler.ini").exists());
    }

    #[test]
    fn settings_roundtrip_and_stay_out_of_the_json_when_unused() {
        assert_eq!(serde_json::to_string(&OptiIni::default()).unwrap(), "{}");
        let o = OptiIni { ratios: Some([1.5, 1.7, 2.0, 3.0]), fg_input: Some("fsrfg".into()), ..Default::default() };
        let back: OptiIni = serde_json::from_str(&serde_json::to_string(&o).unwrap()).unwrap();
        assert_eq!(back, o);
        assert_eq!(o.count(), 2);
        let p = OptiIni { proxy_dll: Some("winmm.dll".into()), ..Default::default() };
        assert_eq!(p.count(), 1);
        assert!(edits(&p, INI).is_empty()); // not an ini key
    }

    #[test]
    fn overrides_file_for_the_wrapper() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game/bin");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("OptiScaler.ini"), INI).unwrap();
        let out = tmp.path().join("ov/1.tsv");
        let o = OptiIni { upscaler: Some("fsr31".into()), fg_enabled: Some("true".into()), proxy_dll: Some("winmm.dll".into()), ..Default::default() };
        write_overrides_to(&o, Some(&tmp.path().join("game")), None, OverrideFiles::default(), &Default::default(), &out);
        let t = std::fs::read_to_string(&out).unwrap();
        assert!(t.contains(&format!("file\t{}\n", game.join("OptiScaler.ini").display())));
        assert!(t.contains("set\tUpscalers\tDx12Upscaler\tffx\t*\n"));
        assert!(t.contains("set\tFrameGen\tEnabled\ttrue\t*\n"));
        assert!(!t.contains("winmm")); // the proxy DLL is not an ini key
        // nothing to override -> file removed; no ini in the folder -> the seed decides the spelling
        write_overrides_to(&OptiIni::default(), Some(&tmp.path().join("game")), None, OverrideFiles::default(), &Default::default(), &out);
        assert!(!out.exists());
        let bare = tmp.path().join("empty");
        std::fs::create_dir_all(&bare).unwrap();
        write_overrides_to(&o, Some(&bare), Some(INI.replace("ffx (", "fsr31 (").as_str()), OverrideFiles::default(), &Default::default(), &out);
        assert!(std::fs::read_to_string(&out).unwrap().contains("set\tUpscalers\tDx12Upscaler\tfsr31\t*\n"));
    }

    #[test]
    fn helixsr_tick_picks_the_add_on_or_dlss() {
        let ini = "[Upscalers]\nDx12Upscaler=auto\n";
        let picked = |o: &OptiIni| edits(o, ini).iter().find(|x| x.key == "Dx12Upscaler").unwrap().value.clone();
        for (mode, ditto_swap) in [("standard", false), ("dittosr", true)] {
            let mut o = OptiIni { hlx_fsr4: Some(mode.into()), upscaler: Some("dlss".into()), ditto_swap, ..Default::default() };
            assert_eq!(picked(&o), "fsr31");
            o.helix_int8 = Some("false".into());
            assert_eq!(picked(&o), "dlss");
        }
    }

    #[test]
    fn helixsr_speed_boost_and_gpu_mode_are_written() {
        let o = OptiIni { hlx_boost: Some("on".into()), hlx_wave: Some("64".into()), ..Default::default() };
        let mut t = String::from("[HelixSR]\nInt8=auto\n");
        for x in edits(&o, &t) {
            t = set(&t, &x.section, x.key, &x.value);
        }
        assert_eq!(get(&t, "HelixSR", "Int8").as_deref(), Some("on"));
        assert_eq!(get(&t, "HelixSR", "WaveSize").as_deref(), Some("64"));
        assert_eq!(o.count(), 2);
    }

    #[test]
    fn hlx_fsr4_routes_through_fsr4_int8() {
        let o = OptiIni { hlx_fsr4: Some("full".into()), upscaler: Some("dlss".into()), ..Default::default() };
        let ed = edits(&o, INI);
        let val = |k: &str| ed.iter().find(|x| x.key == k).map(|x| x.value.clone());
        // HLX wins over a generic upscaler choice, and uses the build's own spelling
        assert_eq!(val("Dx12Upscaler").as_deref(), Some("ffx"));
        assert_eq!(val("Dx11Upscaler").as_deref(), Some("ffx_12"));
        assert_eq!(ed.iter().filter(|x| x.key == "Dx12Upscaler").count(), 1);
        assert_eq!(val("Fsr4ForceEnableInt8").as_deref(), Some("true")); // key missing: boolean
        let old = INI.replace("ffx (", "fsr31 (");
        assert_eq!(edits(&o, &old).iter().find(|x| x.key == "Dx12Upscaler").unwrap().value, "fsr31");
        // numeric key (OptiScaler 0.9.5+) -> 1; Fsr4ForceModel is only touched when the build has it
        let num = format!("{INI}\n[FSR]\n; 0 = Disabled, 1 = Force INT8\nFsr4ForceEnableInt8=0\nFsr4ForceModel=2\n");
        let ed = edits(&o, &num);
        assert_eq!(ed.iter().find(|x| x.key == "Fsr4ForceEnableInt8").unwrap().value, "1");
        assert_eq!(ed.iter().find(|x| x.key == "Fsr4ForceModel").unwrap().value, "auto");
        assert!(edits(&OptiIni { hlx_fsr4: Some(" ".into()), ..Default::default() }, INI).is_empty());
        assert_eq!(o.count(), 2);
    }

    #[test]
    fn v10_fsr4_keys_and_vulkan_vsync_keys() {
        let v10 = format!("{INI}\n[FSR]\nFsr4GpuSupport=auto\nFsr4Model=auto\n\n[V-Sync]\nVulkanPresentMode=auto\nVsyncThroughVulkan=auto\n\n[Log]\nCreateDumps=auto\n");
        let o = OptiIni { hlx_fsr4: Some("full".into()), ..Default::default() };
        let ed = edits(&o, &v10);
        assert_eq!(ed.iter().find(|x| x.key == "Fsr4GpuSupport").unwrap().value, "2");
        assert!(!ed.iter().any(|x| x.key == "Fsr4ForceEnableInt8" || x.key == "Fsr4ForceModel"));
        let o = OptiIni {
            vk_present_mode: Some("0".into()),
            vsync_via_vk: Some("true".into()),
            log_dumps: Some("true".into()),
            disable_splash: Some("true".into()),
            ..Default::default()
        };
        assert_eq!(o.count(), 4);
        let mut t = v10.clone();
        for x in edits(&o, &v10) {
            t = set(&t, &x.section, x.key, &x.value);
        }
        assert_eq!(get(&t, "V-Sync", "VulkanPresentMode").as_deref(), Some("0"));
        assert_eq!(get(&t, "V-Sync", "VsyncThroughVulkan").as_deref(), Some("true"));
        assert_eq!(get(&t, "Log", "CreateDumps").as_deref(), Some("true"));
        assert_eq!(get(&t, "Menu", "DisableSplash").as_deref(), Some("true"));
    }

    #[test]
    fn dittosr_selects_the_custom_upscaler_on_every_api() {
        let o = OptiIni { hlx_fsr4: Some("dittosr".into()), upscaler: Some("fsr4".into()), sharpness: Some(0.6), ..Default::default() };
        let ed = edits(&o, INI);
        let val = |k: &str| ed.iter().find(|x| x.key == k).map(|x| x.value.clone());
        // DittoSR wins over a generic upscaler choice, like the other add-ons do
        assert_eq!(val("Dx12Upscaler").as_deref(), Some("DittoSR"));
        assert_eq!(val("Dx11Upscaler").as_deref(), Some("DittoSR"));
        assert_eq!(val("VulkanUpscaler").as_deref(), Some("DittoSR"));
        assert_eq!(ed.iter().filter(|x| x.key == "Dx12Upscaler").count(), 1);
        // no HLX / Helix keys, and OptiScaler's own sharpness still goes through (it drives DittoSR)
        assert!(val("Fsr4ForceEnableInt8").is_none());
        assert!(!ed.iter().any(|x| x.section == "DLSS"));
        assert_eq!(val("OverrideSharpness").as_deref(), Some("true"));
        // the other add-on helpers do not claim it
        assert!(crate::hlx::fsr_mode(&o.hlx_fsr4).is_none());
        assert!(!crate::hlx::wants_dlss(&o.hlx_fsr4));
        assert!(crate::dittosr::wants(&o.hlx_fsr4));
    }

    #[test]
    fn dittosr_off_gives_the_ini_back() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        let ini = game.join("OptiScaler.ini");
        std::fs::write(&ini, INI).unwrap();
        let sp = tmp.path().join("state.json");
        apply_with(&OptiIni { hlx_fsr4: Some("dittosr".into()), ..Default::default() }, Some(&game), Some(&sp), None);
        let on = std::fs::read_to_string(&ini).unwrap();
        assert_eq!(get(&on, "Upscalers", "Dx12Upscaler").as_deref(), Some("DittoSR"));
        apply_with(&OptiIni::default(), Some(&game), Some(&sp), None);
        let off = std::fs::read_to_string(&ini).unwrap();
        for k in ["Dx11Upscaler", "Dx12Upscaler", "VulkanUpscaler"] {
            assert_eq!(get(&off, "Upscalers", k).as_deref(), Some("auto"), "{k}");
        }
    }

    #[test]
    fn dittosr_on_helixsr_selects_fsr_not_the_custom_upscaler() {
        let o = OptiIni { hlx_fsr4: Some("dittosr".into()), ditto_swap: true, upscaler: Some("dlss".into()), ..Default::default() };
        let out = std::path::PathBuf::from(tempfile::tempdir().unwrap().keep()).join("o.tsv");
        write_overrides_to(&o, None, Some(INI), OverrideFiles { hlx: Some(Path::new("/x/amd_fidelityfx_dx12.dll")), ..Default::default() }, &Default::default(), &out);
        let t = std::fs::read_to_string(&out).unwrap();
        assert!(t.contains("hlx\t/x/amd_fidelityfx_dx12.dll\n"), "{t}");
        assert!(t.contains("set\tUpscalers\tDx12Upscaler\t"), "{t}");
        assert!(!t.contains("DittoSR") && !t.contains("Int8"), "{t}");
    }

    #[test]
    fn overrides_file_carries_the_dittosr_dll() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("ov/1.tsv");
        let o = OptiIni { hlx_fsr4: Some("dittosr".into()), ..Default::default() };
        write_overrides_to(&o, None, Some(INI), OverrideFiles { dittosr: Some(Path::new("/x/build/amd_fidelityfx_dx12.dll")), ..Default::default() }, &Default::default(), &out);
        let t = std::fs::read_to_string(&out).unwrap();
        assert!(t.contains("dittosr\t/x/build/amd_fidelityfx_dx12.dll\n"));
        assert!(t.contains("set\tUpscalers\tDx12Upscaler\tDittoSR\t*\n"));
        assert!(!t.contains("hlx\t"));
    }

    #[test]
    fn helix_dlss_keeps_dlss_selected_and_hooks_the_library() {
        let o = OptiIni { hlx_fsr4: Some("dlss".into()), upscaler: Some("fsr4".into()), ..Default::default() };
        let ed = edits(&o, INI);
        let val = |k: &str| ed.iter().find(|x| x.key == k).map(|x| x.value.clone());
        // Helix DLSS wins over a generic upscaler choice, like HLX FSR 4 does
        assert_eq!(val("Dx12Upscaler").as_deref(), Some("dlss"));
        assert_eq!(val("Dx11Upscaler").as_deref(), Some("dlss"));
        assert_eq!(val("VulkanUpscaler").as_deref(), Some("dlss"));
        assert_eq!(ed.iter().filter(|x| x.key == "Dx12Upscaler").count(), 1);
        assert!(ed.iter().any(|x| x.section == "DLSS" && x.key == "Enabled" && x.value == "true"));
        // none of the FSR 4 INT8 keys
        assert!(val("Fsr4ForceEnableInt8").is_none());
    }

    #[test]
    fn helix_dlss_off_gives_the_ini_back() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        let ini = game.join("OptiScaler.ini");
        std::fs::write(&ini, INI).unwrap();
        let sp = tmp.path().join("s.json");
        apply_with(&OptiIni { hlx_fsr4: Some("dlss".into()), ..Default::default() }, Some(&game), Some(&sp), None);
        let t = std::fs::read_to_string(&ini).unwrap();
        assert_eq!(get(&t, "Upscalers", "Dx12Upscaler").as_deref(), Some("dlss"));
        assert_eq!(get(&t, "DLSS", "Enabled").as_deref(), Some("true"));
        apply_with(&OptiIni::default(), Some(&game), Some(&sp), None);
        let t = std::fs::read_to_string(&ini).unwrap();
        assert_eq!(get(&t, "Upscalers", "Dx12Upscaler").as_deref(), Some("auto"));
        assert_eq!(get(&t, "DLSS", "Enabled").as_deref(), Some("auto"));
    }

    #[test]
    fn channel_choice_maps_to_goverlays_number() {
        assert_eq!(channel_number(&Some("nightly".into())), Some(1));
        assert_eq!(channel_number(&Some(" Stable ".into())), Some(0));
        assert_eq!(channel_number(&Some("".into())), None);
        assert_eq!(channel_number(&None), None);
        assert_eq!(OptiIni { opti_channel: Some("nightly".into()), ..Default::default() }.count(), 1);
    }

    #[test]
    fn overrides_file_carries_the_helix_dlss_dll() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("ov/1.tsv");
        let o = OptiIni { hlx_fsr4: Some("dlss".into()), ..Default::default() };
        write_overrides_to(&o, None, Some(INI), OverrideFiles { helix_dlss: Some(Path::new("/x/HelixSR/helixsr.dll")), ..Default::default() }, &Default::default(), &out);
        let t = std::fs::read_to_string(&out).unwrap();
        assert!(t.contains("helixdlss\t/x/HelixSR/helixsr.dll\n"));
        assert!(!t.contains("hlx\t"));
        assert!(t.contains("set\tUpscalers\tDx12Upscaler\tdlss\t*\n"));
    }

    #[test]
    fn helix_dlss_path_is_only_reset_when_it_points_at_helixsr() {
        let tmp = tempfile::tempdir().unwrap();
        let ini = tmp.path().join("OptiScaler.ini");
        std::fs::write(&ini, "[Libraries]\nNvngxDlssPath=Z:\\g\\HelixSR\\helixsr.dll\n").unwrap();
        assert!(reset_helix_dlss_path(&ini));
        assert_eq!(get(&std::fs::read_to_string(&ini).unwrap(), "Libraries", "NvngxDlssPath").as_deref(), Some("auto"));
        std::fs::write(&ini, "[Libraries]\nNvngxDlssPath=Z:\\mine\\nvngx_dlss.dll\n").unwrap();
        assert!(!reset_helix_dlss_path(&ini));
        assert!(std::fs::read_to_string(&ini).unwrap().contains("mine"));
    }

    #[test]
    fn hlx_off_gives_the_ini_back() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        let ini = game.join("OptiScaler.ini");
        std::fs::write(&ini, format!("{INI}\n[FSR]\nFsr4ForceEnableInt8=0\n")).unwrap();
        let sp = tmp.path().join("s.json");
        let on = OptiIni { hlx_fsr4: Some("standard".into()), ..Default::default() };
        apply_with(&on, Some(&game), Some(&sp), None);
        let t = std::fs::read_to_string(&ini).unwrap();
        assert_eq!(get(&t, "FSR", "Fsr4ForceEnableInt8").as_deref(), Some("1"));
        assert_eq!(get(&t, "Upscalers", "Dx12Upscaler").as_deref(), Some("ffx"));
        apply_with(&OptiIni::default(), Some(&game), Some(&sp), None);
        let t = std::fs::read_to_string(&ini).unwrap();
        assert_eq!(get(&t, "FSR", "Fsr4ForceEnableInt8").as_deref(), Some("0"));
        assert_eq!(get(&t, "Upscalers", "Dx12Upscaler").as_deref(), Some("auto"));
    }

    #[test]
    fn overrides_file_carries_the_hlx_dll() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("ov/1.tsv");
        let o = OptiIni { hlx_fsr4: Some("full".into()), ..Default::default() };
        write_overrides_to(&o, None, Some(INI), OverrideFiles { hlx: Some(Path::new("/x/HLX FSR 4 Full/ffx/amd_fidelityfx_upscaler_dx12.dll")), ..Default::default() }, &Default::default(), &out);
        let t = std::fs::read_to_string(&out).unwrap();
        assert!(t.contains("hlx\t/x/HLX FSR 4 Full/ffx/amd_fidelityfx_upscaler_dx12.dll\n"));
        assert!(t.contains("set\tUpscalers\tDx12Upscaler\tffx\t*\n"));
    }

    #[test]
    fn menu_changes_survive_and_only_morpheus_changes_are_written() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        let ini = game.join("OptiScaler.ini");
        std::fs::write(&ini, INI).unwrap();
        let sp = tmp.path().join("state.json");

        let o = OptiIni { upscaler: Some("dlss".into()), fg_enabled: Some("true".into()), ..Default::default() };
        apply_with(&o, Some(&game), Some(&sp), None);
        // the player changes two things in OptiScaler's menu (one of them a key Morpheus manages) and adds an unrelated one
        let mut t = std::fs::read_to_string(&ini).unwrap();
        t = set(&t, "FrameGen", "Enabled", "false");
        t = set(&t, "Menu", "ShortcutKey", "0x2E");
        std::fs::write(&ini, &t).unwrap();

        // applying again (a launch, an unrelated change in Morpheus) leaves all of it alone
        apply_with(&o, Some(&game), Some(&sp), None);
        assert_eq!(std::fs::read_to_string(&ini).unwrap(), t);

        // changing ONE option in Morpheus writes that key only
        let o2 = OptiIni { upscaler: Some("xess".into()), ..o.clone() };
        apply_with(&o2, Some(&game), Some(&sp), None);
        let t2 = std::fs::read_to_string(&ini).unwrap();
        assert_eq!(get(&t2, "Upscalers", "Dx12Upscaler").as_deref(), Some("xess"));
        assert_eq!(get(&t2, "FrameGen", "Enabled").as_deref(), Some("false")); // menu value kept
        assert_eq!(get(&t2, "Menu", "ShortcutKey").as_deref(), Some("0x2E"));

        // dropping an option in Morpheus does not undo a value the menu changed since
        apply_with(&OptiIni { upscaler: Some("xess".into()), ..Default::default() }, Some(&game), Some(&sp), None);
        assert_eq!(get(&std::fs::read_to_string(&ini).unwrap(), "FrameGen", "Enabled").as_deref(), Some("false"));
    }

    #[test]
    fn an_upscaler_saved_in_the_menu_stays_until_changed_in_morpheus() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        let ini = game.join("OptiScaler.ini");
        std::fs::write(&ini, INI).unwrap();
        let sp = tmp.path().join("s.json");
        let o = OptiIni { upscaler: Some("fsr21".into()), vk_spoof: Some("false".into()), ..Default::default() };
        apply_with(&o, Some(&game), Some(&sp), None);
        let mut t = std::fs::read_to_string(&ini).unwrap();
        t = set(&t, "Upscalers", "VulkanUpscaler", "xess");
        t = set(&t, "Spoofing", "Vulkan", "true");
        std::fs::write(&ini, &t).unwrap();
        apply_with(&o, Some(&game), Some(&sp), None);
        assert_eq!(std::fs::read_to_string(&ini).unwrap(), t);

        // a change made in Morpheus wins over the menu
        let o2 = OptiIni { upscaler: Some("dlss".into()), ..o };
        apply_with(&o2, Some(&game), Some(&sp), None);
        let t = std::fs::read_to_string(&ini).unwrap();
        assert_eq!(get(&t, "Upscalers", "VulkanUpscaler").as_deref(), Some("dlss"));
        assert_eq!(get(&t, "Spoofing", "Vulkan").as_deref(), Some("true"));
    }

    #[test]
    fn wrapper_only_writes_keys_that_still_have_the_stock_value() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("ov/1.tsv");
        let o = OptiIni { fg_enabled: Some("true".into()), sharpness: Some(0.5), ..Default::default() };
        let mut stock = BTreeMap::new();
        stock.insert(id("FrameGen", "Enabled"), Some("auto".to_string()));
        stock.insert(id("Sharpness", "Sharpness"), None);
        write_overrides_to(&o, None, Some(INI), OverrideFiles::default(), &stock, &out);
        let t = std::fs::read_to_string(&out).unwrap();
        assert!(t.contains("set\tFrameGen\tEnabled\ttrue\t=auto\n"));
        assert!(t.contains("set\tSharpness\tSharpness\t0.5\t=\n"));
        assert!(t.contains("set\tSharpness\tOverrideSharpness\ttrue\t*\n")); // stock value not known
    }

    #[test]
    fn none_addon_is_off() {
        let o = Some("none".to_string());
        assert!(crate::hlx::fsr_mode(&o).is_none());
        assert!(!crate::hlx::wants_dlss(&o));
        assert!(!crate::dittosr::wants(&o));
    }
}
