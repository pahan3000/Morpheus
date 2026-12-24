//! The achievement pop-up: Morpheus's own always-on-top toast window in the "Steamstation 5" style
//! (a dark 550x92 card with an animated Steam-logo background, the achievement icon, name, description
//! and a rarity trophy with its percentage), ported from the Playnite Achievements workshop style
//! `Steamstation_5.panotif`. The background video was baked into 15 fps frames (`toast_assets.rs`)
//! and the four rarity badges are embedded, so nothing has to be installed.
//!
//! The achievement watcher thread only `push`es a `Toast`; the window (`ui.rs`) pops them one at a time
//! and draws each with `show` inside its own viewport, like the in-game overlay.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Vec2};

use crate::notify::{ToastCorner, ToastLook};

/// Logical size of the card (the style's CardWidth x CardHeight).
pub const CARD: Vec2 = Vec2::new(550.0, 92.0);
/// The Steam Style preset's Width x Height.
const STEAM_CARD: Vec2 = Vec2::new(356.0, 90.0);
/// How long the Steam Style preset stays up, from its file.
pub const STEAM_MS: u32 = 6600;
const FPS: u128 = 15;

#[derive(Debug, Clone)]
pub struct Toast {
    pub title: String,
    pub desc: String,
    pub icon: Option<PathBuf>,
    /// Share of players who have it, 0..=100.
    pub percent: Option<f32>,
    pub look: ToastLook,
}

impl Toast {
    /// Logical size of this pop-up's card.
    pub fn size(&self) -> Vec2 {
        match self.look {
            ToastLook::Steamstation5 => CARD,
            ToastLook::Steam => STEAM_CARD,
        }
    }
}

fn queue() -> &'static Mutex<VecDeque<Toast>> {
    static Q: OnceLock<Mutex<VecDeque<Toast>>> = OnceLock::new();
    Q.get_or_init(Default::default)
}

fn ctx_cell() -> &'static OnceLock<egui::Context> {
    static C: OnceLock<egui::Context> = OnceLock::new();
    &C
}

/// So that a toast pushed from a background thread wakes the window up.
pub fn set_ctx(ctx: &egui::Context) {
    let _ = ctx_cell().set(ctx.clone());
}

pub fn push(t: Toast) {
    if let Ok(mut q) = queue().lock() {
        if q.len() < 20 {
            q.push_back(t);
        }
    }
    if let Some(c) = ctx_cell().get() {
        c.request_repaint();
    }
}

static SHOWN_AT_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Called every frame the UI is drawing a toast, so `showing` can tell a live window from a stalled one
/// (a hidden or minimised window runs no frames, and then nothing would ever pick a queued toast up).
pub fn mark_showing() {
    SHOWN_AT_MS.store(now_ms(), Ordering::Relaxed);
}

pub fn showing() -> bool {
    now_ms().saturating_sub(SHOWN_AT_MS.load(Ordering::Relaxed)) < 1500
}

/// Takes a still-queued toast with this title back out of the queue; true if it was there.
pub fn take_queued(title: &str) -> bool {
    let Ok(mut q) = queue().lock() else { return false };
    match q.iter().position(|t| t.title == title) {
        Some(i) => {
            q.remove(i);
            true
        }
        None => false,
    }
}

pub fn pop() -> Option<Toast> {
    queue().lock().ok()?.pop_front()
}

pub fn sample() -> Toast {
    Toast { title: "Platinum Hunter".into(), desc: "Unlock every achievement in the game.".into(), icon: None, percent: Some(3.2), look: crate::notify::cfg().toast_look }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Common,
    Uncommon,
    Rare,
    UltraRare,
}

/// Which trophy a global unlock percentage gets.
pub fn tier(percent: f32) -> Tier {
    if percent <= 5.0 {
        Tier::UltraRare
    } else if percent <= 10.0 {
        Tier::Rare
    } else if percent <= 50.0 {
        Tier::Uncommon
    } else {
        Tier::Common
    }
}

