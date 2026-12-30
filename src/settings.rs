//! Global app settings + per-game toggles (FPS, ReShade/vkBasalt, upscaler, tweaks).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::options::{self, Resolved};

/// Built-in FPS presets used when the user hasn't customized the list yet.
pub const DEFAULT_FPS_PRESETS: &[f64] = &[
    0.0, 30.0, 40.0, 45.0, 48.0, 60.0, 72.0, 90.0, 120.0, 144.0, 165.0, 240.0,
];

/// GOverlay-style upscaler stack (OptiScaler / HelixSR / DLSS-NR / …).
/// Applied through a GOverlay game profile (see `goverlay.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Upscaler {
    #[default]
    #[serde(alias = "fsr")] // the removed Proton FSR choice reads as Off
    Off,
    /// OptiScaler (GOverlay / bgmod)
    Optiscaler,
    /// DLSS Enabler path through GOverlay
    DlssEnabler,
    /// HelixSR
    HelixSr,
    /// DLSS Neural Rendering (AMD)
    DlssNr,
}

impl Upscaler {
    pub fn label(self) -> &'static str {
        match self {
            Upscaler::Off => "Off",
            Upscaler::Optiscaler => "OptiScaler",
            Upscaler::DlssEnabler => "DLSS Enabler",
            Upscaler::HelixSr => "HelixSR",
            Upscaler::DlssNr => "DLSS-NR",
        }
    }

    /// Value of `MORPHEUS_UPSCALER` read by the `morpheus-gov` wrapper.
    pub fn wrapper_word(self) -> &'static str {
        match self {
            Upscaler::Optiscaler => "optiscaler",
            Upscaler::DlssEnabler => "dlssenabler",
            Upscaler::HelixSr => "helixsr",
            Upscaler::DlssNr => "dlssnr",
            Upscaler::Off => "off",
        }
    }

    pub fn needs_bgmod(self) -> bool {
        matches!(
            self,
            Upscaler::Optiscaler | Upscaler::DlssEnabler | Upscaler::HelixSr | Upscaler::DlssNr
        )
    }

    pub const ALL: [Upscaler; 5] = [
        Upscaler::Off,
        Upscaler::Optiscaler,
        Upscaler::DlssEnabler,
        Upscaler::HelixSr,
        Upscaler::DlssNr,
    ];
}

/// Look of the Morpheus window: Darker Helium OLED (true black, neutral gray, light accent).
/// Older settings files may still say `steam_helium`; that now reads as the OLED look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiTheme {
    #[default]
    #[serde(other)]
    Oled,
}

/// Unit the FPS caps are typed and shown in. Caps are always stored as FPS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LimitUnit {
    #[default]
    Fps,
    FrameTime,
}

/// Per-monitor "Global FPS limits" options (ported from FPS Limiter 3000).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorLimit {
    /// Display type chosen by hand; `None` follows what the display server reports.
    #[serde(default)]
    pub fixed_refresh: Option<bool>,
    /// Build the preset buttons from the refresh rate (Hz, Hz/2, Hz/3 … down to 28 FPS).
    #[serde(default)]
    pub match_presets: bool,
    /// Use every refresh mode of the monitor, not just the current one.
    #[serde(default = "default_true")]
    pub all_modes: bool,
    /// Put each matched preset 0.01 FPS below the exact step.
    #[serde(default)]
    pub low_lag: bool,
    /// Refresh rate typed by hand when it can't be detected or is slightly off (0 = detected).
    #[serde(default)]
    pub hz_override: f64,
    /// VRR displays: add the VRR-safe cap (Refresh - Refresh^2/3600) as a preset button.
    #[serde(default = "default_true")]
    pub vrr_cap_preset: bool,
}

impl Default for MonitorLimit {
    fn default() -> Self {
        Self { fixed_refresh: None, match_presets: false, all_modes: true, low_lag: false, hz_override: 0.0, vrr_cap_preset: true }
    }
}

/// GOverlay-style Tweaks tab (EnvVars). Each flag maps to the env var / wrapper shown there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Tweaks {
    // ---- General ----
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub steam_deck: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wayland: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub obs_vkcapture: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hdr: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub proton_log: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discord_bridge: bool,
    // ---- Graphics ----
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub emulate_rt: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub enable_nvapi: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_fast_clears: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dlss_upgrade: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_nvidia_gpu: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub use_wined3d: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fsr4_upgrade: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub xess_upgrade: bool,
    // ---- Performance ----
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gamemode: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wow64: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub staging_shared_memory: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub heap_delay_free: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub large_address_aware: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_ntsync: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_shader_cache: bool,
    // ---- Latency ----
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub low_latency_layer: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub low_latency_reflex: bool,
    /// The other GOverlay tweaks (see `TWEAK_DEFS`), by id.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub extra: std::collections::BTreeSet<String>,
    // ---- Audio ----
    /// `PULSE_LATENCY_MSEC`: a bigger audio buffer for Wine/Proton, against popping and drifting sound
    /// (0 = leave it alone).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub audio_latency_ms: u32,
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

/// Buffer sizes offered for `Tweaks::audio_latency_ms` (milliseconds, 0 = default).
pub const AUDIO_LATENCY_CHOICES: [u32; 5] = [0, 30, 60, 90, 120];

/// One row of GOverlay's Tweaks tab: its category, the variable(s) shown, GOverlay's own description and
/// what it sets. `env` empty means Morpheus handles it another way (GameMode is a wrapper word).
pub struct TweakDef {
    pub id: &'static str,
    pub cat: &'static str,
    pub var: &'static str,
    pub desc: &'static str,
    pub env: &'static [(&'static str, &'static str)],
}

const fn td(id: &'static str, cat: &'static str, var: &'static str, desc: &'static str, env: &'static [(&'static str, &'static str)]) -> TweakDef {
    TweakDef { id, cat, var, desc, env }
}

/// GOverlay's Tweaks tab (tweaks_md3.pas, TWEAK_ROWS), in its order and with its descriptions.
pub const TWEAK_DEFS: &[TweakDef] = &[
    td("steam_deck", "General", "SteamDeck=1", "Simulate Steam Deck hardware", &[("SteamDeck", "1")]),
    td("hdr", "General", "PROTON_ENABLE_HDR=1", "Enable HDR", &[("PROTON_ENABLE_HDR", "1"), ("ENABLE_HDR_WSI", "1"), ("DXVK_HDR", "1")]),
    td("wayland", "General", "PROTON_ENABLE_WAYLAND=1", "Enable Wayland", &[("PROTON_ENABLE_WAYLAND", "1")]),
    td("proton_log", "General", "PROTON_LOG=1", "Active Proton Logs", &[("PROTON_LOG", "1")]),
    td("obs_vkcapture", "General", "OBS_VKCAPTURE=1", "Activate Vulkan capture for OBS Studio", &[("OBS_VKCAPTURE", "1")]),
    td("discord_bridge", "General", "PROTON_DISCORD_BRIDGE=1", "[proton-cachyos] Enable Discord's Rich Presence.", &[("PROTON_DISCORD_BRIDGE", "1")]),
    td("emulate_rt", "Graphics", "RADV_EXPERIMENTAL=emulate_rt RADV_PERFTEST=emulate_rt", "Emulates RT on older AMD GPUs", &[("RADV_EXPERIMENTAL", "emulate_rt"), ("RADV_PERFTEST", "emulate_rt")]),
    td("float16_gfx8", "Graphics", "radv_enable_float16_gfx8=true", "[MESA] 16-bit float support on Polaris / GFX8, needed by some RT games", &[("radv_enable_float16_gfx8", "true")]),
    td("hide_nvidia_gpu", "Graphics", "PROTON_HIDE_NVIDIA_GPU=1", "Hide Nvidia GPU", &[("PROTON_HIDE_NVIDIA_GPU", "1")]),
    td("enable_nvapi", "Graphics", "PROTON_ENABLE_NVAPI=1", "Force enable NVAPI", &[("PROTON_ENABLE_NVAPI", "1")]),
    td("use_wined3d", "Graphics", "PROTON_USE_WINED3D=1", "Use old WINED3D", &[("PROTON_USE_WINED3D", "1")]),
    td("no_fast_clears", "Graphics", "RADV_DEBUG=nofastclears", "Disables fast clear optimization (AMD)", &[("RADV_DEBUG", "nofastclears")]),
    td("fsr4_upgrade", "Graphics", "PROTON_FSR4_UPGRADE=1", "Automatically upgrade FSR to the latest version", &[("PROTON_FSR4_UPGRADE", "1")]),
    td("dlss_upgrade", "Graphics", "PROTON_DLSS_UPGRADE=1", "Automatically upgrade DLSS to the latest version", &[("PROTON_DLSS_UPGRADE", "1")]),
    td("xess_upgrade", "Graphics", "PROTON_XESS_UPGRADE=1", "Automatically upgrade XeSS to the latest version", &[("PROTON_XESS_UPGRADE", "1")]),
    td("gamemode", "Performance", "gamemoderun", "Use Feral Gamemode set of optimisations", &[]),
    td("wow64", "Performance", "PROTON_USE_WOW64=1", "Windows 64-bit compatibility", &[("PROTON_USE_WOW64", "1")]),
    td("large_address_aware", "Performance", "PROTON_FORCE_LARGE_ADDRESS_AWARE=1", "Allows 32-bit games to use more than 2GB RAM", &[("PROTON_FORCE_LARGE_ADDRESS_AWARE", "1")]),
    td("staging_shared_memory", "Performance", "STAGING_SHARED_MEMORY=1", "Memory optimization for AMD GPUs", &[("STAGING_SHARED_MEMORY", "1")]),
    td("no_ntsync", "Performance", "PROTON_NO_NTSYNC=1", "Disable NTSYNC", &[("PROTON_NO_NTSYNC", "1")]),
    td("heap_delay_free", "Performance", "PROTON_HEAP_DELAY_FREE=1", "Delay in heap allocation (Wine)", &[("PROTON_HEAP_DELAY_FREE", "1")]),
    td("local_shader_cache", "Performance", "PROTON_LOCAL_SHADER_CACHE=1", "[proton-cachyos] Enable per-game shader cache", &[("PROTON_LOCAL_SHADER_CACHE", "1")]),
    td("mesa_cache_size", "Performance", "MESA_SHADER_CACHE_MAX_SIZE=10G", "[MESA] Bigger shader cache (10 GB): fewer shader recompiles", &[("MESA_SHADER_CACHE_MAX_SIZE", "10G")]),
    td("mesa_glthread", "Performance", "mesa_glthread=true", "[MESA] Threaded OpenGL: moves the driver work to another core (OpenGL games)", &[("mesa_glthread", "true")]),
    td("low_latency_layer", "Latency reduction", "LOW_LATENCY_LAYER=1", "[proton-cachyos] Expose to enable the layer", &[("LOW_LATENCY_LAYER", "1")]),
    td("low_latency_reflex", "Latency reduction", "LOW_LATENCY_LAYER_REFLEX=1", "[proton-cachyos] Expose Reflex support", &[("LOW_LATENCY_LAYER_REFLEX", "1")]),
    td("low_latency_spoof_nvidia", "Latency reduction", "LOW_LATENCY_LAYER_SPOOF_NVIDIA=1", "[proton-cachyos] Report device as NVIDIA GPU", &[("LOW_LATENCY_LAYER_SPOOF_NVIDIA", "1")]),
    td("low_latency_hide_amd", "Latency reduction", "DXVK_CONFIG=dxgi.hideAmdGpu", "[proton-cachyos] Also hide AMD GPU", &[("DXVK_CONFIG", "dxgi.customDeviceDescription=10de:2204,dxgi.hideAmdGpu=True")]),
    td("mesa_antilag", "Latency reduction", "ENABLE_LAYER_MESA_ANTI_LAG=1", "[MESA] Enable AMD Anti-Lag 2", &[("ENABLE_LAYER_MESA_ANTI_LAG", "1")]),
    td("vkd3d_lowlatency", "Latency reduction", "PROTON_VKD3D_LOWLATENCY / PROTON_DXVK_LOWLATENCY", "[proton-cachyos] Low latency frame pacing (DX8 to DX12)", &[("PROTON_VKD3D_LOWLATENCY", "1"), ("PROTON_DXVK_LOWLATENCY", "1")]),
    td("use_sdl", "Controllers", "PROTON_USE_SDL=1", "Use SDL instead of Steam Input", &[("PROTON_USE_SDL", "1")]),
    td("sony_names", "Controllers", "PROTON_SONY_WINDOWS_DEVICE_NAMES=1", "[GE] Use Windows names for Sony controllers", &[("PROTON_SONY_WINDOWS_DEVICE_NAMES", "1")]),
    td("xbox_prompts", "Controllers", "PROTON_STEAM_INPUT_XBOX_PROMPTS=1", "[GE] Force Xbox prompts on Steam Deck/Controller", &[("PROTON_STEAM_INPUT_XBOX_PROMPTS", "1")]),
    td("sony_no_auto_xinput", "Controllers", "PROTON_SONY_AUTO_XINPUT=0", "[GE] Disable Sony XInput auto-fallback", &[("PROTON_SONY_AUTO_XINPUT", "0")]),
    td("sony_hidraw", "Controllers", "PROTON_SONY_HIDRAW_XINPUT=1", "[GE] Force Sony hidraw XInput mode", &[("PROTON_SONY_HIDRAW_XINPUT", "1")]),
    td("dualsense_nonev", "Controllers", "PROTON_DUALSENSE_HAPTICS_PREFER_NON_EVENT=1", "[GE] Prefer non-event device for DualSense", &[("PROTON_DUALSENSE_HAPTICS_PREFER_NON_EVENT", "1")]),
    td("zink", "Experimental", "MESA_LOADER_DRIVER_OVERRIDE=zink", "[MESA] Uses OpenGL over Vulkan translation (ZINK)", &[("MESA_LOADER_DRIVER_OVERRIDE", "zink")]),
    td("descriptor_heap", "Experimental", "VKD3D_CONFIG=descriptor_heap", "Alternative descriptor heap", &[("VKD3D_CONFIG", "descriptor_heap")]),
    td("dlss_rr", "Experimental", "NGX_DLSS_RR_OVERRIDE=on", "[nvidia] Activates Ray Reconstruction", &[("NGX_DLSS_RR_OVERRIDE", "on")]),
    td("rtas_mult", "Experimental", "VKD3D_RTAS_SIZE_MULT=8", "Multiplier for Ray Tracing Acceleration Structures size", &[("VKD3D_RTAS_SIZE_MULT", "8")]),
    td("zluda", "Experimental", "PROTON_ZLUDA=1", "[proton-cachyos] Enable 32-bit PhysX on AMD via ZLUDA", &[("PROTON_ZLUDA", "1")]),
];

