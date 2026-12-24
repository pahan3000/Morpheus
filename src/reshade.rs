//! Per-game ReShade for Windows games that run through Wine / Proton.
//!
//! How it works (same idea as reshade-steam-proton, written from scratch):
//! - A shared library in `~/.local/share/morpheus/reshade/` holds ReShade64.dll / ReShade32.dll,
//!   a native d3dcompiler_47.dll for each bitness, the shader repositories (merged into one
//!   `merged/` tree) and your presets.
//! - For a game, Morpheus symlinks the right ReShade DLL into the game folder under the name of
//!   the API it should hook (`dxgi.dll`, `d3d9.dll`, ...), plus the compiler DLL, the shader
//!   tree and a starter `ReShade.ini`.
//! - Wine only loads those DLLs when told to: `WINEDLLOVERRIDES=d3dcompiler_47=n;dxgi=n,b`.
//!   Local games get that variable automatically; for Steam games it is part of the launch line.
//!
//! Upscalers: OptiScaler also wants to be `dxgi.dll`, so with an OptiScaler-based upscaler on,
//! ReShade is not linked as `dxgi.dll` but as `ReShade64.dll` and OptiScaler loads it itself
//! (`LoadReshade=true` in `OptiScaler.ini`, the method OptiScaler documents).
//!
//! Not covered by the DLL: Vulkan-native Windows games and native Linux games. For Vulkan games
//! Morpheus uses vkBasalt instead (see `vulkan.rs`), which runs the same `.fx` shaders.

use crate::shaderimport;
use crate::library::{expand_tilde, Entry};
use crate::options::Resolved;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

pub const OVERRIDES_VAR: &str = "WINEDLLOVERRIDES";
const SHADER_LINK: &str = "Morpheus_shaders";
/// Written when `merge_shaders` has finished; the shader folders being newer than it means a rebuild is due.
const MERGE_STAMP: &str = ".merged";
const PRESET_FILE: &str = "ReShadePreset.ini";
const PRESET_LINK: &str = "Morpheus_presets";
/// `GameReshade::preset` value meaning "leave this game's own preset alone".
pub const OWN_PRESET: &str = "@own";

/// Which API's DLL name ReShade takes in the game folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hook {
    #[default]
    Dxgi,
    D3d9,
    OpenGl32,
    Ddraw,
    D3d8,
    Dinput8,
}

impl Hook {
    pub const ALL: [Hook; 6] = [Hook::Dxgi, Hook::D3d9, Hook::OpenGl32, Hook::Ddraw, Hook::D3d8, Hook::Dinput8];

    pub fn dll(self) -> &'static str {
        match self {
            Hook::Dxgi => "dxgi",
            Hook::D3d9 => "d3d9",
            Hook::OpenGl32 => "opengl32",
            Hook::Ddraw => "ddraw",
            Hook::D3d8 => "d3d8",
            Hook::Dinput8 => "dinput8",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Hook::Dxgi => "Direct3D 10 / 11 / 12  (dxgi)",
            Hook::D3d9 => "Direct3D 9  (d3d9)",
            Hook::OpenGl32 => "OpenGL  (opengl32)",
            Hook::Ddraw => "DirectDraw / Direct3D 7  (ddraw)",
            Hook::D3d8 => "Direct3D 8  (d3d8)",
            Hook::Dinput8 => "Fallback via input  (dinput8)",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameReshade {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub hook: Hook,
    /// The hook was picked by hand in ReShade setup. Otherwise it follows the game's exe (a saved hook
    /// other than dxgi counts as picked by hand: settings from before this field existed).
    #[serde(default)]
    pub hook_manual: bool,
    /// Folder that holds the game's .exe. Empty = work it out.
    #[serde(default)]
    pub exe_dir: String,
    /// Preset file name in the library; empty = follow the global preset; `@own` = the game's own.
    #[serde(default)]
    pub preset: String,
    /// vkBasalt preset (file in `vkbasalt-presets`) picked for this game. Empty = `preset` / global.
    #[serde(default)]
    pub vk_preset: String,
}

impl GameReshade {
    /// The DLL name ReShade takes: the hand-picked one, else what the exe points to, else the saved one.
    pub fn resolved_hook(&self, api: Api) -> Hook {
        match api {
            Api::Hook(h) if !self.hook_manual && self.hook == Hook::Dxgi => h,
            _ => self.hook,
        }
    }
}

// ---------------------------------------------------------------- per-game settings file

pub struct ReshadeStore {
    path: PathBuf,
    games: BTreeMap<String, GameReshade>,
}

impl ReshadeStore {
    pub fn default_path() -> PathBuf {
        dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/reshade.json")
    }

    pub fn load() -> Self {
        Self::load_from(Self::default_path())
    }

    pub fn load_from(path: PathBuf) -> Self {
        let games = fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Self { path, games }
    }

    pub fn get(&self, key: &str) -> GameReshade {
        self.games.get(key).cloned().unwrap_or_default()
    }

    pub fn set(&mut self, key: &str, cfg: GameReshade) -> std::io::Result<()> {
        if cfg == GameReshade::default() {
            self.games.remove(key);
        } else {
            self.games.insert(key.to_string(), cfg);
        }
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(&self.games)?)?;
        fs::rename(tmp, &self.path)
    }
}

// ---------------------------------------------------------------- the shared library

#[derive(Debug, Clone)]
pub struct Library {
    pub root: PathBuf,
}

impl Library {
    pub fn default_root() -> PathBuf {
        dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/reshade")
    }

    pub fn open() -> Self {
        Self { root: Self::default_root() }
    }

    pub fn reshade_dll(&self, bits: u32) -> PathBuf {
        self.root.join(if bits == 32 { "ReShade32.dll" } else { "ReShade64.dll" })
    }

    pub fn compiler_dll(&self, bits: u32) -> PathBuf {
        self.root.join(if bits == 32 { "d3dcompiler_47_32.dll" } else { "d3dcompiler_47_64.dll" })
    }

    pub fn repos_dir(&self) -> PathBuf {
        self.root.join("shaders")
    }

    pub fn merged_dir(&self) -> PathBuf {
        self.root.join("merged")
    }

    /// What the Windows ReShade DLL sees in a game: `merged/` with CShade's `cMath.fxh` patched (some versions define
    /// `CMath_Med3_FLT1` twice, so every CShade effect failed with "redefinition", 30 errors per launch). The
    /// originals are never changed: everything else in here is a link into `merged/`.
    pub fn dll_shaders_dir(&self) -> PathBuf {
        self.root.join("merged-dll")
    }

    /// Earlier versions added a "Fake HDR" preset on their own. Takes it out once; presets are the user's choice.
    pub fn remove_seeded_presets(&self) {
        for (marker, name) in [(".seeded-fakehdr-rcas", "Fake HDR + RCAS.ini"), (".seeded-fakehdr", "Fake HDR + CAS.ini")] {
            let marker = self.root.join(marker);
            if marker.exists() {
                let _ = fs::remove_file(self.presets_dir().join(name));
                let _ = fs::remove_file(marker);
            }
        }
    }

    pub fn presets_dir(&self) -> PathBuf {
        self.root.join("presets")
    }

    pub fn version(&self) -> Option<String> {
        fs::read_to_string(self.root.join("version.txt")).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    /// Everything a game needs is present.
    /// Rebuilds `merged/` when something in the shader folders is newer than it (files imported or
    /// copied in by hand since the last merge), so every shader is there when a game starts.
    pub fn refresh_shaders_if_stale(&self) -> bool {
        fn newest(dir: &Path, depth: u32) -> Option<std::time::SystemTime> {
            let mut best = fs::metadata(dir).and_then(|m| m.modified()).ok();
            for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.file_name() == ".git" {
                    continue;
                }
                let p = e.path();
                let m = e.metadata().ok();
                let t = if p.is_dir() && depth > 0 && !e.file_type().map(|t| t.is_symlink()).unwrap_or(false) { newest(&p, depth - 1) } else { m.and_then(|m| m.modified().ok()) };
                best = best.max(t);
            }
            best
        }
        let merged = fs::metadata(self.merged_dir().join(MERGE_STAMP)).and_then(|m| m.modified()).ok();
        let stale = match (merged, newest(&self.repos_dir(), 6)) {
            (Some(m), Some(r)) => r > m,
            (None, _) => true,
            _ => false,
        };
        stale && self.repos_dir().is_dir() && merge_shaders(self).is_ok()
    }

    pub fn has_shader_repo(&self, name: &str) -> bool {
        self.repos_dir().join(name).join(".git").is_dir()
    }

    pub fn is_installed(&self) -> bool {
        [32, 64].iter().all(|&b| self.reshade_dll(b).is_file() && self.compiler_dll(b).is_file()) && self.merged_dir().join("Shaders").is_dir()
    }

    /// Preset file names (`*.ini`) in the library, sorted.
    pub fn presets(&self) -> Vec<String> {
        let mut out: Vec<String> = fs::read_dir(self.presets_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_file())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.to_ascii_lowercase().ends_with(".ini"))
            .collect();
        out.sort_by_key(|n| n.to_ascii_lowercase());
        out
    }


    /// "Load every effect at start": ReShade compiles (and allocates for) the whole shader library instead of only the
    /// effects that are switched on. Off by default.
    pub fn compile_all(&self) -> bool {
        self.root.join("compile_all.txt").is_file()
    }

    pub fn set_compile_all(&self, on: bool) -> std::io::Result<()> {
        let f = self.root.join("compile_all.txt");
        if on {
            fs::create_dir_all(&self.root)?;
            fs::write(f, "1")
        } else {
            let _ = fs::remove_file(f);
            Ok(())
        }
    }

    pub fn custom_dir(&self) -> PathBuf {
        self.repos_dir().join("custom")
    }

    /// Number of shader/texture files you imported (the `custom` repo).
    pub fn custom_file_count(&self) -> usize {
        fn count(p: &Path) -> usize {
            fs::read_dir(p).into_iter().flatten().flatten().map(|e| if e.path().is_dir() { count(&e.path()) } else { 1 }).sum()
        }
        count(&self.custom_dir())
    }

    fn global_file(&self) -> PathBuf {
        self.root.join("global_preset.txt")
    }

    /// The preset every game follows unless it picks its own. None when unset or the file is gone.
    pub fn global_preset(&self) -> Option<String> {
        let n = fs::read_to_string(self.global_file()).ok()?.trim().to_string();
        (!n.is_empty() && self.presets_dir().join(&n).is_file()).then_some(n)
    }

    pub fn set_global_preset(&self, name: Option<&str>) -> std::io::Result<()> {
        match name {
            Some(n) => {
                fs::create_dir_all(&self.root)?;
                fs::write(self.global_file(), n)
            }
            None => {
                let _ = fs::remove_file(self.global_file());
                Ok(())
            }
        }
    }

    pub fn vk_presets_dir(&self) -> PathBuf {
        self.root.join("vkbasalt-presets")
    }