fn badge(t: Tier) -> (&'static str, &'static [u8], Color32) {
    match t {
        Tier::Common => ("bytes://morpheus-badge-common.png", include_bytes!("assets/steamstation5/badge_common.png"), Color32::from_rgb(0xCD, 0x7F, 0x32)),
        Tier::Uncommon => ("bytes://morpheus-badge-uncommon.png", include_bytes!("assets/steamstation5/badge_uncommon.png"), Color32::from_rgb(0xC8, 0xD0, 0xDC)),
        Tier::Rare => ("bytes://morpheus-badge-rare.png", include_bytes!("assets/steamstation5/badge_rare.png"), Color32::from_rgb(0xFF, 0xC8, 0x3C)),
        Tier::UltraRare => ("bytes://morpheus-badge-ultrarare.png", include_bytes!("assets/steamstation5/badge_ultrarare.png"), Color32::from_rgb(0x8F, 0xD8, 0xFF)),
    }
}

/// "3.2%" / "12%" / "<0.1%".
pub fn percent_label(p: f32) -> String {
    if p < 0.1 {
        "<0.1%".into()
    } else if p < 10.0 {
        format!("{p:.1}%")
    } else {
        format!("{p:.0}%")
    }
}

static LOADED: AtomicBool = AtomicBool::new(false);

/// Every picture of the card, decoded once and kept as a GPU texture while a toast is up. Going through
/// egui's async image loaders instead made each of the 95 background frames (and the icon and the trophy)
/// draw as an empty hole for a few frames the first time it was needed, which is the flicker.
#[derive(Default)]
struct Textures {
    frames: Vec<Option<egui::TextureHandle>>,
    misc: std::collections::HashMap<String, Option<egui::TextureHandle>>,
}

type SharedTextures = std::sync::Arc<Mutex<Textures>>;

fn textures(ctx: &egui::Context) -> SharedTextures {
    ctx.data_mut(|d| d.get_temp_mut_or_insert_with::<SharedTextures>(egui::Id::new("morpheus-toast-textures"), Default::default).clone())
}

fn upload(ctx: &egui::Context, name: &str, img: image::DynamicImage) -> egui::TextureHandle {
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    ctx.load_texture(name, egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()), egui::TextureOptions::LINEAR)
}

fn frame_texture(ctx: &egui::Context, i: usize) -> Option<egui::TextureHandle> {
    let shared = textures(ctx);
    let mut t = shared.lock().ok()?;
    if t.frames.len() != crate::toast_assets::FRAMES.len() {
        t.frames = vec![None; crate::toast_assets::FRAMES.len()];
    }
    if t.frames[i].is_none() {
        let img = image::load_from_memory(crate::toast_assets::FRAMES[i]).ok()?;
        t.frames[i] = Some(upload(ctx, &format!("morpheus-toast-bg-{i}"), img));
    }
    t.frames[i].clone()
}

/// A picture by key (embedded bytes, or a file path when `bytes` is empty), decoded on first use.
fn misc_texture(ctx: &egui::Context, key: &str, bytes: &[u8]) -> Option<egui::TextureHandle> {
    let shared = textures(ctx);
    let mut t = shared.lock().ok()?;
    if let Some(h) = t.misc.get(key) {
        return h.clone();
    }
    let img = if bytes.is_empty() { image::open(key).ok() } else { image::load_from_memory(bytes).ok() };
    let h = img.map(|img| upload(ctx, &format!("morpheus-toast-{key}"), img));
    t.misc.insert(key.to_string(), h.clone());
    h
}

/// Frees the decoded textures once no toast is showing (95 frames are about 75 MB).
pub fn idle(ctx: &egui::Context) {
    if LOADED.swap(false, Ordering::Relaxed) {
        if let Ok(mut t) = textures(ctx).lock() {
            *t = Textures::default();
        }
    }
}

/// Where the card's top-left goes on a monitor of this size.
pub fn position(corner: ToastCorner, monitor: Vec2, card: Vec2) -> Pos2 {
    let (mx, my_top, my_bottom) = (24.0, 24.0, 56.0);
    let x = match corner {
        ToastCorner::TopLeft | ToastCorner::BottomLeft => mx,
        ToastCorner::TopCenter | ToastCorner::BottomCenter => (monitor.x - card.x) / 2.0,
        ToastCorner::TopRight | ToastCorner::BottomRight => monitor.x - card.x - mx,
    };
    let y = match corner {
        ToastCorner::TopLeft | ToastCorner::TopCenter | ToastCorner::TopRight => my_top,
        _ => monitor.y - card.y - my_bottom,
    };
    Pos2::new(x.max(0.0), y.max(0.0))
}