/// Tweaks the Tweaks panel does not list among the others: they have a place of their own (the older-CPU box).
pub const CPU_BOX_TWEAKS: &[&str] = &["mesa_cache_size"];

/// Games that refuse to start without ray tracing.
pub fn needs_rt(name: &str) -> bool {
    let n: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
    ["gearsofwareday", "doomthedarkages", "indianajonesandthegreatcircle"].iter().any(|t| n.contains(t))
}

/// A ready-made set of tweaks, offered for one kind of hardware (see `crate::gpu`).
pub struct TweakPreset {
    pub name: &'static str,
    pub desc: &'static str,
    /// `TWEAK_DEFS` ids switched on by the preset.
    pub ids: &'static [&'static str],
    /// `Tweaks::audio_latency_ms` the preset sets (0 = leave the audio buffer alone).
    pub audio_ms: u32,
}

/// Presets for AMD Polaris cards (RX 460 - RX 590), shown in the Tweaks panel only when one is installed.
/// Polaris has no ray tracing hardware (only "RT performance" turns on emulation), no FSR 4 and no Anti-Lag 2.
/// The presets use what helps a GCN 4 card on RADV, and take some load off the CPU (which is the usual limit with it).
pub const POLARIS_PRESETS: &[TweakPreset] = &[
    TweakPreset {
        name: "Best performance",
        desc: "GameMode (CPU governor), per-game shader cache (fewer shader stutters on later runs), AMD memory optimisation and threaded OpenGL.",
        ids: &["gamemode", "local_shader_cache", "staging_shared_memory", "mesa_glthread"],
        audio_ms: 0,
    },
    TweakPreset {
        name: "Best performance, busy CPU",
        desc: "The same, plus a 60 ms audio buffer so the sound thread wakes up less often. For older / slower CPUs that are already the limit (Xeon E5, Ryzen 1000, ...).",
        ids: &["gamemode", "local_shader_cache", "staging_shared_memory", "mesa_glthread"],
        audio_ms: 60,
    },
    TweakPreset {
        name: "RT performance",
        desc: "Best performance plus software ray tracing and FP16, for games that require RT (Gears of War: E-Day, DOOM: The Dark Ages, Indiana Jones). Emulated RT is very slow.",
        ids: &["gamemode", "local_shader_cache", "staging_shared_memory", "mesa_glthread", "emulate_rt", "float16_gfx8"],
        audio_ms: 0,
    },
    TweakPreset {
        name: "Safe",
        desc: "Only GameMode and the per-game shader cache: the fewest changes, nothing that can upset a game.",
        ids: &["gamemode", "local_shader_cache"],
        audio_ms: 0,
    },
];

impl Tweaks {
    pub fn is_empty(&self) -> bool {
        self == &Tweaks::default()
    }

    fn flag(&mut self, id: &str) -> Option<&mut bool> {
        Some(match id {
            "steam_deck" => &mut self.steam_deck,
            "wayland" => &mut self.wayland,
            "obs_vkcapture" => &mut self.obs_vkcapture,
            "hdr" => &mut self.hdr,
            "proton_log" => &mut self.proton_log,
            "discord_bridge" => &mut self.discord_bridge,
            "emulate_rt" => &mut self.emulate_rt,
            "enable_nvapi" => &mut self.enable_nvapi,
            "no_fast_clears" => &mut self.no_fast_clears,
            "dlss_upgrade" => &mut self.dlss_upgrade,
            "hide_nvidia_gpu" => &mut self.hide_nvidia_gpu,
            "use_wined3d" => &mut self.use_wined3d,
            "fsr4_upgrade" => &mut self.fsr4_upgrade,
            "xess_upgrade" => &mut self.xess_upgrade,
            "gamemode" => &mut self.gamemode,
            "wow64" => &mut self.wow64,
            "staging_shared_memory" => &mut self.staging_shared_memory,
            "heap_delay_free" => &mut self.heap_delay_free,
            "large_address_aware" => &mut self.large_address_aware,
            "no_ntsync" => &mut self.no_ntsync,
            "local_shader_cache" => &mut self.local_shader_cache,
            "low_latency_layer" => &mut self.low_latency_layer,
            "low_latency_reflex" => &mut self.low_latency_reflex,
            _ => return None,
        })
    }

    pub fn is_on(&self, id: &str) -> bool {
        let mut c = self.clone();
        match c.flag(id) {
            Some(f) => *f,
            None => self.extra.contains(id),
        }
    }

    pub fn set(&mut self, id: &str, on: bool) {
        if let Some(f) = self.flag(id) {
            *f = on;
        } else if on {
            self.extra.insert(id.to_string());
        } else {
            self.extra.remove(id);
        }
    }

    /// Every tweak any Polaris preset touches, so switching presets leaves nothing of the old one behind.
    fn preset_ids() -> Vec<&'static str> {
        let mut all: Vec<&'static str> = Vec::new();
        for p in POLARIS_PRESETS {
            for id in p.ids {
                if !all.contains(id) {
                    all.push(id);
                }
            }
        }
        all
    }

    /// Switch the preset on: its tweaks go on and the other presets' tweaks go off. Tweaks that no preset
    /// knows about stay as the user set them.
    pub fn apply_preset(&mut self, p: &TweakPreset) {
        for id in Self::preset_ids() {
            self.set(id, p.ids.contains(&id));
        }
        self.audio_latency_ms = p.audio_ms;
    }

    /// True when exactly this preset is what the preset-managed tweaks are set to.
    pub fn preset_is_on(&self, p: &TweakPreset) -> bool {
        Self::preset_ids().into_iter().all(|id| self.is_on(id) == p.ids.contains(&id)) && self.audio_latency_ms == p.audio_ms
    }

    /// Switch every preset tweak (and the audio buffer) off again.
    pub fn clear_presets(&mut self) {
        for id in Self::preset_ids() {
            self.set(id, false);
        }
        self.audio_latency_ms = 0;
    }

    pub fn active_count(&self) -> usize {
        TWEAK_DEFS.iter().filter(|d| self.is_on(d.id)).count() + usize::from(self.audio_latency_ms > 0)
    }

    /// Every variable the active tweaks set, in GOverlay's order.
    pub fn env_list(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for d in TWEAK_DEFS.iter().filter(|d| self.is_on(d.id)) {
            for (k, v) in d.env {
                out.push((k.to_string(), v.to_string()));
            }
            // GOverlay adds this with Zink when the NVIDIA module is loaded.
            if d.id == "zink" && std::path::Path::new("/sys/module/nvidia").exists() {
                out.push(("__GLX_VENDOR_LIBRARY_NAME".into(), "mesa".into()));
            }
        }
        if self.audio_latency_ms > 0 {
            out.push(("PULSE_LATENCY_MSEC".into(), self.audio_latency_ms.to_string()));
        }
        out
    }
}

/// How the FPS cap is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FpsMethod {
    /// Morpheus's own Vulkan layer (`limiter.c`): the cap is re-read from a small file, so changing it in a
    /// running game rebuilds nothing inside the game (no MangoHud reload, no crash). Vulkan games (DXVK / VKD3D
    /// included); OpenGL games too. A saved "gamescope" or MangoHud "early" (removed methods) loads as this.
    #[default]
    #[serde(alias = "gamescope", alias = "early")]
    Live,
    /// Same Morpheus layer as `Live`, but it waits right AFTER the present call (the start of the next frame, before
    /// the game reads input): can lower latency a little. Switching Live <-> LiveLate in a running game is safe:
    /// only the method word in the cap file changes, nothing is rebuilt or reloaded.
    #[serde(alias = "live_early", alias = "late")]
    LiveLate,
    /// Same layer again: holds the present on its slot like Late, AND holds the next frame back until
    /// (slot - the game's predicted CPU time - a margin), so input is sampled as late as it safely can be.
    /// Late's pacing with Early's (or better) latency. Switching it in a running game is safe too.
    #[serde(alias = "live_smart", alias = "live_middle")]
    LiveHybrid,
}

impl FpsMethod {
    pub fn label(self) -> &'static str {
        match self {
            FpsMethod::Live => "Live early",
            FpsMethod::LiveLate => "Live late",
            FpsMethod::LiveHybrid => "Live hybrid",
        }
    }
    /// The method word the layer reads from the cap file.
    pub fn live_word(self) -> &'static str {
        match self {
            FpsMethod::Live => "early",
            FpsMethod::LiveLate => "late",
            FpsMethod::LiveHybrid => "hybrid",
        }
    }
    /// Text on the picker buttons.
    pub fn pick_label(self) -> &'static str {
        match self {
            FpsMethod::Live => "Early",
            FpsMethod::LiveLate => "Late",
            FpsMethod::LiveHybrid => "Hybrid",
        }
    }
    pub const ALL: [FpsMethod; 3] = [FpsMethod::Live, FpsMethod::LiveLate, FpsMethod::LiveHybrid];
    /// What the pickers show. Clicking the chosen one again goes back to Live (early), the default.
    pub const PICKABLE: [FpsMethod; 3] = Self::ALL;

    /// What a click on `clicked` does to the current method: it picks it, or (when it already is the method) goes back to Live.
    pub fn after_click(self, clicked: FpsMethod) -> FpsMethod {
        if self == clicked { FpsMethod::Live } else { clicked }
    }
}

/// VSync as GOverlay's MangoHud tab has it (`vsync=` for Vulkan, `gl_vsync=` for OpenGL).
/// `Default` leaves whatever the game / GOverlay / the user's MangoHud.conf says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Vsync {
    #[default]
    Default,
    Adaptive,
    Off,
    Mailbox,
    On,
}

impl Vsync {
    pub const ALL: [Vsync; 5] = [Vsync::Default, Vsync::Adaptive, Vsync::Off, Vsync::Mailbox, Vsync::On];
    pub fn label(self) -> &'static str {
        match self {
            Vsync::Default => "Default",
            Vsync::Adaptive => "Adaptive",
            Vsync::Off => "Off",
            Vsync::Mailbox => "Mailbox",
            Vsync::On => "On",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Vsync::Default => "Don't touch it: the game's own setting (and GOverlay's / your MangoHud.conf) decide",
            Vsync::Adaptive => "vsync=0, gl_vsync=-1: sync to the display, tear instead of stuttering when below its rate",
            Vsync::Off => "vsync=1, gl_vsync=0: no sync (lowest latency, tearing)",
            Vsync::Mailbox => "vsync=2: Vulkan mailbox (no tearing, newest frame wins). OpenGL has no mailbox, so only Vulkan changes",
            Vsync::On => "vsync=3, gl_vsync=1: classic vsync (FIFO)",
        }
    }
    /// Word the wrapper (`MORPHEUS_VSYNC`) understands.
    pub fn word(self) -> &'static str {
        match self {
            Vsync::Default => "",
            Vsync::Adaptive => "adaptive",
            Vsync::Off => "off",
            Vsync::Mailbox => "mailbox",
            Vsync::On => "on",
        }
    }
    /// The MangoHud.conf lines (empty for Default).
    pub fn lines(self) -> Vec<&'static str> {
        match self {
            Vsync::Default => vec![],
            Vsync::Adaptive => vec!["vsync=0", "gl_vsync=-1"],
            Vsync::Off => vec!["vsync=1", "gl_vsync=0"],
            Vsync::Mailbox => vec!["vsync=2"],
            Vsync::On => vec!["vsync=3", "gl_vsync=1"],
        }
    }
}

fn is_default_vsync(v: &Vsync) -> bool {
    *v == Vsync::Default
}

/// MangoHud.conf text with Morpheus's vsync block replaced. A vsync set here replaces any other `vsync=` /
/// `gl_vsync=` lines; with Default only the block Morpheus added earlier is removed.
pub fn with_vsync(lines: Vec<String>, vsync: Vsync) -> Vec<String> {
    let mut out = Vec::new();
    let mut after = false;
    for l in lines {
        let t = l.trim();
        if t == "# morpheus-vsync" {
            after = true;
            continue;
        }
        let is_v = t.starts_with("vsync=") || t.starts_with("gl_vsync=");
        if is_v && (vsync != Vsync::Default || after) {
            continue;
        }
        after = false;
        out.push(l);
    }
    if vsync != Vsync::Default {
        out.push("# morpheus-vsync".into());
        out.extend(vsync.lines().into_iter().map(String::from));
    }
    out
}

/// The frametime graph of MangoHud's HUD. One spike makes a line graph scale to it, which squashes every other
/// frame into a flat line; these two options show the real shape. `Default` leaves the config alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HudGraph {
    #[default]
    Default,
    /// `dynamic_frame_timing`: the graph's range follows the recent frame times.
    Dynamic,
    /// `histogram`: bars of how often each frame time occurs, not thrown off by a single spike.
    Histogram,
}

impl HudGraph {
    pub const ALL: [HudGraph; 3] = [HudGraph::Default, HudGraph::Dynamic, HudGraph::Histogram];
    pub fn label(self) -> &'static str {
        match self {
            HudGraph::Default => "Default",
            HudGraph::Dynamic => "Dynamic range",
            HudGraph::Histogram => "Histogram",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            HudGraph::Default => "Don't touch it: the graph is drawn the way MangoHud.conf / GOverlay say",
            HudGraph::Dynamic => "dynamic_frame_timing: the frametime graph's range follows the recent frame times, so one spike doesn't flatten the rest",
            HudGraph::Histogram => "histogram: the frametime graph becomes a histogram of how often each frame time occurs",
        }
    }
    /// Word the wrapper (`MORPHEUS_HUDGRAPH`) understands.
    pub fn word(self) -> &'static str {
        match self {
            HudGraph::Default => "",
            HudGraph::Dynamic => "dynamic",
            HudGraph::Histogram => "histogram",
        }
    }
    /// The MangoHud.conf lines (empty for Default).
    pub fn lines(self) -> Vec<&'static str> {
        match self {
            HudGraph::Default => vec![],
            HudGraph::Dynamic => vec!["dynamic_frame_timing"],
            HudGraph::Histogram => vec!["histogram"],
        }
    }
}

