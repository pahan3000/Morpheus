//! The kernel's CPU-vulnerability fixes (Spectre, Meltdown, ...) cost speed on older CPUs. This turns
//! them off or on again by adding / removing `mitigations=off` in the boot options, for the boot
//! loaders it can edit safely: GRUB and systemd-boot (`/etc/kernel/cmdline` or its entry files). It edits
//! only the boot loader that really started this boot (systemd-boot says so in an EFI variable), so a
//! leftover config of another one is never touched.
//!
//! The new file text is worked out here, as the normal user, and written to a temp file. Only the copy
//! into place (with a `.morpheus-bak` backup beside the original) and the boot menu refresh run through
//! `pkexec`. The change takes effect after a restart. It lowers security: the UI says so and asks first.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const OPT: &str = "mitigations=off";

/// How the boot options of this machine can be edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// `/etc/default/grub` (GRUB_CMDLINE_LINUX_DEFAULT), then the grub config is rebuilt.
    Grub { file: PathBuf, regen: Vec<String> },
    /// systemd-boot. Its files sit on the boot partition (`/boot`, `/efi`), which only root can read on
    /// many systems, so everything is edited by one script that runs as root: the entry files,
    /// `/etc/kernel/cmdline` and `/etc/sdboot-manage.conf` (CachyOS) where they exist.
    SystemdBoot,
}

impl Target {
    pub fn name(&self) -> &'static str {
        match self {
            Target::Grub { .. } => "GRUB",
            Target::SystemdBoot => "systemd-boot",
        }
    }
}

fn find_in_path(bin: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(bin)).find(|f| f.is_file()))
}

/// The command that rebuilds the GRUB config on this system, if one is found. The config file itself
/// may sit in a /boot that only root can read, so its place is a good guess when it can't be seen.
fn grub_regen() -> Option<Vec<String>> {
    if find_in_path("update-grub").is_some() {
        return Some(vec!["update-grub".into()]);
    }
    let tool = ["grub-mkconfig", "grub2-mkconfig"].into_iter().find(|t| find_in_path(t).is_some())?;
    let out = if Path::new("/boot/grub2/grub.cfg").exists() || (tool == "grub2-mkconfig" && !Path::new("/boot/grub/grub.cfg").exists()) {
        "/boot/grub2/grub.cfg"
    } else {
        "/boot/grub/grub.cfg"
    };
    Some(vec![tool.into(), "-o".into(), out.into()])
}

/// The text a boot loader left in its EFI variable (UTF-16 after a 4-byte header), as plain text.
fn efi_var_text(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.get(4..).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units).trim_matches('\0').to_string()
}

/// True when a `LoaderInfo` text says systemd-boot ("systemd-boot 255.4-1").
fn is_systemd_boot_info(text: &str) -> bool {
    text.to_ascii_lowercase().contains("systemd-boot")
}

/// True when systemd-boot started this boot. It says so in the `LoaderInfo` EFI variable; GRUB and
/// the others do not set it. This is how a leftover /etc/default/grub (or leftover entry files)
/// is told apart from the boot loader that is really in use.
fn booted_with_systemd_boot() -> bool {
    let Ok(rd) = std::fs::read_dir("/sys/firmware/efi/efivars") else { return false };
    rd.flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("LoaderInfo-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f"))
        .any(|e| std::fs::read(e.path()).map(|b| is_systemd_boot_info(&efi_var_text(&b))).unwrap_or(false))
}

/// Finds out what can be edited here, for the boot loader that really started this boot. `None`: a
/// boot loader Morpheus does not edit (the UI then shows the option for the user to add by hand).
pub fn detect() -> Option<Target> {
    if booted_with_systemd_boot() {
        return detect_systemd_boot();
    }
    detect_grub()
}

fn detect_grub() -> Option<Target> {
    let grub = Path::new("/etc/default/grub");
    if grub.is_file() {
        if let (Ok(text), Some(regen)) = (std::fs::read_to_string(grub), grub_regen()) {
            if text.lines().any(|l| l.trim_start().starts_with("GRUB_CMDLINE_LINUX_DEFAULT=")) {
                return Some(Target::Grub { file: grub.to_path_buf(), regen });
            }
        }
    }
    None
}

/// systemd-boot says so itself (EFI variable), so nothing on the boot partition has to be readable.
fn detect_systemd_boot() -> Option<Target> {
    Some(Target::SystemdBoot)
}