fn text_line(painter: &egui::Painter, pos: Pos2, text: &str, size: f32, color: Color32, width: f32) {
    use egui::text::{LayoutJob, TextFormat, TextWrapping};
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(FontId::proportional(size), color));
    job.wrap = TextWrapping { max_width: width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = painter.layout_job(job);
    painter.galley(pos, galley, color);
}

/// Draws the card (the window's whole content). `elapsed` drives the background animation and the fade.
pub fn paint(ui: &mut egui::Ui, t: &Toast, elapsed: Duration, total: Duration) {
    if t.look == ToastLook::Steam {
        return paint_steam(ui, t, elapsed, total);
    }
    LOADED.store(true, Ordering::Relaxed);
    let a = (elapsed.as_secs_f32() / 0.2).min(1.0).min((total.saturating_sub(elapsed).as_secs_f32() / 0.35).min(1.0));
    let fade = |c: Color32| c.gamma_multiply(a);
    let card = Rect::from_min_size(ui.max_rect().min, CARD);
    let painter = ui.painter().clone();

    let ctx = ui.ctx().clone();
    let tint = Color32::from_white_alpha((a * 255.0) as u8);

    // Background: the baked video, looping.
    let frames = crate::toast_assets::FRAMES;
    let i = (elapsed.as_millis() * FPS / 1000) as usize % frames.len();
    if let Some(h) = frame_texture(&ctx, i) {
        egui::Image::from_texture(egui::load::SizedTexture::from_handle(&h)).tint(tint).corner_radius(6.0).paint_at(ui, card);
    } else {
        painter.rect_filled(card, 6.0, fade(Color32::from_rgb(0x14, 0x17, 0x1C)));
    }

    // Positions are the workshop style's own: icon with the percentage under it, then the trophy and the
    // name on one line, the description (two lines) below. The Steam logo is part of the background.
    let at = |x: f32, y: f32| card.min + Vec2::new(x, y);
    let icon = Rect::from_min_size(at(14.0, if t.percent.is_some() { 8.0 } else { 18.0 }), Vec2::splat(56.0));
    let icon_tex = t.icon.as_ref().and_then(|p| misc_texture(&ctx, &p.to_string_lossy(), &[]));
    if let Some(h) = icon_tex {
        egui::Image::from_texture(egui::load::SizedTexture::from_handle(&h)).tint(tint).paint_at(ui, icon);
    } else {
        painter.rect_filled(icon, 0.0, fade(Color32::from_rgba_unmultiplied(255, 255, 255, 24)));
    }

    let right = card.min.x + 490.0;
    let mut title_x = 94.0;
    if let Some(p) = t.percent {
        painter.text(at(42.0, 77.0), Align2::CENTER_CENTER, percent_label(p), FontId::proportional(12.5), fade(Color32::from_rgb(0xC4, 0xC7, 0xCD)));
        let (uri, bytes, _) = badge(tier(p));
        if let Some(h) = misc_texture(&ctx, uri, bytes) {
            let [w, tall] = h.size();
            let width = 27.0 * w as f32 / tall.max(1) as f32;
            let b = Rect::from_center_size(at(98.0, 21.0), Vec2::new(width, 27.0));
            egui::Image::from_texture(egui::load::SizedTexture::from_handle(&h)).tint(tint).paint_at(ui, b);
        }
        title_x = 118.0;
    }
    let has_desc = !t.desc.trim().is_empty();
    let title_y = if has_desc { 7.0 } else { 31.0 };
    text_line(&painter, at(title_x, title_y), &t.title, 27.0, fade(Color32::from_rgb(0xD2, 0xD4, 0xD9)), right - card.min.x - title_x);
    if has_desc {
        use egui::text::{LayoutJob, TextFormat, TextWrapping};
        let color = fade(Color32::from_rgb(0xEC, 0xEE, 0xF2));
        let mut job = LayoutJob::single_section(t.desc.clone(), TextFormat::simple(FontId::proportional(19.0), color));
        job.wrap = TextWrapping { max_width: right - card.min.x - 94.0, max_rows: 2, break_anywhere: false, overflow_character: Some('…') };
        let galley = painter.layout_job(job);
        painter.galley(at(94.0, 39.0), galley, color);
    }
}

