//! Hides the mouse pointer over a running game while the controller is in use.
//!
//! Morpheus's own windows hide it through egui (see `pad_active` in ui.rs). A game is another program, so
//! this goes through the X server: `XFixesHideCursor` on the root window. Proton games run under
//! XWayland, so on a Wayland desktop only the games (X windows) lose the pointer, not the desktop or
//! native Wayland windows. On a plain X11 session the hidden pointer is global while a game runs, but it
//! comes back with the first mouse movement and when the game ends.
//!
//! libX11 and libXfixes are loaded with `dlopen` when first needed, so nothing is linked or installed.
//! A native Wayland game (gamescope, SDL on Wayland) is out of reach for this.
//!
//! Rules, checked every 100 ms by one background thread:
//! * only while a game is running and the option is on;
//! * hidden once a controller button / stick was used more recently than the mouse;
//! * shown again as soon as the mouse is moved or clicked, or the game ends (closing the connection also shows it).
//!
//! "The mouse was used" comes from the mouse devices themselves (`/dev/input`, needs the `input` group like
//! the hotkeys): a game that keeps re-centring the pointer moves it all the time without anybody touching
//! the mouse, so the pointer position alone cannot tell. Without access to `/dev/input` the position is used.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CString};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Once, OnceLock};
use std::time::{Duration, Instant};

static GAME_RUNNING: AtomicBool = AtomicBool::new(false);
static ENABLED: AtomicBool = AtomicBool::new(true);
static PAD_MS: AtomicU64 = AtomicU64::new(0);
static START: Once = Once::new();
/// The overlay is up: it hides and shows its own pointer, so this module keeps its hands off.
static OVERLAY: AtomicBool = AtomicBool::new(false);

pub fn set_overlay_open(on: bool) {
    OVERLAY.store(on, Ordering::Relaxed);
}
/// Last real mouse movement / click, read from the mouse devices (0 = never).
static MOUSE_MS: AtomicU64 = AtomicU64::new(0);
/// At least one mouse device is being read, so `MOUSE_MS` can be trusted.
static EVDEV_OK: AtomicBool = AtomicBool::new(false);

pub fn now_ms() -> u64 {
    static T0: OnceLock<Instant> = OnceLock::new();
    T0.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1 // never 0: 0 means "never"
}

/// A game process exists (or not). Starts the watcher thread the first time it is true.
pub fn set_game_running(on: bool) {
    GAME_RUNNING.store(on, Ordering::Relaxed);
    if on {
        START.call_once(|| {
            let _ = std::thread::Builder::new().name("morpheus-cursor".into()).spawn(run);
            let _ = std::thread::Builder::new().name("morpheus-mouse".into()).spawn(watch_mice);
        });
    }
}

/// Settings: hide the pointer while a controller is in use.
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// A controller button or stick was used just now.
pub fn note_pad() {
    PAD_MS.store(now_ms(), Ordering::Relaxed);
}

/// When the controller was last used, on `now_ms`'s clock (0 = not yet).
pub fn pad_at() -> u64 {
    PAD_MS.load(Ordering::Relaxed)
}

/// A controller button or stick was used within the last `ms` milliseconds.
pub fn pad_recent(ms: u64) -> bool {
    let p = PAD_MS.load(Ordering::Relaxed);
    p != 0 && now_ms().saturating_sub(p) <= ms
}

type OpenFn = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type CloseFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type RootFn = unsafe extern "C" fn(*mut c_void) -> c_ulong;
type FlushFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type QueryPtrFn = unsafe extern "C" fn(*mut c_void, c_ulong, *mut c_ulong, *mut c_ulong, *mut c_int, *mut c_int, *mut c_int, *mut c_int, *mut c_uint) -> c_int;
type FixesExtFn = unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int) -> c_int;
type FixesVerFn = unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int) -> c_int;
type FixesCursorFn = unsafe extern "C" fn(*mut c_void, c_ulong);

struct Lib {
    open: OpenFn,
    close: CloseFn,
    root: RootFn,
    flush: FlushFn,
    query_ptr: QueryPtrFn,
    fixes_ext: FixesExtFn,
    fixes_ver: FixesVerFn,
    hide: FixesCursorFn,
    show: FixesCursorFn,
}

unsafe fn sym<T: Copy>(h: *mut c_void, name: &str) -> Option<T> {
    let c = CString::new(name).ok()?;
    let p = unsafe { libc::dlsym(h, c.as_ptr()) };
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&p) })
    }
}

