//! One Morpheus at a time. The first one listens on a small Unix socket in the runtime folder; a second start (the
//! taskbar icon, the menu entry, a double click) finds it, asks it to show its window and exits, so a Morpheus that
//! sits in the tray comes up instead of a second window opening.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static WAKE: AtomicBool = AtomicBool::new(false);

pub enum Claim {
    /// This is the first Morpheus: keep the listener and serve it once the window exists.
    First(Option<UnixListener>),
    /// Another one is running and has been told to show itself.
    Other,
}

fn socket_path() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|d| d.is_dir()) {
        Some(d) => d.join("morpheus.sock"),
        None => {
            // no runtime folder: a per-user file in /tmp
            let uid = std::fs::metadata("/proc/self").map(|m| std::os::unix::fs::MetadataExt::uid(&m)).unwrap_or(0);
            PathBuf::from(format!("/tmp/morpheus-{uid}.sock"))
        }
    }
}

/// Asks a running Morpheus to show its window (`show`) or just reports in (`ping`, for the minimized autostart).
fn tell_running(msg: &str) -> bool {
    let Ok(mut s) = UnixStream::connect(socket_path()) else { return false };
    let _ = s.set_write_timeout(Some(Duration::from_secs(1)));
    s.write_all(msg.as_bytes()).is_ok()
}

/// Decides whether this process is the only Morpheus. `minimized`: started by autostart, so don't raise a running one.
/// If anything about the socket fails, Morpheus just starts (never refuses to run because of this).
pub fn claim(minimized: bool) -> Claim {
    if tell_running(if minimized { "ping\n" } else { "show\n" }) {
        return Claim::Other;
    }
    let path = socket_path();
    let _ = std::fs::remove_file(&path); // nobody answered: a leftover from a crash
    match UnixListener::bind(&path) {
        Ok(l) => Claim::First(Some(l)),
        Err(_) => {
            // lost a race with a second start at the same moment: the other one is the first
            if tell_running(if minimized { "ping\n" } else { "show\n" }) {
                Claim::Other
            } else {
                // can't listen (read-only folder ...): run anyway, without the one-instance guard
                Claim::First(None)
            }
        }
    }
}

/// Answers later starts: a `show` message raises the window (the UI polls `take_wake`).
pub fn serve(listener: Option<UnixListener>, ctx: eframe::egui::Context) {
    let Some(listener) = listener else { return };
    let _ = std::thread::Builder::new().name("morpheus-instance".into()).spawn(move || {
        for conn in listener.incoming().flatten() {
            let mut conn = conn;
            let _ = conn.set_read_timeout(Some(Duration::from_millis(500)));
            let mut buf = String::new();
            let _ = conn.read_to_string(&mut buf);
            if buf.trim() == "show" {
                WAKE.store(true, Ordering::Relaxed);
            }
            ctx.request_repaint();
        }
    });
}

/// True once when a second start asked this Morpheus to show itself.
pub fn take_wake() -> bool {
    WAKE.swap(false, Ordering::Relaxed)
}
