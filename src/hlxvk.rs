//! "Build Vulkan kernels": runs HelixSR's own `helixsr-setup.sh --yes --vulkan --rebuild` in the HelixSR folder.
//!
//! HelixSR 3.3.0+ can build native Vulkan DLSS kernels, but only when asked (`--vulkan` on Linux). GOverlay's
//! "compile HelixSR" runs the setup without it, so Vulkan games use HelixSR Scaler's DirectX 12 bridge. This
//! runs the setup again with the flag, in the folder GOverlay (or `MORPHEUS_HLX_DIR`) keeps HelixSR in.
//! A GOverlay HelixSR update or recompile runs the plain setup again and drops the Vulkan kernels:
//! press the button again after an update. To go back to the bridge, rerun the setup without `--vulkan`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender};

pub const SCRIPT: &str = "helixsr-setup.sh";
pub const ARGS: [&str; 3] = ["--yes", "--vulkan", "--rebuild"];
/// The same setup without `--vulkan`: puts the DirectX 12 bridge back.
pub const ARGS_DX12: [&str; 2] = ["--yes", "--rebuild"];

fn args(vulkan: bool) -> Vec<&'static str> {
    if vulkan { ARGS.to_vec() } else { ARGS_DX12.to_vec() }
}

/// The command for the DirectX 12 bridge, for the button's tooltip.
pub fn command_text_dx12() -> String {
    format!("./{SCRIPT} {}", ARGS_DX12.join(" "))
}

pub enum Msg {
    Line(String),
    Done(Result<PathBuf, String>),
}

fn find_script(dir: &Path, depth: u32) -> Option<PathBuf> {
    let p = dir.join(SCRIPT);
    if p.is_file() {
        return Some(p);
    }
    if depth == 0 {
        return None;
    }
    let mut subs: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    subs.sort();
    subs.into_iter().find_map(|s| find_script(&s, depth - 1))
}

/// The HelixSR folder's `helixsr-setup.sh`: `override_dir` (Settings) first, then the usual HelixSR roots.
pub fn find(override_dir: &str) -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let o = override_dir.trim();
    if !o.is_empty() {
        roots.push(PathBuf::from(o));
    }
    roots.extend(crate::hlx::roots(crate::goverlay::base_dir().as_deref()));
    roots.iter().find_map(|r| find_script(r, 3))
}

/// The command shown in the UI (and used by the build).
pub fn command_text() -> String {
    format!("./{SCRIPT} {}", ARGS.join(" "))
}

pub fn start(script: PathBuf, vulkan: bool) -> Receiver<Msg> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let r = run(&script, &tx, vulkan);
        let _ = tx.send(Msg::Done(r));
    });
    rx
}

/// One click: download HelixSR into GOverlay's folder `gov`, then run its plain (DirectX 12) build.
pub fn install(gov: PathBuf) -> Receiver<Msg> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let r = fetch(&gov, &tx).and_then(|dest| run(&dest.join(SCRIPT), &tx, false));
        let _ = tx.send(Msg::Done(r));
    });
    rx
}

fn fetch(gov: &Path, tx: &Sender<Msg>) -> Result<PathBuf, String> {
    let out = Command::new("bash")
        .args(["-c", include_str!("assets/goverlay-bgmod.sh")])
        .env("GOV", gov)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not start bash: {e}"))?;
    for l in String::from_utf8_lossy(&out.stdout).lines().chain(String::from_utf8_lossy(&out.stderr).lines()) {
        let _ = tx.send(Msg::Line(l.to_string()));
    }
    if !out.status.success() {
        return Err("could not set up GOverlay's bgmod, see the log".to_string());
    }
    let dest = gov.join("optiscaler-helixsr");
    // GOverlay's rule for updates: download only when the newest release differs from the recorded one.
    let have = dest.join(SCRIPT).is_file();
    let old = installed_version(&dest);
    let latest = crate::updates::latest_helixsr();
    let newer = latest.as_ref().is_some_and(|(t, _)| !old.is_empty() && version_digits(t) != version_digits(&old));
    if have && !newer {
        let _ = tx.send(Msg::Line(match &latest {
            Some(_) => format!("No newer HelixSR (installed: {}), building what is there", if old.is_empty() { "unknown" } else { &old }),
            None => "Could not check for a newer HelixSR, building what is there".into(),
        }));
        return Ok(dest);
    }
    let (tag, url) = latest.ok_or("could not find the latest HelixSR release (no network?)")?;
    let _ = tx.send(Msg::Line(format!("Installing HelixSR {tag} into {}", dest.display())));
    let out = Command::new("bash")
        .args(["-c", include_str!("assets/helixsr-fetch.sh")])
        .env("URL", url)
        .env("TAG", tag)
        .env("DEST", &dest)
        .env("GOV", gov)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not start bash: {e}"))?;
    for l in String::from_utf8_lossy(&out.stdout).lines().chain(String::from_utf8_lossy(&out.stderr).lines()) {
        let _ = tx.send(Msg::Line(l.to_string()));
    }
    out.status.success().then_some(dest).ok_or_else(|| "HelixSR download failed, see the log".to_string())
}