    pub fn vk_presets(&self) -> Vec<String> {
        let mut out: Vec<String> = fs::read_dir(self.vk_presets_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_file())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| is_vk_preset(n))
            .collect();
        out.sort_by_key(|n| n.to_ascii_lowercase());
        out
    }

    /// vkBasalt's own global preset. None = it follows the ReShade one.
    pub fn vk_global_preset(&self) -> Option<String> {
        let n = fs::read_to_string(self.root.join("vkbasalt_global.txt")).ok()?.trim().to_string();
        (!n.is_empty() && self.vk_presets_dir().join(&n).is_file()).then_some(n)
    }

    pub fn set_vk_global_preset(&self, name: Option<&str>) -> std::io::Result<()> {
        let f = self.root.join("vkbasalt_global.txt");
        match name {
            Some(n) => {
                fs::create_dir_all(&self.root)?;
                fs::write(f, n)
            }
            None => {
                let _ = fs::remove_file(f);
                Ok(())
            }
        }
    }

    pub fn remove_vk_preset(&self, name: &str) -> Result<(), String> {
        if name.contains('/') || name.contains("..") {
            return Err("bad preset name".into());
        }
        fs::remove_file(self.vk_presets_dir().join(name)).map_err(|e| e.to_string())?;
        if self.vk_global_preset().is_none() {
            let _ = self.set_vk_global_preset(None);
        }
        Ok(())
    }

    /// Adds one `.ini` / `.conf`, or every one directly inside a folder.
    pub fn import_vk_presets(&self, src: &Path) -> Result<Vec<String>, String> {
        let files: Vec<PathBuf> = if src.is_dir() {
            fs::read_dir(src).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect()
        } else {
            vec![src.to_path_buf()]
        };
        let mut out = Vec::new();
        for f in files {
            let Some(name) = f.file_name().and_then(|n| n.to_str()) else { continue };
            if f.is_file() && is_vk_preset(name) {
                fs::create_dir_all(self.vk_presets_dir()).map_err(|e| e.to_string())?;
                fs::copy(&f, self.vk_presets_dir().join(name)).map_err(|e| e.to_string())?;
                out.push(name.to_string());
            }
        }
        if out.is_empty() {
            return Err("no .ini or .conf preset there".into());
        }
        Ok(out)
    }

    /// The preset a game ends up with: its own pick, else the global one.
    pub fn effective_preset(&self, cfg: &GameReshade) -> Option<String> {
        match cfg.preset.as_str() {
            "" => self.global_preset(),
            OWN_PRESET => None,
            n => self.presets_dir().join(n).is_file().then(|| n.to_string()),
        }
    }

    pub fn remove_preset(&self, name: &str) -> Result<(), String> {
        if name.contains('/') || name.contains("..") {
            return Err("bad preset name".into());
        }
        fs::remove_file(self.presets_dir().join(name)).map_err(|e| e.to_string())?;
        if self.global_preset().is_none() {
            let _ = fs::remove_file(self.global_file()); // it pointed at the file just removed
        }
        Ok(())
    }

    /// Adds preset `.ini` files: one file, or every `.ini` directly inside a folder.
    pub fn import_presets(&self, src: &Path) -> Result<Vec<String>, String> {
        if src.is_dir() {
            let mut out = Vec::new();
            for e in fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
                if e.path().is_file() && e.file_name().to_string_lossy().to_ascii_lowercase().ends_with(".ini") {
                    out.push(self.import_preset(&e.path())?);
                }
            }
            if out.is_empty() {
                return Err("no .ini presets in that folder".into());
            }
            Ok(out)
        } else {
            Ok(vec![self.import_preset(src)?])
        }
    }

    /// Adds shaders to your own shader folder (`shaders/custom`) and rebuilds the merged tree
    /// every game links to. Takes a folder, an archive (.zip/.7z/.rar/.tar.*) or a single
    /// `.fx`/`.fxh` file; archives inside are opened too, and presets go to the preset library.
    /// A newer file replaces one of the same name, identical ones are left alone.
    pub fn import_shaders(&self, src: &Path) -> Result<String, String> {
        if !src.exists() {
            return Err(format!("{} doesn't exist", src.display()));
        }
        let tmp = self.root.join("tmp-import");
        let _ = fs::remove_dir_all(&tmp);
        let result = self.import_from(src, &tmp);
        let _ = fs::remove_dir_all(&tmp);
        result
    }

    fn import_from(&self, src: &Path, tmp: &Path) -> Result<String, String> {
        let is_archive = |p: &Path| {
            let e = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            ["zip", "7z", "rar", "tar", "gz", "xz", "bz2", "zst"].contains(&e.as_str())
        };
        let unpack = |from: &Path, to: &Path| -> Result<(), String> {
            let z = seven_zip().ok_or("need 7z (package 7zip) to open archives")?;
            fs::create_dir_all(to).map_err(|e| e.to_string())?;
            let ok = Command::new(z).arg("x").arg("-y").arg(format!("-o{}", to.display())).arg(from)
                .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
                .status().map_err(|e| e.to_string())?.success();
            ok.then_some(()).ok_or_else(|| format!("could not open {}", from.display()))
        };

        let mut plan = shaderimport::Plan::default();
        let mut unopened = 0;
        if src.is_file() && !is_archive(src) {
            let e = src.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            if e != "fx" && e != "fxh" {
                return Err("pick a folder, an archive or an .fx file".into());
            }
            plan.files.push((src.to_path_buf(), "Shaders", src.file_name().unwrap_or_default().into()));
        } else {
            let from = if src.is_dir() {
                src.to_path_buf()
            } else {
                let to = tmp.join("main");
                unpack(src, &to)?;
                // a .tar.gz opens into a .tar first
                to
            };
            let mut roots = vec![from.clone()];
            for (i, inner) in shaderimport::walk(&from).into_iter().filter(|p| is_archive(p)).enumerate() {
                let to = tmp.join(format!("inner{i}"));
                match unpack(&inner, &to) {
                    Ok(()) => roots.push(to),
                    Err(_) => unopened += 1,
                }
            }
            for r in roots {
                let p = shaderimport::plan(&r);
                plan.files.extend(p.files);
                plan.presets.extend(p.presets);
            }
        }

        let (mut added, mut replaced, mut same) = (0, 0, 0);
        for (from, kind, rel) in &plan.files {
            let base = shaderimport::join_nocase(&self.custom_dir(), Path::new(kind));
            fs::create_dir_all(&base).map_err(|e| e.to_string())?;
            let to = shaderimport::join_nocase(&base, rel);
            let existed = to.is_file();
            if existed && fs::read(&to).ok() == fs::read(from).ok() {
                same += 1;
                continue;
            }
            if let Some(d) = to.parent() {
                fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            let _ = fs::remove_file(&to);
            fs::copy(from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
            if existed {
                replaced += 1;
            } else {
                added += 1;
            }
        }
        let presets = plan.presets.iter().filter(|p| self.import_preset(p).is_ok()).count();
        if added + replaced + same + presets == 0 {
            return Err("found no shaders, textures or presets in there".into());
        }
        merge_shaders(self).map_err(|e| format!("copied, but rebuilding the shader folder failed: {e}"))?;
        let mut msg = format!("{added} added, {replaced} replaced, {same} already there, {presets} presets");
        if unopened > 0 {
            msg += &format!(", {unopened} inner archives couldn't be opened");
        }
        Ok(format!("{msg}. {}", shaderimport::report(&self.merged_dir().join("Shaders"))))
    }

    /// Copies a preset file into the library (an `.ini` produced by ReShade).
    pub fn import_preset(&self, source: &Path) -> Result<String, String> {
        let name = source.file_name().and_then(|n| n.to_str()).ok_or("that path has no file name")?.to_string();
        if !name.to_ascii_lowercase().ends_with(".ini") {
            return Err("a preset is an .ini file".into());
        }
        if !source.is_file() {
            return Err(format!("{} is not a file", source.display()));
        }
        fs::create_dir_all(self.presets_dir()).map_err(|e| e.to_string())?;
        fs::copy(source, self.presets_dir().join(&name)).map_err(|e| e.to_string())?;
        Ok(name)
    }
}

fn is_vk_preset(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".ini") || n.ends_with(".conf")
}

// ---------------------------------------------------------------- reading the game's exe

/// 32 or 64, from the PE header; None when the file isn't a Windows executable.
pub fn exe_bits(path: &Path) -> Option<u32> {
    let mut f = fs::File::open(path).ok()?;
    let mut dos = [0u8; 64];
    f.read_exact(&mut dos).ok()?;
    if &dos[..2] != b"MZ" {
        return None;
    }
    let pe = u32::from_le_bytes(dos[60..64].try_into().ok()?) as u64;
    f.seek(SeekFrom::Start(pe)).ok()?;
    let mut hdr = [0u8; 6];
    f.read_exact(&mut hdr).ok()?;
    if &hdr[..4] != b"PE\0\0" {
        return None;
    }
    match u16::from_le_bytes([hdr[4], hdr[5]]) {
        0x014c => Some(32),
        0x8664 | 0xaa64 => Some(64),
        _ => None,
    }
}

/// Case-insensitive search for each needle anywhere in the file (first `limit` bytes).
fn find_strings(path: &Path, needles: &[&str], limit: u64) -> Vec<bool> {
    let lowered: Vec<Vec<u8>> = needles.iter().map(|n| n.to_ascii_lowercase().into_bytes()).collect();
    let mut found = vec![false; needles.len()];
    let Ok(f) = fs::File::open(path) else { return found };
    let mut f = f.take(limit);
    let keep = lowered.iter().map(Vec::len).max().unwrap_or(0);
    let mut carry: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; 4 << 20];
    loop {
        let n = match f.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let mut hay = std::mem::take(&mut carry);
        hay.extend_from_slice(&buf[..n]);
        hay.make_ascii_lowercase();
        for (i, needle) in lowered.iter().enumerate() {
            if !found[i] && !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle.as_slice()) {
                found[i] = true;
            }
        }
        let start = hay.len().saturating_sub(keep);
        carry = hay[start..].to_vec();
    }
    found
}

/// A best guess at which graphics API the game uses, from the DLL names inside its exe
/// (and `UnityPlayer.dll` next to it). Only a guess: the window lets you change it.
#[allow(dead_code)] // kept for its tests; guess_api is what the launch path uses
pub fn guess_hook(exe: &Path) -> Option<Hook> {
    const NAMES: [&str; 8] = ["d3d12.dll", "d3d11.dll", "d3d10", "dxgi.dll", "d3d9.dll", "opengl32.dll", "ddraw.dll", "d3d8.dll"];
    let mut files = vec![exe.to_path_buf()];
    if let Some(unity) = exe.parent().map(|d| d.join("UnityPlayer.dll")).filter(|p| p.is_file()) {
        files.push(unity);
    }
    let mut seen = [false; NAMES.len()];
    for f in files {
        for (s, hit) in seen.iter_mut().zip(find_strings(&f, &NAMES, 256 << 20)) {
            *s |= hit;
        }
    }
    let any = |r: std::ops::Range<usize>| seen[r].iter().any(|&b| b);
    if any(0..4) {
        Some(Hook::Dxgi)
    } else if seen[4] {
        Some(Hook::D3d9)
    } else if seen[5] {
        Some(Hook::OpenGl32)
    } else if seen[6] {
        Some(Hook::Ddraw)
    } else if seen[7] {
        Some(Hook::D3d8)
    } else {
        None
    }
}

const SKIP_DIRS: [&str; 9] = ["_commonredist", "redist", "redistributables", "directx", "easyanticheat", "battleye", "__installer", "engine", "crashreporter"];
const SKIP_FILES: [&str; 11] = ["unins", "crashhandler", "crashreport", "unitycrash", "vc_redist", "vcredist", "dxsetup", "dotnet", "setup", "installer", "uninstall"];

