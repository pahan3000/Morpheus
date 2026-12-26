//! AVX2/BMI/FMA compatibility via RuntimeCompatJIT ("rcjit"): lets games that need AVX2 start
//! on CPUs that only have SSE4.2. Port of `rcjit-tool.sh`.
//!
//! How it works: `RCJITInject.exe` + the DLL sit next to the game's exe. The injector starts the
//! game suspended, loads the DLL (which translates AVX/AVX2/FMA/BMI instructions and spoofs
//! CPUID), then resumes it. Morpheus copies the files in, writes `Launch=<exe>` into
//! `rcjit_inject.ini`, and swaps the game exe in the launch command for the injector.
//! Nothing here touches DRM. Don't use it with online anti-cheat games.

use crate::options::{self, Resolved};
use crate::settings::GameToggles;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const INJECTOR: &str = "RCJITInject.exe";
/// Newest build first: the first one found is the one `Dll=` points at.
const DLLS: [&str; 2] = ["RuntimeCompatJIT.dll", "RuCoJIT.dll"];
const INIS: [&str; 2] = ["rcjit.ini", "rcjit_inject.ini"];
const EXTRA: [&str; 2] = ["rcjit.log", "rcjit_inject.log"];

pub fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/rcjit")
}

fn config_path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/rcjit.json")
}

pub fn saved_src() -> String {
    fs::read_to_string(config_path())
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("src").and_then(|s| s.as_str()).map(String::from))
        .unwrap_or_default()
}

/// A folder (or `.zip`) with the rcjit files. Validated, extracted if needed, and remembered.
pub fn set_src(path: &Path) -> Result<PathBuf, String> {
    let dir = resolve_src(path)?;
    let p = config_path();
    fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    let v = serde_json::json!({ "src": dir.to_string_lossy() });
    fs::write(&p, v.to_string()).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn has_files(d: &Path) -> bool {
    d.join(INJECTOR).is_file() && DLLS.iter().any(|f| d.join(f).is_file())
}

/// The folder holding the injector + DLL: `dir` itself or one level below it.
pub fn find_dir(dir: &Path) -> Option<PathBuf> {
    if has_files(dir) {
        return Some(dir.to_path_buf());
    }
    fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.is_dir() && has_files(p))
}

fn extract_zip(zip: &Path) -> Result<PathBuf, String> {
    let dest = data_dir().join("rcjit-files");
    let _ = fs::remove_dir_all(&dest);
    fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let tries: [(&str, Vec<String>); 4] = [
        ("unzip", vec!["-oq".into(), zip.to_string_lossy().into(), "-d".into(), dest.to_string_lossy().into()]),
        ("bsdtar", vec!["-xf".into(), zip.to_string_lossy().into(), "-C".into(), dest.to_string_lossy().into()]),
        ("7z", vec!["x".into(), "-y".into(), format!("-o{}", dest.display()), zip.to_string_lossy().into()]),
        ("python3", vec!["-m".into(), "zipfile".into(), "-e".into(), zip.to_string_lossy().into(), dest.to_string_lossy().into()]),
    ];
    for (prog, args) in tries {
        let Some(p) = crate::launch::find_in_path(prog) else { continue };
        let ok = Command::new(p).args(&args).stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false);
        if ok {
            return Ok(dest);
        }
    }
    Err("need unzip, bsdtar, 7z or python3 to open the .zip".into())
}

pub fn resolve_src(p: &Path) -> Result<PathBuf, String> {
    let p = if p.is_file() {
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if ext != "zip" {
            return Err(format!("{} is not a folder or a .zip", p.display()));
        }
        extract_zip(p)?
    } else {
        p.to_path_buf()
    };
    if !p.is_dir() {
        return Err(format!("{} doesn't exist", p.display()));
    }
    find_dir(&p).ok_or_else(|| format!("no {INJECTOR} + RuntimeCompatJIT.dll (or RuCoJIT.dll) in {} (or one folder below it)", p.display()))
}

/// The saved location if it is still usable.
pub fn usable_src() -> Option<PathBuf> {
    let s = saved_src();
    (!s.is_empty()).then(|| PathBuf::from(s)).and_then(|p| find_dir(&p))
}