/// GOverlay's test for a compiled HelixSR: the setup's files, or its marker at the end of a DLL.
pub fn is_built(dir: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let bigger = |p: &str, n: u64| std::fs::metadata(dir.join(p)).is_ok_and(|m| m.len() > n);
    let marked = |p: &str| {
        let mut tail = [0u8; 32];
        std::fs::File::open(dir.join(p))
            .and_then(|mut f| f.seek(SeekFrom::End(-32)).and_then(|_| f.read_exact(&mut tail)))
            .is_ok()
            && tail.windows(8).any(|w| w == b"HXSRNET1")
    };
    bigger("helixsr_setup.json", 10) || bigger("HelixSR/helixsr_weights.bin", 1000) || marked("amd_fidelityfx_dx12.dll") || marked("HelixSR/helixsr.dll")
}

/// The version recorded in `goverlay.vars` of a HelixSR folder ("" when there is none).
pub fn installed_version(dir: &Path) -> String {
    let text = std::fs::read_to_string(dir.join("goverlay.vars")).unwrap_or_default();
    text.lines().find_map(|l| l.strip_prefix("OPTISCALER_HELIXSR_VERSION=")).unwrap_or_default().trim().to_string()
}

fn version_digits(tag: &str) -> &str {
    tag.trim_start_matches(|c: char| !c.is_ascii_digit())
}

/// HelixSR's setup ends by handing over to its game installer, and with `--yes` that installer puts HelixSR into
/// every game it finds. Morpheus only wants the build (the build needs `--yes` for its download questions), so the
/// copy Morpheus runs stops right before that hand-over. `None` when the script has no such line (a different
/// HelixSR layout): then nothing is run, instead of risking an install into all games.
pub fn without_game_install(text: &str) -> Option<String> {
    let mut found = false;
    let out: Vec<String> = text
        .lines()
        .map(|l| {
            let t = l.trim_start();
            if t.starts_with("exec ") && t.contains("helixsr_install.py") {
                found = true;
                "say \"build finished; Morpheus leaves your games alone (install HelixSR into a game from its own setup)\"; exit 0".to_string()
            } else {
                l.to_string()
            }
        })
        .collect();
    found.then(|| out.join("\n") + "\n")
}

/// The Wine fixes GOverlay applies to HelixSR's setup before compiling it (seen in its `SanitizeHelixSRSetupScript`):
/// a Wine GOverlay/Morpheus has checked (`HELIXSR_WINE`) and then the system Wine come before the Proton builds, and the
/// shader compiler's Wine prefix is 64-bit. Lines this does not recognise are left alone.
pub fn with_wine_fixes(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for l in text.lines() {
        let t = l.trim();
        if t == "WINE=\"\"" {
            out.push(l.to_string());
            out.push("if [ -n \"${HELIXSR_WINE:-}\" ] && [ -x \"$HELIXSR_WINE\" ]; then WINE=\"$HELIXSR_WINE\"; fi".into());
            out.push("if [ -z \"$WINE\" ] && command -v wine >/dev/null 2>&1; then WINE=$(command -v wine); fi".into());
        } else if t == "if [ -x \"$p\" ]; then WINE=\"$p\"; break; fi" {
            // the Proton search only runs while no Wine was chosen above
            out.push(l.replace("if [ -x", "if [ -z \"$WINE\" ] && [ -x"));
        } else {
            out.push(l.to_string());
        }
    }
    let text = out.join("\n") + "\n";
    if text.contains("WINEARCH=win64") {
        text
    } else {
        text.replace("WINEPREFIX=\"$DATA/wineprefix\" WINEDEBUG=-all exec", "WINEARCH=win64 WINEPREFIX=\"$DATA/wineprefix\" WINEDEBUG=-all exec")
    }
}