/// What Morpheus looked at, in one line, for the case where it found nothing it can edit.
pub fn diagnose() -> String {
    let mut parts: Vec<String> = Vec::new();
    let efi = Path::new("/sys/firmware/efi").exists();
    let loader = std::fs::read_dir("/sys/firmware/efi/efivars").ok().and_then(|rd| {
        rd.flatten()
            .find(|e| e.file_name().to_string_lossy().starts_with("LoaderInfo-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f"))
            .and_then(|e| std::fs::read(e.path()).ok())
            .map(|b| efi_var_text(&b))
    });
    parts.push(match (efi, loader) {
        (_, Some(t)) => format!("this boot was started by: {t}"),
        (true, None) => "UEFI boot, and the boot loader did not report itself (not systemd-boot)".to_string(),
        (false, None) => "BIOS boot (no UEFI)".to_string(),
    });
    let grub = Path::new("/etc/default/grub");
    parts.push(format!(
        "/etc/default/grub: {}",
        if !grub.exists() {
            "missing"
        } else if std::fs::read_to_string(grub).is_err() {
            "not readable"
        } else if !std::fs::read_to_string(grub).unwrap_or_default().lines().any(|l| l.trim_start().starts_with("GRUB_CMDLINE_LINUX_DEFAULT=")) {
            "has no GRUB_CMDLINE_LINUX_DEFAULT line"
        } else {
            "ok"
        }
    ));
    parts.push(format!("GRUB rebuild tool: {}", if grub_regen().is_some() { "found" } else { "not found" }));
    let kc = Path::new("/etc/kernel/cmdline");
    parts.push(format!("/etc/kernel/cmdline: {}", if !kc.exists() { "missing" } else if std::fs::read_to_string(kc).is_err() { "not readable" } else { "ok" }));
    let mut entry_dirs: Vec<String> = Vec::new();
    for d in ["/boot/loader/entries", "/efi/loader/entries", "/boot/efi/loader/entries"] {
        match std::fs::read_dir(d) {
            Ok(rd) => entry_dirs.push(format!("{d} ({} files)", rd.flatten().count())),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => entry_dirs.push(format!("{d} (not readable)")),
            Err(_) => {}
        }
    }
    parts.push(format!("systemd-boot entries: {}", if entry_dirs.is_empty() { "none found".to_string() } else { entry_dirs.join(", ") }));
    for (name, file) in [("Limine", "/etc/default/limine"), ("rEFInd", "/boot/EFI/refind/refind.conf"), ("Limine config", "/boot/limine.conf")] {
        if Path::new(file).exists() {
            parts.push(format!("{name} found ({file}), Morpheus does not edit it"));
        }
    }
    parts.join("; ")
}

/// True when the options of the running kernel hold `mitigations=off`.
pub fn running_with_off() -> bool {
    std::fs::read_to_string("/proc/cmdline").map(|t| has_opt(&t)).unwrap_or(false)
}

fn has_opt(s: &str) -> bool {
    s.split_whitespace().any(|w| w == OPT)
}

/// Any `mitigations=` word (off, auto, auto,nosmt ...) removed.
fn strip_opt(s: &str) -> String {
    s.split_whitespace().filter(|w| !w.starts_with("mitigations=")).collect::<Vec<_>>().join(" ")
}

fn with_opt(s: &str, on: bool) -> String {
    let base = strip_opt(s);
    match (on, base.is_empty()) {
        (true, true) => OPT.to_string(),
        (true, false) => format!("{base} {OPT}"),
        (false, _) => base,
    }
}

/// `GRUB_CMDLINE_LINUX_DEFAULT="quiet splash"` -> with the option added or removed. Other lines are
/// left alone. Returns None when the line is not in the file.
pub fn edit_grub(text: &str, off: bool) -> Option<String> {
    let mut found = false;
    let mut out: Vec<String> = Vec::new();
    for l in text.lines() {
        let t = l.trim_start();
        if !found && t.starts_with("GRUB_CMDLINE_LINUX_DEFAULT=") {
            let val = &t["GRUB_CMDLINE_LINUX_DEFAULT=".len()..];
            let quote = val.chars().next().filter(|c| *c == '"' || *c == '\'');
            let inner = match quote {
                Some(q) => val[1..].rsplit_once(q).map(|(a, _)| a).unwrap_or(&val[1..]),
                None => val.trim(),
            };
            let q = quote.unwrap_or('"');
            out.push(format!("GRUB_CMDLINE_LINUX_DEFAULT={q}{}{q}", with_opt(inner, off)));
            found = true;
        } else {
            out.push(l.to_string());
        }
    }
    found.then(|| out.join("\n") + "\n")
}

