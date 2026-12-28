//! Per-game RCJIT options (RuntimeCompatJIT, github.com/Sekhems/RuntimeCompatJIT).
//!
//! Self-contained: it only needs `serde` and `eframe` (egui), no other Morpheus module.
//! It owns three things:
//!   * `RcjitOpts`   - the per-game settings (serde, so it lives inside GameToggles)
//!   * ini handling  - writes those settings into `rcjit.ini` without touching other keys and
//!                     copies the `Profiles` folder next to the game's exe
//!   * `options_ui`  - an egui panel for the AVX2 tool window
//!
//! The default values are the config the author ships for Indiana Jones and the Great Circle
//! (game is told AVX1 only, `TheGreatCircle.json` profile forces its non-AVX2 code path).

use eframe::egui::{self, Color32, RichText};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;

pub const INI_NAME: &str = "rcjit.ini";
pub const PROFILES_DIR: &str = "Profiles";
/// The DLL's own default for BoostThreads.
pub const DEFAULT_BOOST_THREADS: &str = "audio;wwise;fmod;xaudio;mixer;ak::;sound";
/// DLL names, newest build first. `RuntimeCompatJIT.dll` is the author's current build (it knows
/// SpoofAvx2 / ForceSseProfiles); the older `RuCoJIT.dll` from the first zip ignores those keys.
pub const DLL_NAMES: [&str; 2] = ["RuntimeCompatJIT.dll", "RuCoJIT.dll"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RcjitOpts {
    /// Let Morpheus write these options into the game's rcjit.ini (and copy the profiles) at every
    /// launch. Off = leave the game's rcjit.ini exactly as it is.
    pub manage_ini: bool,
    /// Log=  (rcjit.log next to the DLL)
    pub log: bool,
    /// SpoofCpuid=  0 real CPU, 1 main exe, 2 only the listed sites
    pub spoof_cpuid: u8,
    /// SpoofAvx2=  true = tell the game AVX2 exists, false = it sees AVX1 only
    pub spoof_avx2: bool,
    /// SpoofDlls=  also spoof CPUID inside DLLs
    pub spoof_dlls: bool,
    /// SpoofSites=  RVAs of single CPUID instructions (mode 2)
    pub spoof_sites: String,
    /// ForceSseProfiles=  `;`-separated JSON profile names from Profiles\
    pub force_profiles: String,
    /// FmaMode=  0 exact (slow), 1 fast (two roundings), 2 closer via double
    pub fma_mode: u8,
    /// FastFmaDouble=
    pub fast_fma_double: bool,
    /// UdSkip=  skip an instruction that could not be emulated (can corrupt results)
    pub ud_skip: bool,
    /// EarlyInstall=
    pub early_install: bool,
    /// InlineHookIpfp=
    pub inline_hook_ipfp: bool,
    /// WorkerEnabled=
    pub worker: bool,
    /// MainCpuScan=
    pub main_cpu_scan: bool,
    /// BoostPriority=  0 off; the author uses 2
    pub boost_priority: u8,
    /// BoostUnnamedHotThread=
    pub boost_unnamed_hot_thread: bool,
    /// BoostThreads=  `;`-separated parts of thread names that BoostPriority applies to
    pub boost_threads: String,
    /// Diagnostics=  periodic thread / CPU-load lines in rcjit.log (shows the real thread names)
    pub diagnostics: bool,
    /// AudioProfile=  extra audio-thread and #UD statistics in rcjit.log
    pub audio_profile: bool,
    /// ResumeFallbackMs=
    pub resume_fallback_ms: u32,
    /// ShortJmp=  2-byte jumps where a normal one does not fit (needs the patched translator)
    pub short_jmp: bool,
    /// DropDeadInserts=  skip upper-register writes that are redone at once
    pub drop_dead_inserts: bool,
    /// FastVex=  translate common AVX2 operations with AVX1 only
    pub fast_vex: bool,
    /// Experimental=  try translator changes that are not proven yet
    pub experimental: bool,
}

impl Default for RcjitOpts {
    /// The author's Great Circle configuration ("Recommended").
    fn default() -> Self {
        RcjitOpts {
            manage_ini: true,
            log: true,
            spoof_cpuid: 1,
            spoof_avx2: false,
            spoof_dlls: false,
            spoof_sites: String::new(),
            force_profiles: "TheGreatCircle.json;AkConvolutionReverb.json".into(),
            fma_mode: 1,
            fast_fma_double: false,
            ud_skip: false,
            early_install: true,
            inline_hook_ipfp: true,
            worker: true,
            main_cpu_scan: true,
            boost_priority: 2,
            boost_unnamed_hot_thread: true,
            boost_threads: DEFAULT_BOOST_THREADS.into(),
            diagnostics: true,
            audio_profile: true,
            resume_fallback_ms: 15000,
            short_jmp: true,
            drop_dead_inserts: true,
            fast_vex: true,
            experimental: false,
        }
    }
}

/// For `skip_serializing_if`: nothing is saved while the options are the Recommended ones.
pub fn is_default(o: &RcjitOpts) -> bool {
    *o == RcjitOpts::default()
}

impl RcjitOpts {
    /// What the DLL does when a key is missing from rcjit.ini.
    pub fn dll_defaults() -> Self {
        RcjitOpts {
            manage_ini: true,
            log: true,
            spoof_cpuid: 1,
            spoof_avx2: true,
            spoof_dlls: false,
            spoof_sites: String::new(),
            force_profiles: String::new(),
            fma_mode: 1,
            fast_fma_double: false,
            ud_skip: false,
            early_install: false,
            inline_hook_ipfp: false,
            worker: false,
            main_cpu_scan: false,
            boost_priority: 0,
            boost_unnamed_hot_thread: false,
            boost_threads: DEFAULT_BOOST_THREADS.into(),
            diagnostics: true,
            audio_profile: true,
            resume_fallback_ms: 3000,
            short_jmp: true,
            drop_dead_inserts: true,
            fast_vex: true,
            experimental: false,
        }
    }

    /// The "Recommended" preset: the speed settings measured on an AVX1-only Xeon.
    pub fn recommended() -> Self {
        RcjitOpts {
            early_install: false,
            fast_fma_double: true,
            log: false,
            diagnostics: false,
            audio_profile: false,
            ..Self::default()
        }
    }

    /// The "Experimental" preset: Recommended plus translator changes that are still being tried.
    /// New, risky work is switched on by `experimental` only, so the other presets never get it.
    pub fn experimental() -> Self {
        RcjitOpts { experimental: true, ..Self::recommended() }
    }

    /// Key/value pairs this struct manages, in the order they are written.
    pub fn pairs(&self) -> Vec<(&'static str, String)> {
        let b = |v: bool| if v { "1" } else { "0" }.to_string();
        vec![
            ("Log", b(self.log)),
            ("WorkerEnabled", b(self.worker)),
            ("EarlyInstall", b(self.early_install)),
            ("InlineHookIpfp", b(self.inline_hook_ipfp)),
            ("MainCpuScan", b(self.main_cpu_scan)),
            ("ResumeFallbackMs", self.resume_fallback_ms.to_string()),
            ("SpoofCpuid", self.spoof_cpuid.min(2).to_string()),
            ("SpoofDlls", b(self.spoof_dlls)),
            ("SpoofAvx2", b(self.spoof_avx2)),
            ("SpoofSites", self.spoof_sites.trim().to_string()),
            ("ForceSseProfiles", self.force_profiles.trim().to_string()),
            ("SseProfileDir", format!(".\\{PROFILES_DIR}")),
            ("FmaMode", self.fma_mode.min(2).to_string()),
            ("FastFmaDouble", b(self.fast_fma_double)),
            ("UdSkip", b(self.ud_skip)),
            ("BoostPriority", self.boost_priority.to_string()),
            ("BoostThreads", self.boost_threads.trim().to_string()),
            ("BoostUnnamedHotThread", b(self.boost_unnamed_hot_thread)),
            ("Diagnostics", b(self.diagnostics)),
            ("AudioProfile", b(self.audio_profile)),
            ("ShortJmp", b(self.short_jmp)),
            ("DropDeadInserts", b(self.drop_dead_inserts)),
            ("FastVex", b(self.fast_vex)),
            ("Experimental", b(self.experimental)),
        ]
    }

    /// Read the managed keys out of an rcjit.ini text; missing keys keep the DLL's defaults.
    pub fn from_text(text: &str) -> Self {
        let mut o = Self::dll_defaults();
        let truthy = |v: &str| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on");
        for (k, v) in section_pairs(text, "rcjit") {
            match k.to_ascii_lowercase().as_str() {
                "log" => o.log = truthy(&v),
                "workerenabled" => o.worker = truthy(&v),
                "earlyinstall" => o.early_install = truthy(&v),
                "inlinehookipfp" => o.inline_hook_ipfp = truthy(&v),
                "maincpuscan" => o.main_cpu_scan = truthy(&v),
                "resumefallbackms" => o.resume_fallback_ms = v.parse().unwrap_or(o.resume_fallback_ms),
                "spoofcpuid" => o.spoof_cpuid = v.parse::<u8>().unwrap_or(o.spoof_cpuid).min(2),
                "spoofdlls" => o.spoof_dlls = truthy(&v),
                "spoofavx2" => o.spoof_avx2 = truthy(&v),
                "spoofsites" => o.spoof_sites = v,
                "forcesseprofiles" => o.force_profiles = v,
                "fmamode" => o.fma_mode = v.parse::<u8>().unwrap_or(o.fma_mode).min(2),
                "fastfmadouble" => o.fast_fma_double = truthy(&v),
                "udskip" => o.ud_skip = truthy(&v),
                "boostpriority" => o.boost_priority = v.parse().unwrap_or(o.boost_priority),
                "boostunnamedhotthread" => o.boost_unnamed_hot_thread = truthy(&v),
                "boostthreads" => o.boost_threads = v,
                "diagnostics" => o.diagnostics = truthy(&v),
                "audioprofile" => o.audio_profile = truthy(&v),
                "shortjmp" => o.short_jmp = truthy(&v),
                "dropdeadinserts" => o.drop_dead_inserts = truthy(&v),
                "fastvex" => o.fast_vex = truthy(&v),
                "experimental" => o.experimental = truthy(&v),
                _ => {}
            }
        }
        o
    }

    /// Short human summary for a status line.
    pub fn summary(&self) -> String {
        let avx = if self.spoof_avx2 { "AVX2 reported" } else { "AVX1 only" };
        let prof = if self.force_profiles.trim().is_empty() { "no profiles" } else { "SSE profiles on" };
        let exp = if self.experimental { ", experimental" } else { "" };
        format!("{avx}, {prof}, FMA mode {}{exp}", self.fma_mode)
    }

    /// The profile names as a list.
    pub fn profile_list(&self) -> Vec<String> {
        self.force_profiles
            .split(';')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }
}

// ------------------------------------------------------------------ ini text

/// Decode an ini file: UTF-8 (with or without BOM) or UTF-16 with a BOM.
pub fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let u: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&u);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let u: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&u);
    }
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(b).into_owned()
}