/// A Wine that starts (`wine --version` works), for `HELIXSR_WINE`.
fn working_wine() -> Option<PathBuf> {
    let w = crate::launch::find_in_path("wine")?;
    Command::new(&w).arg("--version").output().ok().filter(|o| o.status.success()).map(|_| PathBuf::from(w))
}

/// Name of the temporary copy, next to the original (the script finds its folders from its own location).
const TEMP_SCRIPT: &str = "helixsr-setup.morpheus-build.sh";

fn run(script: &Path, tx: &Sender<Msg>, vulkan: bool) -> Result<PathBuf, String> {
    let dir = script.parent().ok_or("bad script path")?.to_path_buf();
    let text = std::fs::read_to_string(script).map_err(|e| format!("could not read {SCRIPT}: {e}"))?;
    let patched = without_game_install(&text).ok_or_else(|| {
        format!("this HelixSR's {SCRIPT} has no separate game-install step, so Morpheus won't run it with --yes (it could install into all your games). Run `./{SCRIPT}` yourself in {}", dir.display())
    })?;
    let patched = with_wine_fixes(&patched);
    // like GOverlay: a stale Wine prefix is the usual cause of c0000135 / kernel32 failures, so start clean
    if let Some(d) = dirs::data_dir() {
        let _ = std::fs::remove_dir_all(d.join("HelixSR/wineprefix"));
    }
    let _ = Command::new("chmod").arg("+x").arg(script).arg(dir.join("setup/lib/model/launch_synth")).output();
    let temp = dir.join(TEMP_SCRIPT);
    std::fs::write(&temp, patched).map_err(|e| format!("could not write a temporary copy of {SCRIPT}: {e}"))?;
    let r = run_script(&temp, &dir, tx, vulkan);
    let _ = std::fs::remove_file(&temp);
    r
}

fn run_script(script: &Path, dir: &Path, tx: &Sender<Msg>, vulkan: bool) -> Result<PathBuf, String> {
    use std::io::{BufRead, BufReader};
    let dir = dir.to_path_buf();
    let bash = crate::launch::find_in_path("bash").ok_or("bash not found")?;
    let _ = tx.send(Msg::Line(format!("$ cd {}", dir.display())));
    let _ = tx.send(Msg::Line(format!("$ {}", if vulkan { command_text() } else { command_text_dx12() })));
    let mut cmd = Command::new(bash);
    if let Some(w) = working_wine() {
        let _ = tx.send(Msg::Line(format!("Using Wine: {}", w.display())));
        cmd.env("HELIXSR_WINE", w);
    }
    let mut child = cmd
        .arg(script)
        .args(args(vulkan))
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start {SCRIPT}: {e}"))?;
    let out = child.stdout.take().ok_or("no output")?;
    let err = child.stderr.take().ok_or("no output")?;
    let tx2 = tx.clone();
    let t = std::thread::spawn(move || {
        for l in BufReader::new(err).lines().map_while(Result::ok) {
            let _ = tx2.send(Msg::Line(l));
        }
    });
    for l in BufReader::new(out).lines().map_while(Result::ok) {
        let _ = tx.send(Msg::Line(l));
    }
    let _ = t.join();
    let st = child.wait().map_err(|e| e.to_string())?;
    if st.success() { Ok(dir) } else { Err(format!("{SCRIPT} failed ({st}); see the log above")) }
}

// ---------------------------------------------------------------- the switch

/// The Vulkan kernels are one entry of this pack; without it HelixSR uses its DirectX 12 bridge.
const PAK: &str = "helixsr_kernels.pak";
const ENTRY: &[u8] = b"hx_vk_pak";
const SAVED: &str = "helixsr_kernels.pak.vulkan";