/// A note Morpheus keeps after it turned the fixes off, because systemd-boot's files may be unreadable.
fn marker() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/mitigations-off")
}

/// True when the saved boot options already hold the option.
pub fn is_set(t: &Target) -> bool {
    match t {
        Target::Grub { file, .. } => std::fs::read_to_string(file)
            .unwrap_or_default()
            .lines()
            .any(|l| l.trim_start().starts_with("GRUB_CMDLINE_LINUX_DEFAULT=") && has_opt(&l.replace(['"', '\''], " "))),
        Target::SystemdBoot => marker().exists(),
    }
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The root script for systemd-boot. `entry_dirs`, `cmdline` and `conf` are the places it edits where
/// they exist (a parameter so a test can point it at a temp folder). The first backup of each file is
/// kept as `<file>.morpheus-bak`. Fails (exit 3) when no entry file and no other file was found.
fn sdboot_script(on: bool, entry_dirs: &[&str], cmdline: &str, conf: &str) -> String {
    let (strip_opts, add_cmd, add_conf) = if on {
        (
            "s/[[:space:]]+mitigations=[^[:space:]]*//g;s/[[:space:]]*$/ mitigations=off/",
            "s/[[:space:]]*$/ mitigations=off/",
            "if grep -q '^[[:space:]]*LINUX_OPTIONS=\"' \"$C\"; then sed -i -E '/^[[:space:]]*LINUX_OPTIONS=\"/s/\"[[:space:]]*$/ mitigations=off\"/' \"$C\"; else printf '\\nLINUX_OPTIONS=\"mitigations=off\"\\n' >> \"$C\"; fi",
        )
    } else {
        ("s/[[:space:]]+mitigations=[^[:space:]]*//g", "", "")
    };
    let dirs = entry_dirs.iter().map(|d| quote(d)).collect::<Vec<_>>().join(" ");
    format!(
        r#"set -e
n=0
bak() {{ [ -e "$1.morpheus-bak" ] || cp -p -- "$1" "$1.morpheus-bak"; }}
for d in {dirs}; do
  for f in "$d"/*.conf; do
    [ -f "$f" ] || continue
    grep -q '^options' "$f" || continue
    bak "$f"
    sed -i -E '/^options[[:space:]]/{{{strip_opts}}}' "$f"
    n=$((n+1))
  done
done
K={cmdline}
if [ -f "$K" ]; then
  bak "$K"
  sed -i -E 's/(^|[[:space:]]+)mitigations=[^[:space:]]*//g' "$K"
  {add_cmd_line}
  n=$((n+1))
fi
C={conf}
if [ -f "$C" ]; then
  bak "$C"
  sed -i -E '/^[[:space:]]*LINUX_OPTIONS=/s/[[:space:]]*mitigations=[^"[:space:]]*//g' "$C"
  {add_conf}
  n=$((n+1))
fi
[ "$n" -gt 0 ] || {{ echo "found no systemd-boot entry files or /etc/kernel/cmdline to change" >&2; exit 3; }}
"#,
        dirs = dirs,
        strip_opts = strip_opts,
        cmdline = quote(cmdline),
        conf = quote(conf),
        add_cmd_line = if add_cmd.is_empty() { String::new() } else { format!("sed -i -E '{add_cmd}' \"$K\"") },
        add_conf = add_conf,
    )
}

/// Writes the edited files to a temp folder and returns the root script that puts them in place.
fn plan(t: &Target, off: bool, tmp: &Path) -> Result<String, String> {
    match t {
        Target::SystemdBoot => Ok(sdboot_script(off, &["/boot/loader/entries", "/efi/loader/entries", "/boot/efi/loader/entries"], "/etc/kernel/cmdline", "/etc/sdboot-manage.conf")),
        Target::Grub { file, regen } => {
            std::fs::create_dir_all(tmp).map_err(|e| format!("could not make a temp folder: {e}"))?;
            let old = std::fs::read_to_string(file).map_err(|e| format!("could not read {}: {e}", file.display()))?;
            let new = edit_grub(&old, off).ok_or("GRUB_CMDLINE_LINUX_DEFAULT is not in /etc/default/grub")?;
            let staged = tmp.join("new0");
            std::fs::write(&staged, new).map_err(|e| format!("could not write {}: {e}", staged.display()))?;
            let (f, st) = (quote(&file.to_string_lossy()), quote(&staged.to_string_lossy()));
            // The first backup is kept: the one made before Morpheus's first change.
            let mut script = format!("set -e\n[ -e {f}.morpheus-bak ] || cp -p -- {f} {f}.morpheus-bak\ncat -- {st} > {f}\n");
            script.push_str(&regen.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" "));
            script.push('\n');
            Ok(script)
        }
    }
}