fn collect_exes(dir: &Path, depth: u32, out: &mut Vec<(u64, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            if depth > 0 && !SKIP_DIRS.contains(&name.as_str()) {
                collect_exes(&path, depth - 1, out);
            }
        } else if name.ends_with(".exe") && !SKIP_FILES.iter().any(|s| name.contains(s)) {
            out.push((meta.len(), path));
        }
    }
}

/// The game's main executable: the biggest real-looking .exe within a few levels.
pub fn find_game_exe(install_dir: &Path) -> Option<PathBuf> {
    let mut exes = Vec::new();
    collect_exes(install_dir, 4, &mut exes);
    exes.retain(|(_, p)| exe_bits(p).is_some());
    exes.into_iter().max_by_key(|(size, _)| *size).map(|(_, p)| p)
}

/// The exe path in a local game's command, if there is one (`wine /games/x/game.exe`).
fn exe_from_command(command: &str, args: &str, workdir: &str) -> Option<PathBuf> {
    let whole = expand_tilde(command.trim());
    if whole.is_file() && whole.to_string_lossy().to_ascii_lowercase().ends_with(".exe") {
        return Some(whole);
    }
    let mut tokens = shlex::split(command).unwrap_or_default();
    tokens.extend(shlex::split(args).unwrap_or_default());
    let base = (!workdir.trim().is_empty()).then(|| expand_tilde(workdir.trim()));
    tokens.iter().filter(|t| t.to_ascii_lowercase().ends_with(".exe")).find_map(|t| {
        let p = expand_tilde(t);
        let p = if p.is_relative() { base.as_ref()?.join(p) } else { p };
        p.is_file().then_some(p)
    })
}

/// What kind of graphics API a game's exe points to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Api {
    /// Imports Vulkan and none of the Direct3D / OpenGL / DirectDraw DLLs: a Vulkan-native game.
    /// A ReShade DLL has nothing to hook there.
    Vulkan,
    Hook(Hook),
    Unknown,
}

/// Like `guess_hook`, but also spots Vulkan-native games. `dxgi.dll` alone doesn't count as
/// Direct3D: Vulkan engines load it to list monitors.
pub fn guess_api(exe: &Path) -> Api {
    const NAMES: [&str; 9] = ["d3d12.dll", "d3d11.dll", "d3d10", "dxgi.dll", "d3d9.dll", "opengl32.dll", "ddraw.dll", "d3d8.dll", "vulkan-1.dll"];
    let mut files = vec![exe.to_path_buf()];
    if let Some(unity) = exe.parent().map(|d| d.join("UnityPlayer.dll")).filter(|p| p.is_file()) {
        files.push(unity);
    }
    let mut seen = [false; NAMES.len()];
    for f in files {
        for (s, hit) in seen.iter_mut().zip(find_strings(&f, &NAMES, 128 << 20)) {
            *s |= hit;
        }
    }
    api_from_seen(&seen)
}

/// `seen` is in the order of `NAMES` in `guess_api`.
fn api_from_seen(seen: &[bool; 9]) -> Api {
    let direct = seen[0] || seen[1] || seen[2] || seen[4] || seen[5] || seen[6] || seen[7];
    if seen[8] && !direct {
        Api::Vulkan
    } else if seen[0] || seen[1] || seen[2] || seen[3] {
        Api::Hook(Hook::Dxgi)
    } else if seen[4] {
        Api::Hook(Hook::D3d9)
    } else if seen[5] {
        Api::Hook(Hook::OpenGl32)
    } else if seen[6] {
        Api::Hook(Hook::Ddraw)
    } else if seen[7] {
        Api::Hook(Hook::D3d8)
    } else {
        Api::Unknown
    }
}

/// Where the ReShade files go, and which exe decides the bitness.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub dir: PathBuf,
    pub exe: Option<PathBuf>,
}

pub fn resolve_target(entry: &Entry, cfg: &GameReshade) -> Result<Target, String> {
    let manual = cfg.exe_dir.trim();
    if !manual.is_empty() {
        let dir = expand_tilde(manual);
        if !dir.is_dir() {
            return Err(format!("{} is not a folder", dir.display()));
        }
        let exe = find_game_exe(&dir);
        return Ok(Target { dir, exe });
    }
    match entry {
        Entry::Steam(g) => {
            let exe = find_game_exe(&g.install_dir).ok_or("could not find the game's .exe; set the folder by hand")?;
            Ok(Target { dir: exe.parent().map(Path::to_path_buf).unwrap_or_else(|| g.install_dir.clone()), exe: Some(exe) })
        }
        Entry::Local(g) => {
            let exe = exe_from_command(&g.command, &g.args, &g.workdir)
                .ok_or("this game's command has no .exe path; set the folder by hand")?;
            Ok(Target { dir: exe.parent().map(Path::to_path_buf).ok_or("exe has no folder")?, exe: Some(exe) })
        }
    }
}

// ---------------------------------------------------------------- DLL overrides

/// `d3dcompiler_47=n;dxgi=n,b`
pub fn overrides_for(hook: Hook) -> String {
    format!("d3dcompiler_47=n;{}=n,b", hook.dll())
}

/// Adds our entries to an existing `WINEDLLOVERRIDES` value without touching entries the user
/// already wrote for the same DLL.
pub fn merge_overrides(existing: &str, ours: &str) -> String {
    let mut parts: Vec<String> = existing.split(';').map(str::trim).filter(|p| !p.is_empty()).map(String::from).collect();
    let names = |entry: &str| -> Vec<String> {
        entry.split_once('=').map(|(n, _)| n).unwrap_or(entry).split(',').map(|s| s.trim().to_string()).collect()
    };
    for entry in ours.split(';').filter(|p| !p.is_empty()) {
        let wanted = names(entry);
        let already = parts.iter().any(|p| names(p).iter().any(|n| wanted.contains(n)));
        if !already {
            parts.push(entry.to_string());
        }
    }
    parts.join(";")
}

/// Puts the override into the variables a launch will use.
pub fn add_to(resolved: &mut Resolved, hook: Hook) {
    let ours = overrides_for(hook);
    match resolved.env.iter_mut().find(|(k, _)| k == OVERRIDES_VAR) {
        Some(slot) => slot.1 = merge_overrides(&slot.1, &ours),
        None => resolved.env.push((OVERRIDES_VAR.to_string(), ours)),
    }
}

/// Only the shader-compiler override (ReShade loaded by OptiScaler needs no DLL-name override).
pub fn add_compiler_override(resolved: &mut Resolved) {
    let ours = "d3dcompiler_47=n";
    match resolved.env.iter_mut().find(|(k, _)| k == OVERRIDES_VAR) {
        Some(slot) => slot.1 = merge_overrides(&slot.1, ours),
        None => resolved.env.push((OVERRIDES_VAR.to_string(), ours.to_string())),
    }
}

// ---------------------------------------------------------------- installing into a game folder

fn link_target(path: &Path) -> Option<PathBuf> {
    fs::read_link(path).ok()
}

fn is_ours(path: &Path, lib: &Library) -> bool {
    link_target(path).map(|t| t.starts_with(&lib.root)).unwrap_or(false)
}

/// Makes `path` a symlink to `target`. Replaces a link of ours; never replaces anything else.
fn put_link(lib: &Library, target: &Path, path: &Path) -> Result<bool, String> {
    if path.symlink_metadata().is_ok() {
        if is_ours(path, lib) {
            fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
        } else {
            return Ok(false); // something else lives there
        }
    }
    std::os::unix::fs::symlink(target, path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}


/// A search path that is GOverlay's own copy of the shaders. Morpheus's library already holds those shaders, so
/// leaving it in the list shows every effect twice in ReShade and compiles every effect twice at game start.
fn is_goverlay_shader_path(p: &str) -> bool {
    let l = p.to_ascii_lowercase().replace('/', "\\");
    l.contains("goverlay") && l.contains("reshade")
}

/// The search path list with Morpheus's folder first, without GOverlay's copy of the shaders and without repeats.
fn clean_search_paths(old: &str, link: &str) -> String {
    let mut out: Vec<String> = vec![link.to_string()];
    for p in old.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let same = |o: &String| o.eq_ignore_ascii_case(p);
        if p.contains(SHADER_LINK) || is_goverlay_shader_path(p) || out.iter().any(same) {
            continue;
        }
        out.push(p.to_string());
    }
    out.join(",")
}

/// Puts Morpheus's shader folders into a ReShade.ini that was there already, keeping its other paths (but not
/// GOverlay's copy of the same shaders), and sets "compile only the enabled effects" the way Settings → ReShade says.
fn ensure_search_paths(ini: &Path) -> bool {
    let Ok(mut text) = fs::read_to_string(ini) else { return false };
    if !text.to_ascii_uppercase().contains("[GENERAL]") {
        return false; // not a settings file ReShade wrote
    }
    let mut changed = false;
    for (key, sub) in [("EffectSearchPaths", "Shaders"), ("TextureSearchPaths", "Textures")] {
        let old = text.lines().find_map(|l| l.trim().strip_prefix(key)?.trim_start().strip_prefix('=')).unwrap_or("").trim().to_string();
        let link = format!(".\\{SHADER_LINK}\\{sub}\\**");
        // Morpheus's own entry may already be there (with its own spelling); keep that one.
        let own = old.split(',').map(str::trim).find(|p| p.contains(SHADER_LINK)).map(str::to_string).unwrap_or(link);
        let new = clean_search_paths(&old, &own);
        if new != old {
            text = ini_set_anywhere(&text, "GENERAL", key, &new);
            changed = true;
        }
    }
    // "Compile only the enabled effects" (SkipLoadingDisabledEffects=1) is the default: with the whole library
    // loaded, ReShade builds every effect's textures and pipelines, which is slow and can freeze a game on a
    // weaker GPU. Settings → ReShade can switch it off ("Load every effect at start").
    let want = if Library::open().compile_all() { "0" } else { "1" };
    let skip = text.lines().find_map(|l| l.trim().strip_prefix("SkipLoadingDisabledEffects")?.trim_start().strip_prefix('=')).map(|v| v.trim().to_string());
    if skip.as_deref() != Some(want) {
        text = ini_set_anywhere(&text, "GENERAL", "SkipLoadingDisabledEffects", want);
        changed = true;
    }
    changed && fs::write(ini, text).is_ok()
}

/// Marks ReShade's first-run tutorial as finished in a ReShade.ini that was there already.
fn skip_tutorial(ini: &Path) {
    let Ok(text) = fs::read_to_string(ini) else { return };
    if !text.contains('[') {
        return; // not a settings file
    }
    let new = ini_set_anywhere(&text, "OVERLAY", "TutorialProgress", "4");
    if new != text {
        let _ = fs::write(ini, new);
    }
}