fn is_section(t: &str) -> Option<&str> {
    let t = t.trim();
    if t.starts_with('[') && t.ends_with(']') && t.len() >= 2 { Some(&t[1..t.len() - 1]) } else { None }
}

fn is_comment(t: &str) -> bool {
    t.starts_with(';') || t.starts_with('#')
}

/// All `key=value` pairs of a section (keys keep their spelling, values are trimmed).
pub fn section_pairs(text: &str, section: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut inside = false;
    for l in text.lines() {
        let t = l.trim();
        if let Some(name) = is_section(t) {
            inside = name.eq_ignore_ascii_case(section);
            continue;
        }
        if !inside || t.is_empty() || is_comment(t) {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            out.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    out
}

/// Set keys inside `[section]`, keeping every other line (comments, unknown keys) as it is.
/// Existing keys are replaced in place (a leading space on the key is fixed), missing keys are
/// appended at the end of the section; the section is created when absent.
pub fn set_keys(text: &str, section: &str, pairs: &[(&str, String)]) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();

    let mut start: Option<usize> = None;
    let mut end = lines.len();
    for (i, l) in lines.iter().enumerate() {
        if let Some(name) = is_section(l) {
            if name.eq_ignore_ascii_case(section) {
                if start.is_none() {
                    start = Some(i);
                }
            } else if start.is_some() {
                end = i;
                break;
            }
        }
    }
    let start = match start {
        Some(s) => s,
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("[{section}]"));
            end = lines.len();
            lines.len() - 1
        }
    };

    let mut seen: HashSet<&str> = HashSet::new();
    for line in lines.iter_mut().take(end).skip(start + 1) {
        let t = line.trim_start();
        if t.is_empty() || is_comment(t) {
            continue;
        }
        if let Some((k, _)) = t.split_once('=') {
            let key = k.trim();
            if let Some((name, val)) = pairs.iter().find(|(pk, _)| pk.eq_ignore_ascii_case(key)) {
                *line = format!("{name}={val}");
                seen.insert(name);
            }
        }
    }

    let mut at = end;
    while at > start + 1 && lines[at - 1].trim().is_empty() {
        at -= 1;
    }
    let missing: Vec<String> = pairs.iter().filter(|(k, _)| !seen.contains(k)).map(|(k, v)| format!("{k}={v}")).collect();
    lines.splice(at..at, missing);

    let mut s = lines.join(nl);
    s.push_str(nl);
    s
}