fn load() -> Option<Lib> {
    unsafe {
        let open_lib = |name: &str| {
            let c = CString::new(name).ok()?;
            let h = libc::dlopen(c.as_ptr(), libc::RTLD_NOW);
            (!h.is_null()).then_some(h)
        };
        let x11 = open_lib("libX11.so.6")?;
        let xfixes = open_lib("libXfixes.so.3")?;
        Some(Lib {
            open: sym(x11, "XOpenDisplay")?,
            close: sym(x11, "XCloseDisplay")?,
            root: sym(x11, "XDefaultRootWindow")?,
            flush: sym(x11, "XFlush")?,
            query_ptr: sym(x11, "XQueryPointer")?,
            fixes_ext: sym(xfixes, "XFixesQueryExtension")?,
            fixes_ver: sym(xfixes, "XFixesQueryVersion")?,
            hide: sym(xfixes, "XFixesHideCursor")?,
            show: sym(xfixes, "XFixesShowCursor")?,
        })
    }
}

struct Conn<'a> {
    lib: &'a Lib,
    dpy: *mut c_void,
    root: c_ulong,
}

impl<'a> Conn<'a> {
    fn open(lib: &'a Lib) -> Option<Self> {
        std::env::var_os("DISPLAY")?;
        unsafe {
            let dpy = (lib.open)(std::ptr::null());
            if dpy.is_null() {
                return None;
            }
            let (mut ev, mut err) = (0, 0);
            let (mut major, mut minor) = (4, 0); // hiding the cursor needs XFixes 4
            if (lib.fixes_ext)(dpy, &mut ev, &mut err) == 0 || (lib.fixes_ver)(dpy, &mut major, &mut minor) == 0 || major < 4 {
                (lib.close)(dpy);
                return None;
            }
            let root = (lib.root)(dpy);
            Some(Self { lib, dpy, root })
        }
    }

    fn pointer(&self) -> Option<(i32, i32)> {
        unsafe {
            let (mut r, mut c) = (0, 0);
            let (mut rx, mut ry, mut wx, mut wy, mut mask) = (0, 0, 0, 0, 0);
            ((self.lib.query_ptr)(self.dpy, self.root, &mut r, &mut c, &mut rx, &mut ry, &mut wx, &mut wy, &mut mask) != 0).then_some((rx, ry))
        }
    }

    fn set_hidden(&self, hide: bool) {
        unsafe {
            if hide {
                (self.lib.hide)(self.dpy, self.root);
            } else {
                (self.lib.show)(self.dpy, self.root);
            }
            (self.lib.flush)(self.dpy);
        }
    }
}

impl Drop for Conn<'_> {
    fn drop(&mut self) {
        // Closing the connection also gives the pointer back.
        unsafe {
            (self.lib.close)(self.dpy);
        }
    }
}

fn run() {
    let Some(lib) = load() else { return }; // no X libraries: Wayland-only box, nothing to do
    let mut conn: Option<Conn> = None;
    let (mut hidden, mut last_pos, mut mouse_ms) = (false, None::<(i32, i32)>, 0u64);
    loop {
        std::thread::sleep(Duration::from_millis(100));
        let active = GAME_RUNNING.load(Ordering::Relaxed) && ENABLED.load(Ordering::Relaxed) && !OVERLAY.load(Ordering::Relaxed);
        if !active {
            if conn.take().is_some() {
                hidden = false; // dropped: the connection is closed and the pointer is back
            }
            continue;
        }
        if conn.is_none() {
            conn = Conn::open(&lib);
            last_pos = None;
            mouse_ms = 0;
            if conn.is_none() {
                std::thread::sleep(Duration::from_secs(3));
                continue;
            }
        }
        let Some(c) = conn.as_ref() else { continue };
        if EVDEV_OK.load(Ordering::Relaxed) {
            mouse_ms = MOUSE_MS.load(Ordering::Relaxed); // the real mouse, not a pointer the game moves itself
        } else if let Some(p) = c.pointer() {
            if last_pos.is_some() && last_pos != Some(p) {
                mouse_ms = now_ms();
            }
            last_pos = Some(p);
        }
        let pad = PAD_MS.load(Ordering::Relaxed);
        if hidden && mouse_ms > pad {
            c.set_hidden(false);
            hidden = false;
        } else if !hidden && pad > mouse_ms {
            c.set_hidden(true);
            hidden = true;
        }
    }
}

// ---- the mouse devices (linux/input.h)

const fn ioc_read(ty: u8, nr: u8, size: usize) -> libc::c_ulong {
    ((2u32 << 30) | ((size as u32) << 16) | ((ty as u32) << 8) | nr as u32) as libc::c_ulong
}