/// The "Steam Style" preset: colours, sizes and timings are the ones in its file. It slides up 72 px inside
/// its own window while fading in (180 ms) and fades out (280 ms).
fn paint_steam(ui: &mut egui::Ui, t: &Toast, elapsed: Duration, total: Duration) {
    use egui::text::{LayoutJob, TextFormat, TextWrapping};
    LOADED.store(true, Ordering::Relaxed);
    let enter = (elapsed.as_secs_f32() / 0.18).min(1.0);
    let a = enter.min((total.saturating_sub(elapsed).as_secs_f32() / 0.28).min(1.0)) * 0.98;
    let fade = |c: Color32| c.gamma_multiply(a);
    let slide = (1.0 - enter).powi(3) * 72.0;
    let window = Rect::from_min_size(ui.max_rect().min, STEAM_CARD);
    let card = window.translate(Vec2::new(0.0, slide));
    let painter = ui.painter().with_clip_rect(window);
    let ctx = ui.ctx().clone();
    let tint = Color32::from_white_alpha((a * 255.0) as u8);
    let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    // The preset's background picture, filling the card (the sides are trimmed rather than stretched).
    painter.rect_filled(card, 0.0, fade(Color32::from_rgb(0x1E, 0x24, 0x30)));
    if let Some(h) = misc_texture(&ctx, "bytes://morpheus-steam-toast-bg", include_bytes!("assets/steam_toast_bg.png")) {
        let [w, tall] = h.size();
        let keep = (card.width() / card.height()) / (w as f32 / tall as f32);
        let trim = ((1.0 - keep) / 2.0).max(0.0);
        let uv = Rect::from_min_max(Pos2::new(trim, 0.0), Pos2::new(1.0 - trim, 1.0));
        painter.add(egui::epaint::RectShape::filled(card, 0.0, tint).with_texture(h.id(), uv));
    }

    let icon = Rect::from_min_size(Pos2::new(card.min.x + 14.0, card.center().y - 28.0), Vec2::splat(56.0));
    if let Some(p) = t.percent {
        let glow = badge(tier(p)).2;
        for (grow, alpha) in [(6.0, 14), (3.0, 34)] {
            painter.rect_filled(icon.expand(grow), 10.0 + grow, fade(Color32::from_rgba_unmultiplied(glow.r(), glow.g(), glow.b(), alpha)));
        }
    }
    painter.rect_filled(icon, 10.0, fade(Color32::from_rgba_unmultiplied(255, 255, 255, 0x24)));
    if let Some(h) = t.icon.as_ref().and_then(|p| misc_texture(&ctx, &p.to_string_lossy(), &[])) {
        painter.add(egui::epaint::RectShape::filled(icon, 10.0, tint).with_texture(h.id(), whole));
    }

    let left = icon.right() + 14.0;
    let width = card.right() - 12.0 - left;
    let grey = Color32::from_rgb(0x86, 0x8D, 0x95);
    let line = |text: &str, size: f32, color: Color32, rows: usize| {
        let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(FontId::proportional(size), fade(color)));
        job.wrap = TextWrapping { max_width: width, max_rows: rows, break_anywhere: false, overflow_character: Some('…') };
        painter.layout_job(job)
    };
    let mut lines = vec![line(&t.title, 14.0, Color32::WHITE, 1)];
    if !t.desc.trim().is_empty() {
        lines.push(line(&t.desc, 12.0, grey, 2));
    }
    if let Some(p) = t.percent {
        lines.push(line(&percent_label(p), 12.0, grey, 1));
    }
    let tall: f32 = lines.iter().map(|g| g.size().y).sum::<f32>() + 3.0 * (lines.len() - 1) as f32;
    let mut y = card.center().y - tall / 2.0;
    for g in lines {
        let h = g.size().y;
        painter.galley(Pos2::new(left, y), g, Color32::WHITE);
        y += h + 3.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_follow_the_percentage() {
        assert_eq!(tier(0.4), Tier::UltraRare);
        assert_eq!(tier(5.0), Tier::UltraRare);
        assert_eq!(tier(7.5), Tier::Rare);
        assert_eq!(tier(30.0), Tier::Uncommon);
        assert_eq!(tier(80.0), Tier::Common);
    }

    #[test]
    fn labels() {
        assert_eq!(percent_label(0.04), "<0.1%");
        assert_eq!(percent_label(3.21), "3.2%");
        assert_eq!(percent_label(64.9), "65%");
    }

    #[test]
    fn corners_stay_on_screen() {
        let m = Vec2::new(1920.0, 1080.0);
        let br = position(ToastCorner::BottomRight, m, CARD);
        assert!(br.x + CARD.x <= m.x && br.y + CARD.y <= m.y);
        assert_eq!(position(ToastCorner::TopLeft, m, CARD), Pos2::new(24.0, 24.0));
        assert_eq!(position(ToastCorner::TopCenter, m, CARD).x, (1920.0 - 550.0) / 2.0);
        assert!(!crate::toast_assets::FRAMES.is_empty());
    }
}