fn is_default_graph(g: &HudGraph) -> bool {
    *g == HudGraph::Default
}

/// MangoHud.conf text with Morpheus's frametime-graph block replaced. A choice made here replaces any other
/// `histogram` / `dynamic_frame_timing` lines; with Default only the block Morpheus added earlier is removed.
pub fn with_graph(lines: Vec<String>, graph: HudGraph) -> Vec<String> {
    let mut out = Vec::new();
    let mut after = false;
    for l in lines {
        let t = l.trim();
        if t == "# morpheus-graph" {
            after = true;
            continue;
        }
        let is_g = t == "histogram" || t == "dynamic_frame_timing" || t.starts_with("histogram=") || t.starts_with("dynamic_frame_timing=");
        if is_g && (graph != HudGraph::Default || after) {
            continue;
        }
        after = false;
        out.push(l);
    }
    if graph != HudGraph::Default {
        out.push("# morpheus-graph".into());
        out.extend(graph.lines().into_iter().map(String::from));
    }
    out
}

/// True when this game needs a MangoHud config (an FPS limit, a vsync choice or a graph style).
pub fn wants_mangohud(t: &GameToggles) -> bool {
    t.vsync != Vsync::Default || t.graph != HudGraph::Default
}

/// Same as `mangohud_conf` but through the paced writer (see `write_in_place`), for the background sync that
/// runs after every settings change: it only needs the path, and an immediate write there would reload
/// MangoHud inside a running game right after (and apart from) the paced live write.
pub fn mangohud_conf_lazy(key: &str, t: &GameToggles) -> Option<PathBuf> {
    write_limit_file(key, t.fps, t.fps_method);
    if wants_mangohud(t) {
        write_mangohud_for(key, t).ok()
    } else {
        live_conf_path(key, t)
    }
}

/// Live method with a cap: the path whose `.limit` sibling the layer reads (no MangoHud config is needed).
fn live_conf_path(key: &str, t: &GameToggles) -> Option<PathBuf> {
    t.fps.is_some().then(|| mangohud_file(key))
}

/// Writes the game's MangoHud file when there is something to put in it.
pub fn mangohud_conf(key: &str, t: &GameToggles) -> Option<PathBuf> {
    write_limit_file(key, t.fps, t.fps_method);
    if wants_mangohud(t) {
        write_mangohud_for_now(key, t).ok()
    } else {
        live_conf_path(key, t)
    }
}

/// The cap file of the Live limiter for one game, next to its MangoHud config.
pub fn limit_file(key: &str) -> PathBuf {
    mangohud_file(key).with_extension("limit")
}

/// What the cap file says: "<fps> <early|late|hybrid>"; 0 = unlimited.
fn limit_text(fps: Option<f64>, method: FpsMethod) -> String {
    format!("{} {}\n", format_fps(fps.unwrap_or(0.0)), method.live_word())
}

/// Writes the cap the Live layer reads ("<fps> <method>"; 0 = unlimited). Done at once (a few bytes, replaced by a
/// rename, the layer re-reads it about four times a second). The layer is built (gcc / clang, once) before the first
/// capped launch.
pub fn write_limit_file(key: &str, fps: Option<f64>, method: FpsMethod) {
    let path = limit_file(key);
    if fps.is_none() && !path.exists() {
        return;
    }
    if fps.is_some() {
        let _ = crate::limiter::available();
    }
    let text = limit_text(fps, method);
    if std::fs::read_to_string(&path).is_ok_and(|c| c == text) {
        return;
    }
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = path.with_extension("limit.tmp");
    if std::fs::write(&tmp, &text).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// How ReShade effects reach the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReshadeMethod {
    /// Morpheus picks: the native Linux ReShade for every game when it is installed; without it vkBasalt for Vulkan games and the ReShade DLL for Direct3D / OpenGL games.
    #[default]
    Auto,
    /// The real ReShade DLL (Wine / Proton, Direct3D or OpenGL games only).
    Dll,
    /// vkBasalt, a native Vulkan layer that runs the same `.fx` shaders. Works for Vulkan games.
    Vulkan,
    /// The native Linux ReShade port (`nativers.rs`): ReShade itself as a Vulkan layer, `RESHADE_ENABLE=1`.
    Native,
}

impl ReshadeMethod {
    pub fn label(self) -> &'static str {
        match self {
            ReshadeMethod::Auto => "Auto",
            ReshadeMethod::Dll => "ReShade DLL",
            ReshadeMethod::Vulkan => "Vulkan (vkBasalt)",
            ReshadeMethod::Native => "Native Linux ReShade",
        }
    }
    pub const ALL: [ReshadeMethod; 4] = [ReshadeMethod::Auto, ReshadeMethod::Dll, ReshadeMethod::Vulkan, ReshadeMethod::Native];
}

/// What Morpheus worked out for a game's ReShade at launch time. Never saved; filled in by
/// `vulkan::resolve_reshade` right before the launch line is built.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReshadePlan {
    /// Use vkBasalt (a Vulkan layer) instead of a ReShade DLL.
    pub vulkan: bool,
    /// DLL name the ReShade DLL takes in the game folder (Morpheus's own ReShade only).
    pub hook: crate::reshade::Hook,
    /// An OptiScaler-based upscaler is on: ReShade is not a `dxgi.dll` of its own but is loaded by
    /// OptiScaler (`ReShade64.dll` + `LoadReshade=true`), so the two don't fight over the DLL name.
    pub loader: bool,
    /// The vkBasalt config file for this game (in the game folder when that is writable).
    pub vk_conf: Option<PathBuf>,
    /// The vkBasalt *overlay* fork (in-game menu) is the layer that will run.
    pub vk_overlay: bool,
    /// The native Linux ReShade port runs instead of vkBasalt (`RESHADE_ENABLE=1`); `vulkan` is set too.
    pub native: bool,
    /// The folder the native ReShade takes as its base path (its `ReShade.ini` points at Morpheus's shaders / presets).
    pub native_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameToggles {
    /// FPS cap. `None` = don't force. `Some(0.0)` = unlimited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<f64>,
    /// MangoHud fps_limit_method (Late / Early). Only used when fps is set.
    #[serde(default, skip_serializing_if = "is_default_method")]
    pub fps_method: FpsMethod,
    /// VSync (MangoHud `vsync` / `gl_vsync`, as in GOverlay). Default = leave alone.
    #[serde(default, skip_serializing_if = "is_default_vsync")]
    pub vsync: Vsync,
    /// MangoHud's frametime graph style (dynamic range / histogram). Default = leave alone.
    #[serde(default, skip_serializing_if = "is_default_graph")]
    pub graph: HudGraph,
    /// Enable vkBasalt (shader effects; closest thing to ReShade via env on Linux).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reshade: bool,
    /// How ReShade reaches the game (see `ReshadeMethod`).
    #[serde(default, skip_serializing_if = "is_auto_method")]
    pub reshade_method: ReshadeMethod,
    /// Worked out at launch time, never saved.
    #[serde(skip)]
    pub rs_plan: ReshadePlan,
    #[serde(default, skip_serializing_if = "is_off_upscaler")]
    pub upscaler: Upscaler,
    /// The game's own launch options, any number of them: variables, wrappers or game arguments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<String>,
    /// GOverlay-style EnvVars / Tweaks tab.
    #[serde(default, skip_serializing_if = "Tweaks::is_empty")]
    pub tweaks: Tweaks,
    /// This game's own Proton (folder of a Proton build). Empty = the one chosen in Settings / automatic.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub proton: String,
    /// AVX2/BMI/FMA translation (RuntimeCompatJIT injector) for CPUs without AVX2.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub avx2_compat: bool,
    /// Game exe (top level of the game folder) the injector starts.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub avx2_exe: String,
    /// RCJIT options written into the game's rcjit.ini (see `rcjitcfg.rs`). Recommended by default.
    #[serde(default, skip_serializing_if = "crate::rcjitcfg::is_default")]
    pub rcjit: crate::rcjitcfg::RcjitOpts,
    /// OptiScaler.ini options written into the game's own ini (see `optiini.rs`).
    #[serde(default, skip_serializing_if = "crate::optiini::OptiIni::is_empty")]
    pub opti: crate::optiini::OptiIni,
    /// Load the game folder's mod DLLs (winmm, version, dinput8 ...) native-first (see `moddll.rs`). Off by default.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mod_dlls_on: bool,
    /// DLL names typed in by hand for fix files that use names no scan could guess (`OnlineFix64, winmm`).
    /// Each gets `name=n,b` in `WINEDLLOVERRIDES`, whether or not the scan above is on. See `moddll::parse_names`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mod_dlls_extra: String,
    /// DLL names the user crossed out: never added to `WINEDLLOVERRIDES`, even when the scan finds them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mod_dlls_off: String,
    /// Mod DLLs found in the game folder at launch time, never saved.
    #[serde(skip)]
    pub mod_dlls: Vec<String>,
}

fn is_default_method(m: &FpsMethod) -> bool {
    *m == FpsMethod::Live
}

fn is_auto_method(m: &ReshadeMethod) -> bool {
    *m == ReshadeMethod::Auto
}

fn is_off_upscaler(u: &Upscaler) -> bool {
    *u == Upscaler::Off
}