/// The pack without its Vulkan entry: `None` when it has none, or is not a pack this understands.
/// Layout: 8 bytes magic, u32 version, u32 count, count x (32 byte name, u32 offset, u32 length), data.
fn strip(pak: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |o: usize| pak.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let count = u32_at(12)?;
    let mut keep: Vec<(&[u8], &[u8])> = Vec::new();
    let mut found = false;
    for i in 0..count {
        let at = 16 + i.checked_mul(40)?;
        let name = pak.get(at..at + 32)?;
        let (off, len) = (u32_at(at + 32)?, u32_at(at + 36)?);
        let data = pak.get(off..off.checked_add(len)?)?;
        if name.split(|&c| c == 0).next() == Some(ENTRY) {
            found = true;
        } else {
            keep.push((name, data));
        }
    }
    if !found {
        return None;
    }
    let mut out = pak[..12].to_vec();
    out.extend((keep.len() as u32).to_le_bytes());
    let mut off = 16 + 40 * keep.len();
    for (name, data) in &keep {
        out.extend_from_slice(name);
        out.extend((off as u32).to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        off += data.len();
    }
    for (_, data) in &keep {
        out.extend_from_slice(data);
    }
    Some(out)
}

/// Switches the Vulkan kernels of the pack in `dir`. `Ok(true)` when the file changed. Off keeps a copy of
/// the full pack; on puts it back, unless the pack was rebuilt in the meantime.
fn set_in(dir: &Path, on: bool) -> std::io::Result<bool> {
    let (pak, saved) = (dir.join(PAK), dir.join(SAVED));
    let now = std::fs::read(&pak)?;
    if on {
        let Ok(full) = std::fs::read(&saved) else { return Ok(false) };
        if strip(&full).as_deref() != Some(now.as_slice()) {
            return Ok(false);
        }
        std::fs::write(&pak, full)?;
    } else {
        let Some(less) = strip(&now) else { return Ok(false) };
        std::fs::write(&saved, &now)?;
        std::fs::write(&pak, less)?;
    }
    Ok(true)
}

fn packs(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for d in dirs {
        crate::keys::find_named(d, PAK, 6, &mut found);
    }
    found.sort();
    found.dedup();
    found
}

/// The HelixSR folders Morpheus knows about (where games get their copies from).
pub fn source_dirs(override_dir: &str) -> Vec<PathBuf> {
    let base = crate::goverlay::base_dir();
    let mut v = crate::hlx::roots(base.as_deref());
    v.extend(base);
    // HelixSR's own data folder (its build cache holds the kernel packs).
    if let Some(d) = dirs::data_dir().map(|d| d.join("HelixSR")).filter(|d| d.is_dir()) {
        v.push(d);
    }
    if !override_dir.trim().is_empty() {
        v.push(PathBuf::from(override_dir.trim()));
    }
    v
}

/// `(any pack has Vulkan kernels on, any pack has them switched off)`.
pub fn state(dirs: &[PathBuf]) -> (bool, bool) {
    let (mut on, mut off) = (false, false);
    for p in packs(dirs) {
        use std::io::Read;
        let mut head = Vec::new();
        if std::fs::File::open(&p).and_then(|f| f.take(64 * 1024).read_to_end(&mut head)).is_ok() {
            let has = head.windows(ENTRY.len()).any(|w| w == ENTRY);
            on |= has;
            off |= !has && p.with_file_name(SAVED).is_file();
        }
    }
    (on, off)
}

/// Entry names of a pack (same layout as `strip`), for the "why is the switch greyed out" hint.
fn entry_names(pak: &[u8]) -> Option<Vec<String>> {
    let count = pak.get(12..16).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)?;
    if count > 512 {
        return None;
    }
    let mut v = Vec::new();
    for i in 0..count {
        let at = 16 + i * 40;
        let name = pak.get(at..at + 32)?;
        v.push(String::from_utf8_lossy(name.split(|&c| c == 0).next().unwrap_or_default()).into_owned());
    }
    Some(v)
}

