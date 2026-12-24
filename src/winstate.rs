//! Remembers the window (size, position, maximized) in ~/.config/morpheus/window.json.
//! First start (no file): maximized.
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct WinState {
    pub maximized: bool,
    pub w: f32,
    pub h: f32,
    pub x: Option<f32>,
    pub y: Option<f32>,
}

impl Default for WinState {
    fn default() -> Self {
        WinState { maximized: true, w: 1180.0, h: 720.0, x: None, y: None }
    }
}

fn path() -> std::path::PathBuf {
    dirs::config_dir().unwrap_or_else(|| std::path::PathBuf::from(".")).join("morpheus/window.json")
}

pub fn load() -> WinState {
    std::fs::read_to_string(path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save(s: &WinState) {
    let p = path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(t) = serde_json::to_string_pretty(s) {
        let _ = std::fs::write(p, t);
    }
}

struct Track {
    cur: WinState,
    saved: WinState,
    last: Instant,
}

static TRACK: Mutex<Option<Track>> = Mutex::new(None);

/// Call every frame. Writes the file shortly after the window changed.
pub fn track(ctx: &egui::Context) {
    let (maximized, inner, outer, minimized) = ctx.input(|i| {
        let v = i.viewport();
        (v.maximized.unwrap_or(false), v.inner_rect, v.outer_rect, v.minimized.unwrap_or(false))
    });
    if minimized {
        return;
    }
    let mut guard = TRACK.lock().unwrap();
    let t = guard.get_or_insert_with(|| {
        let s = load();
        Track { cur: s, saved: s, last: Instant::now() }
    });
    t.cur.maximized = maximized;
    if !maximized {
        // Keep the last normal geometry, so un-maximizing later returns to it.
        if let Some(r) = inner {
            if r.width() > 100.0 && r.height() > 100.0 {
                t.cur.w = r.width();
                t.cur.h = r.height();
            }
        }
        if let Some(r) = outer {
            t.cur.x = Some(r.min.x);
            t.cur.y = Some(r.min.y);
        }
    }
    if t.cur != t.saved && t.last.elapsed() > Duration::from_millis(800) {
        save(&t.cur);
        t.saved = t.cur;
        t.last = Instant::now();
    }
}