// ---------------------------------------------------------------- pop-up as its own process (Wayland)
//
// A Wayland client cannot choose where its window goes, so on Wayland the card is shown by a second,
// tiny Morpheus process (`morpheus --toast <json>`) that runs through XWayland, where a window can be placed
// exactly and kept on top, like Playnite's pop-up on Windows. One window, shown once, closed at the end.

/// True when the pop-up should go through the helper process: a Wayland session.
pub fn use_helper() -> bool {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v == "wayland");
    let forced_x11 = std::env::var("WINIT_UNIX_BACKEND").is_ok_and(|v| v == "x11");
    wayland && !forced_x11
}

fn helper_lock() -> &'static Mutex<()> {
    static L: OnceLock<Mutex<()>> = OnceLock::new();
    L.get_or_init(Default::default)
}

/// Exit status of a helper that found no layer-shell: the caller then tries the XWayland window.
const NO_LAYER_SHELL: i32 = 3;

/// Runs one helper process. `native` = the Wayland overlay (layer-shell, over fullscreen games), otherwise the
/// XWayland window. `None` = it could not show anything (no layer-shell / no XWayland / not startable).
fn run_helper_process(t: &Toast, cfg: &crate::notify::NotifySettings, native: bool) -> Option<bool> {
    let exe = std::env::current_exe().ok()?;
    let arg = serde_json::json!({
        "title": t.title, "desc": t.desc, "icon": t.icon, "percent": t.percent,
        "look": t.look, "corner": cfg.toast_corner, "ms": cfg.achievement_ms,
    })
    .to_string();
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--toast").arg(arg).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    if native {
        cmd.env("MORPHEUS_TOAST_BACKEND", "wayland");
    } else {
        cmd.env_remove("MORPHEUS_TOAST_BACKEND").env_remove("WAYLAND_DISPLAY").env("WINIT_UNIX_BACKEND", "x11");
    }
    let started = std::time::Instant::now();
    let status = cmd.spawn().ok()?.wait().ok()?;
    let kind = if native { "overlay" } else { "XWayland window" };
    crate::achievements::log(&format!("pop-up helper ({kind}) for \"{}\" exited after {} ms ({status})", t.title, started.elapsed().as_millis()));
    if native && status.code() == Some(NO_LAYER_SHELL) {
        return None;
    }
    // Dying at once means it could not open a window: not shown.
    Some(status.success() || started.elapsed() > Duration::from_secs(2))
}

/// Shows `t` through the helper process, one card at a time. Works with Morpheus's own window hidden
/// (the game in front), because it does not need that window to draw anything. The helper first tries a
/// Wayland layer-shell overlay, the only kind of window that goes over a fullscreen game; without layer-shell
/// (GNOME) it uses an XWayland window, which a fullscreen game can cover, so then a system notification is
/// sent too while a game runs. If nothing can be shown the toast goes to the in-process queue. Returns at once.
pub fn show_via_helper(t: Toast) {
    std::thread::spawn(move || {
        let _one_at_a_time = helper_lock().lock();
        let cfg = crate::notify::cfg().clamped();
        let mut ok = run_helper_process(&t, &cfg, true) == Some(true);
        if !ok && std::env::var_os("DISPLAY").is_some() {
            ok = run_helper_process(&t, &cfg, false) == Some(true);
            if ok && crate::achievements::any_game_running() {
                crate::achievements::log(&format!("pop-up \"{}\": no overlay on this desktop, a fullscreen game can hide the XWayland card: also a system notification", t.title));
                let def = crate::achievements::Def { id: t.title.clone(), name: t.title.clone(), desc: t.desc.clone(), ..Default::default() };
                crate::achievements::system_notify(&def, t.icon.as_deref(), false);
            }
        }
        if !ok {
            crate::achievements::log(&format!("pop-up helper failed for \"{}\", using the in-window card", t.title));
            push(t.clone());
            // A hidden or minimised Morpheus window draws no frames, so nobody would show the queued card:
            // after a moment fall back to the system notification.
            std::thread::sleep(Duration::from_millis(1500));
            if !showing() && take_queued(&t.title) {
                let def = crate::achievements::Def { id: t.title.clone(), name: t.title.clone(), desc: t.desc.clone(), ..Default::default() };
                crate::achievements::system_notify(&def, t.icon.as_deref(), false);
            }
        }
    });
}