/// One line per pack found (or where it looked), shown under the switch while it is greyed out.
pub fn diagnose(dirs: &[PathBuf]) -> String {
    let found = packs(dirs);
    if found.is_empty() {
        let list: Vec<String> = dirs.iter().filter(|d| d.is_dir()).map(|d| d.display().to_string()).collect();
        return format!("No {PAK} found under: {}. Pick the HelixSR folder above (the one that holds {PAK}).", if list.is_empty() { "(no HelixSR folder known)".to_string() } else { list.join(", ") });
    }
    let mut out = Vec::new();
    for p in found.iter().take(4) {
        let names = std::fs::read(p).ok().and_then(|b| entry_names(&b));
        let saved = p.with_file_name(SAVED).is_file();
        out.push(match names {
            Some(n) => format!("{}: entries [{}]{}", p.display(), n.join(", "), if saved { ", saved Vulkan copy present" } else { "" }),
            None => format!("{}: not a pack Morpheus understands", p.display()),
        });
    }
    format!("The switch needs a {PAK} that has the \"{}\" entry (or a saved .vulkan copy). Found: {}", String::from_utf8_lossy(ENTRY), out.join(" | "))
}

/// Switches every pack under `dirs`; returns how many changed and what failed.
pub fn set(dirs: &[PathBuf], on: bool) -> (usize, Vec<String>) {
    let (mut n, mut errors) = (0, Vec::new());
    for p in packs(dirs) {
        match p.parent().map(|d| set_in(d, on)) {
            Some(Ok(true)) => n += 1,
            Some(Err(e)) => errors.push(format!("{}: {e}", p.display())),
            _ => {}
        }
    }
    (n, errors)
}

#[cfg(test)]
mod switch_tests {
    use super::*;

    #[test]
    fn vulkan_entry_goes_and_comes_back() {
        let d = std::env::temp_dir().join(format!("morpheus-pak-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut full = b"MAGICMAG".to_vec();
        full.extend(2u32.to_le_bytes());
        full.extend(2u32.to_le_bytes());
        for (name, off) in [("a", 96u32), ("hx_vk_pak", 99)] {
            let mut n = [0u8; 32];
            n[..name.len()].copy_from_slice(name.as_bytes());
            full.extend(n);
            full.extend(off.to_le_bytes());
            full.extend(3u32.to_le_bytes());
        }
        full.extend(b"dx1vk1");
        std::fs::write(d.join(PAK), &full).unwrap();
        assert!(set_in(&d, false).unwrap());
        let less = std::fs::read(d.join(PAK)).unwrap();
        assert_eq!((less.len(), &less[56..]), (59, &b"dx1"[..]));
        assert!(set_in(&d, true).unwrap());
        assert_eq!(std::fs::read(d.join(PAK)).unwrap(), full);
        std::fs::remove_dir_all(d).unwrap();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn wine_fixes_put_wine_before_proton_and_make_the_prefix_64_bit() {
        let t = "WINE=\"\"\nfor p in a b; do\n    if [ -x \"$p\" ]; then WINE=\"$p\"; break; fi\ndone\nWINEPREFIX=\"$DATA/wineprefix\" WINEDEBUG=-all exec \"$WINE\"\n";
        let f = with_wine_fixes(t);
        assert!(f.contains("HELIXSR_WINE") && f.contains("command -v wine"));
        assert!(f.contains("if [ -z \"$WINE\" ] && [ -x \"$p\" ]"));
        assert!(f.contains("WINEARCH=win64 WINEPREFIX="));
    }

    #[test]
    fn the_build_copy_stops_before_the_game_installer() {
        let t = "echo hi\nsay \"done\"\necho\nexec \"$PY\" \"$PKG/helixsr_install.py\" \"$HERE\" \"${INST[@]}\"\n";
        let p = without_game_install(t).unwrap();
        assert!(p.contains("exit 0") && !p.contains("helixsr_install.py"));
        assert!(p.starts_with("echo hi\n"));
        assert!(without_game_install("echo nothing to see\n").is_none());
    }

    use super::*;

    #[test]
    fn finds_script_in_subfolder() {
        let d = tempfile::tempdir().unwrap();
        let s = d.path().join("helixsr-scaler");
        std::fs::create_dir_all(&s).unwrap();
        std::fs::write(s.join(SCRIPT), "#!/bin/sh\n").unwrap();
        assert_eq!(find(d.path().to_str().unwrap()), Some(s.join(SCRIPT)));
        assert_eq!(command_text(), "./helixsr-setup.sh --yes --vulkan --rebuild");
    }
}