/// Points `PresetPath` in a game's ReShade.ini at `value` (None: back to the game's own file,
/// only if it currently points at a Morpheus preset link).
fn patch_preset_path(ini: &Path, value: Option<&str>) {
    let Ok(text) = fs::read_to_string(ini) else { return };
    let crlf = text.contains("\r\n");
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let idx = lines.iter().position(|l| l.trim_start().starts_with("PresetPath="));
    let ours = idx.map(|i| lines[i].contains(PRESET_LINK)).unwrap_or(false);
    let new = match value {
        Some(v) => format!("PresetPath=.\\{PRESET_LINK}\\{v}"),
        None if ours => format!("PresetPath=.\\{PRESET_FILE}"),
        None => return,
    };
    match idx {
        Some(i) => {
            if lines[i] == new {
                return;
            }
            lines[i] = new;
        }
        None => match lines.iter().position(|l| l.trim().eq_ignore_ascii_case("[GENERAL]")) {
            Some(g) => lines.insert(g + 1, new),
            None => {
                lines.insert(0, "[GENERAL]".into());
                lines.insert(1, new);
            }
        },
    }
    let sep = if crlf { "\r\n" } else { "\n" };
    let _ = fs::write(ini, lines.join(sep) + sep);
}

pub fn ini_template() -> String {
    // Relative paths: ReShade resolves them against the folder the DLL sits in.
    [
        "[GENERAL]",
        &format!("EffectSearchPaths=.\\{SHADER_LINK}\\Shaders\\**"),
        &format!("TextureSearchPaths=.\\{SHADER_LINK}\\Textures\\**"),
        &format!("PresetPath=.\\{PRESET_FILE}"),
        "IntermediateCachePath=C:\\users\\steamuser\\Temp",
        &format!("SkipLoadingDisabledEffects={}", if Library::open().compile_all() { 0 } else { 1 }),
        "",
        "[INPUT]",
        "KeyOverlay=36,0,0,0",
        "KeyScreenshot=44,0,0,0",
        "InputProcessing=2",
        "",
        "[OVERLAY]",
        "TutorialProgress=4",
        "SaveWindowState=0",
        "",
    ]
    .join("\r\n")
}

/// How ReShade gets loaded next to an upscaler.
#[derive(Debug, Clone, Default)]
pub struct Loader {
    /// OptiScaler loads ReShade (`ReShade64.dll` + `LoadReshade=true`) instead of ReShade being a
    /// proxy DLL of its own.
    pub on: bool,
    /// An `OptiScaler.ini` to start from when the game folder has none yet.
    pub seed: Option<PathBuf>,
    /// OptiScaler was moved to another proxy name than ReShade's hook: an OptiScaler DLL still sitting
    /// under the hook name is the old deploy and may be replaced (bgmod puts it back under its new name).
    pub replace_opti: bool,
}

/// OptiScaler / HelixSR with a proxy DLL name other than ReShade's hook name.
pub fn opti_moved(t: &crate::settings::GameToggles, hook: Hook) -> bool {
    matches!(t.upscaler, crate::settings::Upscaler::Optiscaler | crate::settings::Upscaler::HelixSr)
        && t.opti.proxy_dll.as_deref().is_some_and(|d| !d.eq_ignore_ascii_case(&format!("{}.dll", hook.dll())))
}

/// The original ReShade can't be loaded by OptiScaler as `ReShade64.dll` on Linux, so ReShade keeps its own hook DLL
/// (dxgi.dll, d3d9.dll ...) and OptiScaler moves out of its way: `winmm.dll` when its proxy name (default dxgi.dll)
/// is the one ReShade hooks. None when there is nothing to move.
pub fn opti_proxy_for_dll(t: &crate::settings::GameToggles, hook: Hook) -> Option<&'static str> {
    if !matches!(t.upscaler, crate::settings::Upscaler::Optiscaler | crate::settings::Upscaler::HelixSr) {
        return None;
    }
    let opti = t.opti.proxy_dll.as_deref().map(str::trim).filter(|d| !d.is_empty()).unwrap_or("dxgi.dll");
    opti.eq_ignore_ascii_case(&format!("{}.dll", hook.dll())).then_some("winmm.dll")
}

/// The name OptiScaler looks for.
fn loader_dll(bits: u32) -> &'static str {
    if bits == 32 { "ReShade32.dll" } else { "ReShade64.dll" }
}

/// Sets `key=value` wherever `key` already is in an ini; otherwise adds it under `[section]`
/// (creating the section). Keeps the file's line endings.
pub fn ini_set_anywhere(text: &str, section: &str, key: &str, value: &str) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let mut sec_end: Option<usize> = None;
    let mut cur = String::new();
    for i in 0..lines.len() {
        let t = lines[i].trim().to_string();
        if t.starts_with('[') && t.ends_with(']') {
            cur = t[1..t.len() - 1].trim().to_string();
            if cur.eq_ignore_ascii_case(section) {
                sec_end = Some(i + 1);
            }
            continue;
        }
        if t.starts_with(';') || t.starts_with('#') {
            continue;
        }
        if let Some((k, _)) = t.split_once('=') {
            if k.trim().eq_ignore_ascii_case(key) {
                lines[i] = format!("{}={}", k.trim(), value);
                return lines.join(nl) + nl;
            }
        }
        if cur.eq_ignore_ascii_case(section) && !t.is_empty() {
            sec_end = Some(i + 1);
        }
    }
    let new = format!("{key}={value}");
    match sec_end {
        Some(i) => lines.insert(i, new),
        None => {
            if lines.last().map(|l| !l.trim().is_empty()).unwrap_or(false) {
                lines.push(String::new());
            }
            lines.push(format!("[{section}]"));
            lines.push(new);
        }
    }
    lines.join(nl) + nl
}

/// Tells OptiScaler to load `ReShade64.dll`. Returns a note for the user.
fn enable_optiscaler_loader(dir: &Path, seed: Option<&Path>, dll: &str) -> Result<String, String> {
    let ini = dir.join("OptiScaler.ini");
    let (text, seeded) = match fs::read_to_string(&ini) {
        Ok(t) => (t, false),
        Err(_) => match seed.and_then(|s| fs::read_to_string(s).ok()) {
            Some(t) => (t, true),
            None => return Ok("OptiScaler.ini isn't in the game folder yet: start the game once with the upscaler on, then launch again".into()),
        },
    };
    let mut new = ini_set_anywhere(&text, "Plugins", "LoadReshade", "true");
    // Newer builds (and GOverlay's bgmod) use a [ReShade] section instead: Enabled + Path.
    if crate::optiini::has_section(&new, "ReShade") {
        new = crate::optiini::set(&new, "ReShade", "Enabled", "true");
        new = crate::optiini::set(&new, "ReShade", "Path", dll);
    }
    if new == text && !seeded {
        return Ok(String::new());
    }
    fs::write(&ini, new).map_err(|e| format!("{}: {e}", ini.display()))?;
    Ok("set LoadReshade=true in OptiScaler.ini".into())
}

/// Links the ReShade files into the game folder. Safe to run again. Returns notes for the user.
/// `apply_preset` also copies the chosen library preset over the game's `ReShadePreset.ini`.
pub fn install(lib: &Library, target: &Target, cfg: &GameReshade, apply_preset: bool, loader: &Loader) -> Result<Vec<String>, String> {
    if !lib.is_installed() {
        return Err("ReShade isn't downloaded yet (ReShade… window, Download)".into());
    }
    let dir = &target.dir;
    let mut notes = Vec::new();
    let bits = target.exe.as_deref().and_then(exe_bits).unwrap_or_else(|| {
        notes.push("exe not found, assuming 64-bit".to_string());
        64
    });

    // A different API picked earlier, or the other way of loading: drop our old DLL links.
    let keep_hook = (!loader.on).then_some(cfg.hook);
    for h in Hook::ALL.into_iter().filter(|h| Some(*h) != keep_hook) {
        let p = dir.join(format!("{}.dll", h.dll()));
        if is_ours(&p, lib) {
            let _ = fs::remove_file(p);
        }
    }
    for n in ["ReShade64.dll", "ReShade32.dll"] {
        let p = dir.join(n);
        if (!loader.on || n != loader_dll(bits)) && is_ours(&p, lib) {
            let _ = fs::remove_file(p);
        }
    }
    let hook_dll = if loader.on { dir.join(loader_dll(bits)) } else { dir.join(format!("{}.dll", cfg.hook.dll())) };
    if loader.replace_opti && !loader.on && hook_dll.symlink_metadata().is_ok() && !is_ours(&hook_dll, lib) && crate::goverlay::looks_like_upscaler_proxy(&hook_dll) {
        // The old OptiScaler deploy under the name ReShade now takes.
        if fs::remove_file(&hook_dll).is_ok() {
            notes.push(format!("removed OptiScaler's old {} (bgmod deploys it under its new name at launch)", cfg.hook.dll()));
        }
    }
    if !put_link(lib, &lib.reshade_dll(bits), &hook_dll)? {
        let what = if crate::goverlay::looks_like_upscaler_proxy(&hook_dll) { "an OptiScaler / upscaler DLL" } else { "a DLL that isn't ReShade or OptiScaler" };
        return Err(format!("{} already exists and is {what}, not from Morpheus. Move it away first (or give ReShade another hook name in ReShade setup).", hook_dll.display()));
    }
    if loader.on {
        match enable_optiscaler_loader(dir, loader.seed.as_deref(), loader_dll(bits))? {
            n if n.is_empty() => {}
            n => notes.push(n),
        }
    }
    if !put_link(lib, &lib.compiler_dll(bits), &dir.join("d3dcompiler_47.dll"))? {
        notes.push("the game has its own d3dcompiler_47.dll, left in place".into());
    }
    if !put_link(lib, &shader_link_target(lib), &dir.join(SHADER_LINK))? {
        return Err(format!("{} exists and is not a Morpheus link", dir.join(SHADER_LINK).display()));
    }
    let ini = dir.join("ReShade.ini");
    if ini.symlink_metadata().is_err() {
        fs::write(&ini, ini_template()).map_err(|e| format!("{}: {e}", ini.display()))?;
        notes.push("created ReShade.ini".into());
    } else if ensure_search_paths(&ini) {
        notes.push("added Morpheus's shader folder to ReShade.ini".into());
    }
    skip_tutorial(&ini);
    // The game gets its own copy of the chosen preset (`Morpheus_presets/<name>` in the game folder). It is made once
    // and then left alone, so values changed in the ReShade menu stay for every later launch and never leak into
    // other games or into the stored preset. Delete the copy to start over from the stored preset.
    let _ = apply_preset;
    match lib.effective_preset(cfg) {
        Some(name) => {
            let pdir = dir.join(PRESET_LINK);
            // Older installs linked the whole library folder here: swap that link for a real folder.
            if pdir.symlink_metadata().is_ok() && is_ours(&pdir, lib) {
                fs::remove_file(&pdir).map_err(|e| format!("{}: {e}", pdir.display()))?;
            }
            if pdir.symlink_metadata().is_err() {
                fs::create_dir_all(&pdir).map_err(|e| format!("{}: {e}", pdir.display()))?;
            } else if !pdir.is_dir() {
                return Err(format!("{} exists and is not a folder", pdir.display()));
            }
            let dst = pdir.join(&name);
            if dst.symlink_metadata().is_err() {
                fs::copy(lib.presets_dir().join(&name), &dst).map_err(|e| format!("{}: {e}", dst.display()))?;
                notes.push(format!("preset {name}: copied into the game (your changes in it are kept)"));
            } else {
                notes.push(format!("preset {name} (the game's own copy)"));
            }
            patch_preset_path(&ini, Some(&name));
        }
        None => patch_preset_path(&ini, None),
    }
    crate::keys::apply_reshade_ini(dir); // the hotkeys from Settings, if any are set
    Ok(notes)
}