impl GameToggles {
    pub fn is_empty(&self) -> bool {
        self.custom.is_empty() && self.fps.is_none() && self.fps_method == FpsMethod::default() && self.vsync == Vsync::Default && self.graph == HudGraph::Default && !self.reshade && self.reshade_method == ReshadeMethod::Auto && self.upscaler == Upscaler::Off && self.tweaks.is_empty() && self.proton.is_empty() && !self.avx2_compat && crate::rcjitcfg::is_default(&self.rcjit) && self.opti.is_empty() && !self.mod_dlls_on && self.mod_dlls_extra.trim().is_empty() && self.mod_dlls_off.trim().is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsData {
    /// FPS or frametime (ms) when typing / showing caps.
    #[serde(default)]
    pub limit_unit: LimitUnit,
    /// Monitor whose matched presets are used for the preset buttons (empty = first detected).
    #[serde(default)]
    pub preferred_monitor: String,
    #[serde(default)]
    pub monitor_cfg: BTreeMap<String, MonitorLimit>,
    /// Presets built from the preferred monitor's refresh rate; used while its matching is on.
    #[serde(default)]
    pub matched_presets: Vec<f64>,
    /// Keep the user's own preset list next to the refresh-rate matched buttons (merged, no duplicates).
    #[serde(default)]
    pub keep_own_presets: bool,
    /// Window look: Darker Helium OLED (the only one; old values read as OLED).
    #[serde(default)]
    pub ui_theme: UiTheme,
    /// User-editable FPS preset list (shown as buttons). May include decimals.
    #[serde(default = "default_presets")]
    pub fps_presets: Vec<f64>,
    /// Apply per-game settings through the Morpheus Steam compatibility tool instead of writing
    /// launch options into Steam.
    #[serde(default)]
    pub compat_tool: bool,
    /// A fresh install whose setup wizard has not been finished or closed yet.
    #[serde(default)]
    pub setup_pending: bool,
    /// Folder of the real Proton the compatibility tool runs underneath (empty = pick automatically).
    #[serde(default)]
    pub compat_proton: String,
    /// Hotkeys written into each game's ReShade.ini / OptiScaler.ini (empty = leave as is).
    #[serde(default)]
    pub keybinds: crate::keys::Keybinds,
    /// Advanced: a launch option written straight into Steam for every game in the library.
    #[serde(default)]
    pub steam_direct: String,
    /// Advanced: also replace launch options a game already has when applying `steam_direct`.
    #[serde(default)]
    pub steam_direct_overwrite: bool,
    /// Show Steam games that are in the account but not installed (names and art read from Steam's local cache).
    #[serde(default = "default_true")]
    pub show_uninstalled: bool,
    /// How the game list is grouped (the "Group by" menu in the top bar).
    #[serde(default)]
    pub group_by: crate::grouping::GroupBy,
    #[serde(default)]
    pub sort_by: crate::filtering::SortBy,
    #[serde(default)]
    pub sort_descending: bool,
    #[serde(default)]
    pub filters: crate::filtering::Filters,
    /// The filter panel's Installed / Not installed / Hidden switches.
    #[serde(default)]
    pub only_installed: bool,
    #[serde(default)]
    pub only_missing: bool,
    #[serde(default)]
    pub only_hidden: bool,
    /// Look for new OptiScaler, ReShade and GE-Proton versions in the background (Settings → Updates).
    #[serde(default = "default_true")]
    pub check_updates: bool,
    /// The newest version of each component the user was already told about (so one is announced once).
    #[serde(default)]
    pub updates_told: std::collections::BTreeMap<String, String>,
    /// Start Morpheus when the desktop session starts (XDG autostart entry).
    #[serde(default)]
    pub autostart: bool,
    /// With `autostart`: start minimized (the entry passes `--minimized`).
    #[serde(default = "default_true")]
    pub start_minimized: bool,
    /// Start hidden in the system tray (every start).
    #[serde(default)]
    pub start_in_tray: bool,
    /// The close button hides Morpheus to the tray instead of quitting.
    #[serde(default)]
    pub close_to_tray: bool,
    /// Suspend/resume combo, e.g. "ctrl+alt+s". Restart Morpheus after changing.
    #[serde(default = "default_suspend_hotkey")]
    pub suspend_hotkey: String,
    /// When suspending, also minimize game windows (xdotool/wmctrl if available).
    #[serde(default = "default_true")]
    pub minimize_on_suspend: bool,
    /// While a game is suspended, switch LACT to `lact_suspend_profile` (a GameMode rule would keep the gaming
    /// profile, and its clocks, on a frozen game), and back on resume. Does nothing without `lact`.
    #[serde(default = "default_true")]
    pub lact_on_suspend: bool,
    /// The LACT profile used while a game is suspended.
    #[serde(default = "default_lact_profile")]
    pub lact_suspend_profile: String,
    /// Keep the game window focused: after a game starts (and whenever its window is replaced or Morpheus
    /// grabs the focus) Morpheus hands the focus to the game, so the Guide button is not needed.
    #[serde(default = "default_true")]
    pub focus_game: bool,
    /// Write the game diagnostics log (perf.log): CPU / GPU load, focus changes and OptiScaler's swapchain lines
    /// while a game runs. For hunting problems; off by default.
    #[serde(default)]
    pub perf_log: bool,
    /// Ids of the logs switched off in Settings → Advanced → Logs (see `advanced::logs`); empty = all written.
    #[serde(default)]
    pub logs_off: Vec<String>,
    /// Keyboard combo that brings Morpheus to the front (or minimizes it), e.g. "ctrl+alt+l". Empty = none.
    #[serde(default = "default_window_hotkey")]
    pub window_hotkey: String,
    /// The Alt+` default was put into `window_hotkey` once for settings saved before it existed.
    #[serde(default)]
    pub window_hotkey_default_applied: bool,
    /// Alt+` and Guide were made the overlay's hotkeys once for everyone (0.13.305). Later changes stick.
    #[serde(default)]
    pub overlay_hotkeys_reset: bool,
    /// What Morpheus may tell you through desktop notifications (Settings → Notifications).
    #[serde(default)]
    pub notifications: crate::notify::NotifySettings,
    /// HowLongToBeat lookup in the details panel (Settings → HowLongToBeat).
    #[serde(default)]
    pub hltb: crate::hltb::HltbSettings,
    /// Which links the game details show (Settings → Links).
    #[serde(default)]
    pub links: crate::links::LinksSettings,
    /// In-game overlay: fullscreen-game handling and look (Settings > Overlay).
    #[serde(default)]
    pub overlay: crate::ovfs::OverlaySettings,
    /// Turn Num Lock back on whenever it is off (trainer hotkeys use the numpad).
    #[serde(default = "default_true")]
    pub keep_numlock: bool,
    /// Cheat Engine's program (cheatengine-x86_64.exe), empty until chosen.
    #[serde(default)]
    pub cheat_engine: String,
    /// Keys the overlay's Record / Replay / Stream buttons press (your recorder's own shortcuts). Empty hides the button.
    #[serde(default)]
    pub record_keys: String,
    #[serde(default)]
    pub replay_keys: String,
    #[serde(default)]
    pub stream_keys: String,
    /// Leave the time a game is suspended out of its playtime.
    #[serde(default)]
    pub playtime_skip_suspended: bool,
    /// Sessions shorter than this many minutes are not counted (0 = count all).
    #[serde(default)]
    pub playtime_min_minutes: u32,
    /// Volume hotkeys (system volume through wpctl, 10 % per press). Empty = none.
    #[serde(default = "default_vol_up_hotkey")]
    pub volume_up_hotkey: String,
    #[serde(default = "default_vol_down_hotkey")]
    pub volume_down_hotkey: String,
    #[serde(default = "default_vol_mute_hotkey")]
    pub volume_mute_hotkey: String,
    /// Key that shows / hides MangoHud's HUD inside the game (MangoHud itself handles it). Empty = MangoHud's default.
    #[serde(default = "default_mangohud_hotkey")]
    pub mangohud_hotkey: String,
    /// Games whose folder holds no DLSS / FSR / XeSS library: an injected upscaler stays off for them.
    #[serde(default)]
    pub no_upscaler_libs: std::collections::BTreeSet<String>,
    /// RT games that already got the RT tweaks once, so switching them off again sticks.
    #[serde(default)]
    pub rt_auto_done: std::collections::BTreeSet<String>,
    /// Show the in-game overlay menu (see `overlay.rs`) when the show/hide hotkey fires during a game.
    #[serde(default = "default_true")]
    pub overlay_menu: bool,
    /// Controller combos like "Back+A" or "LB+RB+Y" (see `pad.rs`). Empty = none.
    #[serde(default)]
    pub pad_hotkey_suspend: String,
    #[serde(default)]
    pub pad_hotkey_window: String,
    /// Controller combos for the volume hotkeys (empty = none).
    #[serde(default)]
    pub pad_hotkey_vol_up: String,
    #[serde(default)]
    pub pad_hotkey_vol_down: String,
    #[serde(default)]
    pub pad_hotkey_vol_mute: String,
    /// Move around Morpheus with a game controller.
    #[serde(default = "default_true")]
    pub pad_nav: bool,
    /// Full screen (no taskbar) while a controller is connected.
    #[serde(default = "default_true")]
    pub pad_fullscreen: bool,
    /// Write controller presses and what they did to pad.log.
    #[serde(default = "default_true")]
    pub pad_log: bool,
    /// Hide the mouse pointer (in Morpheus and over a running game) while a controller is in use.
    #[serde(default = "default_true")]
    pub hide_cursor: bool,
    /// While the controller is in use the mouse is ignored over Morpheus's windows, so the two never select
    /// two things at once. A quick shake of the mouse gives it back. (A new key, so it starts on for everyone.)
    #[serde(default = "default_true")]
    pub pad_excludes_mouse: bool,
    /// Folders of games Morpheus scans for local games: every subfolder is one game.
    #[serde(default)]
    pub game_folders: Vec<String>,
    /// Scan those folders each time Morpheus starts.
    #[serde(default = "default_true")]
    pub scan_on_start: bool,
    /// Add the games installed in RecompLauncher (recomplauncher.com) to the library.
    #[serde(default = "default_true")]
    pub recomp_import: bool,
    /// Add the Epic and GOG games installed with Heroic.
    #[serde(default = "default_true")]
    pub heroic_import: bool,
    /// RecompLauncher's data folder (or library.json) when it isn't in the default place; empty = default places.
    #[serde(default)]
    pub recomp_library_path: String,
    /// ROM folder for emulator support (`emu.rs`).
    #[serde(default)]
    pub emu_roms_path: String,
    /// All ROM folders (the single `emu_roms_path` above is moved in here the first time Settings opens).
    #[serde(default)]
    pub emu_rom_folders: Vec<String>,
    /// HelixSR folder for "Build Vulkan kernels" (empty = look in GOverlay's optiscaler-helixsr).
    #[serde(default)]
    pub hlx_dir: String,
    /// Helix DLSS uses HelixSR's Preset K runtime (`k/helixsr.dll`).
    #[serde(default)]
    pub hlx_preset_k: bool,
    /// Remove imported games that were uninstalled in RecompLauncher.
    #[serde(default = "default_true")]
    pub recomp_prune: bool,
    /// Look local games up in Steam's store (description, developer, cover). Only the name is sent.
    #[serde(default = "default_true")]
    pub fetch_metadata: bool,
    /// Slowly download the information of every game that has none yet, while no game is running.
    #[serde(default)]
    pub meta_background: bool,
    /// The game that was selected when Morpheus was last used (its key), selected again on start.
    #[serde(default)]
    pub last_selected: String,
    /// Per-game choice of the main artwork source ("steam" / "sgdb"); a game without one follows `art_source`.
    #[serde(default)]
    pub art_source_games: BTreeMap<String, String>,
    /// SteamGridDB API key (empty = SteamGridDB isn't used).
    #[serde(default)]
    pub sgdb_key: String,
    /// Where covers and banners come first from: "steam" (Steam's own cache, SteamGridDB fills the
    /// gaps) or "sgdb" (SteamGridDB first, Steam's cache fills the gaps).
    #[serde(default = "default_art_source")]
    pub art_source: String,
    /// Instant Play for Steam games: start the game's program directly, without Steam's launch step.
    #[serde(default)]
    pub instant_play: bool,
    /// With Instant Play on, a game that has never been run (not through Steam, not through Morpheus) starts the
    /// normal way once, so Steam can set it up; every run after that is an Instant Play.
    #[serde(default)]
    pub instant_after_first_run: bool,
    /// The icon rail on the left (Steam, emulators, RecompLauncher).
    #[serde(default = "default_true")]
    pub show_rail: bool,
    /// Sidebar edge: 0 left, 1 top, 2 right, 3 bottom.
    #[serde(default)]
    pub rail_pos: u8,
    /// Sidebar buttons switched off (keys, see `railitems`).
    #[serde(default)]
    pub rail_hidden: Vec<String>,
    /// The sidebar buttons in the user's order; empty = the default order.
    #[serde(default)]
    pub rail_order: Vec<String>,
    /// The user's own programs and shortcuts in the sidebar.
    #[serde(default)]
    pub rail_custom: Vec<crate::railitems::Custom>,
    /// Per-game Instant Play choice (true = on, false = off); a game without an entry follows `instant_play`.
    #[serde(default)]
    pub instant_games: BTreeMap<String, bool>,
    /// Per-game program for Instant Play, when the automatic pick is wrong.
    #[serde(default)]
    pub instant_exe: BTreeMap<String, String>,
    /// Default toggles applied when a game has no per-game entry (global defaults).
    #[serde(default)]
    pub defaults: GameToggles,
    /// Per-game overrides keyed by `steam:APPID` / `local:ID`.
    #[serde(default)]
    pub games: BTreeMap<String, GameToggles>,
}

fn default_presets() -> Vec<f64> {
    DEFAULT_FPS_PRESETS.to_vec()
}
fn default_art_source() -> String {
    "steam".into()
}

fn default_true() -> bool {
    true
}

fn default_window_hotkey() -> String {
    crate::hotkey::DEFAULT_WINDOW.into()
}

fn default_lact_profile() -> String {
    "Default".to_string()
}

fn default_suspend_hotkey() -> String {
    "ctrl+alt+s".into()
}

/// MangoHud's own show / hide key (`toggle_hud=` in the game's MangoHud.conf).
pub const DEFAULT_MANGOHUD_HOTKEY: &str = "backslash";
fn default_mangohud_hotkey() -> String {
    DEFAULT_MANGOHUD_HOTKEY.into()
}
/// The Guide button alone: handled by the pad thread's own Guide rule (see `pad::GuideTap`).
pub const DEFAULT_PAD_WINDOW: &str = "Guide";
pub const DEFAULT_VOL_UP: &str = "ctrl+alt+pageup";
pub const DEFAULT_VOL_DOWN: &str = "ctrl+alt+pagedown";
pub const DEFAULT_VOL_MUTE: &str = "ctrl+alt+m";

fn default_vol_up_hotkey() -> String {
    DEFAULT_VOL_UP.into()
}

fn default_vol_down_hotkey() -> String {
    DEFAULT_VOL_DOWN.into()
}

fn default_vol_mute_hotkey() -> String {
    DEFAULT_VOL_MUTE.into()
}

impl Default for SettingsData {
    fn default() -> Self {
        Self {
            limit_unit: LimitUnit::default(),
            preferred_monitor: String::new(),
            monitor_cfg: BTreeMap::new(),
            matched_presets: Vec::new(),
            keep_own_presets: false,
            ui_theme: UiTheme::default(),
            fps_presets: default_presets(),
            compat_tool: false,
            setup_pending: false,
            compat_proton: String::new(),
            keybinds: Default::default(),
            steam_direct: String::new(),
            steam_direct_overwrite: false,
            show_uninstalled: true,
            autostart: false,
            start_minimized: true,
            start_in_tray: false,
            close_to_tray: false,
            suspend_hotkey: default_suspend_hotkey(),
            minimize_on_suspend: true,
            lact_on_suspend: true,
            lact_suspend_profile: default_lact_profile(),
            focus_game: true,
            perf_log: false,
            logs_off: Vec::new(),
            window_hotkey: default_window_hotkey(),
            window_hotkey_default_applied: true,
            overlay_hotkeys_reset: true,
            notifications: Default::default(),
            hltb: Default::default(),
            links: Default::default(),
            keep_numlock: true,
            cheat_engine: String::new(),
            record_keys: String::new(),
            replay_keys: String::new(),
            stream_keys: String::new(),
            playtime_skip_suspended: false,
            playtime_min_minutes: 0,
            overlay: Default::default(),
            volume_up_hotkey: default_vol_up_hotkey(),
            volume_down_hotkey: default_vol_down_hotkey(),
            volume_mute_hotkey: default_vol_mute_hotkey(),
            mangohud_hotkey: default_mangohud_hotkey(),
            no_upscaler_libs: Default::default(),
            rt_auto_done: Default::default(),
            overlay_menu: true,
            pad_hotkey_suspend: String::new(),
            pad_hotkey_window: DEFAULT_PAD_WINDOW.into(),
            pad_hotkey_vol_up: String::new(),
            pad_hotkey_vol_down: String::new(),
            pad_hotkey_vol_mute: String::new(),
            pad_nav: true,
            pad_fullscreen: true,
            pad_log: true,
            hide_cursor: true,
            pad_excludes_mouse: true,
            game_folders: Vec::new(),
            scan_on_start: true,
            recomp_import: true,
            heroic_import: true,
            recomp_library_path: String::new(),
            emu_roms_path: String::new(),
            emu_rom_folders: Vec::new(),
            hlx_dir: String::new(),
            hlx_preset_k: false,
            recomp_prune: true,
            fetch_metadata: true,
            meta_background: false,
            group_by: crate::grouping::GroupBy::default(),
            sort_by: Default::default(),
            sort_descending: false,
            filters: Default::default(),
            only_installed: false,
            only_missing: false,
            only_hidden: false,
            check_updates: true,
            updates_told: Default::default(),
            last_selected: String::new(),
            art_source_games: BTreeMap::new(),
            sgdb_key: String::new(),
            art_source: default_art_source(),
            instant_play: false,
            instant_after_first_run: false,
            show_rail: true,
            rail_pos: 0,
            rail_hidden: Vec::new(),
            rail_order: Vec::new(),
            rail_custom: Vec::new(),
            instant_games: BTreeMap::new(),
            instant_exe: BTreeMap::new(),
            defaults: GameToggles::default(),
            games: BTreeMap::new(),
        }
    }
}

#[derive(Clone)]
pub struct Settings {
    path: PathBuf,
    pub data: SettingsData,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct ViewFilters {
    filters: crate::filtering::Filters,
    only_installed: bool,
    only_missing: bool,
    only_hidden: bool,
}

impl Settings {
    pub fn default_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("morpheus/settings.json")
    }

    pub fn load() -> Self {
        Self::load_from(Self::default_path())
    }

    pub fn load_from(path: PathBuf) -> Self {
        let data = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let mut data: SettingsData = data;
        if !data.window_hotkey_default_applied {
            if data.window_hotkey.trim().is_empty() {
                data.window_hotkey = default_window_hotkey();
            }
            data.window_hotkey_default_applied = true;
        }
        if !data.overlay_hotkeys_reset {
            data.window_hotkey = default_window_hotkey();
            data.pad_hotkey_window = DEFAULT_PAD_WINDOW.into();
            data.overlay_hotkeys_reset = true;
        }
        if let Some(v) = std::fs::read_to_string(path.with_file_name("filters.json")).ok().and_then(|t| serde_json::from_str::<ViewFilters>(&t).ok()) {
            (data.filters, data.only_installed, data.only_missing, data.only_hidden) = (v.filters, v.only_installed, v.only_missing, v.only_hidden);
        }
        crate::keys::set_current(data.keybinds.clone());
        Self { path, data }
    }

    pub fn save(&self) -> std::io::Result<()> {
        crate::keys::set_current(self.data.keybinds.clone());
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&self.data)?)?;
        std::fs::rename(tmp, &self.path)
    }