struct HelperApp {
    toast: Toast,
    corner: ToastCorner,
    total: Duration,
    started: std::time::Instant,
    shown: Option<std::time::Instant>,
}

impl eframe::App for HelperApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.shown.is_none() {
            // The monitor size is only known once the window exists, so it starts hidden and is
            // moved to its corner before it is shown.
            let monitor = ctx.input(|i| i.viewport().monitor_size);
            if monitor.is_some() || self.started.elapsed() > Duration::from_millis(800) {
                let pos = position(self.corner, monitor.unwrap_or(Vec2::new(1920.0, 1080.0)), self.toast.size());
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                self.shown = Some(std::time::Instant::now());
            }
            ctx.request_repaint_after(Duration::from_millis(30));
            return;
        }
        let elapsed = self.shown.map(|s| s.elapsed()).unwrap_or_default();
        if elapsed >= self.total {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if elapsed < Duration::from_millis(600) {
            // Some window managers place a new window first and only then take the position / level.
            let monitor = ctx.input(|i| i.viewport().monitor_size).unwrap_or(Vec2::new(1920.0, 1080.0));
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(position(self.corner, monitor, self.toast.size())));
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
            paint(ui, &self.toast, elapsed, self.total);
        });
        ctx.request_repaint_after(Duration::from_millis(33));
    }
}

/// Entry point of `morpheus --toast <json>`.
pub fn run_helper(arg: &str) -> eframe::Result {
    let v: serde_json::Value = serde_json::from_str(arg).unwrap_or_default();
    let toast = Toast {
        title: v["title"].as_str().unwrap_or("").to_string(),
        desc: v["desc"].as_str().unwrap_or("").to_string(),
        icon: v["icon"].as_str().map(PathBuf::from),
        percent: v["percent"].as_f64().map(|p| p as f32),
        look: serde_json::from_value(v["look"].clone()).unwrap_or_default(),
    };
    let size = toast.size();
    let corner: ToastCorner = serde_json::from_value(v["corner"].clone()).unwrap_or_default();
    let total = Duration::from_millis(v["ms"].as_u64().unwrap_or(5000).clamp(1000, 20_000));
    // Never hang around: a helper that got stuck (no frames drawn, window never mapped) would also block
    // every later pop-up, which wait for it one at a time.
    std::thread::spawn(move || {
        std::thread::sleep(total + Duration::from_secs(6));
        std::process::exit(0);
    });
    // The native Wayland overlay: no eframe window at all (see toastwl.rs).
    if std::env::var("MORPHEUS_TOAST_BACKEND").is_ok_and(|v| v == "wayland") {
        match crate::toastwl::run(&toast, corner, total) {
            Ok(()) => std::process::exit(0),
            Err(e) => {
                crate::achievements::log(&format!("pop-up overlay not available: {e}"));
                std::process::exit(NO_LAYER_SHELL);
            }
        }
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Morpheus achievement")
            .with_app_id("morpheus-toast")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            // A "notification" window is what the window manager keeps above a fullscreen game.
            .with_window_type(egui::X11WindowType::Notification)
            .with_taskbar(false)
            .with_resizable(false)
            .with_active(false)
            .with_mouse_passthrough(true)
            .with_visible(false)
            .with_inner_size(size),
        ..Default::default()
    };
    eframe::run_native(
        "Morpheus achievement",
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            crate::ui::install_fonts(&cc.egui_ctx);
            Ok(Box::new(HelperApp { toast, corner, total, started: std::time::Instant::now(), shown: None }))
        }),
    )
}