/// Removes the links Morpheus made. ReShade.ini and presets are yours and stay.
pub fn uninstall(lib: &Library, dir: &Path) -> usize {
    let mut names: Vec<String> = Hook::ALL.iter().map(|h| format!("{}.dll", h.dll())).collect();
    names.push("ReShade64.dll".into());
    names.push("ReShade32.dll".into());
    names.push("d3dcompiler_47.dll".into());
    names.push(SHADER_LINK.into());
    names.push(PRESET_LINK.into());
    names
        .iter()
        .map(|n| dir.join(n))
        .filter(|p| is_ours(p, lib))
        .filter(|p| fs::remove_file(p).is_ok())
        .count()
}

/// A real ReShade DLL (not a link), told by the product name in its version resource. OptiScaler, DXVK and
/// a game's own DLLs carry other names.
fn is_reshade_file(path: &Path) -> bool {
    if !path.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() < 64 * 1024 * 1024) {
        return false;
    }
    let wide = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let (key, name) = (wide("ProductName\0"), wide("ReShade"));
    let Ok(bytes) = fs::read(path) else { return false };
    bytes.windows(key.len()).enumerate().any(|(i, w)| {
        // the value follows the key after at most a few bytes of padding
        w == key && (0..=4).any(|pad| bytes.get(i + key.len() + pad..).is_some_and(|r| r.starts_with(&name)))
    })
}

/// ReShade is off for a game: nothing in its folder may load it. Our links are removed; a ReShade DLL put there
/// by something else (ReShade's installer, an older GOverlay launch) is renamed to `*.reshade-off`, not deleted.
pub fn switch_off(lib: &Library, dir: &Path) -> Vec<String> {
    let mut notes = Vec::new();
    let n = uninstall(lib, dir);
    if n > 0 {
        notes.push(format!("removed {n} link(s)"));
    }
    let names = Hook::ALL.iter().map(|h| format!("{}.dll", h.dll())).chain(["ReShade64.dll".into(), "ReShade32.dll".into()]);
    for name in names {
        let p = dir.join(&name);
        if is_reshade_file(&p) && fs::rename(&p, dir.join(format!("{name}.reshade-off"))).is_ok() {
            notes.push(format!("{name} renamed to {name}.reshade-off"));
        }
    }
    notes
}

// ---------------------------------------------------------------- downloading the library

/// The newest plain ReShade version listed on the download page (add-on builds are skipped).
pub fn latest_version(html: &str) -> Option<String> {
    const PREFIX: &str = "/downloads/ReShade_Setup_";
    let mut rest = html;
    while let Some(i) = rest.find(PREFIX) {
        rest = &rest[i + PREFIX.len()..];
        let digits = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').count(); // ASCII only
        let mut ver = &rest[..digits];
        let mut tail = &rest[digits..];
        if let Some(stripped) = ver.strip_suffix('.') {
            // the dot belongs to ".exe"
            ver = stripped;
            tail = &rest[digits - 1..];
        }
        if tail.starts_with(".exe") && ver.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return Some(ver.to_string());
        }
    }
    None
}

/// Name, git URL, branch.
pub const SHADER_REPOS: &[(&str, &str, Option<&str>)] = &[
    ("reshade-shaders", "https://github.com/crosire/reshade-shaders", Some("slim")),
    ("sweetfx-shaders", "https://github.com/CeeJayDK/SweetFX", None),
    ("martymc-shaders", "https://github.com/martymcmodding/qUINT", None),
    ("astrayfx-shaders", "https://github.com/BlueSkyDefender/AstrayFX", None),
    ("prod80-shaders", "https://github.com/prod80/prod80-ReShade-Repository", None),
];

const FIREFOX_32: (&str, &str) = (
    "https://download-installer.cdn.mozilla.net/pub/firefox/releases/62.0.3/win32/ach/Firefox%20Setup%2062.0.3.exe",
    "d6edb4ff0a713f417ebd19baedfe07527c6e45e84a6c73ed8c66a33377cc0aca",
);
const FIREFOX_64: (&str, &str) = (
    "https://download-installer.cdn.mozilla.net/pub/firefox/releases/62.0.3/win64/ach/Firefox%20Setup%2062.0.3.exe",
    "721977f36c008af2b637aedd3f1b529f3cfed6feb10f68ebe17469acb1934986",
);

/// Programs the download needs.
pub fn missing_tools() -> Vec<&'static str> {
    let mut missing = Vec::new();
    for t in ["curl", "git"] {
        if crate::launch::find_in_path(t).is_none() {
            missing.push(t);
        }
    }
    if seven_zip().is_none() {
        missing.push("7z (package 7zip)");
    }
    missing
}

fn seven_zip() -> Option<PathBuf> {
    ["7z", "7zz", "7za"].iter().find_map(|n| crate::launch::find_in_path(n))
}

#[derive(Debug, Default, Clone)]
pub struct Progress {
    pub running: bool,
    pub lines: Vec<String>,
    pub error: Option<String>,
}

pub type SharedProgress = Arc<Mutex<Progress>>;

fn log(p: &SharedProgress, msg: impl Into<String>) {
    if let Ok(mut g) = p.lock() {
        g.lines.push(msg.into());
    }
}

fn run(cmd: &mut Command, what: &str) -> Result<(), String> {
    let out = cmd.stdin(Stdio::null()).output().map_err(|e| format!("{what}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(format!("{what} failed: {}", err.lines().last().unwrap_or("no message")))
    }
}

fn download(url: &str, dest: &Path, what: &str) -> Result<(), String> {
    let h = crate::progress::begin(format!("ReShade — {what}"));
    crate::progress::download(&h, url, dest, what)
}

fn sha256(path: &Path) -> Result<String, String> {
    let out = Command::new("sha256sum").arg(path).output().map_err(|e| format!("sha256sum: {e}"))?;
    String::from_utf8_lossy(&out.stdout).split_whitespace().next().map(String::from).ok_or_else(|| "sha256sum gave nothing".into())
}

/// `7z e` flattens the archive into `out`.
fn extract(archive: &Path, out: &Path, filter: Option<&str>) -> Result<(), String> {
    let sz = seven_zip().ok_or("7z is not installed")?;
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(sz);
    cmd.args(["-y", "e"]).arg(archive).arg(format!("-o{}", out.display()));
    if let Some(f) = filter {
        cmd.arg("-r").arg(f);
    }
    run(&mut cmd, "7z")
}

fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name)))
}

fn fetch_page(url: &str) -> Option<String> {
    let out = Command::new("curl").args(["-fsSL", "--max-time", "15", url]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The newest ReShade version on reshade.me, for the update check.
pub fn latest_remote() -> Option<String> {
    latest_version(&fetch_page("https://reshade.me").or_else(|| fetch_page("http://static.reshade.me"))?)
}

fn download_reshade(lib: &Library, tmp: &Path, p: &SharedProgress, force: bool) -> Result<(), String> {
    let (html, base) = match fetch_page("https://reshade.me") {
        Some(h) => (h, "https://reshade.me"),
        None => (fetch_page("http://static.reshade.me").ok_or("could not reach reshade.me")?, "http://static.reshade.me"),
    };
    let version = latest_version(&html).ok_or("could not find the ReShade version on reshade.me")?;
    if !force && lib.version().as_deref() == Some(version.as_str()) && lib.reshade_dll(32).is_file() && lib.reshade_dll(64).is_file() {
        log(p, format!("ReShade {version} is already up to date"));
        return Ok(());
    }
    log(p, format!("Downloading ReShade {version}…"));
    let exe = tmp.join("reshade_setup.exe");
    download(&format!("{base}/downloads/ReShade_Setup_{version}.exe"), &exe, "ReShade download")?;
    if fs::read(&exe).map(|b| !b.starts_with(b"MZ")).unwrap_or(true) {
        return Err("the ReShade download is not an executable".into());
    }
    let out = tmp.join("reshade");
    extract(&exe, &out, None)?;
    for bits in [32, 64] {
        let name = format!("ReShade{bits}.dll");
        let found = find_file(&out, &name).ok_or_else(|| format!("{name} not found inside the installer"))?;
        fs::copy(found, lib.reshade_dll(bits)).map_err(|e| e.to_string())?;
    }
    fs::write(lib.root.join("version.txt"), &version).map_err(|e| e.to_string())?;
    Ok(())
}

fn download_compilers(lib: &Library, tmp: &Path, p: &SharedProgress) -> Result<(), String> {
    for (bits, (url, hash)) in [(32, FIREFOX_32), (64, FIREFOX_64)] {
        if lib.compiler_dll(bits).is_file() {
            continue;
        }
        log(p, format!("Downloading the {bits}-bit shader compiler (d3dcompiler_47, from a Firefox installer)…"));
        let exe = tmp.join(format!("firefox{bits}.exe"));
        download(url, &exe, "d3dcompiler download")?;
        let got = sha256(&exe)?;
        if got != hash {
            return Err(format!("integrity check failed for the {bits}-bit compiler download"));
        }
        let out = tmp.join(format!("ff{bits}"));
        let mut found = extract(&exe, &out, Some("d3dcompiler_47.dll")).ok().and_then(|_| find_file(&out, "d3dcompiler_47.dll"));
        if found.is_none() {
            extract(&exe, &out, None)?; // some 7z builds ignore the filter
            found = find_file(&out, "d3dcompiler_47.dll");
        }
        let found = found.ok_or("d3dcompiler_47.dll not found in the download")?;
        fs::copy(found, lib.compiler_dll(bits)).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(exe);
    }
    Ok(())
}

fn update_repos(lib: &Library, p: &SharedProgress, pull: bool, repos: &[(&str, &str, Option<&str>)]) {
    let _ = fs::create_dir_all(lib.repos_dir());
    for (name, url, branch) in repos {
        let dir = lib.repos_dir().join(name);
        let result = if dir.join(".git").is_dir() {
            if pull {
                log(p, format!("Updating {name}…"));
                run(Command::new("git").arg("-C").arg(&dir).args(["pull", "--ff-only", "-q"]), "git pull")
            } else {
                continue;
            }
        } else {
            log(p, format!("Downloading shaders: {name}…"));
            let mut cmd = Command::new("git");
            cmd.args(["clone", "-q", "--depth", "1"]);
            if let Some(b) = branch {
                cmd.args(["--branch", b]);
            }
            run(cmd.arg(url).arg(&dir), "git clone")
        };
        if let Err(e) = result {
            log(p, format!("  skipped {name}: {e}")); // one broken repo must not stop the rest
        }
    }
}

/// Links `file` as `base/rel`. The first one wins, whatever the case of its name.
fn link_file(file: &Path, base: &Path, rel: &Path) -> std::io::Result<()> {
    let dest = shaderimport::join_nocase(base, rel);
    if dest.symlink_metadata().is_err() {
        if let Some(d) = dest.parent() {
            fs::create_dir_all(d)?;
        }
        std::os::unix::fs::symlink(file, dest)?;
    }
    Ok(())
}

/// Rebuilds `merged/Shaders` and `merged/Textures` from every folder in `shaders/`. Downloaded
/// packs give their `Shaders` / `Textures` folders; `custom/` (yours) and folders without those
/// are searched whole, so files copied in by hand are found wherever they are.
pub fn merge_shaders(lib: &Library) -> std::io::Result<usize> {
    let merged = lib.merged_dir();
    if merged.exists() {
        fs::remove_dir_all(&merged)?;
    }
    fs::create_dir_all(merged.join("Shaders"))?;
    fs::create_dir_all(merged.join("Textures"))?;
    let custom = lib.custom_dir();
    fs::create_dir_all(custom.join("Shaders"))?;
    fs::create_dir_all(custom.join("Textures"))?;
    let mut repos: Vec<PathBuf> = fs::read_dir(lib.repos_dir())?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    // custom first, so your own shaders win over the downloaded ones
    repos.sort_by_key(|p| (p != &custom, p.clone()));
    let mut n = 0;
    for repo in repos {
        let subs: Vec<(&str, PathBuf)> = ["Shaders", "Textures"]
            .into_iter()
            .map(|s| (s, shaderimport::join_nocase(&repo, Path::new(s))))
            .filter(|(_, p)| p.is_dir())
            .collect();
        if repo == custom || subs.is_empty() {
            let plan = shaderimport::plan(&repo);
            for (file, kind, rel) in &plan.files {
                link_file(file, &merged.join(kind), rel)?;
            }
            n += if repo == custom { 2 } else { usize::from(!plan.files.is_empty()) };
        } else {
            for (sub, dir) in subs {
                for file in shaderimport::walk(&dir) {
                    if let Ok(rel) = file.strip_prefix(&dir) {
                        link_file(&file, &merged.join(sub), rel)?;
                    }
                }
                n += 1;
            }
        }
    }
    fs::write(merged.join(MERGE_STAMP), b"")?;
    let _ = build_dll_tree(lib);
    Ok(n)
}

/// Rebuilds `merged-dll/`: links to everything in `merged/`, except CShade's `cMath.fxh`, which is written as a
/// patched copy when it needs the duplicate-definition fix.
pub fn build_dll_tree(lib: &Library) -> std::io::Result<()> {
    let merged = lib.merged_dir();
    let out = lib.dll_shaders_dir();
    if out.exists() {
        fs::remove_dir_all(&out)?;
    }
    for sub in ["Shaders", "Textures"] {
        fs::create_dir_all(out.join(sub))?;
        let base = merged.join(sub);
        for file in shaderimport::walk(&base) {
            let Ok(rel) = file.strip_prefix(&base) else { continue };
            let dest = out.join(sub).join(rel);
            if let Some(d) = dest.parent() {
                fs::create_dir_all(d)?;
            }
            let is_cmath = sub == "Shaders"
                && rel.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("cMath.fxh"))
                && rel.components().any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("CShade"));
            if is_cmath {
                if let Ok(bytes) = fs::read(&file) {
                    if let Ok(text) = String::from_utf8(bytes) {
                        let (fixed, n) = crate::vkpatch::patch_med3_dup(&text);
                        if n > 0 {
                            fs::write(&dest, fixed)?;
                            continue;
                        }
                    }
                }
            }
            let _ = std::os::unix::fs::symlink(&file, &dest);
        }
    }
    Ok(())
}