    /// Writes the filter panel's choices to `filters.json`; only the panel itself calls this.
    pub fn save_filters(&self) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let d = &self.data;
        let v = ViewFilters { filters: d.filters.clone(), only_installed: d.only_installed, only_missing: d.only_missing, only_hidden: d.only_hidden };
        let tmp = self.path.with_file_name("filters.json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&v)?)?;
        std::fs::rename(tmp, self.path.with_file_name("filters.json"))
    }

    /// ReShade's switch and method are global: games with settings of their own get them too.
    pub fn reshade_for_all(&mut self) {
        let (on, method) = (self.data.defaults.reshade, self.data.defaults.reshade_method);
        for t in self.data.games.values_mut() {
            t.reshade = on;
            t.reshade_method = method;
        }
    }

    pub fn toggles_for(&self, key: &str) -> GameToggles {
        let mut t = self
            .data
            .games
            .get(key)
            .cloned()
            .unwrap_or_else(|| self.data.defaults.clone());
        // A game added from a ROM folder runs in a native emulator: there is no Windows game with upscaler
        // DLLs to inject into and no Proton, so an upscaler (the global one included) never applies to it.
        if crate::vulkan::is_emulator_key(key) || (t.upscaler.needs_bgmod() && self.data.no_upscaler_libs.contains(key)) {
            t.upscaler = Upscaler::Off;
            t.opti = Default::default();
        }
        t
    }

    /// Gives each listed game the global defaults as its own settings (FPS, ReShade, upscaler, tweaks,
    /// AVX2, OptiScaler.ini options). The game's own AVX2 exe name stays, because it differs per game.
    /// An injected upscaler (OptiScaler, DLSS Enabler, HelixSR, DLSS-NR) only goes to games for which
    /// `supports_upscaler` says yes; the others keep the upscaler they have of their own (Off when they
    /// only followed the defaults). Off and Proton's FSR work for any game. A game that then matches
    /// the defaults has no entry left and simply follows them. Returns the games whose effective
    /// settings changed, with what they had before.
    pub fn apply_defaults_to(&mut self, keys: &[String], supports_upscaler: &dyn Fn(&str) -> bool) -> Vec<(String, GameToggles)> {
        let d = self.data.defaults.clone();
        let mut changed = Vec::new();
        for key in keys {
            let prev = self.toggles_for(key);
            let mut t = d.clone();
            t.avx2_exe = prev.avx2_exe.clone();
            if d.upscaler.needs_bgmod() && !supports_upscaler(key) {
                let own = self.data.games.get(key);
                t.upscaler = own.map(|g| g.upscaler).unwrap_or_default();
                t.opti = own.map(|g| g.opti.clone()).unwrap_or_default();
            }
            if t == d {
                self.data.games.remove(key);
            } else {
                self.data.games.insert(key.clone(), t);
            }
            if self.toggles_for(key) != prev {
                changed.push((key.clone(), prev));
            }
        }
        changed
    }

    /// The global defaults changed from `old`: every game takes over each setting it had not changed itself
    /// (a setting that still equals the old global one). `adjust` can hold single settings back for a game.
    /// Returns the games whose settings changed, with what they had before.
    pub fn follow_defaults(&mut self, old: &GameToggles, keys: &[String], adjust: &dyn Fn(&str, &GameToggles, &mut GameToggles)) -> Vec<(String, GameToggles)> {
        let new = self.data.defaults.clone();
        let mut changed = Vec::new();
        for key in keys {
            let prev = self.data.games.get(key).unwrap_or(old).clone();
            let mut t = inherit(old, &new, &prev);
            adjust(key, &prev, &mut t);
            if t == new {
                self.data.games.remove(key);
            } else {
                self.data.games.insert(key.clone(), t.clone());
            }
            if t != prev {
                changed.push((key.clone(), prev));
            }
        }
        changed
    }

    /// Does this game start through Instant Play? (Steam games only; the caller checks that.)
    pub fn instant_for(&self, key: &str) -> bool {
        self.data.instant_games.get(key).copied().unwrap_or(self.data.instant_play)
    }

    /// Does this run of the game start through Instant Play? Like `instant_for`, but a game that has never been run
    /// starts the normal way when "only after the first run" is on. `steam_last_played` is the game's LastPlayed
    /// from Steam's own files.
    pub fn instant_for_run(&self, key: &str, steam_last_played: u64) -> bool {
        self.instant_for(key) && (!self.data.instant_after_first_run || crate::instant::ran_before(key, steam_last_played))
    }

    /// Sets the game's own choice; one that equals the global setting is not kept.
    pub fn set_instant(&mut self, key: &str, on: bool) {
        if on == self.data.instant_play {
            self.data.instant_games.remove(key);
        } else {
            self.data.instant_games.insert(key.to_string(), on);
        }
    }

    /// Switches the RT tweaks on the first time an RT-only game is seen. True when something was changed.
    pub fn auto_rt(&mut self, key: &str, name: &str) -> bool {
        if !needs_rt(name) || !self.data.rt_auto_done.insert(key.to_string()) {
            return false;
        }
        let mut t = self.data.games.get(key).cloned().unwrap_or_else(|| self.data.defaults.clone());
        t.tweaks.set("emulate_rt", true);
        t.tweaks.set("float16_gfx8", true);
        self.data.games.insert(key.to_string(), t);
        true
    }

    pub fn set_toggles(&mut self, key: &str, t: GameToggles) {
        if t.is_empty() && !self.data.games.contains_key(key) {
            return;
        }
        if t.is_empty() {
            self.data.games.remove(key);
        } else {
            self.data.games.insert(key.to_string(), t);
        }
    }

    /// Preset buttons actually shown: the refresh-rate matched ones while matching is on.
    pub fn shown_presets(&self) -> Vec<f64> {
        let matched = crate::monitors::live_matched(&self.data);
        let mut all = if matched.is_empty() {
            self.fps_presets().to_vec()
        } else if !self.data.keep_own_presets {
            return matched;
        } else {
            let mut all = matched;
            for &v in self.fps_presets() {
                if all.iter().all(|m| (m - v).abs() > 0.005) {
                    all.push(v);
                }
            }
            all
        };
        // A VRR display also gets its VRR-safe cap, next to the user's own presets.
        if let Some(cap) = crate::monitors::live_vrr_cap(&self.data) {
            if all.iter().all(|m| (m - cap).abs() > 0.005) {
                all.push(cap);
            }
        }
        all.sort_by(|a, b| a.partial_cmp(b).unwrap());
        all
    }

    pub fn fps_presets(&self) -> &[f64] {
        if self.data.fps_presets.is_empty() {
            DEFAULT_FPS_PRESETS
        } else {
            &self.data.fps_presets
        }
    }
}

/// Three-way merge of one game's settings. OptiScaler options and tweaks are merged one by one.
fn inherit(old: &GameToggles, new: &GameToggles, game: &GameToggles) -> GameToggles {
    use serde_json::{Map, Value};
    fn merge(old: Option<&Value>, new: Option<&Value>, game: Option<&Value>, depth: u8) -> Option<Value> {
        if game == old {
            return new.cloned();
        }
        let all = [old, new, game];
        if depth > 0 && all.iter().all(|v| v.is_none_or(Value::is_object)) {
            let keys: std::collections::BTreeSet<&String> = all.iter().filter_map(|v| v.and_then(Value::as_object)).flat_map(Map::keys).collect();
            let at = |v: Option<&'_ Value>, k: &str| v.and_then(|v| v.get(k)).cloned();
            return Some(Value::Object(keys.into_iter().filter_map(|k| {
                let (o, n, g) = (at(old, k), at(new, k), at(game, k));
                merge(o.as_ref(), n.as_ref(), g.as_ref(), depth - 1).map(|v| (k.clone(), v))
            }).collect()));
        }
        game.cloned()
    }
    let (Ok(Value::Object(o)), Ok(Value::Object(n)), Ok(Value::Object(g))) = (serde_json::to_value(old), serde_json::to_value(new), serde_json::to_value(game)) else { return game.clone() };
    let keys: std::collections::BTreeSet<&String> = o.keys().chain(n.keys()).chain(g.keys()).collect();
    let out: Map<String, Value> = keys
        .into_iter()
        .filter_map(|k| {
            let depth = u8::from(k == "opti" || k == "tweaks");
            merge(o.get(k), n.get(k), g.get(k), depth).map(|v| (k.clone(), v))
        })
        .collect();
    serde_json::from_value(Value::Object(out)).unwrap_or_else(|_| game.clone())
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    #[test]
    fn preview_shows_typed_and_custom_overrides_without_the_removed_ones() {
        let t = GameToggles {
            custom: vec!["WINEDLLOVERRIDES=foo=n".into()],
            mod_dlls_extra: "winmm, version".into(),
            mod_dlls_off: "version".into(),
            ..Default::default()
        };
        assert_eq!(overrides_preview(&Resolved::default(), "local:x", None, &t), "foo=n;winmm=n,b");
        assert_eq!(overrides_preview(&Resolved::default(), "local:x", None, &GameToggles::default()), "");
    }
}

#[cfg(test)]
mod inherit_tests {
    use super::*;

    #[test]
    fn games_follow_only_what_they_did_not_change() {
        let mut old = GameToggles { fps: Some(60.0), ..Default::default() };
        old.opti.upscaler = Some("xess".into());
        let mut new = old.clone();
        new.fps = Some(90.0);
        new.opti.upscaler = Some("fsr31".into());
        new.opti.proxy_dll = Some("winmm.dll".into());
        let mut game = old.clone();
        game.opti.upscaler = Some("dlss".into());
        let got = inherit(&old, &new, &game);
        assert_eq!((got.fps, got.opti.upscaler.as_deref(), got.opti.proxy_dll.as_deref()), (Some(90.0), Some("dlss"), Some("winmm.dll")));
    }
}