/// Merge the options into an existing rcjit.ini text.
pub fn merge_into(existing: &str, o: &RcjitOpts) -> String {
    let p = o.pairs();
    set_keys(existing, "rcjit", &p)
}

// ------------------------------------------------------------------ files

fn read_text(path: &Path) -> String {
    fs::read(path).map(|b| decode(&b)).unwrap_or_default()
}

/// Write the options into `<game_dir>/rcjit.ini`, keeping the rest of the file.
pub fn write_options(game_dir: &Path, o: &RcjitOpts) -> io::Result<()> {
    let path = game_dir.join(INI_NAME);
    let merged = merge_into(&read_text(&path), o);
    fs::write(path, merged)
}

/// Read the options currently in `<game_dir>/rcjit.ini` (None when there is no such file).
pub fn read_options(game_dir: &Path) -> Option<RcjitOpts> {
    let b = fs::read(game_dir.join(INI_NAME)).ok()?;
    Some(RcjitOpts::from_text(&decode(&b)))
}

/// Copy the profile JSON files into `<game_dir>/Profiles`. Uses `<src>/Profiles` or, if only the
/// repo's `Profiles.zip` is there, unpacks it with `unzip`. Returns how many files changed.
pub fn install_profiles(src: &Path, game_dir: &Path) -> io::Result<usize> {
    let mut from = src.join(PROFILES_DIR);
    let mut _tmp_guard: Option<std::path::PathBuf> = None;
    if !from.is_dir() {
        let zip = src.join("Profiles.zip");
        if !zip.is_file() {
            return Ok(0);
        }
        let tmp = std::env::temp_dir().join(format!("morpheus-rcjit-profiles-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp)?;
        let ok = Command::new("unzip").arg("-oq").arg(&zip).arg("-d").arg(&tmp).status().map(|s| s.success()).unwrap_or(false);
        if !ok {
            let _ = fs::remove_dir_all(&tmp);
            return Err(io::Error::other("could not unpack Profiles.zip (is `unzip` installed?)"));
        }
        from = if tmp.join(PROFILES_DIR).is_dir() { tmp.join(PROFILES_DIR) } else { tmp.clone() };
        _tmp_guard = Some(tmp);
    }
    let to = game_dir.join(PROFILES_DIR);
    fs::create_dir_all(&to)?;
    let mut n = 0;
    for e in fs::read_dir(&from)? {
        let p = e?.path();
        if !p.is_file() || p.extension().and_then(|x| x.to_str()).map(|x| x.eq_ignore_ascii_case("json")) != Some(true) {
            continue;
        }
        let dest = to.join(p.file_name().unwrap());
        let same = fs::read(&dest).ok().zip(fs::read(&p).ok()).is_some_and(|(a, b)| a == b);
        if !same {
            fs::copy(&p, &dest)?;
            n += 1;
        }
    }
    if let Some(t) = _tmp_guard {
        let _ = fs::remove_dir_all(t);
    }
    Ok(n)
}

/// True when the DLL file knows the SpoofAvx2 / ForceSseProfiles keys (the old RuCoJIT.dll build
/// does not, so those options would silently do nothing).
pub fn dll_knows_profiles(dll: &Path) -> bool {
    let Ok(b) = fs::read(dll) else { return false };
    let ascii = b"ForceSseProfiles";
    let wide: Vec<u8> = "ForceSseProfiles".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let has = |needle: &[u8]| b.windows(needle.len()).any(|w| w == needle);
    has(ascii) || has(&wide)
}

/// One call at launch time: writes the options into the game's rcjit.ini and copies the profiles.
/// Never fails hard; the returned warnings are for the user.
pub fn apply_to_game(src: &Path, game_dir: &Path, o: &RcjitOpts) -> Vec<String> {
    let mut warn = Vec::new();
    if !o.manage_ini {
        return warn;
    }
    if let Err(e) = write_options(game_dir, o) {
        warn.push(format!("rcjit.ini: {e}"));
    }
    let wants_new = !o.spoof_avx2 || !o.profile_list().is_empty();
    if wants_new {
        let dll = DLL_NAMES.iter().map(|n| game_dir.join(n)).find(|p| p.is_file());
        if let Some(dll) = dll {
            if !dll_knows_profiles(&dll) {
                warn.push(format!(
                    "{} is an older build: it ignores SpoofAvx2 and ForceSseProfiles. Put the newer RuntimeCompatJIT.dll in the rcjit folder.",
                    dll.file_name().and_then(|n| n.to_str()).unwrap_or("the DLL")
                ));
            }
        }
    }
    if !o.profile_list().is_empty() {
        match install_profiles(src, game_dir) {
            Ok(_) if !game_dir.join(PROFILES_DIR).is_dir() => {
                warn.push("no Profiles folder (or Profiles.zip) in the rcjit folder, so ForceSseProfiles has nothing to load".into());
            }
            Ok(_) => {}
            Err(e) => warn.push(format!("profiles: {e}")),
        }
    }
    warn
}

// ------------------------------------------------------------------ UI

/// The options panel. Returns true when something changed.
/// Width for a text field: what is left in the row, capped so an auto-sized window can't grow past the
/// screen (an infinite width made the window wider than the display and clipped its left side).
fn field_w(ui: &egui::Ui, reserve: f32) -> f32 {
    (ui.available_width().min(560.0) - reserve).clamp(140.0, 520.0)
}

pub fn options_ui(ui: &mut egui::Ui, o: &mut RcjitOpts) -> bool {
    let mut ch = false;

    ch |= ui
        .checkbox(&mut o.manage_ini, "Let Morpheus write these options into the game's rcjit.ini")
        .on_hover_text("On: rcjit.ini is updated at every launch (other keys and comments stay). Off: Morpheus never touches rcjit.ini, edit it by hand.")
        .changed();
    ui.add_enabled_ui(o.manage_ini, |ui| {
        ch |= options_body(ui, o);
    });
    ch
}

fn options_body(ui: &mut egui::Ui, o: &mut RcjitOpts) -> bool {
    let mut ch = false;

    ui.horizontal(|ui| {
        ui.label("Preset");
        if ui
            .button("Recommended")
            .on_hover_text("Fastest tested settings for CPUs without AVX2: all speed fixes and fast maths on, logging off. Untick the fast maths if you see odd physics or flickering.")
            .clicked()
        {
            *o = RcjitOpts::recommended();
            ch = true;
        }
        if ui
            .button("Original")
            .on_hover_text("The translator author's Great Circle config (the default): exact maths, logging on.")
            .clicked()
        {
            *o = RcjitOpts::default();
            ch = true;
        }
        if ui
            .button("Experimental")
            .on_hover_text("Recommended plus changes still being tried. It can crash or draw wrong; go back to Recommended if it does. Now testing: a faster index shuffle, and grouped patching during loading.")
            .clicked()
        {
            *o = RcjitOpts::experimental();
            ch = true;
        }
    });
    ui.label(RichText::new(o.summary()).small().weak());
    ui.add_space(4.0);

    ch |= ui
        .checkbox(&mut o.spoof_avx2, "Tell the game this CPU has AVX2")
        .on_hover_text("Off (recommended): the game sees AVX1 only and takes its non-AVX2 code path.\nOn: the translator has to cover every AVX2 instruction the game then uses. That coverage is incomplete and can break rendering.")
        .changed();

    ui.horizontal(|ui| {
        ui.label("Profiles");
        let r = ui
            .add(egui::TextEdit::singleline(&mut o.force_profiles).hint_text("TheGreatCircle.json;AkConvolutionReverb.json").desired_width(field_w(ui, 70.0)))
            .on_hover_text("ForceSseProfiles: verified byte patches from the Profiles folder, applied in memory only when the game's bytes match. Empty = none.");
        ch |= r.changed();
    });

    ui.horizontal(|ui| {
        ui.label("FMA mode");
        let label = match o.fma_mode {
            0 => "0 · exact (slow)",
            2 => "2 · closer, via double",
            _ => "1 · fast (default)",
        };
        egui::ComboBox::from_id_salt("rcjit_fma").selected_text(label).show_ui(ui, |ui| {
            ch |= ui.selectable_value(&mut o.fma_mode, 0, "0 · exact (slow)").changed();
            ch |= ui.selectable_value(&mut o.fma_mode, 1, "1 · fast (default)").changed();
            ch |= ui.selectable_value(&mut o.fma_mode, 2, "2 · closer, via double").changed();
        });
    });

    egui::CollapsingHeader::new("Advanced").id_salt("rcjit_adv").show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label("CPUID spoofing");
            let label = match o.spoof_cpuid {
                0 => "Real CPU (none)",
                2 => "Listed sites only",
                _ => "Main exe",
            };
            egui::ComboBox::from_id_salt("rcjit_cpuid").selected_text(label).show_ui(ui, |ui| {
                ch |= ui.selectable_value(&mut o.spoof_cpuid, 0, "Real CPU (none)").changed();
                ch |= ui.selectable_value(&mut o.spoof_cpuid, 1, "Main exe").changed();
                ch |= ui.selectable_value(&mut o.spoof_cpuid, 2, "Listed sites only").changed();
            });
        });
        if o.spoof_cpuid == 2 {
            ch |= ui
                .add(egui::TextEdit::singleline(&mut o.spoof_sites).hint_text("RVAs of CPUID instructions").desired_width(field_w(ui, 0.0)))
                .changed();
        }
        ch |= ui.checkbox(&mut o.spoof_dlls, "Also spoof CPUID inside DLLs").changed();
        ch |= ui.checkbox(&mut o.early_install, "Early install (hook the main exe's imports early)").changed();
        ch |= ui.checkbox(&mut o.inline_hook_ipfp, "Inline hook for IsProcessorFeaturePresent").changed();
        ch |= ui.checkbox(&mut o.worker, "Extra worker thread").changed();
        ch |= ui.checkbox(&mut o.main_cpu_scan, "Scan the main exe for CPU instructions").changed();
        ch |= ui.checkbox(&mut o.fast_fma_double, "Fast but not fused FMA (all forms)").on_hover_text("FastFmaDouble: much faster multiply-add maths, rounded very slightly differently. Untick if you see odd physics, flickering or crashes.").changed();
        ui.separator();
        ui.label(RichText::new("Speed fixes (need \"Build from source\")").strong());
        ch |= ui.checkbox(&mut o.fast_vex, "AVX-only translations").on_hover_text("FastVex: common AVX2 operations are done with your CPU's AVX instructions, without switching to old SSE ones. Helps CPUs like Sandy and Ivy Bridge.").changed();
        ch |= ui.checkbox(&mut o.short_jmp, "Short jumps for tight spots").on_hover_text("ShortJmp: stops some instructions from raising a slow exception every time they run.").changed();
        ch |= ui.checkbox(&mut o.drop_dead_inserts, "Skip repeated register writes").on_hover_text("DropDeadInserts: removes writes that are immediately overwritten.").changed();
        ui.separator();
        ch |= ui.checkbox(&mut o.log, "Write rcjit.log").changed();
        ui.separator();
        ui.label(RichText::new("Audio and threads (for crackling or desync)").strong());
        ui.horizontal(|ui| {
            ui.label("Thread boost");
            ch |= ui
                .add(egui::DragValue::new(&mut o.boost_priority).range(0..=3))
                .on_hover_text("BoostPriority: 0 = off. The author uses 2. Too high a priority for the audio thread can starve the game's other threads.")
                .changed();
            ui.label("Resume wait (ms)");
            ch |= ui
                .add(egui::DragValue::new(&mut o.resume_fallback_ms).range(0..=60000).speed(100.0))
                .on_hover_text("How long the DLL waits for the injector's resume notice. The author's ini uses 15000; an older injector may make the game wait this long at start.")
                .changed();
        });
        ui.horizontal(|ui| {
            ui.label("Boost threads named");
            ch |= ui
                .add(egui::TextEdit::singleline(&mut o.boost_threads).hint_text(DEFAULT_BOOST_THREADS).desired_width(field_w(ui, 190.0)))
                .on_hover_text("BoostThreads: parts of thread names, `;` separated. With Diagnostics on, rcjit.log lists the real thread names, so you can see whether the game's audio thread matches.")
                .changed();
            if ui.small_button("Reset").clicked() {
                o.boost_threads = DEFAULT_BOOST_THREADS.into();
                ch = true;
            }
        });
        ch |= ui.checkbox(&mut o.boost_unnamed_hot_thread, "Boost the unnamed hot audio thread (Wwise)").on_hover_text("BoostUnnamedHotThread: for Wwise, tries to find the audio thread when it has no name and the CPU is busy.").changed();
        ch |= ui.checkbox(&mut o.diagnostics, "Diagnostics (thread names and CPU load in rcjit.log)").changed();
        ch |= ui.checkbox(&mut o.audio_profile, "Audio profile (audio-thread and #UD statistics in rcjit.log)").changed();
        ui.separator();
        ch |= ui
            .checkbox(&mut o.ud_skip, "Skip instructions that fail to emulate (UdSkip)")
            .on_hover_text("The game keeps running but the skipped calculation gives wrong results. Not recommended.")
            .changed();
        if o.ud_skip {
            ui.colored_label(Color32::from_rgb(230, 170, 90), "UdSkip can corrupt rendering or audio. Leave it off unless you are debugging.");
        }
    });

    ch
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_the_authors_config() {
        let o = RcjitOpts::default();
        assert!(!o.spoof_avx2);
        assert_eq!(o.spoof_cpuid, 1);
        assert_eq!(o.profile_list(), vec!["TheGreatCircle.json", "AkConvolutionReverb.json"]);
        assert_eq!(o.resume_fallback_ms, 15000);
    }

    #[test]
    fn render_then_parse_round_trips() {
        for o in [RcjitOpts::default(), RcjitOpts::experimental(), RcjitOpts { spoof_cpuid: 2, spoof_sites: "0x1;0x2".into(), fma_mode: 2, ud_skip: true, ..RcjitOpts::default() }] {
            let text = merge_into("", &o);
            assert_eq!(RcjitOpts::from_text(&text), o, "text was:\n{text}");
        }
    }

    #[test]
    fn audio_keys_round_trip_and_default_to_the_dll_values() {
        let o = RcjitOpts { boost_threads: "xaudio;ak::".into(), diagnostics: false, audio_profile: false, ..RcjitOpts::default() };
        let text = merge_into("", &o);
        assert!(text.contains("BoostThreads=xaudio;ak::"));
        assert!(text.contains("Diagnostics=0"));
        assert_eq!(RcjitOpts::from_text(&text), o);
        assert_eq!(RcjitOpts::dll_defaults().boost_threads, DEFAULT_BOOST_THREADS);
        assert!(RcjitOpts::from_text("[rcjit]\n").diagnostics);
    }

    #[test]
    fn missing_keys_use_dll_defaults() {
        let o = RcjitOpts::from_text("[rcjit]\nLog=1\nSpoofCpuid=1\n");
        assert!(o.spoof_avx2, "the DLL reports AVX2 unless told otherwise");
        assert_eq!(o.resume_fallback_ms, 3000);
        assert!(o.force_profiles.is_empty());
    }

    #[test]
    fn merge_keeps_comments_and_unknown_keys() {
        let old = "; my notes\n[rcjit]\nLog=0\nScanExclude=denuvo;overlay\n; keep me\nSpoofAvx2=1\n\n[other]\nx=1\n";
        let out = merge_into(old, &RcjitOpts::default());
        assert!(out.contains("; my notes"));
        assert!(out.contains("; keep me"));
        assert!(out.contains("ScanExclude=denuvo;overlay"));
        assert!(out.contains("Log=1"), "{out}");
        assert!(out.contains("SpoofAvx2=0"));
        assert!(!out.contains("Log=0"));
        // new keys land inside [rcjit], before [other]
        let rc = out.find("[rcjit]").unwrap();
        let ot = out.find("[other]").unwrap();
        let ff = out.find("ForceSseProfiles=").unwrap();
        assert!(rc < ff && ff < ot, "{out}");
        assert!(out.contains("[other]\nx=1"));
    }

    #[test]
    fn leading_space_key_is_fixed_and_not_duplicated() {
        let out = merge_into("[rcjit]\n ForceSseProfiles=a.json\n", &RcjitOpts::default());
        assert_eq!(out.matches("ForceSseProfiles=").count(), 1);
        assert!(!out.contains(" ForceSseProfiles"));
    }

    #[test]
    fn crlf_is_kept() {
        let out = merge_into("[rcjit]\r\nLog=0\r\n", &RcjitOpts::default());
        assert!(out.contains("\r\n"));
        assert!(!out.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn section_is_created_when_absent() {
        let out = merge_into("; empty\n", &RcjitOpts::default());
        assert!(out.contains("[rcjit]\n"));
        assert!(out.contains("SpoofAvx2=0"));
    }

    #[test]
    fn utf16_ini_is_decoded() {
        let mut b = vec![0xFF, 0xFE];
        for u in "[rcjit]\nSpoofAvx2=0\n".encode_utf16() {
            b.extend_from_slice(&u.to_le_bytes());
        }
        assert!(!RcjitOpts::from_text(&decode(&b)).spoof_avx2);
    }

    #[test]
    fn write_and_read_back() {
        let d = tempfile::tempdir().unwrap();
        write_options(d.path(), &RcjitOpts::default()).unwrap();
        assert_eq!(read_options(d.path()).unwrap(), RcjitOpts::default());
        assert!(read_options(&d.path().join("nope")).is_none());
    }

    #[test]
    fn default_is_not_saved() {
        assert!(is_default(&RcjitOpts::default()));
        assert!(!is_default(&RcjitOpts::experimental()));
    }

    #[test]
    fn serde_keeps_missing_fields_recommended() {
        let o: RcjitOpts = serde_json::from_str(r#"{"spoof_avx2": true}"#).unwrap();
        assert!(o.spoof_avx2);
        assert!(o.manage_ini);
        assert_eq!(o.resume_fallback_ms, 15000);
        let back: RcjitOpts = serde_json::from_str(&serde_json::to_string(&o).unwrap()).unwrap();
        assert_eq!(back, o);
    }

    #[test]
    fn profiles_are_copied_once() {
        let src = tempfile::tempdir().unwrap();
        let game = tempfile::tempdir().unwrap();
        fs::create_dir(src.path().join("Profiles")).unwrap();
        fs::write(src.path().join("Profiles/TheGreatCircle.json"), b"{}").unwrap();
        fs::write(src.path().join("Profiles/READ_ME.txt"), b"x").unwrap();
        assert_eq!(install_profiles(src.path(), game.path()).unwrap(), 1);
        assert!(game.path().join("Profiles/TheGreatCircle.json").is_file());
        assert!(!game.path().join("Profiles/READ_ME.txt").exists());
        assert_eq!(install_profiles(src.path(), game.path()).unwrap(), 0);
    }

    #[test]
    fn profiles_from_zip_when_unzip_exists() {
        if Command::new("unzip").arg("-v").output().is_err() || Command::new("python3").arg("-V").output().is_err() {
            return; // tools missing on this machine
        }
        let src = tempfile::tempdir().unwrap();
        let game = tempfile::tempdir().unwrap();
        let code = "import zipfile,sys; z=zipfile.ZipFile(sys.argv[1],'w'); z.writestr('Profiles/TheGreatCircle.json','{}'); z.close()";
        let ok = Command::new("python3").arg("-c").arg(code).arg(src.path().join("Profiles.zip")).status().unwrap().success();
        assert!(ok);
        assert_eq!(install_profiles(src.path(), game.path()).unwrap(), 1);
        assert!(game.path().join("Profiles/TheGreatCircle.json").is_file());
    }

    #[test]
    fn no_profiles_anywhere_is_not_an_error() {
        let src = tempfile::tempdir().unwrap();
        let game = tempfile::tempdir().unwrap();
        assert_eq!(install_profiles(src.path(), game.path()).unwrap(), 0);
    }

    #[test]
    fn dll_support_check_finds_the_key() {
        let d = tempfile::tempdir().unwrap();
        let new = d.path().join("new.dll");
        let wide = d.path().join("wide.dll");
        let old = d.path().join("old.dll");
        fs::write(&new, b"xxForceSseProfilesxx").unwrap();
        let w: Vec<u8> = "ForceSseProfiles".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        fs::write(&wide, w).unwrap();
        fs::write(&old, b"SpoofCpuid only").unwrap();
        assert!(dll_knows_profiles(&new));
        assert!(dll_knows_profiles(&wide));
        assert!(!dll_knows_profiles(&old));
        assert!(!dll_knows_profiles(&d.path().join("missing.dll")));
    }

    #[test]
    fn apply_to_game_writes_ini_and_profiles() {
        let src = tempfile::tempdir().unwrap();
        let game = tempfile::tempdir().unwrap();
        fs::create_dir(src.path().join("Profiles")).unwrap();
        fs::write(src.path().join("Profiles/TheGreatCircle.json"), b"{}").unwrap();
        fs::write(game.path().join("RuntimeCompatJIT.dll"), b"..ForceSseProfiles..").unwrap();
        let w = apply_to_game(src.path(), game.path(), &RcjitOpts::default());
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(read_options(game.path()).unwrap(), RcjitOpts::default());
        assert!(game.path().join("Profiles/TheGreatCircle.json").is_file());
    }

    #[test]
    fn apply_to_game_warns_about_an_old_dll_and_missing_profiles() {
        let src = tempfile::tempdir().unwrap();
        let game = tempfile::tempdir().unwrap();
        fs::write(game.path().join("RuCoJIT.dll"), b"old build").unwrap();
        let w = apply_to_game(src.path(), game.path(), &RcjitOpts::default());
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[0].contains("older build"));
        assert!(w[1].contains("Profiles"));
    }

    #[test]
    fn manage_ini_off_touches_nothing() {
        let src = tempfile::tempdir().unwrap();
        let game = tempfile::tempdir().unwrap();
        fs::write(game.path().join(INI_NAME), "[rcjit]\nSpoofAvx2=1\n").unwrap();
        let o = RcjitOpts { manage_ini: false, ..RcjitOpts::default() };
        assert!(apply_to_game(src.path(), game.path(), &o).is_empty());
        assert_eq!(fs::read_to_string(game.path().join(INI_NAME)).unwrap(), "[rcjit]\nSpoofAvx2=1\n");
        assert!(!game.path().join(PROFILES_DIR).exists());
    }
}