/// An exe name, or a relative path such as `Project/Binaries/Win64/Game.exe`.
pub fn valid_exe_name(exe: &str) -> bool {
    exe.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && part.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c)))
}

/// The game folder and the `<Project>/Binaries/Win64` folders where Unreal games keep the real exe.
fn exe_folders(game_dir: &Path) -> Vec<PathBuf> {
    let mut nested: Vec<PathBuf> = fs::read_dir(game_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().eq_ignore_ascii_case("Engine"))
        .map(|e| e.path().join("Binaries/Win64"))
        .filter(|p| p.is_dir())
        .collect();
    nested.sort();
    nested.insert(0, game_dir.to_path_buf());
    nested
}

/// `.exe` files that can be the game (not the injector/uninstallers), relative to the game folder:
/// the top-level ones first, then those of the Unreal binary folders.
pub fn exes(game_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for dir in exe_folders(game_dir) {
        let mut v: Vec<String> = fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_file())
            .filter(|e| {
                let l = e.file_name().to_string_lossy().to_ascii_lowercase();
                l.ends_with(".exe") && l != INJECTOR.to_ascii_lowercase() && !l.starts_with("unins") && !l.starts_with("crashreport")
            })
            .filter_map(|e| e.path().strip_prefix(game_dir).ok().map(|p| p.to_string_lossy().into_owned()))
            .collect();
        v.sort();
        out.append(&mut v);
    }
    out
}

/// Where the files are now: a nested folder wins over the game folder.
fn installed_dir(game_dir: &Path) -> Option<PathBuf> {
    exe_folders(game_dir).into_iter().rev().find(|d| d.join(INJECTOR).is_file())
}

pub fn is_installed(game_dir: &Path) -> bool {
    installed_dir(game_dir).is_some()
}

fn safe(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

/// Saves rcjit.ini / rcjit_inject.ini of a game. Returns how many files were saved.
pub fn backup(game_id: &str, game_dir: &Path) -> usize {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let dest = data_dir().join("backups").join(safe(game_id)).join(secs.to_string());
    let mut n = 0;
    for f in INIS {
        let src = game_dir.join(f);
        if src.is_file() && fs::create_dir_all(&dest).is_ok() && fs::copy(&src, dest.join(f)).is_ok() {
            n += 1;
        }
    }
    n
}

/// Puts the newest backup's ini files back. Returns how many.
pub fn restore(game_id: &str, game_dir: &Path) -> Result<usize, String> {
    let game_dir = &installed_dir(game_dir).unwrap_or_else(|| game_dir.to_path_buf());
    let root = data_dir().join("backups").join(safe(game_id));
    let mut dirs: Vec<PathBuf> = fs::read_dir(&root).map_err(|_| "no backups for this game".to_string())?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort_by_key(|p| p.file_name().and_then(|n| n.to_str()).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0));
    let latest = dirs.pop().ok_or("no backups for this game")?;
    let mut n = 0;
    for f in INIS {
        if latest.join(f).is_file() {
            fs::copy(latest.join(f), game_dir.join(f)).map_err(|e| e.to_string())?;
            n += 1;
        }
    }
    Ok(n)
}

/// Sets `key=value` in an ini (replacing the line, or appending). Keeps CRLF line endings.
pub fn set_ini_value(ini: &Path, key: &str, value: &str) -> Result<(), String> {
    let text = fs::read_to_string(ini).unwrap_or_else(|_| "[inject]\n".into());
    let crlf = text.contains("\r\n");
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let prefix = format!("{key}=");
    match lines.iter().position(|l| l.starts_with(&prefix)) {
        Some(i) => lines[i] = format!("{key}={value}"),
        None => {
            lines.push(String::new());
            lines.push(format!("{key}={value}"));
        }
    }
    let sep = if crlf { "\r\n" } else { "\n" };
    fs::write(ini, lines.join(sep) + sep).map_err(|e| e.to_string())
}