/// Merge global launch options + per-game toggles into one Resolved.
pub fn apply_toggles(base: &Resolved, t: &GameToggles, bgmod: Option<&std::path::Path>, mh_conf: Option<&std::path::Path>) -> Resolved {
    let mut out = base.clone();
    add_custom(&mut out, &t.custom);

    // ---- FPS → MangoHud ----
    // The limit lives ONLY in Morpheus's per-game config file (never MANGOHUD_CONFIG, which would
    // override the file). MangoHud watches that file and reloads it when it changes, so a new
    // value applies to the running game within a moment.
    // With the wrapper in front (FPS limit / upscaler / GOverlay ReShade), the wrapper writes the limit
    // into GOverlay's MangoHud.conf (see morpheus-gov), so no second config is put on the line. The bare
    // MANGOHUD=1 line is only the fallback for machines without GOverlay's bgmod.
    if wants_mangohud(t) && bgmod.is_none() {
        // With the GOverlay wrapper in front, bgmod exports MANGOHUD=1 and the config path itself.
        set_env(&mut out.env, "MANGOHUD", "1");
        if let Some(p) = mh_conf {
            set_env(&mut out.env, "MANGOHUD_CONFIGFILE", &p.to_string_lossy());
        }
    }

    // ---- GOverlay: bgmod reads its profile (bgmod.conf, written by goverlay::prepare), not env vars ----
    if let Some(bg) = bgmod {
        // The wrapper reads these at game start and writes them into GOverlay's global config.
        if t.vsync != Vsync::Default {
            set_env(&mut out.env, "MORPHEUS_VSYNC", t.vsync.word());
        }
        if t.graph != HudGraph::Default {
            set_env(&mut out.env, "MORPHEUS_HUDGRAPH", t.graph.word());
        }
        // MangoHud's show / hide key goes into GOverlay's MangoHud.conf too (the file the game really loads)
        if let Some(k) = crate::hotkey::mangohud_toggle_text() {
            set_env(&mut out.env, "MORPHEUS_HUDKEY", &k);
        }
        // GOverlay applies the tweaks too: the wrapper writes them into its bgmod.conf [Env] (the launch line
        // keeps them as well, so they work if the wrapper can't).
        set_env(&mut out.env, "MORPHEUS_TWEAKS", &t.tweaks.env_list().iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(";"));
        set_env(&mut out.env, "MORPHEUS_UPSCALER", t.upscaler.wrapper_word());
        set_env(&mut out.env, "MORPHEUS_DLL", t.opti.proxy_dll.as_deref().filter(|d| t.upscaler.needs_bgmod() && !d.trim().is_empty()).unwrap_or("default"));
        // OptiScaler build (GOverlay's OPT_CHANNEL): only OptiScaler has the Stable / Nightly choice.
        set_env(
            &mut out.env,
            "MORPHEUS_OPTI_CHANNEL",
            match crate::optiini::channel_number(&t.opti.opti_channel).filter(|_| t.upscaler == Upscaler::Optiscaler) {
                Some(1) => "nightly",
                Some(_) => "stable",
                None => "default",
            },
        );
        set_env(&mut out.env, "MORPHEUS_RESHADE", if t.reshade && !t.rs_plan.vulkan && crate::goverlay::reshade_via_goverlay() { "1" } else { "0" });
        let bg_s = bg.to_string_lossy().into_owned();
        if !out.words.iter().any(|w| w == &bg_s) {
            if let Some(i) = out.words.iter().position(|w| w == options::PLACEHOLDER) {
                out.words.insert(i, bg_s);
            } else {
                out.words.insert(0, options::PLACEHOLDER.into());
                out.words.insert(0, bg_s);
            }
        }
    }
    // ---- Live limiter: Morpheus's Vulkan layer reads the cap from a file next to the game's MangoHud config ----
    // Written by `write_limit_file`; changing the number later never touches the running game's config.
    // Loaded whenever there is a cap (idle while MangoHud limits), so any of the five methods can be picked live.
    if t.fps.is_some() {
        if let Some(p) = mh_conf {
            set_env(&mut out.env, "MORPHEUS_LIMITER", "1");
            set_env(&mut out.env, "MORPHEUS_LIMIT_FILE", &p.with_extension("limit").to_string_lossy());
        }
    }
    // Performance log: the same layer also reports frame times (it limits nothing without a cap file).
    if crate::advanced::PERF_ON.load(std::sync::atomic::Ordering::Relaxed) {
        set_env(&mut out.env, "MORPHEUS_LIMITER", "1");
        set_env(&mut out.env, "MORPHEUS_FRAMES_DIR", &crate::advanced::frames_dir().to_string_lossy());
    }
    // ---- ReShade ----
    if t.reshade && t.rs_plan.native {
        // The native Linux ReShade port: its own opt-in Vulkan layer. vkBasalt stays off so the two don't stack.
        set_env(&mut out.env, "RESHADE_ENABLE", "1");
        if let Some(d) = &t.rs_plan.native_dir {
            set_env(&mut out.env, "RESHADE_BASE_PATH_OVERRIDE", &d.to_string_lossy());
        }
        set_env(&mut out.env, crate::vulkan::CLASSIC_ENABLE_VAR, "0");
        let overlay_var = crate::vulkan::enable_var(true);
        if overlay_var != crate::vulkan::CLASSIC_ENABLE_VAR {
            set_env(&mut out.env, &overlay_var, "0");
        }
    } else if t.reshade && t.rs_plan.vulkan {
        // vkBasalt: a native Vulkan layer, so it works for Vulkan games and sits after any upscaler.
        // The overlay fork may have its own switch (its manifest decides). When it does, the classic
        // `ENABLE_VKBASALT` is set to 0 so a stock vkBasalt (Proton builds bundle one, GOverlay's
        // global option exports the variable) can't switch on beside it and apply a second profile.
        let var = crate::vulkan::enable_var(t.rs_plan.vk_overlay);
        set_env(&mut out.env, &var, "1");
        if var != crate::vulkan::CLASSIC_ENABLE_VAR {
            set_env(&mut out.env, crate::vulkan::CLASSIC_ENABLE_VAR, "0");
        }
        if let Some(p) = &t.rs_plan.vk_conf {
            set_env(&mut out.env, "VKBASALT_CONFIG_FILE", &p.to_string_lossy());
        }
    } else if t.reshade && !(bgmod.is_some() && crate::goverlay::reshade_via_goverlay()) {
        // Morpheus's own ReShade library (GOverlay's ReShade isn't handling it). The wrapper being in
        // front for an FPS limit doesn't change that.
        if bgmod.is_some() && t.rs_plan.loader {
            // OptiScaler loads ReShade itself (ReShade64.dll), so only the shader compiler needs an override.
            crate::reshade::add_compiler_override(&mut out);
        } else {
            crate::reshade::add_to(&mut out, t.rs_plan.hook);
        }
    }

    // ---- mod DLLs in the game folder (winmm.dll, version.dll ...): native first ----
    crate::moddll::add_to(&mut out, &t.mod_dlls);

    // ---- Individual tweak env vars (GOverlay Tweaks → EnvVars tab) ----
    apply_tweaks(&mut out, &t.tweaks);

    // ---- AVX2 compatibility: innermost wrapper, so it goes in last ----
    if t.avx2_compat && crate::rcjit::valid_exe_name(&t.avx2_exe) {
        crate::rcjit::wrap(&mut out, &t.avx2_exe);
    }

    out
}

/// Adds a game's own options to the line: variables are set, `-x` / `+x` words go to the game, anything else is
/// a wrapper in front of it. An option with `%command%` says itself what goes where.
fn add_custom(out: &mut Resolved, rows: &[String]) {
    for row in rows {
        let Ok(p) = crate::options::parse(row) else { continue };
        let r = p.resolved;
        for (k, v) in &r.env {
            set_env(&mut out.env, k, v);
        }
        if r.words.is_empty() {
            continue;
        }
        if !out.has_command() {
            out.words.insert(0, options::PLACEHOLDER.into());
        }
        let at = out.words.iter().position(|w| w == options::PLACEHOLDER).unwrap_or(0);
        let (front, back) = match r.words.iter().position(|w| w == options::PLACEHOLDER) {
            Some(i) => (r.words[..i].to_vec(), r.words[i + 1..].to_vec()),
            None if r.words[0].starts_with(['-', '+']) => (Vec::new(), r.words),
            None => (r.words, Vec::new()),
        };
        out.words.splice(at..at, front);
        out.words.extend(back);
    }
}

fn apply_tweaks(out: &mut Resolved, tw: &Tweaks) {
    for (k, v) in tw.env_list() {
        set_env(&mut out.env, &k, &v);
    }
    // GameMode as wrapper
    if tw.gamemode && !out.words.iter().any(|w| w == "gamemoderun") {
        if out.has_command() {
            if let Some(i) = out.words.iter().position(|w| w == options::PLACEHOLDER) {
                out.words.insert(i, "gamemoderun".into());
            }
        } else {
            out.words.insert(0, options::PLACEHOLDER.into());
            out.words.insert(0, "gamemoderun".into());
        }
    }
}

/// The `WINEDLLOVERRIDES` value Morpheus will set for a game, empty when none. Only looks, changes nothing.
pub fn overrides_preview(global: &Resolved, key: &str, game_dir: Option<&std::path::Path>, t: &GameToggles) -> String {
    let mut t = t.clone();
    t.avx2_compat = false; // adds no overrides, and setting it up copies files
    let mut warnings = Vec::new();
    crate::vulkan::resolve_reshade(key, game_dir, &mut t, crate::vulkan::Mode::Preview, &mut warnings);
    crate::moddll::resolve(game_dir, &mut t, &mut warnings);
    // apply_toggles only asks whether GOverlay's wrapper is in front, to leave its ReShade to it
    let wrapper = (t.rs_plan.loader || crate::goverlay::reshade_via_goverlay()).then(|| std::path::Path::new("bgmod"));
    let r = apply_toggles(global, &t, wrapper, None);
    r.env.into_iter().find(|(k, _)| k == crate::reshade::OVERRIDES_VAR).map(|(_, v)| v).unwrap_or_default()
}

pub fn launch_line(global: &Resolved, t: &GameToggles, bgmod: Option<&std::path::Path>, mh_conf: Option<&std::path::Path>) -> String {
    let r = apply_toggles(global, t, bgmod, mh_conf);
    if r.is_empty() {
        String::new()
    } else {
        options::to_line(&r)
    }
}