fn ioctl_read(file: &std::fs::File, request: libc::c_ulong, buf: &mut [u8]) -> bool {
    use std::os::fd::AsRawFd;
    // SAFETY: `buf` is valid for the size encoded in the request, and the fd is open.
    unsafe { libc::ioctl(file.as_raw_fd(), request as _, buf.as_mut_ptr()) >= 0 }
}

fn test_bit(bits: &[u8], n: usize) -> bool {
    bits.get(n / 8).is_some_and(|b| b & (1 << (n % 8)) != 0)
}

const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const REL_X: usize = 0;
const REL_Y: usize = 1;
const BTN_LEFT: usize = 0x110;

/// A mouse: relative X / Y movement and a left button (so not a pad, a keyboard or a touchpad).
fn is_mouse(file: &std::fs::File) -> bool {
    let mut types = [0u8; 4];
    if !ioctl_read(file, ioc_read(b'E', 0x20, 4), &mut types) || !test_bit(&types, EV_REL as usize) || !test_bit(&types, EV_KEY as usize) {
        return false;
    }
    let mut rel = [0u8; 2];
    if !ioctl_read(file, ioc_read(b'E', 0x20 + EV_REL as u8, 2), &mut rel) || !test_bit(&rel, REL_X) || !test_bit(&rel, REL_Y) {
        return false;
    }
    let mut keys = [0u8; 96];
    ioctl_read(file, ioc_read(b'E', 0x20 + EV_KEY as u8, 96), &mut keys) && test_bit(&keys, BTN_LEFT)
}

/// Reads every mouse in /dev/input and stamps `MOUSE_MS` on movement and clicks. Rescans every 3 s (plugged
/// in / unplugged). `EVDEV_OK` tells `run` whether this works (no access: the pointer position is used).
fn watch_mice() {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    let ev_size = std::mem::size_of::<libc::timeval>() + 8; // struct input_event: time, u16 type, u16 code, s32 value
    let tv = std::mem::size_of::<libc::timeval>();
    let mut devs: Vec<(String, std::fs::File)> = Vec::new();
    let mut last_scan: Option<Instant> = None;
    loop {
        if last_scan.is_none_or(|t| t.elapsed() >= Duration::from_secs(3)) {
            last_scan = Some(Instant::now());
            if let Ok(rd) = std::fs::read_dir("/dev/input") {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if !name.starts_with("event") || devs.iter().any(|(n, _)| *n == name) {
                        continue;
                    }
                    if let Ok(f) = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(e.path()) {
                        if is_mouse(&f) {
                            devs.push((name, f));
                        }
                    }
                }
            }
            EVDEV_OK.store(!devs.is_empty(), Ordering::Relaxed);
        }
        if devs.is_empty() {
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        let mut fds: Vec<libc::pollfd> = devs.iter().map(|(_, f)| libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
        // SAFETY: `fds` is a valid array of `fds.len()` pollfd structs.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 300) };
        if n <= 0 {
            continue;
        }
        let mut dead = Vec::new();
        for (i, p) in fds.iter().enumerate() {
            if p.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                dead.push(i);
                continue;
            }
            if p.revents & libc::POLLIN == 0 {
                continue;
            }
            let mut buf = [0u8; 64 * 32];
            loop {
                // SAFETY: `buf` is valid for `buf.len()` bytes and the fd is open.
                let got = unsafe { libc::read(p.fd, buf.as_mut_ptr().cast(), buf.len()) };
                if got <= 0 {
                    break;
                }
                for ev in buf[..got as usize].chunks_exact(ev_size) {
                    let ty = u16::from_ne_bytes([ev[tv], ev[tv + 1]]);
                    let code = u16::from_ne_bytes([ev[tv + 2], ev[tv + 3]]);
                    let val = i32::from_ne_bytes([ev[tv + 4], ev[tv + 5], ev[tv + 6], ev[tv + 7]]);
                    let moved = ty == EV_REL && val != 0;
                    let clicked = ty == EV_KEY && val == 1 && (0x110..0x118).contains(&code);
                    if moved || clicked {
                        MOUSE_MS.store(now_ms(), Ordering::Relaxed);
                    }
                }
            }
        }
        for i in dead.into_iter().rev() {
            devs.remove(i);
        }
        if devs.is_empty() {
            EVDEV_OK.store(false, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioctl_numbers_match_linux_input_h() {
        assert_eq!(ioc_read(b'E', 0x20 + 1, 96), 0x8060_4521); // EVIOCGBIT(EV_KEY, 96)
    }

    #[test]
    fn clock_is_never_zero_and_pad_beats_never_used_mouse() {
        assert!(now_ms() > 0);
        note_pad();
        assert!(PAD_MS.load(Ordering::Relaxed) > 0);
    }
}