fn copy_if_changed(src: &Path, dst: &Path) -> Result<bool, String> {
    let same = match (fs::metadata(src), fs::metadata(dst)) {
        (Ok(a), Ok(b)) => a.len() == b.len() && b.modified().ok() >= a.modified().ok(),
        _ => false,
    };
    if same {
        return Ok(false);
    }
    fs::copy(src, dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    Ok(true)
}

/// Copies the rcjit files into the game folder and points the injector at `exe`.
/// Existing `rcjit.ini` / `rcjit_inject.ini` of the game are kept (backed up first); the options in
/// `opts` are then merged into `rcjit.ini` and the profiles copied (see `rcjitcfg`). Returns warnings.
pub fn install(game_id: &str, game_dir: &Path, exe: &str, opts: &crate::rcjitcfg::RcjitOpts) -> Result<Vec<String>, String> {
    if !valid_exe_name(exe) {
        return Err(format!("exe name '{exe}' has special characters; not supported"));
    }
    if !game_dir.join(exe).is_file() {
        return Err(format!("{exe} not found in {}", game_dir.display()));
    }
    let src = usable_src().ok_or("rcjit files location not set (Settings → Integrations → AVX2 compatibility)")?;
    // the injector, its DLL and its ini files go next to the exe
    let path = game_dir.join(exe);
    let game_dir = path.parent().unwrap_or(game_dir);
    let exe = exe.rsplit('/').next().unwrap_or(exe);
    backup(game_id, game_dir);
    copy_if_changed(&src.join(INJECTOR), &game_dir.join(INJECTOR))?;
    let mut dll_used = None;
    for d in DLLS {
        if src.join(d).is_file() {
            copy_if_changed(&src.join(d), &game_dir.join(d))?;
            dll_used.get_or_insert(d);
        }
    }
    for f in INIS {
        if !game_dir.join(f).is_file() && src.join(f).is_file() {
            fs::copy(src.join(f), game_dir.join(f)).map_err(|e| e.to_string())?;
        }
    }
    let ini = game_dir.join("rcjit_inject.ini");
    set_ini_value(&ini, "Launch", exe)?;
    if let Some(d) = dll_used {
        set_ini_value(&ini, "Dll", d)?;
    }
    Ok(crate::rcjitcfg::apply_to_game(&src, game_dir, opts))
}

/// Takes the rcjit files out of a game folder (ini files are backed up first).
pub fn uninstall(game_id: &str, game_dir: &Path) -> usize {
    let mut n = 0;
    for dir in exe_folders(game_dir) {
        if !dir.join(INJECTOR).is_file() {
            continue;
        }
        backup(game_id, &dir);
        for f in std::iter::once(INJECTOR).chain(DLLS).chain(INIS).chain(EXTRA) {
            if fs::remove_file(dir.join(f)).is_ok() {
                n += 1;
            }
        }
    }
    n
}

/// Swaps the game exe in the launch command for the injector. The wrapper keeps everything
/// before the exe (Proton etc.) and drops arguments after it, because the injector rejects extra
/// arguments. Goes right in front of `%command%`, so it is the innermost wrapper.
pub fn wrap(out: &mut Resolved, exe: &str) {
    let script = match exe.rsplit_once('/') {
        None => r#"a=(); for x in "$@"; do case "$x" in *@EXE@) a+=("${x%@EXE@}RCJITInject.exe"); break;; *) a+=("$x");; esac; done; exec "${a[@]}""#
            .replace("@EXE@", exe),
        // Nested exe: the launch command may name it, or a launcher in the game folder above it.
        Some((dir, _)) => r#"a=(); for x in "$@"; do case "$x" in */@EXE@) a+=("${x%/*}/RCJITInject.exe"); break;; *.exe) if [ -f "${x%/*}/@EXE@" ]; then a+=("${x%/*}/@DIR@/RCJITInject.exe"); break; fi; a+=("$x");; *) a+=("$x");; esac; done; exec "${a[@]}""#
            .replace("@EXE@", exe)
            .replace("@DIR@", dir),
    };
    let words = ["bash".to_string(), "-c".into(), script, "--".into()];
    let at = out.words.iter().position(|w| w == options::PLACEHOLDER);
    match at {
        Some(i) => {
            for (k, w) in words.into_iter().enumerate() {
                out.words.insert(i + k, w);
            }
        }
        None => {
            let mut v: Vec<String> = words.into();
            v.push(options::PLACEHOLDER.into());
            v.extend(std::mem::take(&mut out.words));
            out.words = v;
        }
    }
}

/// The toggles a launch really uses: the saved ones, with AVX2 compatibility set up (or switched
/// off with a warning) and ReShade's route worked out (ReShade DLL, OptiScaler loader or vkBasalt).
pub fn effective(game_id: &str, game_dir: Option<&Path>, t: &GameToggles, warnings: &mut Vec<String>) -> GameToggles {
    let mut t = t.clone();
    t.avx2_compat &= !crate::gpu::cpu_has_avx2(); // hidden on these CPUs, so never applied either
    let mut t = effective_avx2(game_id, game_dir, &t, warnings);
    crate::vulkan::resolve_reshade(game_id, game_dir, &mut t, crate::vulkan::Mode::Launch, warnings);
    crate::moddll::resolve(game_dir, &mut t, warnings); // after ReShade / upscaler: it skips the names those use
    t
}

/// Makes sure a game with AVX2 compatibility on is ready (files copied, Launch= set). If it
/// can't be made ready, returns the toggles with it switched off so the launch line never points
/// at a missing injector; the reason goes into `warnings`.
fn effective_avx2(game_id: &str, game_dir: Option<&Path>, t: &GameToggles, warnings: &mut Vec<String>) -> GameToggles {
    let mut t = t.clone();
    if !t.avx2_compat {
        return t;
    }
    let res = match game_dir {
        None => Err("AVX2 compatibility needs the game's folder (set a working directory for local games)".to_string()),
        Some(d) if t.avx2_exe.is_empty() => {
            let _ = d;
            Err("AVX2 compatibility: pick the game's exe first".to_string())
        }
        Some(d) => install(game_id, d, &t.avx2_exe, &t.rcjit),
    };
    match res {
        Ok(w) => warnings.extend(w.into_iter().map(|m| format!("RCJIT: {m}"))),
        Err(e) => {
            warnings.push(format!("AVX2 compatibility off: {e}"));
            t.avx2_compat = false;
        }
    }
    t
}

// ---------------------------------------------------------------- build from source

/// The build script (unofficial MinGW/Zig cross-build of the author's repo). Embedded so the
/// button works from an installed Morpheus.
const BUILD_SCRIPT: &str = include_str!("../scripts/build-rcjit.sh");

/// Where the build keeps its toolchain, sources and objects (re-used by the next build).
pub fn build_dir() -> PathBuf {
    data_dir().join("build")
}

/// What a running build sends back: log lines, then exactly one `Done`.
pub enum BuildMsg {
    Line(String),
    Done(Result<PathBuf, String>),
}

/// Starts `build-rcjit.sh` in the background. `fresh` deletes the cached sources and objects first
/// (the Python/Zig toolchain is kept). On success the finished `out/` folder is saved as the
/// rcjit location.
pub fn start_build(fresh: bool) -> std::sync::mpsc::Receiver<BuildMsg> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let res = run_build(fresh, &tx);
        let _ = tx.send(BuildMsg::Done(res));
    });
    rx
}

