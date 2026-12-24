//! LACT (the AMD GPU control app) while a game is suspended.
//!
//! A LACT profile with a GameMode rule stays active for as long as the game is registered with GameMode, and a
//! frozen game stays registered, so the GPU keeps its "gaming" clocks and power while nothing is being drawn.
//! While any game is suspended Morpheus switches LACT to a plain profile (normally "Default") and, on resume
//! (or when the game quits, or Morpheus closes), puts LACT back the way it was. It talks to the LACT daemon through
//! `lact cli profile ...`, so `lact` must be installed and the user allowed by the daemon (`admin_user` /
//! `admin_group` in /etc/lact/config.yaml).

use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;
use std::time::Duration;

/// What LACT was set to before Morpheus switched it, so it can be put back.
#[derive(Debug, Clone, PartialEq)]
struct Saved {
    /// The profile that was active (`None` when `lact cli profile get` said nothing usable).
    profile: Option<String>,
    /// Whether LACT was switching profiles by its own rules (the GameMode one among them).
    auto_switch: bool,
}

enum Job {
    Park(String),
    /// Put LACT back; the sender, when given, is told when it is done.
    Unpark(Option<Sender<()>>),
}

pub fn available() -> bool {
    crate::launch::find_in_path("lact").is_some()
}

/// `lact cli <args>`: the trimmed text it printed, or what went wrong.
fn run(args: &[&str]) -> Result<String, String> {
    let exe = crate::launch::find_in_path("lact").ok_or("`lact` is not installed (not in PATH)")?;
    let out = Command::new(exe)
        .arg("cli")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run lact: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() {
        Ok(stdout)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let why = if err.is_empty() { stdout } else { err };
        Err(format!("lact cli {}: {why}", args.join(" ")))
    }
}

/// `lact cli profile auto-switch get` prints "enabled" or "disabled".
fn is_enabled(text: &str) -> bool {
    text.lines().next().is_some_and(|l| l.trim().eq_ignore_ascii_case("enabled"))
}

/// `lact cli profile get` prints the profile's name on a line of its own.
fn profile_name(text: &str) -> Option<String> {
    text.lines().map(str::trim).find(|l| !l.is_empty()).map(str::to_string)
}

fn log(msg: &str) {
    crate::advanced::overlay_log(&format!("lact: {msg}"));
}

fn park(name: &str, saved: &mut Option<Saved>) {
    if saved.is_some() {
        return; // already parked
    }
    let profile = run(&["profile", "get"]).ok().as_deref().and_then(profile_name);
    let auto_switch = run(&["profile", "auto-switch", "get"]).is_ok_and(|t| is_enabled(&t));
    // With auto-switch on, LACT would put the GameMode profile straight back.
    if auto_switch {
        if let Err(e) = run(&["profile", "auto-switch", "disable"]) {
            log(&format!("couldn't pause automatic switching: {e}"));
            return;
        }
    }
    if let Err(e) = run(&["profile", "set", name]) {
        log(&format!("couldn't switch to \"{name}\": {e}"));
        if auto_switch {
            let _ = run(&["profile", "auto-switch", "enable"]);
        }
        return;
    }
    // Setting a profile by hand may turn automatic switching back on in some LACT versions.
    if auto_switch || run(&["profile", "auto-switch", "get"]).is_ok_and(|t| is_enabled(&t)) {
        let _ = run(&["profile", "auto-switch", "disable"]);
    }
    log(&format!("game suspended: \"{}\" -> \"{name}\"", profile.as_deref().unwrap_or("?")));
    *saved = Some(Saved { profile, auto_switch });
}

fn unpark(saved: &mut Option<Saved>) {
    let Some(s) = saved.take() else { return };
    if let Some(p) = &s.profile {
        if let Err(e) = run(&["profile", "set", p]) {
            log(&format!("couldn't switch back to \"{p}\": {e}"));
        }
    }
    if s.auto_switch {
        // Back on its own rules: the GameMode one picks the gaming profile again while the game runs.
        if let Err(e) = run(&["profile", "auto-switch", "enable"]) {
            log(&format!("couldn't turn automatic switching back on: {e}"));
        }
    } else {
        let _ = run(&["profile", "auto-switch", "disable"]);
    }
    log(&format!("game running again: back to \"{}\"{}", s.profile.as_deref().unwrap_or("?"), if s.auto_switch { " (automatic switching on)" } else { "" }));
}

/// One worker thread does every `lact` call in order, so a quick suspend / resume can't interleave them.
fn worker() -> &'static Sender<Job> {
    static TX: OnceLock<Sender<Job>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::spawn(move || {
            let mut saved: Option<Saved> = None;
            while let Ok(job) = rx.recv() {
                match job {
                    Job::Park(name) => park(&name, &mut saved),
                    Job::Unpark(done) => {
                        unpark(&mut saved);
                        if let Some(d) = done {
                            let _ = d.send(());
                        }
                    }
                }
            }
        });
        tx
    })
}

/// Lives in the app: follows "is a game suspended" and keeps LACT in step. Dropping it (Morpheus closing)
/// puts LACT back, so a suspended game never leaves LACT stuck on the default profile.
#[derive(Default)]
pub struct Guard {
    parked: bool,
}

impl Guard {
    /// Call on every poll. `want_parked`: a game is suspended and the setting is on. `profile`: the LACT profile to use then.
    pub fn follow(&mut self, want_parked: bool, profile: &str) {
        if want_parked == self.parked {
            return;
        }
        let name = profile.trim();
        if want_parked {
            if name.is_empty() || !available() {
                return; // nothing to do; asked again on the next poll
            }
            self.parked = true;
            let _ = worker().send(Job::Park(name.to_string()));
        } else {
            self.parked = false;
            let _ = worker().send(Job::Unpark(None));
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.parked {
            let (tx, rx) = channel();
            if worker().send(Job::Unpark(Some(tx))).is_ok() {
                let _ = rx.recv_timeout(Duration::from_secs(5));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_switch_text() {
        assert!(is_enabled("enabled\n"));
        assert!(is_enabled("Enabled"));
        assert!(!is_enabled("disabled"));
        assert!(!is_enabled(""));
    }

    #[test]
    fn profile_text() {
        assert_eq!(profile_name("Gaming\n"), Some("Gaming".to_string()));
        assert_eq!(profile_name("\n  Default \n"), Some("Default".to_string()));
        assert_eq!(profile_name(""), None);
    }
}