/// What the background change is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    Idle,
    Working,
    /// Finished: Ok(message) or Err(message).
    Done(Result<String, String>),
}

fn job() -> &'static Mutex<Job> {
    static J: OnceLock<Mutex<Job>> = OnceLock::new();
    J.get_or_init(|| Mutex::new(Job::Idle))
}

pub fn state() -> Job {
    job().lock().map(|j| j.clone()).unwrap_or(Job::Idle)
}

/// Forgets a finished result (after the UI has shown it).
pub fn clear() {
    if let Ok(mut j) = job().lock() {
        if matches!(*j, Job::Done(_)) {
            *j = Job::Idle;
        }
    }
}

/// Starts the change on a thread (the password prompt would freeze the window otherwise).
/// `off`: true adds `mitigations=off`, false removes it.
pub fn start(t: Target, off: bool) {
    {
        let Ok(mut j) = job().lock() else { return };
        if *j == Job::Working {
            return;
        }
        *j = Job::Working;
    }
    std::thread::spawn(move || {
        let r = apply(&t, off);
        if let Ok(mut j) = job().lock() {
            *j = Job::Done(r);
        }
    });
}

fn apply(t: &Target, off: bool) -> Result<String, String> {
    if find_in_path("pkexec").is_none() {
        return Err("pkexec isn't installed (polkit), so Morpheus can't ask for the password".into());
    }
    let tmp = std::env::temp_dir().join(format!("morpheus-mitig-{}", std::process::id()));
    let script = plan(t, off, &tmp);
    let result = script.and_then(|s| {
        let out = std::process::Command::new("pkexec").args(["sh", "-c", &s]).output().map_err(|e| format!("could not run pkexec: {e}"))?;
        if out.status.success() {
            Ok(())
        } else if matches!(out.status.code(), Some(126) | Some(127)) {
            Err("the password prompt was cancelled or refused, nothing was changed".to_string())
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            Err(format!("could not change the boot options: {}", err.lines().last().unwrap_or("unknown error")))
        }
    });
    let _ = std::fs::remove_dir_all(&tmp);
    result?;
    if matches!(t, Target::SystemdBoot) {
        if off {
            if let Some(d) = marker().parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(marker(), "mitigations=off was added to the systemd-boot options by Morpheus\n");
        } else {
            let _ = std::fs::remove_file(marker());
        }
    }
    Ok(if off {
        format!("Added {OPT} to {}. It takes effect after a restart.", t.name())
    } else {
        format!("Removed {OPT} from {}. It takes effect after a restart.", t.name())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grub_line_gets_and_loses_the_option() {
        let t = "GRUB_TIMEOUT=5\nGRUB_CMDLINE_LINUX_DEFAULT=\"quiet splash\"\nGRUB_CMDLINE_LINUX=\"\"\n";
        let on = edit_grub(t, true).unwrap();
        assert!(on.contains("GRUB_CMDLINE_LINUX_DEFAULT=\"quiet splash mitigations=off\""));
        assert!(on.contains("GRUB_TIMEOUT=5") && on.contains("GRUB_CMDLINE_LINUX=\"\""));
        let back = edit_grub(&on, false).unwrap();
        assert!(back.contains("GRUB_CMDLINE_LINUX_DEFAULT=\"quiet splash\""));
    }

    #[test]
    fn grub_empty_and_single_quotes() {
        assert!(edit_grub("GRUB_CMDLINE_LINUX_DEFAULT=\"\"\n", true).unwrap().contains("=\"mitigations=off\""));
        assert!(edit_grub("GRUB_CMDLINE_LINUX_DEFAULT='quiet'\n", true).unwrap().contains("='quiet mitigations=off'"));
        assert_eq!(edit_grub("GRUB_TIMEOUT=5\n", true), None);
    }

    #[test]
    fn other_mitigation_words_are_replaced_not_doubled() {
        let t = "GRUB_CMDLINE_LINUX_DEFAULT=\"quiet mitigations=auto,nosmt\"\n";
        assert!(edit_grub(t, true).unwrap().contains("\"quiet mitigations=off\""));
        assert!(edit_grub(&edit_grub(t, true).unwrap(), true).unwrap().matches(OPT).count() == 1);
    }

    fn run_script(on: bool, dir: &Path) -> std::process::Output {
        let entries = dir.join("entries");
        let script = sdboot_script(on, &[&entries.to_string_lossy()], &dir.join("cmdline").to_string_lossy(), &dir.join("sdboot-manage.conf").to_string_lossy());
        std::process::Command::new("sh").arg("-c").arg(script).output().unwrap()
    }

    fn setup(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("morpheus-mitig-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("entries")).unwrap();
        std::fs::write(d.join("entries/linux-cachyos.conf"), "title CachyOS\nlinux /vmlinuz\noptions root=UUID=abc rw quiet\n").unwrap();
        std::fs::write(d.join("entries/linux-cachyos-lts.conf"), "title LTS\noptions root=UUID=abc rw mitigations=auto\n").unwrap();
        std::fs::write(d.join("cmdline"), "root=UUID=abc rw quiet\n").unwrap();
        std::fs::write(d.join("sdboot-manage.conf"), "LINUX_OPTIONS=\"splash\"\nOTHER=1\n").unwrap();
        d
    }

    #[test]
    fn systemd_boot_script_adds_and_removes_everywhere() {
        let d = setup("a");
        let o = run_script(true, &d);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let rd = |f: &str| std::fs::read_to_string(d.join(f)).unwrap();
        assert!(rd("entries/linux-cachyos.conf").contains("options root=UUID=abc rw quiet mitigations=off\n"));
        assert!(rd("entries/linux-cachyos.conf").contains("title CachyOS"));
        assert!(rd("entries/linux-cachyos-lts.conf").contains("options root=UUID=abc rw mitigations=off\n"));
        assert_eq!(rd("cmdline"), "root=UUID=abc rw quiet mitigations=off\n");
        assert!(rd("sdboot-manage.conf").contains("LINUX_OPTIONS=\"splash mitigations=off\"\nOTHER=1"));
        // twice does not double it
        assert!(run_script(true, &d).status.success());
        assert_eq!(rd("cmdline").matches("mitigations=off").count(), 1);
        assert_eq!(rd("sdboot-manage.conf").matches("mitigations=off").count(), 1);
        // and off puts everything back (the lts entry had mitigations=auto: that is gone, the backup keeps it)
        assert!(run_script(false, &d).status.success());
        assert_eq!(rd("entries/linux-cachyos.conf"), "title CachyOS\nlinux /vmlinuz\noptions root=UUID=abc rw quiet\n");
        assert_eq!(rd("cmdline"), "root=UUID=abc rw quiet\n");
        assert_eq!(rd("sdboot-manage.conf"), "LINUX_OPTIONS=\"splash\"\nOTHER=1\n");
        assert!(rd("entries/linux-cachyos-lts.conf.morpheus-bak").contains("mitigations=auto"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn systemd_boot_script_adds_linux_options_when_missing() {
        let d = setup("b");
        std::fs::write(d.join("sdboot-manage.conf"), "#LINUX_OPTIONS=\"\"\nOTHER=1\n").unwrap();
        assert!(run_script(true, &d).status.success());
        assert!(std::fs::read_to_string(d.join("sdboot-manage.conf")).unwrap().contains("\nLINUX_OPTIONS=\"mitigations=off\"\n"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn systemd_boot_script_fails_when_nothing_is_found() {
        let d = setup("c");
        std::fs::remove_dir_all(d.join("entries")).unwrap();
        std::fs::remove_file(d.join("cmdline")).unwrap();
        std::fs::remove_file(d.join("sdboot-manage.conf")).unwrap();
        let o = run_script(true, &d);
        assert_eq!(o.status.code(), Some(3));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn systemd_boot_is_told_from_the_efi_variable() {
        // 4 bytes of attributes, then "systemd-boot 255" in UTF-16LE with a closing NUL.
        let mut b = vec![6u8, 0, 0, 0];
        for u in "systemd-boot 255\0".encode_utf16() {
            b.extend_from_slice(&u.to_le_bytes());
        }
        assert!(is_systemd_boot_info(&efi_var_text(&b)));
        let mut g = vec![6u8, 0, 0, 0];
        for u in "GRUB 2.12\0".encode_utf16() {
            g.extend_from_slice(&u.to_le_bytes());
        }
        assert!(!is_systemd_boot_info(&efi_var_text(&g)));
        assert_eq!(efi_var_text(&[1, 2]), "");
    }

    #[test]
    fn option_is_found() {
        assert!(has_opt("quiet mitigations=off splash"));
        assert!(!has_opt("quiet mitigations=auto"));
    }
}