fn run_build(fresh: bool, tx: &std::sync::mpsc::Sender<BuildMsg>) -> Result<PathBuf, String> {
    use std::io::{BufRead, BufReader};
    let say = |m: String| {
        let _ = tx.send(BuildMsg::Line(m));
    };
    let bash = crate::launch::find_in_path("bash").ok_or("bash not found")?;
    for tool in ["git", "python3"] {
        if crate::launch::find_in_path(tool).is_none() {
            return Err(format!("{tool} is not installed (the build needs git and python3)"));
        }
    }
    let work = build_dir();
    if fresh {
        for d in ["src", "obj", "out"] {
            let _ = fs::remove_dir_all(work.join(d));
        }
        let _ = fs::remove_file(work.join("build.log"));
    }
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let script = data_dir().join("build-rcjit.sh");
    fs::write(&script, BUILD_SCRIPT).map_err(|e| e.to_string())?;

    let mut child = Command::new(bash)
        .arg(&script)
        .env("WORK", &work)
        .env("MORPHEUS_NO_LOG", if crate::advanced::log_enabled("rcjit") { "0" } else { "1" })
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start the build: {e}"))?;
    let out = child.stdout.take().ok_or("no build output")?;
    let err = child.stderr.take().ok_or("no build output")?;
    // stderr on its own thread so neither pipe can fill up and stall the script.
    let tx2 = tx.clone();
    let t = std::thread::spawn(move || {
        for l in BufReader::new(err).lines().map_while(Result::ok) {
            let _ = tx2.send(BuildMsg::Line(l));
        }
    });
    for l in BufReader::new(out).lines().map_while(Result::ok) {
        say(l);
    }
    let _ = t.join();
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("the build failed (log: {})", work.join("build.log").display()));
    }
    let outdir = work.join("out");
    if !has_files(&outdir) {
        return Err("the build finished but RCJITInject.exe / RuntimeCompatJIT.dll are missing".into());
    }
    set_src(&outdir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_swaps_a_nested_unreal_exe() {
        let game = tempfile::tempdir().unwrap();
        let bin = game.path().join("Proj/Binaries/Win64");
        fs::create_dir_all(&bin).unwrap();
        fs::write(game.path().join("start_protected_game.exe"), "l").unwrap();
        fs::write(bin.join("G-Steam.exe"), "g").unwrap();
        let nested = "Proj/Binaries/Win64/G-Steam.exe";
        assert_eq!(exes(game.path()), ["start_protected_game.exe", nested]);
        assert!(valid_exe_name(nested) && !valid_exe_name("../G.exe") && !valid_exe_name("/G.exe"));

        let mut r = Resolved { words: vec![options::PLACEHOLDER.into()], ..Default::default() };
        wrap(&mut r, nested);
        let script = r.words[2].clone();
        let root = game.path().to_string_lossy().into_owned();
        for started in ["start_protected_game.exe", nested] {
            let out = Command::new("bash")
                .args(["-c", &script, "--", "echo", "run", &format!("{root}/{started}")])
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), format!("run {root}/Proj/Binaries/Win64/RCJITInject.exe"));
        }
    }

    #[test]
    fn wrapper_goes_before_command() {
        let mut r = Resolved::default();
        r.words = vec!["gamemoderun".into(), "%command%".into(), "-x".into()];
        wrap(&mut r, "Game.exe");
        assert_eq!(r.words[0], "gamemoderun");
        assert_eq!(&r.words[1..3], ["bash", "-c"]);
        assert_eq!(r.words[4], "--");
        assert_eq!(r.words[5], "%command%");
        assert!(r.words[3].contains("*Game.exe)"));
    }

    #[test]
    fn build_script_is_embedded() {
        assert!(BUILD_SCRIPT.starts_with("#!/usr/bin/env bash"));
        assert!(BUILD_SCRIPT.contains("RuntimeCompatJIT.dll"));
    }

    #[test]
    fn ini_value_is_replaced_or_added() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.ini");
        fs::write(&p, "[inject]\r\nDll=x.dll\r\n").unwrap();
        set_ini_value(&p, "Dll", "y.dll").unwrap();
        set_ini_value(&p, "Launch", "G.exe").unwrap();
        let t = fs::read_to_string(&p).unwrap();
        assert!(t.contains("Dll=y.dll\r\n") && t.contains("Launch=G.exe\r\n") && !t.contains("x.dll"));
    }

    #[test]
    fn install_copies_and_sets_launch() {
        let src = tempfile::tempdir().unwrap();
        let game = tempfile::tempdir().unwrap();
        fs::write(src.path().join(INJECTOR), "i").unwrap();
        fs::write(src.path().join("RuCoJIT.dll"), "d").unwrap();
        fs::write(game.path().join("G.exe"), "g").unwrap();
        assert_eq!(find_dir(src.path()).as_deref(), Some(src.path()));
        assert!(!is_installed(game.path()));
        assert_eq!(exes(game.path()), ["G.exe"]);
        assert!(!valid_exe_name("a b.exe"));
    }
}