pub fn format_fps(n: f64) -> String {
    if (n.fract()).abs() < 1e-9 {
        format!("{}", n as i64)
    } else {
        // trim trailing zeros
        let s = format!("{n:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

pub fn fps_label(fps: Option<f64>) -> String {
    match fps {
        None => "Off".into(),
        Some(n) if n == 0.0 => "Unlimited".into(),
        Some(n) => format!("{} FPS", format_fps(n)),
    }
}

fn set_env(env: &mut Vec<(String, String)>, key: &str, value: &str) {
    if let Some((_, v)) = env.iter_mut().find(|(k, _)| k == key) {
        *v = value.to_string();
    } else {
        env.push((key.to_string(), value.to_string()));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn three_limiters_and_old_saved_names() {
        let load = |v: &str| serde_json::from_str::<FpsMethod>(&format!("\"{v}\"")).unwrap();
        for v in ["live", "early", "gamescope"] {
            assert_eq!(load(v), FpsMethod::Live);
        }
        for v in ["live_late", "live_early", "late"] {
            assert_eq!(load(v), FpsMethod::LiveLate);
        }
        for v in ["live_hybrid", "live_middle", "live_smart"] {
            assert_eq!(load(v), FpsMethod::LiveHybrid);
        }
        assert_eq!(FpsMethod::PICKABLE.map(|m| m.pick_label()), ["Early", "Late", "Hybrid"]);
        assert_eq!(FpsMethod::PICKABLE.map(|m| m.live_word()), ["early", "late", "hybrid"]);
        assert_eq!(FpsMethod::LiveLate.after_click(FpsMethod::LiveLate), FpsMethod::Live);
        assert_eq!(limit_text(Some(57.0), FpsMethod::LiveHybrid), "57 hybrid\n");
    }

    #[test]
    fn live_is_the_default_and_gamescope_is_gone() {
        assert_eq!(serde_json::from_str::<FpsMethod>("\"live\"").unwrap(), FpsMethod::Live);
        assert_eq!(serde_json::from_str::<FpsMethod>("\"gamescope\"").unwrap(), FpsMethod::Live);
        assert_eq!(FpsMethod::default(), FpsMethod::Live);
        assert!(FpsMethod::ALL.iter().all(|m| m.label() != "Gamescope"));
    }

    #[test]
    fn live_method_gives_the_layer_its_file_and_leaves_mangohud_alone() {
        let t = GameToggles { fps: Some(59.94), ..Default::default() };
        assert!(!wants_mangohud(&t));
        let r = apply_toggles(&Resolved::default(), &t, None, Some(std::path::Path::new("/c/x.conf")));
        let get = |k: &str| r.env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("MORPHEUS_LIMITER"), Some("1"));
        assert_eq!(get("MORPHEUS_LIMIT_FILE"), Some("/c/x.limit"));
        assert_eq!(get("MANGOHUD"), None);
        assert_eq!(get("MORPHEUS_FPS"), None);
        // no cap: the layer is not loaded
        let r = apply_toggles(&Resolved::default(), &GameToggles::default(), None, None);
        assert!(!r.env.iter().any(|(k, _)| k == "MORPHEUS_LIMITER"));
    }

    #[test]
    fn ui_theme_defaults_to_oled_and_old_blue_value_reads_as_oled() {
        let old: SettingsData = serde_json::from_str("{}").unwrap();
        assert_eq!(old.ui_theme, UiTheme::Oled);
        let blue: SettingsData = serde_json::from_str("{\"ui_theme\":\"steam_helium\"}").unwrap();
        assert_eq!(blue.ui_theme, UiTheme::Oled);
    }

    use super::*;
    use crate::options::parse;

    #[test]
    fn apply_fps_decimal_and_toggles() {
        let base = parse("DXVK_ASYNC=1 %command%").unwrap().resolved;
        let t = GameToggles {
            fps: Some(59.94),
            fps_method: FpsMethod::LiveLate,
            reshade: true,
            upscaler: Upscaler::Optiscaler,
            vsync: Vsync::On, // MangoHud is loaded for VSync / graph settings, not for a cap
            ..Default::default()
        };
        let r = apply_toggles(&base, &t, None, Some(std::path::Path::new("/c/x.conf")));
        assert!(r.env.iter().any(|(k, v)| k == "MANGOHUD_CONFIGFILE" && v == "/c/x.conf"));
        assert!(!r.env.iter().any(|(k, _)| k == "MANGOHUD_CONFIG" || k == "MANGOHUD_FPS_LIMIT"));
        let r = apply_toggles(&base, &t, Some(std::path::Path::new("/d/bgmod")), Some(std::path::Path::new("/c/x.conf")));
        assert!(!r.env.iter().any(|(k, _)| k.starts_with("GOVERLAY_")));
        // bgmod owns MangoHud: no MANGOHUD=1 and no second config file on the line
        assert!(!r.env.iter().any(|(k, _)| k == "MANGOHUD" || k == "MANGOHUD_CONFIGFILE"));
        assert_eq!(r.words, ["/d/bgmod", "%command%"]);
    }

    #[test]
    fn wrapper_gets_the_settings_as_env() {
        let base = Resolved::default();
        let t = GameToggles { fps: Some(29.989), upscaler: Upscaler::HelixSr, ..Default::default() };
        let r = apply_toggles(&base, &t, Some(std::path::Path::new("/w/morpheus-gov")), None);
        let get = |k: &str| r.env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("MORPHEUS_FPS"), None); // the layer limits, not MangoHud
        assert_eq!(get("MORPHEUS_UPSCALER"), Some("helixsr"));
        assert_eq!(r.words, ["/w/morpheus-gov", "%command%"]);
        let r = apply_toggles(&base, &GameToggles { upscaler: Upscaler::Optiscaler, ..Default::default() }, Some(std::path::Path::new("/w/morpheus-gov")), None);
        assert!(!r.env.iter().any(|(k, _)| k == "MORPHEUS_FPS"));
    }

    #[test]
    fn a_cap_alone_needs_no_wrapper() {
        let t = GameToggles { fps: Some(60.0), ..Default::default() };
        assert!(!wants_mangohud(&t));
        assert!(!crate::goverlay::wants_wrapper(&t));
    }

    #[test]
    fn own_reshade_still_works_with_the_wrapper_in_front() {
        if crate::goverlay::reshade_via_goverlay() {
            return; // this machine has GOverlay's ReShade, which takes over: a different route
        }
        // FPS limit + ReShade (GOverlay's ReShade not installed): the wrapper is there for the
        // limit, ReShade still needs its DLL override. (0.8.8 dropped it.)
        let t = GameToggles { fps: Some(60.0), fps_method: FpsMethod::LiveLate, reshade: true, rs_plan: ReshadePlan { hook: crate::reshade::Hook::D3d9, ..Default::default() }, ..Default::default() };
        let r = apply_toggles(&Resolved::default(), &t, Some(std::path::Path::new("/w/morpheus-gov")), None);
        let get = |k: &str| r.env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("WINEDLLOVERRIDES"), Some("d3dcompiler_47=n;d3d9=n,b")); // the chosen hook, not always dxgi
        assert_eq!(get("MORPHEUS_RESHADE"), Some("0"));
        assert_eq!(get("ENABLE_VKBASALT"), None);
    }

    #[test]
    fn reshade_next_to_optiscaler_does_not_claim_dxgi() {
        if crate::goverlay::reshade_via_goverlay() {
            return; // this machine has GOverlay's ReShade, which takes over: a different route
        }
        let t = GameToggles {
            reshade: true,
            upscaler: Upscaler::Optiscaler,
            rs_plan: ReshadePlan { loader: true, ..Default::default() },
            ..Default::default()
        };
        let r = apply_toggles(&Resolved::default(), &t, Some(std::path::Path::new("/w/morpheus-gov")), None);
        let get = |k: &str| r.env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("WINEDLLOVERRIDES"), Some("d3dcompiler_47=n"));
        assert_eq!(get("MORPHEUS_UPSCALER"), Some("optiscaler"));
    }

    #[test]
    fn global_defaults_can_be_applied_to_every_game() {
        let mut s = Settings { path: std::path::PathBuf::from("/nonexistent/settings.json"), data: SettingsData::default() };
        s.data.defaults.fps = Some(60.0);
        s.data.defaults.reshade = true;
        s.data.defaults.reshade_method = ReshadeMethod::Vulkan;
        // a: own settings + its own exe name; b: already follows the defaults; c: different again
        s.data.games.insert("a".into(), GameToggles { fps: Some(30.0), avx2_compat: true, avx2_exe: "a.exe".into(), ..Default::default() });
        s.data.games.insert("c".into(), GameToggles { reshade: true, upscaler: Upscaler::DlssNr, ..Default::default() });
        let keys: Vec<String> = ["a", "b", "c"].iter().map(|k| k.to_string()).collect();
        let changed = s.apply_defaults_to(&keys, &|_| true);
        let names: Vec<&str> = changed.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names, ["a", "c"]); // b already matched
        assert_eq!(changed[0].1.fps, Some(30.0)); // what it had before
        for k in ["b", "c"] {
            assert_eq!(s.toggles_for(k), s.data.defaults);
            assert!(!s.data.games.contains_key(k)); // follows the defaults from now on
        }
        let a = s.toggles_for("a");
        assert_eq!((a.fps, a.reshade, a.reshade_method), (Some(60.0), true, ReshadeMethod::Vulkan));
        assert_eq!(a.avx2_exe, "a.exe"); // game-specific, kept
    }

    #[test]
    fn emulator_games_never_get_an_upscaler() {
        let mut s = Settings { path: std::path::PathBuf::from("/nonexistent/settings.json"), data: SettingsData::default() };
        s.data.defaults.upscaler = Upscaler::DlssNr;
        s.data.games.insert("local:emu-1".into(), GameToggles { upscaler: Upscaler::Optiscaler, ..Default::default() });
        assert_eq!(s.toggles_for("local:emu-1").upscaler, Upscaler::Off);
        assert_eq!(s.toggles_for("local:emu-2").upscaler, Upscaler::Off); // no entry: follows the defaults, minus the upscaler
        assert_eq!(s.toggles_for("steam:620").upscaler, Upscaler::DlssNr); // other games still follow them
    }

    #[test]
    fn injected_upscalers_only_go_to_games_that_support_them() {
        let mut s = Settings { path: std::path::PathBuf::from("/nonexistent/settings.json"), data: SettingsData::default() };
        s.data.defaults.upscaler = Upscaler::Optiscaler;
        s.data.defaults.fps = Some(60.0);
        // "own" has an upscaler of its own choosing and no support; "yes" supports it
        s.data.games.insert("own".into(), GameToggles { upscaler: Upscaler::HelixSr, ..Default::default() });
        let keys: Vec<String> = ["yes", "no", "own"].iter().map(|k| k.to_string()).collect();
        s.apply_defaults_to(&keys, &|k| k == "yes");
        assert_eq!(s.toggles_for("yes").upscaler, Upscaler::Optiscaler);
        assert_eq!(s.toggles_for("no").upscaler, Upscaler::Off); // only followed the defaults: stops at Off
        assert_eq!(s.toggles_for("own").upscaler, Upscaler::HelixSr); // its own choice is kept
        for k in ["yes", "no", "own"] {
            assert_eq!(s.toggles_for(k).fps, Some(60.0)); // everything else still applies
        }
        // Off needs no library: every game gets it
        s.data.defaults.upscaler = Upscaler::Off;
        s.apply_defaults_to(&keys, &|_| false);
        assert!(keys.iter().all(|k| s.toggles_for(k).upscaler == Upscaler::Off));
    }

    #[test]
    fn vulkan_route_uses_vkbasalt_and_no_dll_overrides() {
        let t = GameToggles {
            reshade: true,
            upscaler: Upscaler::HelixSr,
            rs_plan: ReshadePlan { vulkan: true, vk_conf: Some("/c/vk/game.conf".into()), ..Default::default() },
            ..Default::default()
        };
        let r = apply_toggles(&Resolved::default(), &t, Some(std::path::Path::new("/w/morpheus-gov")), None);
        let get = |k: &str| r.env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("ENABLE_VKBASALT"), Some("1"));
        assert_eq!(get("VKBASALT_CONFIG_FILE"), Some("/c/vk/game.conf"));
        assert_eq!(get("WINEDLLOVERRIDES"), None);
        assert_eq!(get("MORPHEUS_RESHADE"), Some("0")); // GOverlay's ReShade stays out of it
        assert_eq!(get("MORPHEUS_UPSCALER"), Some("helixsr")); // the upscaler still runs
        // ReShade off: none of it
        let r = apply_toggles(&Resolved::default(), &GameToggles { reshade: false, ..t.clone() }, Some(std::path::Path::new("/w/morpheus-gov")), None);
        assert!(!r.env.iter().any(|(k, _)| k == "ENABLE_VKBASALT" || k == "WINEDLLOVERRIDES"));
    }

    #[test]
    fn method_choice_is_saved_but_the_plan_is_not() {
        let t = GameToggles { reshade: true, reshade_method: ReshadeMethod::Vulkan, rs_plan: ReshadePlan { vulkan: true, ..Default::default() }, ..Default::default() };
        let json = serde_json::to_string(&t).unwrap();
        assert!(json.contains("\"reshade_method\":\"vulkan\""));
        assert!(!json.contains("rs_plan") && !json.contains("vk_conf"));
        let back: GameToggles = serde_json::from_str(&json).unwrap();
        assert_eq!(back.reshade_method, ReshadeMethod::Vulkan);
        assert_eq!(back.rs_plan, ReshadePlan::default());
        // old settings.json without the field
        let old: GameToggles = serde_json::from_str(r#"{"reshade":true}"#).unwrap();
        assert_eq!(old.reshade_method, ReshadeMethod::Auto);
        assert!(!GameToggles { reshade_method: ReshadeMethod::Dll, ..Default::default() }.is_empty());
    }

    #[test]
    fn settings_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        let mut s = Settings::load_from(path.clone());
        s.data.fps_presets.push(59.94);
        s.set_toggles(
            "steam:730",
            GameToggles {
                fps: Some(120.0),
                reshade: true,
                ..Default::default()
            },
        );
        s.save().unwrap();
        let s2 = Settings::load_from(path);
        assert!(s2.data.fps_presets.contains(&59.94));
        assert_eq!(s2.toggles_for("steam:730").fps, Some(120.0));
        assert!(s2.toggles_for("steam:730").reshade);
    }
}


/// Morpheus's own MangoHud config for one game (`~/.config/morpheus/mangohud/<key>.conf`).
pub fn mangohud_file(key: &str) -> PathBuf {
    let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' { c } else { '_' }).collect();
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/mangohud").join(format!("{safe}.conf"))
}

/// Sets (or removes, for `None`) the FPS limit in the game's Morpheus MangoHud file. The file is
/// seeded from the user's own `~/.config/MangoHud/MangoHud.conf` the first time, which is never
/// modified. Replaced atomically; MangoHud's inotify watcher reloads it in the running game.
pub fn write_mangohud_for(key: &str, t: &GameToggles) -> Result<PathBuf, String> {
    write_mangohud_conf(key, t.fps, t.fps_method, t.vsync, t.graph, false)
}

/// Same, but the file is on disk when this returns (a game is about to start and reads it).
pub fn write_mangohud_for_now(key: &str, t: &GameToggles) -> Result<PathBuf, String> {
    write_mangohud_conf(key, t.fps, t.fps_method, t.vsync, t.graph, true)
}

#[allow(dead_code)]
pub fn write_mangohud_file(key: &str, fps: Option<f64>, method: FpsMethod) -> Result<PathBuf, String> {
    write_mangohud_conf(key, fps, method, Vsync::Default, HudGraph::Default, true)
}

pub fn write_mangohud_conf(key: &str, fps: Option<f64>, method: FpsMethod, vsync: Vsync, graph: HudGraph, now: bool) -> Result<PathBuf, String> {
    write_limit_file(key, fps, method);
    let path = mangohud_file(key);
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let text = std::fs::read_to_string(&path).or_else(|_| {
        let global = dirs::config_dir().map(|d| d.join("MangoHud/MangoHud.conf"));
        Ok::<_, String>(global.and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default())
    })?;
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| {
            let s = l.trim();
            !(s.starts_with("fps_limit") || s.starts_with("# morpheus-fps") || s.starts_with("toggle_hud") || s.starts_with("# morpheus-hud-key"))
        })
        .map(String::from)
        .collect();
    trim_trailing_blank(&mut lines); // write_in_place pads with blank lines, don't let them pile up
    if let Some(k) = crate::hotkey::mangohud_toggle_text() {
        lines.push("# morpheus-hud-key".into());
        lines.push(format!("toggle_hud={k}"));
    }
    let lines = with_graph(with_vsync(lines, vsync), graph);
    let new = lines.join("\n") + "\n";
    if now {
        next_live_write(&path); // drops a pending second step of a live switch
        // Nothing changed: don't touch the file, so MangoHud isn't made to reload for no reason.
        // (trim_end: a shorter text is written padded with blank lines, which is the same config.)
        if std::fs::read_to_string(&path).is_ok_and(|cur| cur.trim_end() == new.trim_end()) {
            return Ok(path);
        }
        write_in_place_now(&path, &new).map_err(|e| e.to_string())?;
    } else {
        // Always hand the text to the paced writer, even when it equals what is on disk right now: an
        // older, different text may still be waiting there (60 -> 30 -> 60 within a second or two), and
        // only a newer entry replaces it. Without this the stale 30 was written (a pointless, wrong
        // reload of MangoHud in the game). The writer itself skips a write that matches the file.
        write_live(&path, new);
    }
    Ok(path)
}

/// The cap and method a MangoHud config loads (`None`: no cap; `fps_limit=0` counts as none).
fn loaded_limit(text: &str) -> Option<(&str, &str)> {
    let value = |key: &str| text.lines().rev().find_map(|l| l.trim().strip_prefix(key)?.trim_start().strip_prefix('=').map(str::trim));
    let fps = value("fps_limit").filter(|v| *v != "0")?;
    Some((fps, value("fps_limit_method").unwrap_or("late")))
}

/// MangoHud rebuilds its frame limiter on every config reload, and swapping Late <-> Early while that
/// limiter is busy can take the game down. So a live switch goes in two writes: first this one (cap off,
/// old method), and only once it is on disk the new one. `None`: no switch, `new` can be written as it is.
fn parked_step(existing: &str, new: &str) -> Option<String> {
    let (old_method, new_method) = (loaded_limit(existing)?.1, loaded_limit(new)?.1);
    if old_method == new_method {
        return None;
    }
    let lines: Vec<String> = new
        .lines()
        .map(|l| match l.trim() {
            s if s.starts_with("fps_limit_method") => format!("fps_limit_method={old_method}"),
            s if s.starts_with("fps_limit") => "fps_limit=0".into(),
            _ => l.into(),
        })
        .collect();
    Some(lines.join("\n") + "\n")
}

/// Newest live write per file, so an older second step never lands on top of a newer choice.
static LIVE_WRITES: std::sync::Mutex<Vec<(PathBuf, u64)>> = std::sync::Mutex::new(Vec::new());

fn next_live_write(path: &std::path::Path) -> u64 {
    let mut all = LIVE_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    match all.iter_mut().find(|(p, _)| p == path) {
        Some((_, n)) => {
            *n += 1;
            *n
        }
        None => {
            all.push((path.to_path_buf(), 1));
            1
        }
    }
}

/// A live change to a MangoHud config the running game watches, Late <-> Early switch included.
pub fn write_live(path: &std::path::Path, new: String) {
    let id = next_live_write(path);
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let Some(parked) = parked_step(&existing, &new) else {
        write_in_place(path, new);
        return;
    };
    write_in_place(path, parked.clone());
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        let current = || LIVE_WRITES.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(p, n)| *p == path && *n == id);
        // The paced writer decides when the first step lands; queueing the second earlier would replace it.
        for _ in 0..150 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if !current() {
                return;
            }
            if std::fs::read_to_string(&path).is_ok_and(|t| t.trim_end() == parked.trim_end()) {
                // the paced writer's minimum gap gives MangoHud time to load the uncapped step
                write_in_place(&path, new);
                return;
            }
        }
    });
}