/// The folder a game's `Morpheus_shaders` link points at (the filtered one when it can be built).
fn shader_link_target(lib: &Library) -> PathBuf {
    if !lib.dll_shaders_dir().join("Shaders").is_dir() && lib.merged_dir().join("Shaders").is_dir() {
        let _ = build_dll_tree(lib);
    }
    if lib.dll_shaders_dir().join("Shaders").is_dir() {
        lib.dll_shaders_dir()
    } else {
        lib.merged_dir()
    }
}

fn setup(lib: &Library, p: &SharedProgress, update: bool, repos: &[(&str, &str, Option<&str>)]) -> Result<(), String> {
    fs::create_dir_all(&lib.root).map_err(|e| e.to_string())?;
    fs::create_dir_all(lib.presets_dir()).map_err(|e| e.to_string())?;
    let tmp = lib.root.join("tmp");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let result = (|| {
        download_reshade(lib, &tmp, p, false)?;
        download_compilers(lib, &tmp, p)?;
        update_repos(lib, p, update, repos);
        // the first pack is the standard one: ReShade is not installed without it
        if !lib.has_shader_repo(SHADER_REPOS[0].0) {
            return Err("the standard shaders could not be downloaded (is git working and online?)".to_string());
        }
        log(p, "Collecting shaders…");
        let n = merge_shaders(lib).map_err(|e| format!("could not merge shaders: {e}"))?;
        if n == 0 {
            return Err("no shaders were downloaded (is git working and online?)".to_string());
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    result
}

/// Installs / updates the library on the calling thread (the Updates list and the bell use this): the current
/// step is shown on the shared progress task, and the result is returned for the notice.
pub fn install_blocking(update: bool, h: &crate::progress::Handle) -> Result<String, String> {
    let lib = Library::open();
    let p: SharedProgress = Default::default();
    let done = std::sync::atomic::AtomicBool::new(false);
    let result = std::thread::scope(|s| {
        let t = s.spawn(|| {
            let r = setup(&lib, &p, update, SHADER_REPOS);
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            r
        });
        while !done.load(std::sync::atomic::Ordering::Relaxed) {
            if let Some(l) = p.lock().ok().and_then(|g| g.lines.last().cloned()) {
                h.stage(l);
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        t.join().unwrap_or_else(|_| Err("the ReShade install stopped unexpectedly".to_string()))
    });
    result.map(|()| format!("ReShade {} and shaders are installed", lib.version().unwrap_or_default()))
}

/// Runs the download on a background thread; progress shows up in `progress`.
pub fn start_download(lib: Library, progress: SharedProgress, update: bool) {
    start(lib, progress, update, SHADER_REPOS);
}

/// ReShade with only the standard shaders (the setup wizard's Install button).
pub fn start_standard(lib: Library, progress: SharedProgress) {
    start(lib, progress, false, &SHADER_REPOS[..1]);
}

fn start(lib: Library, progress: SharedProgress, update: bool, repos: &'static [(&'static str, &'static str, Option<&'static str>)]) {
    if let Ok(mut g) = progress.lock() {
        if g.running {
            return;
        }
        *g = Progress { running: true, lines: vec!["Starting…".into()], error: None };
    }
    std::thread::spawn(move || {
        let result = setup(&lib, &progress, update, repos);
        if let Ok(mut g) = progress.lock() {
            g.running = false;
            match result {
                Ok(()) => g.lines.push("Done.".into()),
                Err(e) => g.error = Some(e),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn hook_follows_the_exe_unless_picked_by_hand() {
        let auto = GameReshade::default();
        assert_eq!(auto.resolved_hook(Api::Hook(Hook::D3d9)), Hook::D3d9);
        assert_eq!(auto.resolved_hook(Api::Unknown), Hook::Dxgi);
        let manual = GameReshade { hook: Hook::Dxgi, hook_manual: true, ..Default::default() };
        assert_eq!(manual.resolved_hook(Api::Hook(Hook::D3d9)), Hook::Dxgi);
        let old_saved = GameReshade { hook: Hook::OpenGl32, ..Default::default() }; // saved before hook_manual existed
        assert_eq!(old_saved.resolved_hook(Api::Hook(Hook::Dxgi)), Hook::OpenGl32);
    }

    #[test]
    fn stale_shader_merge_is_rebuilt() {
        let tmp = tempfile::tempdir().unwrap();
        let lib = Library { root: tmp.path().to_path_buf() };
        let custom = lib.custom_dir().join("Shaders/CShade");
        fs::create_dir_all(&custom).unwrap();
        fs::write(custom.join("a.fx"), "x").unwrap();
        assert!(lib.refresh_shaders_if_stale()); // no merged folder yet
        assert!(lib.merged_dir().join("Shaders/CShade/a.fx").exists());
        assert!(!lib.refresh_shaders_if_stale()); // nothing changed
        std::thread::sleep(std::time::Duration::from_millis(1100));
        fs::write(custom.join("b.fx"), "y").unwrap();
        assert!(lib.refresh_shaders_if_stale());
        assert!(lib.merged_dir().join("Shaders/CShade/b.fx").exists());
    }

    #[test]
    fn old_optiscaler_under_the_hook_name_is_replaced_only_when_opti_moved() {
        let t = tempfile::tempdir().unwrap();
        let lib = lib_in(t.path());
        let game = t.path().join("game");
        fake_exe(&game.join("g.exe"), 0x8664, 300, b"");
        let target = Target { dir: game.clone(), exe: Some(game.join("g.exe")) };
        let cfg = GameReshade { enabled: true, hook: Hook::Dxgi, ..Default::default() };
        let dxgi = target.dir.join("dxgi.dll");
        fs::write(&dxgi, b"MZ OptiScaler fake").unwrap();
        // not asked to replace: refused, and the message says what it is
        let err = install(&lib, &target, &cfg, false, &Loader::default()).unwrap_err();
        assert!(err.contains("OptiScaler"), "{err}");
        assert!(dxgi.exists());
        // OptiScaler moved to another name: the old deploy goes, ReShade takes dxgi.dll
        let notes = install(&lib, &target, &cfg, false, &Loader { replace_opti: true, ..Default::default() }).unwrap();
        assert!(notes.iter().any(|n| n.contains("removed OptiScaler")));
        assert!(is_ours(&dxgi, &lib));
        // a foreign dxgi.dll without the signature is never touched
        fs::remove_file(&dxgi).unwrap();
        fs::write(&dxgi, b"MZ something else").unwrap();
        assert!(install(&lib, &target, &cfg, false, &Loader { replace_opti: true, ..Default::default() }).is_err());
        assert!(dxgi.exists());
    }

    #[test]
    fn loader_also_fills_the_reshade_section_of_newer_inis() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("OptiScaler.ini"), "[Plugins]\nLoadReshade=false\n\n[ReShade]\nEnabled=false\nPath=\n\n[FrameGen]\nEnabled=auto\n").unwrap();
        enable_optiscaler_loader(t.path(), None, "ReShade64.dll").unwrap();
        let ini = fs::read_to_string(t.path().join("OptiScaler.ini")).unwrap();
        assert!(ini.contains("LoadReshade=true"));
        assert_eq!(crate::optiini::get(&ini, "ReShade", "Enabled").as_deref(), Some("true"));
        assert_eq!(crate::optiini::get(&ini, "ReShade", "Path").as_deref(), Some("ReShade64.dll"));
        assert_eq!(crate::optiini::get(&ini, "FrameGen", "Enabled").as_deref(), Some("auto")); // not confused
    }

    use super::*;

    fn lib_in(dir: &Path) -> Library {
        let lib = Library { root: dir.join("lib") };
        fs::create_dir_all(lib.merged_dir().join("Shaders")).unwrap();
        fs::create_dir_all(lib.presets_dir()).unwrap();
        for b in [32, 64] {
            fs::write(lib.reshade_dll(b), format!("reshade{b}")).unwrap();
            fs::write(lib.compiler_dll(b), format!("compiler{b}")).unwrap();
        }
        lib
    }

    /// A minimal fake PE file of the given machine type, padded to `size`.
    fn fake_exe(path: &Path, machine: u16, size: usize, extra: &[u8]) {
        let mut b = vec![0u8; size.max(0x100 + extra.len())];
        b[0] = b'M';
        b[1] = b'Z';
        b[60..64].copy_from_slice(&0x80u32.to_le_bytes());
        b[0x80..0x84].copy_from_slice(b"PE\0\0");
        b[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
        b[0x100..0x100 + extra.len()].copy_from_slice(extra);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b).unwrap();
    }

    #[test]
    fn reads_bitness_from_the_pe_header() {
        let t = tempfile::tempdir().unwrap();
        fake_exe(&t.path().join("a.exe"), 0x8664, 300, b"");
        fake_exe(&t.path().join("b.exe"), 0x014c, 300, b"");
        fs::write(t.path().join("c.exe"), "not an exe").unwrap();
        assert_eq!(exe_bits(&t.path().join("a.exe")), Some(64));
        assert_eq!(exe_bits(&t.path().join("b.exe")), Some(32));
        assert_eq!(exe_bits(&t.path().join("c.exe")), None);
        assert_eq!(exe_bits(&t.path().join("missing.exe")), None);
    }

    #[test]
    fn guesses_the_api_from_dll_names() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("dx11.exe");
        fake_exe(&a, 0x8664, 300, b"xx D3D11.DLL xx");
        assert_eq!(guess_hook(&a), Some(Hook::Dxgi));
        let b = t.path().join("dx9.exe");
        fake_exe(&b, 0x014c, 300, b"d3d9.dll");
        assert_eq!(guess_hook(&b), Some(Hook::D3d9));
        let c = t.path().join("gl.exe");
        fake_exe(&c, 0x8664, 300, b"opengl32.dll");
        assert_eq!(guess_hook(&c), Some(Hook::OpenGl32));
        let d = t.path().join("none.exe");
        fake_exe(&d, 0x8664, 300, b"");
        assert_eq!(guess_hook(&d), None);
        // a needle split across the 4 MB read boundary is still found
        let e = t.path().join("big.exe");
        fake_exe(&e, 0x8664, 300, b"");
        let mut bytes = fs::read(&e).unwrap();
        bytes.resize((4 << 20) - 4, 0);
        bytes.extend_from_slice(b"d3d9.dll");
        fs::write(&e, bytes).unwrap();
        assert_eq!(guess_hook(&e), Some(Hook::D3d9));
        // Unity: the API names live in UnityPlayer.dll
        let u = t.path().join("unity/Game.exe");
        fake_exe(&u, 0x8664, 300, b"");
        fs::write(t.path().join("unity/UnityPlayer.dll"), b"..d3d11.dll..").unwrap();
        assert_eq!(guess_hook(&u), Some(Hook::Dxgi));
    }

    #[test]
    fn finds_the_main_exe_and_skips_installers() {
        let t = tempfile::tempdir().unwrap();
        fake_exe(&t.path().join("Game/Binaries/Win64/Game-Win64-Shipping.exe"), 0x8664, 5000, b"");
        fake_exe(&t.path().join("Game/Launcher.exe"), 0x8664, 900, b"");
        fake_exe(&t.path().join("_CommonRedist/vcredist/vc_redist.x64.exe"), 0x8664, 9000, b"");
        fake_exe(&t.path().join("Engine/Binaries/Big.exe"), 0x8664, 9000, b"");
        fake_exe(&t.path().join("unins000.exe"), 0x8664, 9000, b"");
        fs::write(t.path().join("readme.exe"), vec![0u8; 20000]).unwrap(); // not a PE
        let exe = find_game_exe(t.path()).unwrap();
        assert!(exe.ends_with("Game-Win64-Shipping.exe"), "{exe:?}");
        assert_eq!(find_game_exe(&t.path().join("empty")), None);
    }

    #[test]
    fn local_command_exe_lookup() {
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("My Game/game.exe");
        fake_exe(&exe, 0x014c, 300, b"");
        let cmd = format!("wine '{}'", exe.display());
        assert_eq!(exe_from_command(&cmd, "", ""), Some(exe.clone()));
        assert_eq!(exe_from_command("wine game.exe", "-w", t.path().join("My Game").to_str().unwrap()), Some(exe.clone()));
        assert_eq!(exe_from_command(exe.to_str().unwrap(), "", ""), Some(exe));
        assert_eq!(exe_from_command("wine C:/nowhere/x.exe", "", ""), None);
        assert_eq!(exe_from_command("./run.sh", "", ""), None);
    }

    #[test]
    fn overrides_merge_with_what_the_user_wrote() {
        assert_eq!(overrides_for(Hook::Dxgi), "d3dcompiler_47=n;dxgi=n,b");
        assert_eq!(merge_overrides("", "d3dcompiler_47=n;dxgi=n,b"), "d3dcompiler_47=n;dxgi=n,b");
        assert_eq!(merge_overrides("winmm=n,b", "d3dcompiler_47=n;dxgi=n,b"), "winmm=n,b;d3dcompiler_47=n;dxgi=n,b");
        // the user already configured dxgi: theirs stays, we only add what's missing
        assert_eq!(merge_overrides("dxgi=b", "d3dcompiler_47=n;dxgi=n,b"), "dxgi=b;d3dcompiler_47=n");
        assert_eq!(merge_overrides("dxgi,d3d9=n", "d3dcompiler_47=n;dxgi=n,b"), "dxgi,d3d9=n;d3dcompiler_47=n");

        let mut r = Resolved::default();
        add_to(&mut r, Hook::D3d9);
        assert_eq!(r.env, [("WINEDLLOVERRIDES".to_string(), "d3dcompiler_47=n;d3d9=n,b".to_string())]);
        let mut r = Resolved { env: vec![("WINEDLLOVERRIDES".into(), "winmm=n,b".into())], ..Default::default() };
        add_to(&mut r, Hook::Dxgi);
        assert_eq!(r.env[0].1, "winmm=n,b;d3dcompiler_47=n;dxgi=n,b");
        assert_eq!(r.env.len(), 1);
    }

    #[test]
    fn parses_the_latest_version_from_the_page() {
        let html = r#"<a href="/downloads/ReShade_Setup_6.1.1_Addon.exe">add-on</a> <a href="/downloads/ReShade_Setup_6.1.1.exe">x</a> <a href="/downloads/ReShade_Setup_5.9.2.exe">old</a>"#;
        assert_eq!(latest_version(html).as_deref(), Some("6.1.1"));
        assert_eq!(latest_version("<html>Something went wrong.</html>"), None);
        assert_eq!(latest_version("/downloads/ReShade_Setup_.exe"), None);
        assert_eq!(latest_version("/downloads/ReShade_Setup_6.2.exe junk"), Some("6.2".into()));
    }

    #[test]
    fn install_links_files_and_never_clobbers_foreign_ones() {
        let t = tempfile::tempdir().unwrap();
        let lib = lib_in(t.path());
        let game = t.path().join("game");
        fake_exe(&game.join("g.exe"), 0x014c, 300, b"");
        let target = Target { dir: game.clone(), exe: Some(game.join("g.exe")) };
        let mut cfg = GameReshade { enabled: true, hook: Hook::D3d9, ..Default::default() };

        let notes = install(&lib, &target, &cfg, false, &Loader::default()).unwrap();
        assert!(notes.iter().any(|n| n.contains("ReShade.ini")));
        assert_eq!(fs::read_link(game.join("d3d9.dll")).unwrap(), lib.reshade_dll(32)); // 32-bit exe
        assert_eq!(fs::read_link(game.join("d3dcompiler_47.dll")).unwrap(), lib.compiler_dll(32));
        assert_eq!(fs::read_link(game.join("Morpheus_shaders")).unwrap(), shader_link_target(&lib));
        let ini = fs::read_to_string(game.join("ReShade.ini")).unwrap();
        assert!(ini.contains("EffectSearchPaths=.\\Morpheus_shaders\\Shaders\\**"));

        // the user's own ini is never replaced; switching API moves the DLL link
        fs::write(game.join("ReShade.ini"), "mine").unwrap();
        cfg.hook = Hook::Dxgi;
        install(&lib, &target, &cfg, false, &Loader::default()).unwrap();
        assert_eq!(fs::read_to_string(game.join("ReShade.ini")).unwrap(), "mine");
        assert!(game.join("d3d9.dll").symlink_metadata().is_err());
        assert!(game.join("dxgi.dll").symlink_metadata().is_ok());

        // a foreign dxgi.dll (e.g. DXVK, another mod) is refused, not overwritten
        fs::remove_file(game.join("dxgi.dll")).unwrap();
        fs::write(game.join("dxgi.dll"), "foreign").unwrap();
        assert!(install(&lib, &target, &cfg, false, &Loader::default()).unwrap_err().contains("not from Morpheus"));
        assert_eq!(fs::read_to_string(game.join("dxgi.dll")).unwrap(), "foreign");

        // uninstall removes only links of ours
        fs::remove_file(game.join("dxgi.dll")).unwrap();
        install(&lib, &target, &cfg, false, &Loader::default()).unwrap();
        fs::write(game.join("d3d8.dll"), "foreign").unwrap();
        assert_eq!(uninstall(&lib, &game), 3); // dxgi, d3dcompiler_47, Morpheus_shaders
        assert!(game.join("d3d8.dll").is_file() && game.join("ReShade.ini").is_file());
    }

    #[test]
    fn install_needs_a_downloaded_library_and_copies_presets_on_request() {
        let t = tempfile::tempdir().unwrap();
        let empty = Library { root: t.path().join("none") };
        let game = t.path().join("game");
        fs::create_dir_all(&game).unwrap();
        let target = Target { dir: game.clone(), exe: None };
        let cfg = GameReshade { enabled: true, preset: "warm.ini".into(), ..Default::default() };
        assert!(install(&empty, &target, &cfg, false, &Loader::default()).unwrap_err().contains("downloaded"));

        let lib = lib_in(t.path());
        let notes = install(&lib, &target, &cfg, false, &Loader::default()).unwrap();
        assert!(notes.iter().any(|n| n.contains("64-bit"))); // no exe known
        assert!(!game.join("ReShadePreset.ini").exists()); // no loose preset copy in the game folder root
        assert!(game.join(PRESET_LINK).symlink_metadata().is_err()); // warm.ini isn't in the library yet

        let src = t.path().join("warm.ini");
        fs::write(&src, "[GENERAL]\nTechniques=A@a.fx").unwrap();
        assert_eq!(lib.import_preset(&src).unwrap(), "warm.ini");
        assert!(lib.import_preset(&t.path().join("x.txt")).is_err());
        assert_eq!(lib.presets(), ["warm.ini"]);
        install(&lib, &target, &cfg, true, &Loader::default()).unwrap();
        let copy = game.join(PRESET_LINK).join("warm.ini");
        assert!(game.join(PRESET_LINK).symlink_metadata().unwrap().file_type().is_dir()); // a real folder, not a link
        assert_eq!(fs::read_to_string(&copy).unwrap(), "[GENERAL]\nTechniques=A@a.fx");
        fs::write(&copy, "[GENERAL]\nTechniques=B@b.fx").unwrap(); // a tweak made in the ReShade menu
        install(&lib, &target, &cfg, true, &Loader::default()).unwrap(); // next launch
        assert_eq!(fs::read_to_string(&copy).unwrap(), "[GENERAL]\nTechniques=B@b.fx"); // kept
        assert_eq!(fs::read_to_string(lib.presets_dir().join("warm.ini")).unwrap(), "[GENERAL]\nTechniques=A@a.fx"); // stored preset untouched
    }

    #[test]
    fn with_an_upscaler_reshade_is_loaded_by_optiscaler_not_as_dxgi() {
        let t = tempfile::tempdir().unwrap();
        let lib = lib_in(t.path());
        let game = t.path().join("game");
        fake_exe(&game.join("g.exe"), 0x8664, 300, b"");
        let target = Target { dir: game.clone(), exe: Some(game.join("g.exe")) };
        let cfg = GameReshade { enabled: true, ..Default::default() }; // hook = dxgi
        // an earlier plain install left dxgi.dll behind: it must go, OptiScaler needs that name
        install(&lib, &target, &cfg, false, &Loader::default()).unwrap();
        assert!(game.join("dxgi.dll").symlink_metadata().is_ok());

        let seed = t.path().join("OptiScaler.seed.ini");
        fs::write(&seed, "[Upscalers]\r\nDx11Upscaler=auto\r\n\r\n[Plugins]\r\nLoadReshade=false\r\n").unwrap();
        let notes = install(&lib, &target, &cfg, false, &Loader { on: true, seed: Some(seed), ..Default::default() }).unwrap();
        assert!(game.join("dxgi.dll").symlink_metadata().is_err());
        assert_eq!(fs::read_link(game.join("ReShade64.dll")).unwrap(), lib.reshade_dll(64));
        assert!(notes.iter().any(|n| n.contains("LoadReshade")));
        let ini = fs::read_to_string(game.join("OptiScaler.ini")).unwrap();
        assert!(ini.contains("LoadReshade=true") && ini.contains("\r\n") && ini.contains("Dx11Upscaler=auto"));

        // the game's own OptiScaler.ini wins over the seed; a second run changes nothing
        let again = install(&lib, &target, &cfg, false, &Loader { on: true, seed: None, ..Default::default() }).unwrap();
        assert!(!again.iter().any(|n| n.contains("LoadReshade")));

        // switching the upscaler off again hands the dxgi name back to the plain way
        install(&lib, &target, &cfg, false, &Loader::default()).unwrap();
        assert!(game.join("ReShade64.dll").symlink_metadata().is_err());
        assert!(game.join("dxgi.dll").symlink_metadata().is_ok());
    }

    #[test]
    fn missing_optiscaler_ini_is_explained_not_invented() {
        let t = tempfile::tempdir().unwrap();
        let n = enable_optiscaler_loader(t.path(), None, "ReShade64.dll").unwrap();
        assert!(n.contains("start the game once"));
        assert!(!t.path().join("OptiScaler.ini").exists());
    }

    #[test]
    fn ini_set_anywhere_edits_in_place_or_adds_the_section() {
        assert_eq!(ini_set_anywhere("[A]\nX=1\n[Plugins]\nLoadReshade=auto\n", "Plugins", "loadreshade", "true"), "[A]\nX=1\n[Plugins]\nLoadReshade=true\n");
        // key lives in another section: still the same key, edited where it is
        assert_eq!(ini_set_anywhere("[Other]\nLoadReshade=false\n", "Plugins", "LoadReshade", "true"), "[Other]\nLoadReshade=true\n");
        assert_eq!(ini_set_anywhere("[Plugins]\nA=1\n\n[B]\nC=2\n", "Plugins", "LoadReshade", "true"), "[Plugins]\nA=1\nLoadReshade=true\n\n[B]\nC=2\n");
        assert_eq!(ini_set_anywhere("[B]\nC=2\n", "Plugins", "LoadReshade", "true"), "[B]\nC=2\n\n[Plugins]\nLoadReshade=true\n");
        // commented-out keys are not edited
        assert_eq!(ini_set_anywhere("; LoadReshade=false\n[Plugins]\n", "Plugins", "LoadReshade", "true"), "; LoadReshade=false\n[Plugins]\nLoadReshade=true\n");
    }

    #[test]
    fn vulkan_games_are_told_apart_from_direct3d_ones() {
        // names in the order of guess_api: d3d12 d3d11 d3d10 dxgi d3d9 opengl32 ddraw d3d8 vulkan-1
        let seen = |on: &[usize]| {
            let mut a = [false; 9];
            on.iter().for_each(|i| a[*i] = true);
            a
        };
        assert_eq!(api_from_seen(&seen(&[8])), Api::Vulkan);
        assert_eq!(api_from_seen(&seen(&[8, 3])), Api::Vulkan); // dxgi alone is only monitor listing
        assert_eq!(api_from_seen(&seen(&[8, 1])), Api::Hook(Hook::Dxgi)); // a real D3D11 path too
        assert_eq!(api_from_seen(&seen(&[3])), Api::Hook(Hook::Dxgi));
        assert_eq!(api_from_seen(&seen(&[4])), Api::Hook(Hook::D3d9));
        assert_eq!(api_from_seen(&seen(&[])), Api::Unknown);
    }

    #[test]
    fn an_old_reshade_ini_gets_the_shader_folder_and_keeps_its_own() {
        let t = tempfile::tempdir().unwrap();
        let ini = t.path().join("ReShade.ini");
        fs::write(&ini, "[GENERAL]\r\nEffectSearchPaths=.\\reshade-shaders\\Shaders\r\n").unwrap();
        assert!(ensure_search_paths(&ini));
        let text = fs::read_to_string(&ini).unwrap();
        assert!(text.contains("EffectSearchPaths=.\\Morpheus_shaders\\Shaders\\**,.\\reshade-shaders\\Shaders"), "{text}");
        assert!(!ensure_search_paths(&ini));
    }

    #[test]
    fn goverlays_copy_of_the_shaders_is_dropped() {
        let link = ".\\Morpheus_shaders\\Shaders\\**";
        let old = "Z:\\home\\danka\\.local\\share\\goverlay\\reshade\\shaders\\Shaders,.\\Morpheus_shaders\\Shaders\\**,.\\mine,.\\MINE";
        assert_eq!(clean_search_paths(old, link), format!("{link},.\\mine"));
        assert_eq!(clean_search_paths("", link), link);
    }

    #[test]
    fn shaders_merge_with_custom_first_and_first_repo_wins() {
        let t = tempfile::tempdir().unwrap();
        let lib = Library { root: t.path().join("lib") };
        let repos = lib.repos_dir();
        fs::create_dir_all(repos.join("a-repo/Shaders/sub")).unwrap();
        fs::create_dir_all(repos.join("a-repo/Textures")).unwrap();
        fs::create_dir_all(repos.join("b-repo/Shaders")).unwrap();
        fs::create_dir_all(repos.join("custom/Shaders")).unwrap();
        fs::write(repos.join("a-repo/Shaders/ASCII.fx"), "a").unwrap();
        fs::write(repos.join("a-repo/Shaders/sub/x.fxh"), "x").unwrap();
        fs::write(repos.join("a-repo/Textures/t.png"), "t").unwrap();
        fs::write(repos.join("b-repo/Shaders/ASCII.fx"), "b").unwrap();
        fs::write(repos.join("b-repo/Shaders/Only.fx"), "o").unwrap();
        fs::write(repos.join("custom/Shaders/ASCII.fx"), "mine").unwrap();
        fs::create_dir_all(repos.join("junk")).unwrap(); // no Shaders/Textures: ignored
        assert_eq!(merge_shaders(&lib).unwrap(), 5);
        let m = lib.merged_dir();
        assert_eq!(fs::read_to_string(m.join("Shaders/ASCII.fx")).unwrap(), "mine");
        assert_eq!(fs::read_to_string(m.join("Shaders/Only.fx")).unwrap(), "o");
        assert_eq!(fs::read_to_string(m.join("Shaders/sub/x.fxh")).unwrap(), "x");
        assert!(m.join("Textures/t.png").exists());
        assert_eq!(merge_shaders(&lib).unwrap(), 5); // rebuilding is safe
    }

    #[test]
    fn settings_round_trip_and_defaults_are_not_stored() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("cfg/reshade.json");
        let mut s = ReshadeStore::load_from(path.clone());
        assert_eq!(s.get("local:1"), GameReshade::default());
        let cfg = GameReshade { enabled: true, hook: Hook::OpenGl32, exe_dir: "/x".into(), preset: "p.ini".into(), ..Default::default() };
        s.set("local:1", cfg.clone()).unwrap();
        assert_eq!(ReshadeStore::load_from(path.clone()).get("local:1"), cfg);
        s.set("local:1", GameReshade::default()).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap().trim(), "{}");
        fs::write(&path, "[broken").unwrap();
        assert_eq!(ReshadeStore::load_from(path).get("local:1"), GameReshade::default());
    }
}

/// Every `.fx` under `dir` (up to `depth` folders deep) whose file name contains `needle` (lower case).
fn find_fx_named(dir: &Path, needle: &str, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 {
                find_fx_named(&p, needle, depth - 1, out);
            }
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("fx"))
            && p.file_name().is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().contains(needle))
        {
            out.push(p);
        }
    }
}