pub fn trim_trailing_blank(lines: &mut Vec<String>) {
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
}

/// Overwrites a file keeping its inode, with ONE write and so ONE inotify event. MangoHud's watcher is
/// attached to the file itself: a tmp-file + rename swaps the inode out from under it, and a truncate +
/// write (or write + set_len) makes it reload two or three times per change, once on an empty or
/// half-written file. A few quick FPS changes then pile up reloads inside the running game and it freezes.
/// So the file is never truncated: a shorter text is padded with blank lines up to the old length, a
/// longer one just extends the file.
pub fn write_in_place_now(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let old_len = std::fs::metadata(path).map(|m| m.len() as usize).unwrap_or(0);
    let mut buf = text.as_bytes().to_vec();
    if buf.len() < old_len {
        buf.resize(old_len, b'\n');
    }
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(path)?;
    f.write_all(&buf)?;
    f.flush()
}

/// Pacing of live config writes. Every write makes MangoHud re-parse its config inside the running game
/// (in Proton, in every process that has MangoHud loaded), and that reload is not safe to repeat quickly:
/// a few reloads in a short time can corrupt its state and take the game down. So a pending write goes out
/// only when (a) the changes have stopped for WRITE_QUIET (or WRITE_MAX_WAIT passed), and (b) the previous
/// write to that same file was at least WRITE_MIN_GAP ago. Only the newest text is ever written.
const WRITE_QUIET: std::time::Duration = std::time::Duration::from_millis(1200);
const WRITE_MAX_WAIT: std::time::Duration = std::time::Duration::from_millis(4000);
const WRITE_MIN_GAP: std::time::Duration = std::time::Duration::from_millis(5000);

/// When a pending write may go out: after the quiet period (but never later than the max wait), and not
/// before the minimum gap since the last write to the same file has passed. The gap wins over the max wait.
fn write_due(first: std::time::Instant, last: std::time::Instant, last_write: Option<std::time::Instant>) -> std::time::Instant {
    let due = (last + WRITE_QUIET).min(first + WRITE_MAX_WAIT);
    match last_write {
        Some(w) => due.max(w + WRITE_MIN_GAP),
        None => due,
    }
}

/// Live config writes (FPS changes in a running game). Hands the text to a writer thread that keeps only
/// the newest text per file and writes it once the changes stop, so pressing LB/RB or a preset button
/// several times in a row reaches MangoHud as one reload, not one per press, and two reloads of the same
/// file are never closer than WRITE_MIN_GAP.
pub fn write_in_place(path: &std::path::Path, text: String) {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::{mpsc, OnceLock};
    use std::time::Instant;
    if cfg!(test) {
        let _ = write_in_place_now(path, &text); // tests read the file straight after
        return;
    }
    struct Pending {
        text: String,
        first: Instant,
        last: Instant,
    }
    static TX: OnceLock<mpsc::Sender<(PathBuf, String)>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<(PathBuf, String)>();
        std::thread::spawn(move || {
            let mut pending: HashMap<PathBuf, Pending> = HashMap::new();
            let mut last_write: HashMap<PathBuf, Instant> = HashMap::new();
            let mut open = true;
            loop {
                let got = if pending.is_empty() {
                    if !open {
                        return;
                    }
                    rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
                } else {
                    let next = pending.iter().map(|(p, e)| write_due(e.first, e.last, last_write.get(p).copied())).min().unwrap();
                    let wait = next.saturating_duration_since(Instant::now());
                    rx.recv_timeout(wait)
                };
                match got {
                    Ok((p, t)) => {
                        let now = Instant::now();
                        pending.entry(p).and_modify(|e| { e.text = t.clone(); e.last = now; }).or_insert(Pending { text: t, first: now, last: now });
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => open = false,
                }
                let now = Instant::now();
                let ready: Vec<PathBuf> = pending
                    .iter()
                    .filter(|(p, e)| !open || write_due(e.first, e.last, last_write.get(*p).copied()) <= now)
                    .map(|(p, _)| p.clone())
                    .collect();
                for p in ready {
                    let Some(e) = pending.remove(&p) else { continue };
                    if std::fs::read_to_string(&p).is_ok_and(|cur| cur.trim_end() == e.text.trim_end()) {
                        continue; // changed back to what is already there: no reload needed
                    }
                    if write_in_place_now(&p, &e.text).is_ok() {
                        last_write.insert(p, Instant::now());
                    }
                }
            }
        });
        tx
    });
    if tx.send((path.to_path_buf(), text.clone())).is_err() {
        let _ = write_in_place_now(path, &text); // writer thread gone: fall back to writing right away
    }
}

#[cfg(test)]
mod instant_tests {
    use super::*;

    #[test]
    fn a_games_own_choice_beats_the_global_one_and_is_dropped_when_equal() {
        let mut s = Settings::load_from(PathBuf::from("/nonexistent/morpheus-test-settings.json"));
        assert!(!s.instant_for("steam:1"));
        s.set_instant("steam:1", true);
        assert!(s.instant_for("steam:1") && !s.instant_for("steam:2"));
        s.data.instant_play = true;
        assert!(s.instant_for("steam:2"));
        s.set_instant("steam:1", true); // now equal to the global setting
        assert!(s.data.instant_games.is_empty());
        s.set_instant("steam:2", false);
        assert!(!s.instant_for("steam:2") && s.instant_for("steam:3"));
    }

    #[test]
    fn filters_survive_a_stale_settings_save() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        let stale = Settings::load_from(path.clone());
        let mut s = Settings::load_from(path.clone());
        s.data.only_installed = true;
        s.save_filters().unwrap();
        stale.save().unwrap();
        assert!(Settings::load_from(path).data.only_installed);
    }

    #[test]
    fn a_method_switch_uncaps_first() {
        let old = "fps_limit=60
fps_limit_method=early
";
        let new = "hud_compact
fps_limit=30
fps_limit_method=late
";
        assert_eq!(parked_step(old, new).as_deref(), Some("hud_compact
fps_limit=0
fps_limit_method=early
"));
        assert_eq!(parked_step(old, "fps_limit=30
fps_limit_method=early
"), None); // only the number
        assert_eq!(parked_step("hud_compact
", new), None); // nothing loaded
        assert_eq!(parked_step("fps_limit=0
fps_limit_method=early
", new), None); // already uncapped
        assert_eq!(parked_step(old, "hud_compact
"), None); // cap removed
    }

    #[test]
    fn old_settings_files_get_the_new_defaults() {
        let d: SettingsData = serde_json::from_str("{}").unwrap();
        assert!(d.scan_on_start && d.fetch_metadata && !d.instant_play && d.game_folders.is_empty());
    }
}

#[cfg(test)]
mod vsync_tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn vsync_block_is_replaced_and_removed() {
        let base = v(&["fps", "vsync=3", "hud_compact"]);
        let on = with_vsync(base.clone(), Vsync::Off);
        assert_eq!(on, v(&["fps", "hud_compact", "# morpheus-vsync", "vsync=1", "gl_vsync=0"]));
        let again = with_vsync(on.clone(), Vsync::Adaptive);
        assert_eq!(again, v(&["fps", "hud_compact", "# morpheus-vsync", "vsync=0", "gl_vsync=-1"]));
        let none = with_vsync(on, Vsync::Default);
        assert_eq!(none, v(&["fps", "hud_compact"]));
        // Default keeps the user's own lines
        assert_eq!(with_vsync(base.clone(), Vsync::Default), base);
    }

    #[test]
    fn graph_block_is_replaced_and_removed() {
        let base = v(&["fps", "histogram", "hud_compact"]);
        let dynamic = with_graph(base.clone(), HudGraph::Dynamic);
        assert_eq!(dynamic, v(&["fps", "hud_compact", "# morpheus-graph", "dynamic_frame_timing"]));
        let hist = with_graph(dynamic.clone(), HudGraph::Histogram);
        assert_eq!(hist, v(&["fps", "hud_compact", "# morpheus-graph", "histogram"]));
        assert_eq!(with_graph(hist, HudGraph::Default), v(&["fps", "hud_compact"]));
        // Default keeps the user's own lines
        assert_eq!(with_graph(base.clone(), HudGraph::Default), base);
        let t = GameToggles { graph: HudGraph::Dynamic, ..Default::default() };
        assert!(wants_mangohud(&t) && !t.is_empty());
        let g: GameToggles = serde_json::from_str("{}").unwrap();
        assert_eq!(g.graph, HudGraph::Default);
    }

    #[test]
    fn vsync_alone_asks_for_mangohud_and_old_files_load() {
        let t = GameToggles { vsync: Vsync::Mailbox, ..Default::default() };
        assert!(wants_mangohud(&t) && !t.is_empty());
        assert!(!wants_mangohud(&GameToggles::default()));
        let g: GameToggles = serde_json::from_str("{}").unwrap();
        assert_eq!(g.vsync, Vsync::Default);
        let r = apply_toggles(&Default::default(), &t, Some(std::path::Path::new("/x/morpheus-gov")), None);
        assert!(r.env.iter().any(|(k, val)| k == "MORPHEUS_VSYNC" && val == "mailbox"));
    }
}

#[cfg(test)]
mod audio_latency_tests {
    use super::*;

    #[test]
    fn off_by_default_and_not_saved() {
        let t = Tweaks::default();
        assert_eq!(t.audio_latency_ms, 0);
        assert!(t.is_empty());
        assert!(!t.env_list().iter().any(|(k, _)| k == "PULSE_LATENCY_MSEC"));
        assert!(!serde_json::to_string(&t).unwrap().contains("audio_latency_ms"));
    }

    #[test]
    fn sets_pulse_latency_and_counts_as_a_tweak() {
        let mut t = Tweaks::default();
        t.audio_latency_ms = 60;
        assert!(!t.is_empty());
        assert_eq!(t.active_count(), 1);
        assert!(t.env_list().contains(&("PULSE_LATENCY_MSEC".to_string(), "60".to_string())));
    }

    #[test]
    fn survives_a_save_and_old_files_still_load() {
        let mut t = Tweaks::default();
        t.audio_latency_ms = 90;
        let back: Tweaks = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(back.audio_latency_ms, 90);
        let old: Tweaks = serde_json::from_str("{}").unwrap();
        assert_eq!(old.audio_latency_ms, 0);
    }

    #[test]
    fn choices_start_with_default_and_are_sorted() {
        assert_eq!(AUDIO_LATENCY_CHOICES[0], 0);
        assert!(AUDIO_LATENCY_CHOICES.windows(2).all(|w| w[0] < w[1]));
    }
}

#[cfg(test)]
mod preset_tests {
    use super::*;

    #[test]
    fn rt_games_are_recognised() {
        assert!(needs_rt("Gears of War: E-Day"));
        assert!(needs_rt("DOOM: The Dark Ages"));
        assert!(needs_rt("Indiana Jones and the Great Circle\u{2122}"));
        assert!(!needs_rt("DOOM Eternal"));
    }

    #[test]
    fn every_preset_id_exists() {
        for p in POLARIS_PRESETS {
            for id in p.ids {
                assert!(TWEAK_DEFS.iter().any(|d| d.id == *id), "{id} is not a tweak");
            }
            assert!(p.audio_ms == 0 || AUDIO_LATENCY_CHOICES.contains(&p.audio_ms));
        }
    }

    #[test]
    fn applying_sets_the_tweaks_and_the_env() {
        let mut t = Tweaks::default();
        t.apply_preset(&POLARIS_PRESETS[0]);
        assert!(t.preset_is_on(&POLARIS_PRESETS[0]));
        assert!(t.gamemode && t.local_shader_cache && t.staging_shared_memory);
        let env = t.env_list();
        assert!(env.contains(&("mesa_glthread".to_string(), "true".to_string())));
        assert!(env.contains(&("PROTON_LOCAL_SHADER_CACHE".to_string(), "1".to_string())));
    }

    #[test]
    fn switching_presets_drops_the_old_ones_tweaks() {
        let mut t = Tweaks::default();
        t.apply_preset(&POLARIS_PRESETS[1]);
        assert_eq!(t.audio_latency_ms, 60);
        t.apply_preset(&POLARIS_PRESETS[3]); // Safe
        assert!(t.gamemode && t.local_shader_cache);
        assert!(!t.staging_shared_memory && !t.is_on("mesa_glthread"));
        assert_eq!(t.audio_latency_ms, 0);
        assert!(t.preset_is_on(&POLARIS_PRESETS[3]) && !t.preset_is_on(&POLARIS_PRESETS[0]));
    }

    #[test]
    fn other_tweaks_survive_and_clear_works() {
        let mut t = Tweaks::default();
        t.set("hdr", true);
        t.apply_preset(&POLARIS_PRESETS[0]);
        assert!(t.hdr);
        t.clear_presets();
        assert!(t.hdr && !t.gamemode && !t.is_on("mesa_glthread") && t.audio_latency_ms == 0);
        t.set("hdr", false);
        assert!(t.is_empty());
    }

    #[test]
    fn a_games_own_options_land_where_they_belong() {
        let t = GameToggles { custom: vec!["-windowed".into(), "A=1".into(), "gamemoderun".into(), "B=2 env %command% -x 'a b'".into()], ..Default::default() };
        let r = apply_toggles(&Resolved::default(), &t, None, None);
        assert_eq!(launch_line(&Resolved::default(), &t, None, None), crate::options::to_line(&r));
        assert_eq!(r.words, ["gamemoderun", "env", "%command%", "-windowed", "-x", "a b"]);
        assert_eq!(r.env.len(), 2);
    }
}

#[cfg(test)]
mod overlay_hotkey_tests {
    use super::*;

    #[test]
    fn overlay_hotkeys_are_reset_once_and_later_choices_stick() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("settings.json");
        std::fs::write(&p, "{}").unwrap();
        let mut s = Settings::load_from(p.clone());
        assert_eq!((s.data.window_hotkey.as_str(), s.data.pad_hotkey_window.as_str()), ("alt+grave", "Guide"));
        s.data.pad_hotkey_window = "Back+Start".into();
        s.save().unwrap();
        assert_eq!(Settings::load_from(p).data.pad_hotkey_window, "Back+Start");
    }
}