/// Name of the first `technique` in a ReShade effect file.
fn fx_technique(src: &str) -> Option<String> {
    let at = src.find("technique ")?;
    let name: String = src[at + "technique ".len()..].trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    (!name.is_empty()).then_some(name)
}

/// The float setting of an effect that holds its sharpness (`uniform float _Sharpening`, `Sharpness` ...).
fn fx_sharpness_uniform(src: &str) -> Option<String> {
    src.lines().find_map(|l| {
        let t = l.trim_start();
        let rest = t.strip_prefix("uniform")?.trim_start().strip_prefix("float")?;
        let name: String = rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        (name.to_ascii_lowercase().contains("sharp") && !name.is_empty()).then_some(name)
    })
}

#[cfg(test)]
mod seed_tests {
    use super::*;

    #[test]
    fn reads_technique_and_sharpness_from_an_effect() {
        let src = "uniform float _Sharpening < ui_type = \"slider\"; > = 0.2;\nuniform float _Other = 1.0;\ntechnique CShade_RCAS\n{\n}\n";
        assert_eq!(fx_technique(src).as_deref(), Some("CShade_RCAS"));
        assert_eq!(fx_sharpness_uniform(src).as_deref(), Some("_Sharpening"));
        assert_eq!(fx_sharpness_uniform("uniform float Strength = 1.0;"), None);
    }
}

#[cfg(test)]
mod off_tests {
    use super::*;

    #[test]
    fn switching_off_takes_links_and_foreign_reshade_dlls_but_nothing_else() {
        let tmp = tempfile::tempdir().unwrap();
        let (lib, game) = (Library { root: tmp.path().join("lib") }, tmp.path().join("game"));
        fs::create_dir_all(&game).unwrap();
        std::os::unix::fs::symlink(lib.root.join("ReShade64.dll"), game.join("dxgi.dll")).unwrap();
        let wide = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        fs::write(game.join("d3d9.dll"), [wide("ProductName\0"), wide("ReShade\0")].concat()).unwrap();
        fs::write(game.join("d3d11.dll"), [wide("ProductName\0"), wide("DXVK\0")].concat()).unwrap();
        assert_eq!(switch_off(&lib, &game).len(), 2);
        assert!(game.join("dxgi.dll").symlink_metadata().is_err());
        assert!(!game.join("d3d9.dll").exists() && game.join("d3d9.dll.reshade-off").exists());
        assert!(game.join("d3d11.dll").exists());
    }
}
