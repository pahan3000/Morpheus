mod achdesk;
mod achwin;
mod ovtrainer;
mod padnav;
mod launchedit;
mod artpick;
mod extrasbar;
mod ovwin;
mod editgame;
mod rail;
mod railset;
mod pages;
mod achpage;
mod quick;
mod wizard;

use crate::achievements;
use crate::runner;
use crate::hotkey::{self, HotMsg, Hotkey};
use crate::pad::{self, Dir, Msg, Pad, PadEvent};
use crate::exefind;
use crate::filtering::{self, SortBy};
use crate::grouping::{self, GroupBy};
use crate::launch;
use crate::library::{self, Entry, LocalStore};
use crate::recomp;
use crate::hlxvk;
use crate::localadd;
use crate::metadata;
use crate::options::{self, OptionsStore, Resolved};
use crate::overlay;
use crate::procs::{self, Groups};
use crate::rcjit;
use crate::rcjitcfg;
use crate::sgdb;
use crate::settings::{self, FpsMethod, ReshadeMethod, Settings, Upscaler};
use crate::reshade::{self, Hook, ReshadeStore};
use crate::steam::{self, SteamGame};
use crate::steamopts;
use crate::vulkan;
use eframe::egui::{self, vec2, Align, Align2, Color32, FontId, Layout, Rect, RichText, Sense, Stroke, StrokeKind};
use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ---- Darker Helium OLED look (true black, neutral gray) ----
use std::sync::atomic::Ordering;

/// Every surface colour the UI uses (see `PAL_OLED`; `pal()` returns it).
struct Palette {
    bg: Color32,
    panel: Color32,
    bar: Color32,
    group_bg: Color32,
    group_hover: Color32,
    row_sel: Color32,
    row_hover: Color32,
    text: Color32,
    text_dim: Color32,
    /// Controller focus, as in the Playnite overlay: lighter surface + 2px rim.
    focus_fill: Color32,
    focus_rim: Color32,
    /// 1px outlines / separators.
    border: Color32,
    /// Slightly lighter strip above the bottom edge of the library.
    strip: Color32,
    /// Small flat buttons (favourite star, title-bar buttons), normal and hovered.
    btn: Color32,
    btn_hover: Color32,
    /// Disabled Play button (top, bottom).
    play_off: (Color32, Color32),
    window_fill: Color32,
    extreme_bg: Color32,
    faint_bg: Color32,
    w_inactive: Color32,
    w_hovered: Color32,
    w_active: Color32,
    selection: Color32,
    /// Top panel (Helium: TopPanelItemForegroundBrush, TopPanelSearchBoxBackgroundBrush, WindowBarButtonForegroundBrush).
    top_item: Color32,
    top_search: Color32,
    win_btn: Color32,
    /// BackdropGlass1/2 base colour (alpha comes from the theme's stops).
    glass: (u8, u8, u8),
}

const PAL_OLED: Palette = Palette {
    bg: Color32::from_rgb(0, 0, 0),
    panel: Color32::from_rgb(10, 10, 10),
    bar: Color32::from_rgb(0, 0, 0),
    group_bg: Color32::from_rgb(26, 26, 26),
    group_hover: Color32::from_rgb(38, 38, 38),
    row_sel: Color32::from_rgb(44, 44, 44),
    row_hover: Color32::from_rgb(31, 31, 31),
    text: Color32::from_rgb(232, 232, 232),
    text_dim: Color32::from_rgb(184, 184, 184),
    focus_fill: Color32::from_rgb(42, 45, 53),
    focus_rim: Color32::from_rgb(214, 217, 222),
    border: Color32::from_rgb(52, 52, 52),
    strip: Color32::from_rgb(16, 16, 16),
    btn: Color32::from_rgb(30, 30, 30),
    btn_hover: Color32::from_rgb(48, 48, 48),
    play_off: (Color32::from_rgb(58, 58, 58), Color32::from_rgb(44, 44, 44)),
    window_fill: Color32::from_rgb(22, 22, 22),
    extreme_bg: Color32::from_rgb(28, 28, 28),
    faint_bg: Color32::from_rgb(20, 20, 20),
    w_inactive: Color32::from_rgb(60, 60, 60),
    w_hovered: Color32::from_rgb(80, 80, 80),
    w_active: Color32::from_rgb(94, 94, 94),
    selection: Color32::from_rgb(72, 72, 72),
    top_item: Color32::from_rgb(0x9A, 0x9A, 0x9A),
    top_search: Color32::from_rgb(0x11, 0x11, 0x11),
    win_btn: Color32::from_rgb(0x8A, 0x8A, 0x8A),
    glass: (0x0A, 0x0A, 0x0A),
};


/// A status message that reports a failure (the bottom bar shows only these).
static NOTES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Queues a confirmation for the toast ("Saved", "Refreshed"): usable where `self` is borrowed.
pub(crate) fn note(msg: impl Into<String>) {
    if let Ok(mut n) = NOTES.lock() {
        n.push(msg.into());
    }
}

fn is_error_message(m: &str) -> bool {
    let l = m.to_lowercase();
    ["could not", "couldn't", "can't", "cannot", "failed", "error", "unable", "not applied", "no access", "denied", "invalid", "missing", "not found"]
        .iter()
        .any(|k| l.contains(k))
}

/// Writes (or removes) the launch option in Steam's files and says what is on disk afterwards. Steam is closed.
fn write_steam_direct(roots: &[std::path::PathBuf], files: &[std::path::PathBuf], line: &str, add: bool, overwrite: bool) -> String {
    let ids = steam::library_appids(roots, files);
    let rep = if add {
        steamopts::apply_all(files, &ids, line, overwrite)
    } else {
        steamopts::remove_all(files, &ids, line)
    };
    // Read the files back so the message says what is really on disk, not what was attempted.
    let check = steamopts::count_with(files, &ids, line);
    if let Some(d) = dirs::data_dir().filter(|_| crate::advanced::log_enabled("steam-direct")) {
        let log = d.join("morpheus/steam-direct.log");
        let _ = std::fs::create_dir_all(d.join("morpheus"));
        let mut t = format!("{} {} '{}' changed={} already={} skipped={} errors={:?}\n", if add { "add" } else { "remove" }, ids.len(), line, rep.changed, rep.already, rep.skipped, rep.errors);
        for (f, n) in &check {
            t.push_str(&format!("  {} -> {} games hold it now\n", f.display(), n));
        }
        use std::io::Write;
        if let Ok(mut fh) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
            let _ = fh.write_all(t.as_bytes());
        }
    }
    let on_disk: usize = check.iter().map(|(_, n)| *n).sum();
    if let Some(e) = rep.errors.first() {
        format!("Could not write: {e}")
    } else if add && rep.changed + rep.already == 0 {
        format!("Nothing written: all {} games have launch options of their own. Tick \"Also replace launch options a game already has\".", rep.skipped)
    } else if add {
        format!(
            "Written and read back: {} games hold it in {} Steam account file(s) ({} changed, {} already had it, {} left alone).",
            on_disk, check.len(), rep.changed, rep.already, rep.skipped
        )
    } else {
        format!("Removed from {} games.", rep.changed)
    }
}

/// The AVX2 compatibility tool (RCJIT) is only for CPUs without AVX2, so it is only shown on those.
fn avx_tool_shown() -> bool {
    !crate::gpu::cpu_has_avx2()
}

/// The per-game tool windows of the top bar (the FPS limiter has its own window).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Fx,
    Up,
    Avx,
    Tweaks,
}

impl Tool {
    fn title(self) -> &'static str {
        match self {
            Tool::Fx => "Effects (ReShade / vkBasalt)",
            Tool::Up => "Upscaler",
            Tool::Avx => "AVX2 compatibility",
            Tool::Tweaks => "Tweaks (GOverlay EnvVars)",
        }
    }

    /// The Settings tab that holds this tool's global defaults.
    fn settings_page(self) -> SetPage {
        match self {
            Tool::Fx => SetPage::ReshadeDefaults,
            Tool::Up => SetPage::Upscaler,
            Tool::Avx => SetPage::Rcjit,
            Tool::Tweaks => SetPage::Tweaks,
        }
    }
}

fn pal() -> &'static Palette {
    &PAL_OLED
}

const GREEN: Color32 = Color32::from_rgb(56, 178, 58);

/// IcoFont, the icon font Playnite's Helium theme draws all its glyphs with (subset bundled in assets/).
pub const ICO_FAMILY: &str = "icofont";

/// Codepoints used by the UI (the same ones Darker Helium uses where it has the icon).
pub(crate) mod ic {
    pub const GAMEPAD: char = '\u{ea31}';
    pub const SEARCH: char = '\u{ed12}';
    pub const DASHBOARD: char = '\u{eefa}'; // FPS
    pub const PAINT: char = '\u{e9aa}'; // effects
    pub const MONITOR: char = '\u{ea48}'; // upscaler
    pub const CHIP: char = '\u{ea45}'; // AVX2
    pub const WRENCH: char = '\u{e9c4}'; // tweaks
    pub const LINK: char = '\u{ef71}';
    pub const PLAY: char = '\u{ec74}';
    pub const PAUSE: char = '\u{ec72}';
    pub const CLOSE: char = '\u{eee1}';
    pub const VOL: char = '\u{ecba}';
    pub const MUTE: char = '\u{ecb8}';
    pub const CLOCK: char = '\u{eedc}';
    pub const HISTORY: char = '\u{ef46}';
    pub const CARET_DOWN: char = '\u{ea67}';
    pub const STOPWATCH: char = '\u{edcd}';
    pub const GROUP: char = '\u{ee03}'; // Helium: TopPanelGroupSettingsTemplate
    pub const SORT: char = '\u{efee}'; // Helium: TopPanelSortSettingsTemplate
}

const BOLD_FAMILY: &str = "bold";
const HELIUM_ICO: &str = "helium-ico";
const SEG: &str = "seg";
const SEG_SEMI: &str = "seg-semi";
const SEG_BOLD: &str = "seg-bold";

fn seg(name: &str, size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(name.into()))
}

fn bold_font(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(BOLD_FAMILY.into()))
}

pub fn ico_font(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(ICO_FAMILY.into()))
}

/// A single icon glyph as rich text.
fn ico(c: char, size: f32) -> RichText {
    RichText::new(c.to_string()).font(ico_font(size))
}

/// Icon + text on one line (for buttons / labels), each section in its own font.
fn ico_text(c: char, size: f32, text: &str, text_size: f32, color: Color32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.append(&c.to_string(), 0.0, egui::TextFormat { font_id: ico_font(size), color, valign: Align::Center, ..Default::default() });
    job.append(text, 6.0, egui::TextFormat { font_id: FontId::proportional(text_size), color, valign: Align::Center, ..Default::default() });
    job
}

/// Shows a pop-up the way a real unlock does, with its sound.
fn show_preview(t: crate::toast::Toast, sound: bool) {
    if crate::toast::use_helper() {
        crate::toast::show_via_helper(t);
    } else {
        crate::toast::push(t);
    }
    if sound {
        std::thread::spawn(crate::achievements::play_sound);
    }
}

/// Registers the icon font next to egui's defaults.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(ICO_FAMILY.into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("assets/icofont.ttf"))));
    fonts.families.insert(egui::FontFamily::Name(ICO_FAMILY.into()), vec![ICO_FAMILY.into()]);
    // Icofont's glyphs at their own spacing (the top bar's Helium icons: library, search, arrows, ...).
    fonts.font_data.insert(HELIUM_ICO.into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("assets/icofont-helium.ttf"))));
    fonts.families.insert(egui::FontFamily::Name(HELIUM_ICO.into()), vec![HELIUM_ICO.into()]);
    // The two brand fonts of the link icons (Font Awesome 6 Brands, and ThemeExtras' brands font).
    fonts.font_data.insert("fa-brands".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("assets/fa-brands.otf"))));
    fonts.families.insert(egui::FontFamily::Name("fa-brands".into()), vec!["fa-brands".into()]);
    fonts.font_data.insert("linkbrands".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("assets/linkbrands.ttf"))));
    fonts.families.insert(egui::FontFamily::Name("linkbrands".into()), vec!["linkbrands".into()]);
    // Carlito is the open build of Lato, the face Helium's details page is read in.
    fonts.font_data.insert("carlito".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("assets/Carlito-Regular.ttf")).tweak(egui::FontTweak { scale: 1.07, ..Default::default() })));
    fonts.font_data.insert("carlito-bold".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("assets/Carlito-Bold.ttf")).tweak(egui::FontTweak { scale: 1.07, ..Default::default() })));
    // Selawik is the open twin of Segoe UI, the face the Playnite overlay is read in.
    let base = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    for (name, bytes) in [
        (SEG, &include_bytes!("assets/Selawik-Regular.ttf")[..]),
        (SEG_SEMI, &include_bytes!("assets/Selawik-Semibold.ttf")[..]),
        (SEG_BOLD, &include_bytes!("assets/Selawik-Bold.ttf")[..]),
    ] {
        fonts.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_static(bytes)));
        let mut list = vec![name.to_string(), "carlito".to_string()];
        list.extend(base.iter().cloned());
        fonts.families.insert(egui::FontFamily::Name(name.into()), list);
    }
    let mut fallback = Vec::new();
    if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        fallback = list.clone();
        list.insert(0, "carlito".into());
    }
    fallback.insert(0, "carlito-bold".into());
    fonts.families.insert(egui::FontFamily::Name(BOLD_FAMILY.into()), fallback);
    ctx.set_fonts(fonts);
}

/// Focus highlight painted BEFORE the content of a row / card (fill + rim).
fn focus_box(painter: &egui::Painter, rect: Rect, radius: f32) {
    painter.rect_filled(rect, radius, pal().focus_fill);
}

/// Focus rim painted AFTER the content (small buttons that draw their own icon / text).
fn focus_rim(painter: &egui::Painter, rect: Rect, radius: f32) {
    painter.rect_filled(rect, radius, Color32::from_white_alpha(22));
}

/// Near-black surfaces, flat widgets, a green Play button: the look of Playnite's desktop mode.
fn apply_theme(ctx: &egui::Context) {
    let p = pal();
    let mut v = egui::Visuals::dark();
    v.panel_fill = p.panel;
    v.window_fill = p.window_fill;
    v.extreme_bg_color = p.extreme_bg;
    v.faint_bg_color = p.faint_bg;
    v.widgets.noninteractive.fg_stroke.color = Color32::from_gray(210);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    v.widgets.inactive.weak_bg_fill = p.w_inactive;
    v.widgets.inactive.bg_fill = p.w_inactive;
    v.widgets.hovered.weak_bg_fill = p.w_hovered;
    v.widgets.hovered.bg_fill = p.w_hovered;
    v.widgets.active.weak_bg_fill = p.w_active;
    v.widgets.active.bg_fill = p.w_active;
    v.selection.bg_fill = p.selection;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.window_stroke = Stroke::new(1.0_f32, p.border);
    // egui draws the text of a selected chip / row in this colour: it was dark grey on grey, so the selected value read as dimmer than the rest.
    v.selection.stroke = Stroke::new(1.0_f32, Color32::from_gray(250));
    let r = egui::CornerRadius::same(3);
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.corner_radius = r;
    v.widgets.open.corner_radius = r;
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.set_theme(egui::ThemePreference::Dark);
}

// ---- Settings: a tree of tabs, like Playnite's add-on settings ----

/// One tab of the settings window. Every area has its own; nothing is merged.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum SetPage {
    Sidebar,
    Emulators,
    Startup,
    Monitors,
    Steam,
    SteamCompat,
    SteamLaunchOption,
    GpuBooster,
    DriveSleep,
    LocalGames,
    Artwork,
    FpsLimit,
    Upscaler,
    UpscalerHotkeys,
    ReshadeDefaults,
    ReshadeLibrary,
    ReshadeHotkeys,
    Tweaks,
    Suspend,
    ShowHide,
    Volume,
    Controller,
    Achievements,
    Updates,
    Hltb,
    Links,
    Overlay,
    GOverlay,
    Rcjit,
    Deps,
    Logs,
    Folders,
    Setup,
    Heroic,
}

/// What the right side shows: a group's overview (its tabs as big rows) or one tab.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum SetSel {
    Group(usize),
    Page(SetPage),
}

struct SetGroup {
    name: &'static str,
    /// (tab, name, icon for the overview row)
    pages: &'static [(SetPage, &'static str, &'static str)],
}

const SETTINGS_TREE: &[SetGroup] = &[
    // On top and on its own, as in Playnite's add-ons window.
    SetGroup { name: "Updates", pages: &[
        (SetPage::Updates, "Updates", "⬆"),
    ] },
    SetGroup { name: "General", pages: &[
        (SetPage::Startup, "Startup", "⏵"),
        (SetPage::Sidebar, "Sidebar", "☰"),
    ] },
    SetGroup { name: "Library", pages: &[
        (SetPage::Steam, "Steam", "⚙"),
        (SetPage::LocalGames, "Local games", "🗀"),
        (SetPage::Heroic, "Heroic", "🎮"),
        (SetPage::Emulators, "Emulators", "🎮"),
        (SetPage::Artwork, "Metadata", "🖼"),
        (SetPage::Hltb, "HowLongToBeat", "⌛"),
        (SetPage::Links, "Game links", "🌐"),
    ] },
    SetGroup { name: "Proton", pages: &[
        (SetPage::SteamCompat, "Proton", "🔧"),
    ] },
    SetGroup { name: "Performance", pages: &[
        (SetPage::FpsLimit, "FPS limit", "⏱"),
        (SetPage::Monitors, "Monitors and refresh rate", "🖵"),
        (SetPage::Tweaks, "Tweaks (GOverlay EnvVars)", "⚙"),
        (SetPage::Rcjit, "AVX2 compatibility (RCJIT)", "🔩"),
    ] },
    SetGroup { name: "OptiScaler", pages: &[
        (SetPage::Upscaler, "OptiScaler", "🔍"),
        (SetPage::UpscalerHotkeys, "OptiScaler hotkeys", "⌨"),
    ] },
    SetGroup { name: "Achievements", pages: &[
        (SetPage::Achievements, "Achievements", "🏆"),
    ] },
    SetGroup { name: "ReShade", pages: &[
        (SetPage::ReshadeDefaults, "ReShade / vkBasalt", "✨"),
        (SetPage::ReshadeLibrary, "Shader library", "📥"),
        (SetPage::ReshadeHotkeys, "ReShade hotkeys", "⌨"),
    ] },
    SetGroup { name: "Overlay", pages: &[
        (SetPage::Overlay, "Overlay", "🗔"),
        (SetPage::Suspend, "Suspend hotkey", "⏸"),
        (SetPage::ShowHide, "Overlay hotkeys", "🗖"),
        (SetPage::Volume, "Volume hotkeys", "🔊"),
        (SetPage::Controller, "Controller", "🎮"),
    ] },
    SetGroup { name: "Maintenance", pages: &[
        (SetPage::Setup, "Setup wizard", "✨"),
        (SetPage::Deps, "Dependencies", "📦"),
        (SetPage::GOverlay, "GOverlay / bgmod", "🔗"),
        (SetPage::Logs, "Logs", "🗒"),
        (SetPage::Folders, "Folder shortcuts", "🗀"),
        (SetPage::SteamLaunchOption, "Steam launch options override", "⌨"),
        (SetPage::GpuBooster, "GPU booster", "⚡"),
        (SetPage::DriveSleep, "Keep drives awake", "💾"),
    ] },
];

/// The group a tab belongs to, and the tab's name.
fn settings_page_info(p: SetPage) -> (usize, &'static str) {
    for (gi, g) in SETTINGS_TREE.iter().enumerate() {
        if let Some(&(_, label, _)) = g.pages.iter().find(|(q, _, _)| *q == p) {
            return (gi, label);
        }
    }
    (0, "")
}

/// One row of the left-hand tree. `arrow`: Some(open) for a group row, None for a tab.
fn nav_row(ui: &mut egui::Ui, text: &str, indent: f32, arrow: Option<bool>, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, text));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, 4.0, pal().row_sel);
            // accent bar, as on Helium's selected sidebar / list items
            p.rect_filled(Rect::from_min_size(rect.min + vec2(0.0, 6.0), vec2(3.0, rect.height() - 12.0)), 2.0, Color32::from_rgb(0xE6, 0xE6, 0xE6));
        } else if resp.hovered() {
            p.rect_filled(rect, 4.0, pal().row_hover);
        }
        let mut x = rect.left() + 12.0 + indent;
        if let Some(open) = arrow {
            let c = egui::pos2(x + 4.0, rect.center().y);
            let pts = if open {
                vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)]
            } else {
                vec![c + vec2(-2.0, -4.0), c + vec2(3.0, 0.0), c + vec2(-2.0, 4.0)]
            };
            p.add(egui::Shape::convex_polygon(pts, pal().text_dim, Stroke::NONE));
            x += 14.0;
        } else {
            x += 14.0;
        }
        if resp.has_focus() {
            focus_box(p, rect, 3.0);
        }
        let color = if selected || resp.has_focus() { Color32::WHITE } else if indent > 0.0 { pal().text_dim } else { pal().text };
        p.text(egui::pos2(x, rect.center().y), Align2::LEFT_CENTER, text, FontId::proportional(14.0), color);
    }
    resp
}

/// Heading of a settings page: large title and a thin rule (replaces the boxed title bar).
fn page_heading(ui: &mut egui::Ui, label: &str) {
    ui.add_space(2.0);
    ui.label(RichText::new(label).size(22.0).color(pal().text));
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, Color32::from_rgb(0x2A, 0x2A, 0x2A));
    ui.add_space(8.0);
}

/// A rounded card (Helium's control background) that groups a few related controls.
fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(Color32::from_rgb(0x14, 0x14, 0x14))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(0x2A, 0x2A, 0x2A)))
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            add(ui)
        })
        .inner
}

/// Darker Helium (OLED) look for the controls inside a settings page: flat rounded buttons, pill-shaped
/// selected states, dark inputs, roomier spacing.
fn style_settings_page(ui: &mut egui::Ui) {
    let ctl = Color32::from_rgb(0x1C, 0x1C, 0x1C);
    let hover = Color32::from_rgb(0x2C, 0x2C, 0x2C);
    let line = Color32::from_rgb(0x34, 0x34, 0x34);
    let st = ui.style_mut();
    st.spacing.item_spacing = vec2(10.0, 9.0);
    st.spacing.button_padding = vec2(14.0, 6.0);
    st.spacing.interact_size.y = 28.0;
    st.spacing.indent = 18.0;
    let r = egui::CornerRadius::same(3);
    let v = &mut st.visuals;
    v.extreme_bg_color = Color32::from_rgb(0x12, 0x12, 0x12);
    for (w, fill) in [(&mut v.widgets.inactive, ctl), (&mut v.widgets.hovered, hover), (&mut v.widgets.active, Color32::from_rgb(0x38, 0x38, 0x38))] {
        w.corner_radius = r;
        w.weak_bg_fill = fill;
        w.bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0_f32, line);
    }
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x55, 0x55, 0x55));
    v.widgets.open.corner_radius = r;
    v.selection.bg_fill = Color32::from_rgb(0x3A, 0x3A, 0x3A);
    v.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(0xE6, 0xE6, 0xE6));
}

/// The title bar of a settings group box (Darker Helium GroupBox): a lighter bar with an accent stripe on the left.
#[allow(dead_code)]
fn group_box_header(ui: &mut egui::Ui, label: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 0.0, Color32::from_rgb(0x1A, 0x1A, 0x1A));
    p.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, Color32::from_rgb(0x34, 0x34, 0x34)), StrokeKind::Inside);
    p.rect_filled(Rect::from_min_size(rect.min, vec2(4.0, rect.height())), 0.0, Color32::from_rgb(0xBD, 0xBD, 0xBD));
    p.text(egui::pos2(rect.left() + 16.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.5), pal().text);
}

/// One expandable section header in the right-hand pane (click to open / close it).
#[allow(dead_code)]
fn section_header(ui: &mut egui::Ui, label: &str, open: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, 3.0, if resp.hovered() || open { pal().group_hover } else { pal().group_bg });
        p.rect_stroke(rect, 3.0, Stroke::new(1.0_f32, pal().border), StrokeKind::Inside);
        if resp.has_focus() {
            focus_box(p, rect, 3.0);
        }
        let c = egui::pos2(rect.left() + 20.0, rect.center().y);
        let pts = if open {
            vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)]
        } else {
            vec![c + vec2(-2.0, -4.0), c + vec2(3.0, 0.0), c + vec2(-2.0, 4.0)]
        };
        p.add(egui::Shape::convex_polygon(pts, pal().text_dim, Stroke::NONE));
        p.text(egui::pos2(rect.left() + 38.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.5), pal().text);
    }
    resp
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Steam,
    Local,
}

#[derive(Default)]
struct Editor {
    id: Option<String>,
    name: String,
    command: String,
    args: String,
    workdir: String,
    cover: String,
    platform: String,
    error: Option<String>,
}

enum Action {
    Select(String),
    Launch(String),
    Edit(String),
    /// The small form with the command line and the cover of a local game.
    EditCommand(String),
    Remove(String),
    AddNew,
    Rescan,
    /// Look the local game up again (replaces what an earlier lookup stored).
    RefreshMeta(String),
    OpenGoverlay,
    OpenSettings,
    /// Open the achievements window for this game key.
    OpenAchievements(String),
    /// The same, landing on one achievement (a tile of the game page's Achievements block).
    OpenAchievementsAt(String, String),
    /// The Achievements window with Manage Achievements already open.
    OpenAchievementsEdit(String, u8),
    /// Ask, then give every game the global defaults.
    ApplyGlobalToAll,
    /// Force-write Morpheus's launch options over whatever is in Steam for this app.
    /// key, display name, true = suspend / false = resume
    Suspend(String, String, bool),
    /// Right-click menu: the FPS limiter window of this game.
    OpenFps(String),
    /// Right-click menu: one of the per-game tool windows.
    OpenTool(String, Tool),
    /// Right-click menu: the game's installation folder in the file manager.
    OpenFolder(std::path::PathBuf),
    /// Right-click menu: set the FPS cap (None = off, Some(0) = unlimited) through the same path as the FPS window.
    SetFps(String, Option<f64>),
    /// Play button while the game runs (and the right-click menu): ask the game to quit, like Steam's Stop.
    Stop(String, String),
    /// Right-click menu: Instant Play on / off for a Steam game.
    SetInstant(String, bool),
    /// Right-click menu: pick the program Instant Play starts.
    ChooseProgram(String),
    /// Right-click menu: back to the automatic program for Instant Play.
    AutoProgram(String),
    /// Right-click menu: fetch the SteamGridDB artwork again.
    RefreshArt(String),
    /// Right-click menu: copy the full launch line (global options + this game's toggles).
    EditLaunch(String),
    /// Steam: its uninstall dialog. Local: ask, then move the game's files to the Trash.
    Uninstall(String),
    /// The trainer strip of the details page.
    Trainer(String, TrainerOp),
}

#[derive(Clone, PartialEq)]
enum TrainerOp {
    Start,
    /// Gets the newest trainer from the site and imports it.
    Download,
    /// Opens the trainer site's search for this game in the browser.
    Find,
    /// Pick the file that was downloaded.
    Import,
    OpenFolder,
    Remove,
    /// Cheat Engine: start it in the game's prefix, choose its program, add or drop the game's table.
    CeStart,
    CePick,
    CeDownload,
    CeInstall(std::path::PathBuf),
    CeTable,
    CeRemoveTable,
    /// Opens the table site's search and takes the table that is downloaded next.
    CeFind,
}

/// Which keyboard hotkey is waiting for a key press in Settings.
#[derive(Clone, Copy, PartialEq)]
enum KeySlot {
    Suspend,
    Window,
    VolUp,
    VolDown,
    VolMute,
    MangoHud,
}

/// Which controller hotkey is being recorded in Settings.
#[derive(Clone, Copy, PartialEq)]
enum PadSlot {
    Suspend,
    Window,
    VolUp,
    VolDown,
    VolMute,
}

/// A controller combo being recorded: hold the buttons, let go.
struct PadCapture {
    slot: PadSlot,
    /// Every button seen down so far.
    peak: u32,
    started: Instant,
}

#[derive(Clone, Copy, PartialEq)]
enum RunState {
    Idle,
    Running,
    Suspended,
}

// ---- OptiScaler.ini options (see optiini.rs) ----

fn opti_choice(ui: &mut egui::Ui, scope: &str, id: &str, label: &str, cur: &mut Option<String>, choices: crate::optiini::Choices) -> bool {
    opti_choice_or(ui, scope, id, label, cur, choices, "Default (leave as is)")
}

/// `opti_choice` with its own wording for the unset entry.
fn opti_choice_or(ui: &mut egui::Ui, scope: &str, id: &str, label: &str, cur: &mut Option<String>, choices: crate::optiini::Choices, unset: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        let shown = cur.as_deref().map(|v| crate::optiini::label_of(choices, v)).unwrap_or_else(|| if unset.ends_with("(leave as is)") { "Default".into() } else { unset.to_string() });
        egui::ComboBox::from_id_salt((scope, id)).selected_text(shown).show_ui(ui, |ui| {
            if ui.selectable_label(cur.is_none(), unset).clicked() {
                *cur = None;
                changed = true;
            }
            for (l, v) in choices {
                if ui.selectable_label(cur.as_deref() == Some(*v), *l).clicked() {
                    *cur = Some((*v).to_string());
                    changed = true;
                }
            }
        });
    });
    changed
}

fn opti_number(ui: &mut egui::Ui, label: &str, cur: &mut Option<f64>, start: f64, range: std::ops::RangeInclusive<f64>, speed: f64) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let mut on = cur.is_some();
        if ui.checkbox(&mut on, label).changed() {
            *cur = on.then_some(start);
            changed = true;
        }
        if let Some(v) = cur {
            changed |= ui.add(egui::DragValue::new(v).range(range).speed(speed)).changed();
        }
    });
    changed
}

/// The OptiScaler.ini page of the Playnite extension: upscaler, sharpness, quality ratios, frame
/// generation, latency and V-Sync. Everything starts on "Default" = not touched.
fn opti_ini_ui(ui: &mut egui::Ui, scope: &str, up: Upscaler, o: &mut crate::optiini::OptiIni, global: Option<&crate::optiini::OptiIni>) -> bool {
    use crate::optiini as oi;
    let mut changed = false;
    let n = o.count();
    let title = if n == 0 { "OptiScaler.ini options".to_string() } else { format!("OptiScaler.ini options · {n} set") };
    // The id must not come from the title: the title shows "· N set" and changes with every edit, which
    // made egui treat it as a new header and fold the panel shut after each change.
    egui::CollapsingHeader::new(title).id_salt(("opti_ini_opts", scope)).default_open(false).show(ui, |ui| {
        ui.horizontal(|ui| {
            if let Some(g) = global {
                let can = !g.is_empty() && *g != *o;
                if ui.add_enabled(can, egui::Button::new("Apply from global")).clicked()
                {
                    *o = g.clone();
                    changed = true;
                }
            }
            if n > 0 && ui.small_button("Reset all to Default").clicked() {
                *o = oi::OptiIni::default();
                changed = true;
            }
        });
        ui.add_space(4.0);
        // The build (Stable / Nightly) and the add-ons only exist for the OptiScaler type; HelixSR, DLSS Enabler
        // and DLSS-NR bring their own files.
        if up == Upscaler::Optiscaler {
            ui.label(RichText::new("OptiScaler").strong());
        changed |= opti_choice(ui, scope, "chan", "Build:", &mut o.opti_channel, oi::OPTI_CHANNEL);
        }
        changed |= opti_choice(ui, scope, "dll", "Proxy DLL:", &mut o.proxy_dll, oi::PROXY_DLLS);
        ui.add_space(4.0);
        ui.label(RichText::new("Upscaler").strong());
        // HelixSR's "Default" is DLSS (it runs on any GPU); the other types leave the ini as it is.
        let unset = if up == Upscaler::HelixSr { "Default (DLSS)" } else { "Default (leave as is)" };
        changed |= opti_choice_or(ui, scope, "up", "Upscaler:", &mut o.upscaler, oi::UPSCALERS, unset);
        if up == Upscaler::Optiscaler {
        changed |= opti_choice(ui, scope, "hlx", "Upscaler add-on:", &mut o.hlx_fsr4, oi::HLX_FSR4);
        } else if up == Upscaler::HelixSr {
            changed |= opti_choice(ui, scope, "hlx", "Upscaler add-on:", &mut o.hlx_fsr4, oi::HLX_FSR4_HELIXSR);
            // Which of the two the game starts with: the add-on, or HelixSR's DLSS. Both stay in OptiScaler's menu.
            let add_on = crate::hlx::fsr_mode(&o.hlx_fsr4).is_some() || crate::dittosr::wants(&o.hlx_fsr4);
            let mut on = add_on && o.helix_int8.as_deref() != Some("false");
            let tick = ui.add_enabled(add_on, egui::Checkbox::new(&mut on, "Use the add-on as the default upscaler"));
            if tick.on_hover_text("Unticked: the game starts with HelixSR's DLSS").changed() {
                o.helix_int8 = (!on).then(|| "false".to_string());
                changed = true;
            }
        }
        // HelixSR's own settings, for HelixSR and for Helix DLSS as an OptiScaler add-on.
        if up == Upscaler::HelixSr || crate::hlx::wants_dlss(&o.hlx_fsr4) {
            changed |= opti_choice(ui, scope, "hlxb", "Speed boost:", &mut o.hlx_boost, oi::HLX_BOOST);
            changed |= opti_choice(ui, scope, "hlxw", "GPU mode:", &mut o.hlx_wave, oi::HLX_WAVE);
        }
        changed |= opti_number(ui, "Override sharpness", &mut o.sharpness, 0.5, 0.0..=1.0, 0.01);
        let mut r = o.ratios;
        let mut on = r.is_some();
        if ui.checkbox(&mut on, "Override quality ratios").changed() {
            r = on.then_some([1.5, 1.7, 2.0, 3.0]);
            changed = true;
        }
        if let Some(v) = r.as_mut() {
            ui.horizontal(|ui| {
                for (i, name) in ["Quality", "Balanced", "Perf", "Ultra"].iter().enumerate() {
                    ui.label(*name);
                    changed |= ui.add(egui::DragValue::new(&mut v[i]).range(1.0..=10.0).speed(0.01)).changed();
                }
            });
        }
        o.ratios = r;

        ui.add_space(6.0);
        ui.label(RichText::new("Frame generation").strong());
        changed |= opti_choice(ui, scope, "fge", "Enabled:", &mut o.fg_enabled, oi::ON_OFF);
        changed |= opti_choice(ui, scope, "fgi", "FG input:", &mut o.fg_input, oi::FG_INPUT);
        changed |= opti_choice(ui, scope, "fgo", "FG output:", &mut o.fg_output, oi::FG_OUTPUT);
        changed |= opti_choice(ui, scope, "fgn", "NVNGX replacement:", &mut o.fg_nvngx, oi::FG_NVNGX);

        ui.add_space(6.0);
        ui.label(RichText::new("Latency & FPS").strong());
        changed |= opti_number(ui, "OptiScaler FPS limit (0 = none)", &mut o.fps_limit, 60.0, 0.0..=1000.0, 0.5);
        changed |= opti_choice(ui, scope, "lli", "Low latency input:", &mut o.ll_input, oi::LL_INPUT);
        changed |= opti_choice(ui, scope, "llo", "Low latency output:", &mut o.ll_output, oi::LL_OUTPUT);
        changed |= opti_choice(ui, scope, "rfl", "Reflex:", &mut o.force_reflex, oi::FORCE_REFLEX);

        ui.add_space(6.0);
        ui.label(RichText::new("V-Sync").strong());
        changed |= opti_choice(ui, scope, "vso", "Override V-Sync:", &mut o.vsync_override, oi::ON_OFF);
        changed |= opti_choice(ui, scope, "vsf", "Force:", &mut o.vsync_force, oi::FORCE_VSYNC);
        changed |= opti_choice(ui, scope, "vsi", "Sync interval:", &mut o.sync_interval, oi::SYNC_INTERVAL);
        changed |= opti_choice(ui, scope, "vpm", "Vulkan present mode:", &mut o.vk_present_mode, oi::VK_PRESENT_MODE);
        changed |= opti_choice(ui, scope, "vvk", "V-Sync through Vulkan:", &mut o.vsync_via_vk, oi::ON_OFF);

        ui.add_space(6.0);
        ui.label(RichText::new("Menu").strong());
        changed |= opti_choice(ui, scope, "spl", "Disable splash:", &mut o.disable_splash, oi::ON_OFF);

        ui.add_space(6.0);
        ui.label(RichText::new("Spoofing & OptiPatcher").strong());
        changed |= opti_choice(ui, scope, "dxs", "DXGI spoofing:", &mut o.dxgi_spoof, oi::ON_OFF);
        changed |= opti_choice(ui, scope, "vks", "Vulkan spoofing:", &mut o.vk_spoof, oi::ON_OFF);
        changed |= opti_choice(ui, scope, "vke", "Vulkan extension spoofing:", &mut o.vk_ext_spoof, oi::ON_OFF);
        changed |= opti_choice(ui, scope, "opp", "OptiPatcher:", &mut o.optipatcher, oi::ON_OFF);

        ui.add_space(6.0);
        ui.label(RichText::new("Logging").strong());
        changed |= opti_choice(ui, scope, "lgf", "Log to file:", &mut o.log_to_file, oi::ON_OFF);
        changed |= opti_choice(ui, scope, "lgl", "Log level:", &mut o.log_level, oi::LOG_LEVEL);
        changed |= opti_choice(ui, scope, "lgc", "Log to console:", &mut o.log_console, oi::ON_OFF);
        changed |= opti_choice(ui, scope, "lgw", "Open console window:", &mut o.log_window, oi::ON_OFF);
        changed |= opti_choice(ui, scope, "lgn", "Log NVNGX:", &mut o.log_ngx, oi::ON_OFF);
        changed |= opti_choice(ui, scope, "lgs", "Single log file:", &mut o.log_single, oi::ON_OFF);
        changed |= opti_choice(ui, scope, "lgd", "Crash dumps:", &mut o.log_dumps, oi::ON_OFF);
    });
    changed
}

pub struct App {
    steam: Vec<SteamGame>,
    local: LocalStore,
    entries: Vec<Entry>,
    search: String,
    filter_panel: bool,
    page: pages::Page,
    filter: Filter,
    /// Installed / Not installed toggles (both off or both on = everything), like Playnite's filter panel.
    only_installed: bool,
    only_missing: bool,
    /// Filter panel: list the hidden games instead of the others.
    only_hidden: bool,
    selected: Option<String>,
    editor: Option<Editor>,
    game_edit: Option<editgame::Dialog>,
    install: crate::install::Panel,
    emulators: crate::emulators::Page,
    /// Running games found in /proc, by game key.
    procs: Groups,
    hotkey: Hotkey,
    options: OptionsStore,
    options_open: bool,
    settings_open: bool,
    /// The setup wizard, while it is open.
    wizard: Option<wizard::Wizard>,
    /// Settings window: the tab (or group overview) shown, and which groups are open in the tree.
    settings_sel: SetSel,
    settings_expanded: Vec<bool>,
    /// The section open in the right-hand pane (one at a time).
    settings_section: Option<SetPage>,
    /// A section that was just opened: scroll it to the top once.
    settings_focus: Option<SetPage>,
    /// Settings → Advanced → Logs: the log shown and its last lines (read on demand, not per frame).
    log_view: Option<(std::path::PathBuf, String)>,
    reshade: ReshadeStore,
    reshade_lib: reshade::Library,
    reshade_open: Option<String>,
    reshade_notes: Vec<String>,
    reshade_progress: reshade::SharedProgress,
    fps_open: Option<String>,
    /// Open per-game tool window (FX / UP / AVX / TW) of this game.
    tool_open: Option<(String, Tool)>,
    /// The trainer window (top bar TR button) of this game.
    trainer_open: Option<String>,
    /// Waiting for a key press to assign a keyboard hotkey.
    capture_key: Option<KeySlot>,
    /// Game controller: moving around and hotkeys (see pad.rs).
    pad: Pad,
    /// The controller was the last thing used, so its focus ring shows. Mouse or keyboard use hides it.
    pad_active: bool,
    pad_logged: String,
    pad_fullscreen_on: bool,
    /// Controller presses that are not key presses (bumpers, X, Y, Start, triggers), handled in `update`.
    pad_actions: Vec<PadEvent>,
    /// After A on a button: frames left to look for a popup menu that just opened, to move the focus into it.
    menu_probe: u8,
    /// A text field had the keyboard in the last frame.
    text_typing: bool,
    /// Where the controller goes next. Taken at the start of the frame, so the widget sees that it
    /// gained the focus and its scroll area follows.
    pad_focus_next: Option<egui::Id>,
    /// Controller presses for the in-game overlay (it has no egui focus), and its selected row.
    ov_events: Vec<PadEvent>,
    /// Controller presses for the achievement window, and whether that window has the focus.
    ach_events: Vec<PadEvent>,
    ach_focused: bool,
    /// The controller (not the mouse) was used last while the in-game overlay is open: hides its pointer.
    ov_pad: bool,
    /// The output device the controller is on, below the volume bar.
    ov_dev: Option<usize>,
    ov_focus: ovwin::OvFocus,
    /// The controller / keyboard highlight is drawn: only after a direction or A was pressed.
    ov_lit: bool,
    ov_ach: Option<ovwin::OvAch>,
    /// The overlay's trainer panel while it is open.
    ov_trainer: Option<ovtrainer::Panel>,
    /// The overlay's Desktop browser: its toolbar (switches, filter, sort, search).
    ov_desk: Option<achwin::AchWin>,
    ov_was_open: bool,
    ov_pids: Option<Vec<u32>>,
    /// The overlay opened with the game stepped aside (fullscreen game), and its blurred backdrop.
    ov_aside: bool,
    /// The overlay window has had the focus since it opened, and since when it lost it (alt-tab / click elsewhere closes it).
    ov_had_focus: bool,
    ov_blur_at: Option<Instant>,
    ov_open_at: Instant,
    ov_backdrop: Option<crate::ovfs::Backdrop>,
    /// Keeps the focus off window edges and title bars (see `FocusGuard`).
    guard: FocusGuard,
    /// A controller combo is being recorded in Settings.
    capture_pad: Option<PadCapture>,
    /// The show / hide hotkey went off (keyboard or controller).
    toggle_window: bool,
    overlay_open: bool,
    /// Frames still to be asked for after the overlay opened / closed (the overlay's window is made or removed in a frame).
    ov_close_frames: u8,
    /// Set while a closed overlay's window is still kept, painted empty, until this moment.
    ov_blank_until: Option<std::time::Instant>,
    /// The Guide button asked for Morpheus's own window (no game is running).
    focus_window: bool,
    /// Where the mouse pointer was, to tell real mouse use from a re-sent event.
    last_pointer: Option<egui::Pos2>,
    /// The selected filter on the top bar: where Up from the first game lands (set while drawing).
    nav_top: std::cell::Cell<Option<egui::Id>>,
    /// Focusable widgets of the top bar, left to right (the controller steps through them by hand).
    top_ids: Vec<egui::Id>,
    /// The icons LB / RB step through and LT / RT jump between: no search box, no window buttons.
    top_btns: Vec<egui::Id>,
    /// B on a game: its menu opens on the next frame and stays beside its row until it closes.
    menu_open_for: Option<PadMenu>,
    /// After a menu opened with the controller closes, the focus goes back here.
    menu_return: Option<MenuReturn>,
    /// Settings, drawn this frame: the section headers (top to bottom) and the Close button.
    settings_heads: Vec<egui::Id>,
    settings_close: std::cell::Cell<Option<egui::Id>>,
    /// The last controller press that moved Morpheus.
    last_pad: Instant,
    /// Leaves the mouse out while the controller is in use.
    pad_mouse: crate::padmouse::PadMouse,
    /// The first focus stop of the game list (Up from it goes to the top bar).
    list_first: std::cell::Cell<Option<egui::Id>>,
    rect_top: std::cell::Cell<Rect>,
    /// Right edge of the library list: the top bar's search box ends there, as in Helium.
    lib_right: std::cell::Cell<f32>,
    /// Set when a game was chosen with the random button: bring its row into view.
    scroll_to: Option<String>,
    rect_details: std::cell::Cell<Rect>,
    /// Source groups folded shut in the game list.
    collapsed: std::collections::HashSet<String>,
    /// Keys of the group headers drawn last frame (see `group_key`), for the controller / keyboard focus.
    group_keys: Vec<String>,
    /// Banner art found per game (looked up once; the folder walk is not free).
    hero_cache: std::cell::RefCell<HashMap<String, Option<std::path::PathBuf>>>,
    /// SteamGridDB: queue to the worker, its answers, what is on disk per game, what was already asked.
    sgdb_tx: mpsc::Sender<(String, sgdb::Job)>,
    sgdb_rx: mpsc::Receiver<sgdb::Outcome>,
    sgdb_cache: std::cell::RefCell<HashMap<String, (Option<std::path::PathBuf>, Option<std::path::PathBuf>)>>,
    sgdb_queued: std::cell::RefCell<std::collections::HashSet<String>>,
    sgdb_error_shown: bool,
    selection_restored: bool,
    /// The gear menu asked to scroll down to the per-game options.
    scroll_options: std::cell::Cell<bool>,
    /// A top-bar tool was clicked: 1 FPS, 2 Effects, 3 Upscaler, 4 Tweaks (opens + scrolls to that section).
    /// Global settings + per-game FPS / ReShade / upscaler / tweaks.
    settings: Settings,
    /// Draft value for "add FPS preset" field.
    new_preset: String,
    import_shader_path: String,
    rcjit_src_path: String,
    /// The "Build from source" run in Settings → AVX2 compatibility: its output so far and its channel.
    rcjit_build: Option<mpsc::Receiver<rcjit::BuildMsg>>,
    rcjit_build_log: Vec<String>,
    rcjit_build_fresh: bool,
    hlxvk_build: Option<mpsc::Receiver<hlxvk::Msg>>,
    hlxvk_log: Vec<String>,
    import_preset_path: String,
    import_vk_path: String,
    /// What Morpheus wrote into Steam's launch options last time, by app id.
    applied: steamopts::Applied,
    steam_report: steamopts::Report,
    steam_running: bool,
    /// Set when the Steam launch options need another look at this moment (waits a moment
    /// after typing so a half-written line is never applied).
    steam_sync_at: Option<Instant>,
    goverlay: bool,
    last_poll: Instant,
    /// Keeps LACT on its default profile while a game is suspended (see lact.rs).
    lact: crate::lact::Guard,
    /// Games whose trainer runs and whose game process was seen since: key -> polls in a row without it.
    trainer_watch: std::collections::HashMap<String, u8>,
    toast: Option<(String, Instant)>,
    popup: Option<(String, Instant)>,
    ctx: egui::Context,
    /// The Steam library is being read in the background (first start or Rescan).
    loading: Option<mpsc::Receiver<Vec<SteamGame>>>,
    /// False until the first library read is done: the splash shows until then.
    loaded: bool,
    started: Instant,
    /// Per-game launch settings are being worked out in the background.
    sync_job: Option<mpsc::Receiver<Option<SyncOut>>>,
    /// Message to show when the running Rescan finishes.
    rescan_msg: bool,
    /// The "apply global settings to all games" question is open.
    confirm_apply_all: bool,
    /// The global defaults the games were last brought in line with.
    last_defaults: Option<crate::settings::GameToggles>,
    /// Looking for the games that ship an upscaler library, before the global settings go to all games.
    support_job: Option<mpsc::Receiver<std::collections::BTreeSet<String>>>,
    /// Started by the autostart entry: minimize once the window exists.
    minimize_pending: bool,
    /// The tray icon, while "start in tray" or "close to tray" is on.
    tray: crate::tray::Tray,
    /// "Always open hidden in the system tray": hide once the window has been mapped.
    tray_start: bool,
    /// The FPS value being typed into the overlay (double-click on the current cap).
    ov_fps_edit: Option<String>,
    /// Game information lookups for local games (see metadata.rs): jobs out, results in.
    meta_tx: mpsc::Sender<metadata::Job>,
    meta_rx: mpsc::Receiver<metadata::Outcome>,
    /// Background info download: the game being asked about, games already asked, and when to go on.
    bg_inflight: Option<String>,
    bg_tried: std::collections::HashSet<String>,
    bg_next: Instant,
    /// Its bar, the number of games it started with, the game asked last and why it waits.
    bg_bar: Option<(crate::progress::Handle, usize)>,
    bg_name: String,
    bg_why: &'static str,
    /// Refusals per game this run: a refused game goes to the back of the line, and is left after three.
    bg_refused: std::collections::HashMap<String, u8>,
    /// Components with a newer version (Settings → Updates), from the last check.
    updates: Vec<crate::updates::Item>,
    notices: Vec<crate::notices::Notice>,
    notices_open: bool,
    /// The search window (ui/quick.rs): open, typed text, highlighted row, scroll state, first-frame focus, key help.
    quick_open: bool,
    quick_text: String,
    quick_sel: usize,
    quick_scroll: f32,
    quick_view: f32,
    quick_focus: bool,
    quick_help: bool,
    updates_checking: bool,
    updates_checked: bool,
    updates_next: Instant,
    /// Local games already asked this run for the facts their description came without.
    facts_asked: std::collections::HashSet<String>,
    meta_pending: usize,
    meta_error_shown: bool,
    /// A scan of the game folders is running in the background.
    scan_job: Option<mpsc::Receiver<Vec<exefind::Candidate>>>,
    /// Say so when the scan finds nothing (it was asked for, not a start-up scan).
    scan_say_none: bool,
    heroic_job: Option<mpsc::Receiver<(crate::heroic::Found, bool)>>,
    /// The start-up work (scan the game folders, look games up) has been started.
    startup_done: bool,
    /// Instant Play: the program found for the selected Steam game (game key, text), worked out once.
    /// Instant Play's program line per game, filled in by background lookups (a folder walk must not
    /// run on the UI thread: the controller moves over many cards quickly).
    instant_info: HashMap<String, String>,
    instant_pending: HashMap<String, mpsc::Receiver<String>>,
    /// Achievements: settings (API key, per-game app id / folder) and the last view per game.
    ach_store: achievements::Store,
    ach_views: std::cell::RefCell<HashMap<String, achievements::View>>,
    ach_rescan: std::cell::Cell<bool>,
    ach_started: bool,
    /// True once everything the first screen needs is loaded (library, folder scan, first settings sync,
    /// first achievements pass, the first covers); the splash shows until then (at most 15 s).
    ui_ready: bool,
    /// The achievement pop-up on screen right now (see toast.rs) and when it appeared.
    ach_toast: Option<(crate::toast::Toast, Instant)>,
    /// The achievements window (see ui/achwin.rs), when open.
    ach_win: Option<achwin::AchWin>,
    launch_edit: Option<launchedit::LaunchEdit>,
    /// Behind the achievements window: the main window, blurred and darkened (see `achievements_veil`).
    ach_veil_tex: Option<egui::TextureHandle>,
    /// A screenshot for that blur was asked for and has not arrived yet.
    ach_veil_asked: bool,
    /// The "Choose cover / background" window.
    art_pick: Option<artpick::Pick>,
    /// What the user picked per game (cover, banner), read from disk once.
    art_chosen: std::cell::RefCell<HashMap<String, (Option<std::path::PathBuf>, Option<std::path::PathBuf>)>>,
}

/// Everything the per-game sync needs, copied so it can run off the UI thread.
struct SyncJob {
    steam: Vec<SteamGame>,
    settings: Settings,
    options_text: String,
}

struct SyncOut {
    desired: BTreeMap<String, String>,
    warnings: Vec<String>,
}

/// The "Program: ..." line under Instant Play. Walks the game folder: run it off the UI thread.
fn instant_label(g: &SteamGame, over: Option<&str>) -> String {
    match over {
        Some(p) if !p.trim().is_empty() => format!("Program: {p}"),
        _ => match crate::instant::find_exe(g, None) {
            Ok((p, kind)) => format!(
                "Program: {} ({})",
                p.strip_prefix(&g.install_dir).unwrap_or(&p).display(),
                if kind == exefind::Kind::Windows { "Windows, through Proton" } else { "native" }
            ),
            Err(e) => e,
        },
    }
}

/// Works out every Steam game's launch line and writes the files bgmod / the compatibility tool
/// read. This walks game folders, so it must not run on the UI thread.
fn compute_sync(job: SyncJob) -> Option<SyncOut> {
    let parsed = options::parse(&job.options_text).ok()?;
    let global = &parsed.resolved;
    let compat = job.settings.data.compat_tool;
    let mut desired: BTreeMap<String, String> = BTreeMap::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut profiled: std::collections::HashSet<u32> = std::collections::HashSet::new();
    for g in &job.steam {
        let key = format!("steam:{}", g.appid);
        let mut wanted = job.settings.toggles_for(&key);
        wanted.avx2_compat &= still_installed(g);
        let t = crate::rcjit::effective(&key, Some(&g.install_dir), &wanted, &mut warnings);
        let gg = crate::goverlay::Game { name: &g.name, steam_appid: Some(g.appid), install_dir: Some(&g.install_dir) };
        let mh = settings::mangohud_conf_lazy(&key, &t);
        let prep = crate::goverlay::prepare(&gg, &t, mh.as_deref());
        warnings.extend(prep.warnings.iter().cloned());
        if compat {
            // Compatibility tool: the settings go into a profile the tool reads at game start;
            // nothing is written to Steam (and what Morpheus wrote there before gets removed below).
            let full = settings::apply_toggles(global, &t, prep.launcher.as_deref(), mh.as_deref());
            // Game arguments (e.g. -steamless 2) go into Steam's own Launch Options, which is
            // where the game reads them from; env and wrappers stay in the profile.
            let (r, args) = options::split_game_args(&full);
            if !args.is_empty() {
                desired.insert(g.appid.to_string(), options::args_line(&args));
            }
            let own_proton = job.settings.toggles_for(&key).proton;
            match crate::compat::write_profile(g.appid, &r, &own_proton) {
                Ok(()) => {
                    if !r.is_empty() || crate::compat::usable_game_proton(&own_proton).is_some() {
                        profiled.insert(g.appid);
                    }
                }
                Err(e) => warnings.push(e),
            }
            continue;
        }
        let line = settings::launch_line(global, &t, prep.launcher.as_deref(), mh.as_deref());
        if !line.is_empty() {
            desired.insert(g.appid.to_string(), line);
        }
    }
    crate::compat::prune(&profiled); // empty when the tool is off
    Some(SyncOut { desired, warnings })
}

impl App {
    pub fn new(ctx: egui::Context, start_minimized: bool) -> Self {
        crate::toast::set_ctx(&ctx);
        // No settings file yet: a fresh install, so the setup wizard opens.
        let fresh = !Settings::default_path().exists();
        apply_theme(&ctx);
        let pad_mouse = crate::padmouse::PadMouse::default();
        ctx.add_plugin(pad_mouse.clone());
        // The Steam library is read in the background so the window (with its splash) shows at once.
        let (tx, rx) = mpsc::channel();
        {
            let c = ctx.clone();
            let with_uninstalled = Settings::load().data.show_uninstalled;
            std::thread::spawn(move || {
                let _ = tx.send(steam::scan(with_uninstalled));
                c.request_repaint();
            });
        }
        let (sgdb_tx, sgdb_rx) = sgdb::start({
            let c = ctx.clone();
            move || c.request_repaint()
        });
        let mut local = LocalStore::load();
        crate::emulators::warm_up();
        if crate::emulators::migrate(&mut local.games) {
            let _ = local.save();
        }
        if metadata::migrate_matches(&mut local.games) {
            let _ = local.save();
        }
        let entries = library::merge(&[], &local.games);
        let mut settings = Settings::load();
        crate::advanced::apply_log_switches(&settings.data.logs_off);
        #[cfg(not(test))]
        crate::emulators::set_up_retroarch(settings.data.emu_rom_folders.first().cloned());
        apply_theme(&ctx);
        let mut ach_store = achievements::Store::load();
        // Older versions kept the "notify on unlock" choice with the achievements; it lives in
        // Settings → Achievements now.
        if ach_store.no_notify {
            ach_store.no_notify = false;
            let _ = ach_store.save();
            settings.data.notifications.achievements = false;
            let _ = settings.save();
        }
        let (meta_tx, meta_rx) = metadata::start({
            let c = ctx.clone();
            move || c.request_repaint()
        });
        // Keep the autostart entry in step with the setting (and with where Morpheus is installed now).
        let _ = crate::autostart::sync(settings.data.autostart, settings.data.start_minimized);
        let start_in_tray = settings.data.start_in_tray;
        if fresh && !cfg!(test) {
            settings.data.setup_pending = true;
            let _ = settings.save();
        }
        let wizard = settings.data.setup_pending.then(wizard::Wizard::default);
        Self {
            steam: Vec::new(),
            local,
            entries,
            search: String::new(),
            filter_panel: false,
            page: Default::default(),
            filter: Filter::All,
            only_installed: settings.data.only_installed,
            only_hidden: settings.data.only_hidden,
            only_missing: settings.data.only_missing,
            selected: None,
            editor: None,
            game_edit: None,
            install: Default::default(),
            emulators: Default::default(),
            procs: procs::scan(),
            hotkey: hotkey::start(ctx.clone()),
            options: OptionsStore::load(),
            options_open: false,
            settings_open: false,
            wizard,
            settings_sel: SetSel::Group(0),
            settings_expanded: (0..SETTINGS_TREE.len()).map(|i| i == 0).collect(),
            settings_section: None,
            settings_focus: None,
            log_view: None,
            reshade: ReshadeStore::load(),
            reshade_lib: reshade::Library::open(),
            reshade_open: None,
            reshade_notes: Vec::new(),
            reshade_progress: Default::default(),
            fps_open: None,
            tool_open: None,
            trainer_open: None,
            capture_key: None,
            pad: Pad::start(ctx.clone()),
            pad_active: false,
            pad_logged: String::new(),
            pad_fullscreen_on: false,
            pad_actions: Vec::new(),
            menu_probe: 0,
            text_typing: false,
            pad_focus_next: None,
            ov_events: Vec::new(),
            ach_events: Vec::new(),
            ach_focused: false,
            ov_pad: false,
            ov_dev: None,
            ov_focus: ovwin::OvFocus::default(),
            ov_lit: false,
            ov_ach: None,
            ov_trainer: None,
            ov_desk: None,
            ov_was_open: false,
            ov_pids: None,
            ov_aside: false,
            ov_had_focus: false,
            ov_blur_at: None,
            ov_open_at: Instant::now(),
            ov_backdrop: None,
            guard: FocusGuard::default(),
            capture_pad: None,
            toggle_window: false,
            overlay_open: false,
            ov_close_frames: 0,
            ov_blank_until: None,
            focus_window: false,
            last_pointer: None,
            nav_top: Default::default(),
            top_ids: Vec::new(),
            top_btns: Vec::new(),
            menu_open_for: None,
            menu_return: None,
            settings_heads: Vec::new(),
            settings_close: Default::default(),
            last_pad: Instant::now(),
            pad_mouse,
            list_first: Default::default(),
            rect_top: std::cell::Cell::new(Rect::NOTHING),
            lib_right: std::cell::Cell::new(280.0),
            scroll_to: None,
            rect_details: std::cell::Cell::new(Rect::NOTHING),
            collapsed: Default::default(),
            group_keys: Vec::new(),
            hero_cache: Default::default(),
            sgdb_tx,
            sgdb_rx,
            sgdb_cache: Default::default(),
            sgdb_queued: Default::default(),
            sgdb_error_shown: false,
            selection_restored: false,
            scroll_options: Default::default(),
            settings,
            new_preset: String::new(),
            import_shader_path: String::new(),
            rcjit_src_path: String::new(),
            rcjit_build: None,
            rcjit_build_log: Vec::new(),
            rcjit_build_fresh: false,
            hlxvk_build: None,
            hlxvk_log: Vec::new(),
            import_preset_path: String::new(),
            import_vk_path: String::new(),
            applied: steamopts::load_applied(&steamopts::applied_path()),
            steam_report: Default::default(),
            steam_running: steamopts::steam_running(),
            steam_sync_at: None, // set when the library has been read
            goverlay: launch::find_in_path("goverlay").is_some(),
            last_poll: Instant::now(),
            lact: Default::default(),
            trainer_watch: Default::default(),
            toast: None,
            popup: None,
            ctx,
            loading: Some(rx),
            loaded: false,
            started: Instant::now(),
            sync_job: None,
            rescan_msg: false,
            confirm_apply_all: false,
            last_defaults: None,
            support_job: None,
            minimize_pending: start_minimized && !start_in_tray,
            tray: Default::default(),
            tray_start: start_in_tray,
            ov_fps_edit: None,
            meta_tx,
            meta_rx,
            bg_inflight: None,
            bg_tried: Default::default(),
            bg_bar: None,
            bg_name: String::new(),
            bg_why: "",
            bg_refused: Default::default(),
            updates: Vec::new(),
            notices: crate::notices::load(),
            notices_open: false,
            quick_open: false,
            quick_text: String::new(),
            quick_sel: 0,
            quick_scroll: 0.0,
            quick_view: 400.0,
            quick_focus: false,
            quick_help: false,
            updates_checking: false,
            updates_checked: false,
            updates_next: Instant::now() + Duration::from_secs(25),
            facts_asked: Default::default(),
            bg_next: Instant::now() + Duration::from_secs(5),
            meta_pending: 0,
            meta_error_shown: false,
            scan_job: None,
            scan_say_none: false,
            heroic_job: None,
            startup_done: false,
            instant_info: HashMap::new(),
            instant_pending: HashMap::new(),
            ach_store,
            ach_views: Default::default(),
            ach_rescan: Default::default(),
            ach_started: false,
            ui_ready: false,
            ach_toast: None,
            ach_win: None,
            launch_edit: None,
            ach_veil_tex: None,
            ach_veil_asked: false,
            art_pick: None,
            art_chosen: Default::default(),
        }
    }

    /// Reads the Steam library on a background thread; `poll` picks the result up.
    fn start_scan(&mut self) {
        if self.loading.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let c = self.ctx.clone();
        let with_uninstalled = self.settings.data.show_uninstalled;
        std::thread::spawn(move || {
            let _ = tx.send(steam::scan(with_uninstalled));
            c.request_repaint();
        });
        self.loading = Some(rx);
    }

    /// The folder achievement files are looked for in. For a game imported from RecompLauncher without a
    /// working folder of its own, that is the folder RecompLauncher installed it to (before, such a game had
    /// no folder at all, so a `achievements.json` / `.ini` next to it was never found).
    pub(super) fn ach_dir(&self, e: &Entry) -> Option<std::path::PathBuf> {
        match e {
            Entry::Local(g) if g.id.starts_with(crate::recomp::ID_PREFIX) && g.workdir.trim().is_empty() => {
                crate::recomp::install_dir(&self.settings.data.recomp_library_path, &g.id).filter(|p| p.is_dir())
            }
            _ => entry_dir(e).or_else(|| match e {
                Entry::Local(g) if !g.id.starts_with(crate::emu::ID_PREFIX) => crate::sizes::root(g),
                _ => None,
            }),
        }
    }

    /// Tell the background achievement watcher which games to look at.
    fn ach_sync(&self) {
        achievements::set_notify(crate::notify::achievements_wanted());
        let s = &self.ach_store;
        crate::emuach::set_config(crate::emuach::Config { emu: s.emulators.clone(), logs: s.emulator_logs.clone(), no_hash: s.ra_no_hash, no_name: s.ra_no_name });
        crate::retroach::set_account(crate::retroach::Account { user: self.ach_store.ra_user.clone(), key: self.ach_store.ra_key.clone() });
        let list = self.entries.iter().map(|e| {
            let key = e.key();
            let over = self.ach_store.over(&key);
            let game_dir = self.ach_dir(e);
            let (appid, prefix) = match e {
                Entry::Steam(g) => (Some(g.appid), achievements::steam_prefix(&g.install_dir, g.appid)),
                Entry::Local(g) => (achievements::local_appid(g, over.appid, game_dir.as_deref()), runner::prefix_dir(&g.id)),
            };
            let rom = ra_rom(e);
            let (platform, title) = ra_names(e);
            let extra = emu_spec(e, &over.save).unwrap_or_else(|| over.source(&self.ach_vars(e, appid)));
            let preserve = over.preserve.unwrap_or(!self.ach_store.no_preserve);
            let on_close = over.on_close.unwrap_or(self.ach_store.refresh_on_close);
            achievements::Target { key, appid, ra: over.ra_game, rom, platform, title, prefix, game_dir, extra, preserve, on_close }
        }).collect();
        achievements::set_targets(list);
        let c = self.ctx.clone();
        crate::support::scan_games(self.entries.iter().filter_map(|e| Some((e.key(), entry_dir(e)?))).collect(), move || c.request_repaint());
    }

    /// The Steam games to list: installed ones always, the not-installed ones unless switched off.
    fn visible_steam(&self) -> Vec<SteamGame> {
        let all = self.settings.data.show_uninstalled;
        self.steam.iter().filter(|g| all || g.installed).cloned().collect()
    }

    /// On a Polaris card, turns the RT tweaks on once for games that require ray tracing.
    fn seed_rt_tweaks(&mut self) {
        if !crate::gpu::has_polaris() {
            return;
        }
        let mut changed = false;
        for e in &self.entries {
            changed |= self.settings.auto_rt(&e.key(), e.name());
        }
        if changed {
            if let Err(e) = self.settings.save() {
                self.say(format!("Could not save settings: {e}"));
            }
            self.steam_sync_at = Some(Instant::now());
        }
    }

    fn rebuild(&mut self) {
        self.entries = library::merge(&self.visible_steam(), &self.local.games);
        self.entries.retain(|e| !crate::favs::removed::is(&e.key()));
        for e in &mut self.entries {
            let rec = crate::gameedit::get(&e.key());
            if let Entry::Steam(g) = e {
                if let Some(v) = rec.get("installed") {
                    g.installed = v == "1";
                }
            }
            if let Some(n) = rec.get("name").filter(|n| !n.is_empty()) {
                match e {
                    Entry::Steam(g) => g.name = n.to_string(),
                    Entry::Local(g) => g.name = n.to_string(),
                }
            }
        }
        self.entries.sort_by_cached_key(|e| crate::gameedit::get(&e.key()).get("sort").filter(|s| !s.is_empty()).unwrap_or(e.name()).to_lowercase());
        self.ach_sync();
        self.seed_rt_tweaks();
        if let Some(sel) = &self.selected {
            if !self.entries.iter().any(|e| &e.key() == sel) {
                self.selected = None;
            }
        }
    }

    /// The floating confirmation, only for the Morpheus compatibility tool, Steam launch options and the
    /// Emulators page. Everything else stays quiet (errors show in the bottom bar).
    fn toast_overlay(&self, ctx: &egui::Context) {
        let Some((msg, at)) = self.popup.as_ref() else { return };
        let age = at.elapsed().as_secs_f32();
        if age > 5.0 || is_error_message(msg) {
            return;
        }
        let fade = ((5.0 - age) / 0.5).clamp(0.0, 1.0);
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::new("morpheus-toast"))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .fixed_pos(egui::pos2(screen.center().x, screen.bottom() - 46.0))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(pal().bar.gamma_multiply(fade))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(120, 200, 140).gamma_multiply(fade)))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::symmetric(16, 9))
                    .show(ui, |ui| {
                        ui.label(RichText::new(format!("✔  {msg}")).color(Color32::WHITE.gamma_multiply(fade)));
                    });
            });
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    /// `say`, plus the floating box.
    fn say_popup(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        self.popup = Some((msg.clone(), Instant::now()));
        self.say(msg);
    }

    fn say_compat(&mut self, msg: impl Into<String>) {
        if self.settings_open { self.say_popup(msg) } else { self.say(msg) }
    }

    fn say(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    /// The Proton to start a game with: its own (Tweaks window) when it is still installed, else the one
    /// from Settings (empty = automatic).
    fn proton_for(&self, key: &str) -> String {
        match crate::compat::usable_game_proton(&self.settings.toggles_for(key).proton) {
            Some(p) => p.to_string_lossy().into_owned(),
            None => self.settings.data.compat_proton.clone(),
        }
    }

    /// Proton for a trainer: what the game itself uses. A Steam game started by Steam runs with the
    /// tool Steam has for it (empty = let the runner find that one); the rest use the one from Settings.
    fn trainer_proton(&self, entry: &Entry) -> String {
        match entry {
            // Started by Steam: with Morpheus's compatibility tool the game's own Proton runs it, else Steam's tool does.
            Entry::Steam(g) if !self.settings.instant_for_run(&entry.key(), g.last_played) => {
                if self.settings.data.compat_tool {
                    crate::compat::usable_game_proton(&self.settings.toggles_for(&entry.key()).proton).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
                } else {
                    String::new()
                }
            }
            _ => self.proton_for(&entry.key()),
        }
    }

    fn trainer_op(&mut self, key: &str, op: TrainerOp) {
        let Some(entry) = self.entries.iter().find(|e| e.key() == key).cloned() else { return };
        match op {
            TrainerOp::Download => {
                crate::trainer::start_download(key, entry.name());
                self.say(format!("Getting the trainer for {} from FLiNG…", entry.name()));
            }
            TrainerOp::Find => {
                let _ = std::process::Command::new("xdg-open").arg(crate::trainer::search_url(entry.name())).spawn();
                self.say("FLiNG's search is open in your browser. Download the trainer, then press Import");
            }
            TrainerOp::Import => {
                let start = dirs::download_dir().or_else(dirs::home_dir);
                let Some(path) = pick_path_at(false, "Pick the downloaded trainer (.zip, .rar, .7z or .exe)", start.as_deref()) else { return };
                match crate::trainer::import(key, std::path::Path::new(&path)) {
                    Ok(i) => self.say(format!("Trainer ready: {}", i.label())),
                    Err(e) => self.say(format!("Trainer: {e}")),
                }
            }
            TrainerOp::Start => {
                let Some(i) = crate::trainer::get(key) else {
                    self.say("This game has no trainer yet");
                    return;
                };
                let proton = self.trainer_proton(&entry);
                match launch::launch_trainer(&entry, &i.exe, &proton, 0) {
                    Ok(m) => self.say(m),
                    Err(e) => self.say(format!("Trainer: {e}")),
                }
            }
            TrainerOp::CeStart => {
                let exe = std::path::PathBuf::from(launch::cheat_engine_exe(&self.settings.data.cheat_engine));
                let name = exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if !procs::trainer_pids(key, &name).is_empty() {
                    self.say("Cheat Engine is already running");
                    return;
                }
                let table = Some(crate::trainercheats::table_path(key)).filter(|t| t.is_file());
                let game = self.procs.get(key).map(|v| windows_game_process(v.iter().map(|p| p.pid))).unwrap_or_default();
                if let Err(e) = crate::cheattable::install_helper(key, &exe, &game) {
                    self.say(format!("Cheat Engine: couldn't add Morpheus's script ({e}); only hotkeys will work from here"));
                }
                let proton = self.trainer_proton(&entry);
                let windows = exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
                let started = if windows {
                    launch::launch_cheat_engine(&entry, &exe, table.as_deref(), &proton)
                } else {
                    crate::celinux::launch(&exe, table.as_deref())
                };
                match started {
                    Ok(m) => self.say(m),
                    Err(e) => self.say(format!("Cheat Engine: {e}")),
                }
            }
            TrainerOp::CeDownload => {
                // the downloaded Linux build replaces a program chosen earlier
                if !self.settings.data.cheat_engine.is_empty() {
                    self.settings.data.cheat_engine.clear();
                    if let Err(e) = self.settings.save() {
                        self.say(format!("Could not save settings: {e}"));
                    }
                }
            }
            TrainerOp::CeInstall(file) => {
                let proton = self.trainer_proton(&entry);
                match launch::install_cheat_engine(&entry, &file, &proton) {
                    Ok(m) => self.say(m),
                    Err(e) => self.say(format!("Cheat Engine: {e}")),
                }
            }
            TrainerOp::CePick => {
                if let Some(path) = pick_path_at(false, "Pick cheatengine-x86_64.exe", dirs::home_dir().as_deref()) {
                    self.settings.data.cheat_engine = path;
                    if let Err(e) = self.settings.save() {
                        self.say(format!("Could not save settings: {e}"));
                    }
                }
            }
            TrainerOp::CeTable => {
                let start = dirs::download_dir().or_else(dirs::home_dir);
                let Some(path) = pick_path_at(false, "Pick the game's cheat table (.CT)", start.as_deref()) else { return };
                let to = crate::trainercheats::table_path(key);
                let _ = to.parent().map(std::fs::create_dir_all);
                crate::cheattable::forget(key);
                match std::fs::copy(&path, &to) {
                    Ok(_) => self.say("Cheat table added"),
                    Err(e) => self.say(format!("Cheat table: {e}")),
                }
            }
            TrainerOp::CeFind => {
                crate::cheattable::watch_downloads(key, entry.name());
                let _ = std::process::Command::new("xdg-open").arg(crate::cheattable::search_url(entry.name())).spawn();
                self.say("Download the table in your browser: a new .CT in Downloads is added to this game (for 10 minutes)");
            }
            TrainerOp::CeRemoveTable => {
                crate::cheattable::forget(key);
                let _ = std::fs::remove_file(crate::trainercheats::table_path(key));
                self.say("Cheat table removed");
            }
            TrainerOp::OpenFolder => open_in_dolphin(&crate::trainer::dir_for(key)),
            TrainerOp::Remove => {
                crate::trainer::remove(key);
                self.say("Trainer removed");
            }
        }
    }

    /// After Play: starts the game's trainer too when it is set to start with the game.
    fn start_trainer_with_game(&mut self, entry: &Entry, started: String) {
        let Some(i) = crate::trainer::get(&entry.key()).filter(|i| i.auto && self.settings.data.overlay.trainer_button) else {
            self.say(started);
            return;
        };
        let proton = self.trainer_proton(entry);
        match launch::launch_trainer(entry, &i.exe, &proton, i.delay_s) {
            Ok(m) => self.say(format!("{started} · {m}")),
            Err(e) => self.say(format!("{started} · trainer: {e}")),
        }
    }

    fn selected_entry(&self) -> Option<&Entry> {
        let key = self.selected.as_ref()?;
        self.entries.iter().find(|e| &e.key() == key)
    }

    fn visible(&self) -> Vec<&Entry> {
        let d = &self.settings.data;
        for e in &self.entries {
            if let Entry::Local(g) = e {
                crate::sizes::request(g, &d.recomp_library_path);
            }
        }
        let (oi, om) = (self.only_installed, self.only_missing);
        // Typing in the search box looks through EVERY game: the Steam / Local switch, installed / missing,
        // hidden and the filter panel don't apply while there is a search text.
        let searching = !self.search.trim().is_empty();
        let mut rows: Vec<_> = filter_entries(&self.entries, if searching { Filter::All } else { self.filter }, &self.search)
            .into_iter()
            .filter(|e| searching || oi == om || (oi && e.is_installed()) || (om && !e.is_installed()))
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|e| {
                let k = e.key();
                if !searching && crate::favs::hidden::is(&k) != self.only_hidden {
                    return None;
                }
                let fav = crate::favs::is(&k);
                let played = crate::playtime::total(&k).as_secs();
                if !searching && !d.filters.matches(e, fav, played) {
                    return None;
                }
                let sort = filtering::key(e, d.sort_by, fav, played, crate::playtime::last_played(&k));
                Some(((sort, e.name().to_lowercase()), e))
            })
            .collect();
        rows.sort_by(|a, b| filtering::compare(&a.0, &b.0, d.sort_descending));
        let mut games: Vec<&Entry> = rows.into_iter().map(|r| r.1).collect();
        games.sort_by_key(|e| !crate::favs::pinned::is(&e.key())); // stable: pinned first, order kept
        games
    }

    fn save_view(&mut self) {
        if let Err(e) = self.settings.save() {
            eprintln!("morpheus: could not save settings: {e}");
        }
    }

    fn filters_sidebar(&mut self, ctx: &egui::Context) {
        if !self.filter_panel {
            return;
        }
        let before = self.settings.data.filters.clone();
        let mut f = before.clone();
        let (mut inst, mut miss) = (self.only_installed, self.only_missing);
        let mut hid = self.only_hidden;
        let mut close = false;
        let n_inst = self.entries.iter().filter(|e| e.is_installed()).count();
        let n_miss = self.entries.len() - n_inst;
        egui::SidePanel::right("filters")
            .resizable(false)
            .exact_width(300.0)
            .frame(egui::Frame::NONE.fill(pal().panel).inner_margin(egui::Margin::same(12)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let any = f.active() || inst || miss || hid;
                    if ui.add_enabled(any, egui::Button::new("Clear Filters")).clicked() {
                        f = Default::default();
                        inst = false;
                        miss = false;
                        hid = false;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| close = { let r = ui.add(egui::Button::new("").min_size(vec2(22.0, 22.0))); let c = r.rect.center(); let pen = Stroke::new(1.6, pal().text); ui.painter().line_segment([c + vec2(-4.0, -4.0), c + vec2(4.0, 4.0)], pen); ui.painter().line_segment([c + vec2(-4.0, 4.0), c + vec2(4.0, -4.0)], pen); r.on_hover_text("Close").clicked() });
                });
                ui.add_space(8.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let favs = self.entries.iter().filter(|e| crate::favs::is(&e.key())).count();
                    if toggle_row(ui, &mut inst, format!("Installed ({n_inst})")).changed() && inst {
                        miss = false;
                    }
                    if toggle_row(ui, &mut miss, format!("Not installed ({n_miss})")).changed() && miss {
                        inst = false;
                    }
                    toggle_row(ui, &mut f.favorite, format!("Favorite ({favs})"));
                    let n_hid = self.entries.iter().filter(|e| crate::favs::hidden::is(&e.key())).count();
                    toggle_row(ui, &mut hid, format!("Hidden ({n_hid})"));
                    toggle_row(ui, &mut f.match_all, "Match all filters");
                    ui.add_space(10.0);
                    for &by in filtering::FIELDS {
                        let mut counts = std::collections::BTreeMap::<String, usize>::new();
                        for e in &self.entries {
                            for v in filtering::values(e, by, crate::playtime::total(&e.key()).as_secs()) {
                                *counts.entry(v).or_default() += 1;
                            }
                        }
                        // A ticked value stays listed (so it can be unticked) when no game has it any more.
                        for (b, v) in &f.picked {
                            if *b == by {
                                counts.entry(v.clone()).or_default();
                            }
                        }
                        let title = by.title();
                        let open_id = ui.make_persistent_id(("filter_open", by.title()));
                        let open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
                        let chosen: Vec<&str> = f.picked.iter().filter(|(b, _)| *b == by).map(|(_, v)| v.as_str()).collect();
                        ui.label(RichText::new(title).color(pal().text_dim));
                        // The closed box: what is ticked (if anything) and an arrow, like Playnite's drop-down.
                        let head = egui::Frame::new().fill(Color32::from_rgb(0x1C, 0x1C, 0x1C)).corner_radius(2.0).inner_margin(egui::Margin::symmetric(8, 5)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.add(egui::Label::new(chosen.join(", ")).truncate());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                                    let (c, d) = (r.center(), if open { -1.0 } else { 1.0 });
                                    ui.painter().add(egui::Shape::convex_polygon(vec![c + vec2(-4.5, -2.5 * d), c + vec2(4.5, -2.5 * d), c + vec2(0.0, 3.0 * d)], pal().text, Stroke::NONE));
                                });
                            });
                        });
                        let head = ui.interact(head.response.rect, open_id.with("head"), Sense::click());
                        if head.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if head.clicked() {
                            ui.data_mut(|d| d.insert_temp(open_id, !open));
                        }
                        if open {
                            egui::Frame::new().fill(Color32::from_rgb(0x1C, 0x1C, 0x1C)).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                for (v, n) in counts {
                                    let mut on = f.has(by, &v);
                                    ui.horizontal(|ui| {
                                        ui.add(egui::Label::new(format!("{v} ({n})")).truncate());
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if switch(ui, &mut on).changed() {
                                                f.toggle(by, &v);
                                            }
                                        });
                                    });
                                }
                            });
                        }
                        ui.add_space(6.0);
                    }
                });
            });
        if close {
            self.filter_panel = false;
        }
        self.only_installed = inst;
        self.only_missing = miss;
        self.only_hidden = hid;
        let d = &mut self.settings.data;
        if f != before || (d.only_installed, d.only_missing, d.only_hidden) != (inst, miss, hid) {
            d.filters = f;
            (d.only_installed, d.only_missing, d.only_hidden) = (inst, miss, hid);
            if let Err(e) = self.settings.save_filters() {
                self.say(format!("Could not save filters: {e}"));
            }
        }
    }

    fn run_state(&self, e: &Entry) -> RunState {
        // Processes found in /proc are the source of truth (a frozen game shows state T).
        match self.procs.get(&e.key()) {
            Some(found) if !found.is_empty() => {
                if found.iter().all(|p| p.stopped) {
                    RunState::Suspended
                } else {
                    RunState::Running
                }
            }
            _ => RunState::Idle,
        }
    }

    fn run_state_of(&self, key: &str) -> bool {
        self.procs.get(key).is_some_and(|p| !p.is_empty())
    }

    fn refresh_running(&mut self) {
        self.procs = procs::scan();
        // A game that is frozen (every process stopped) must not keep LACT on its gaming profile.
        let any_suspended = self.procs.values().any(|v| !v.is_empty() && v.iter().all(|p| p.stopped));
        self.lact.follow(self.settings.data.lact_on_suspend && any_suspended, &self.settings.data.lact_suspend_profile);
        let live: std::collections::HashSet<String> = self.procs.iter().filter(|(_, v)| !v.is_empty()).map(|(k, _)| k.clone()).collect();
        achievements::set_running(live.clone());
        let frozen: std::collections::HashSet<String> = if self.settings.data.playtime_skip_suspended {
            self.procs.iter().filter(|(_, v)| !v.is_empty() && v.iter().all(|p| p.stopped)).map(|(k, _)| k.clone()).collect()
        } else {
            Default::default()
        };
        crate::playtime::tick(&live, &frozen, self.settings.data.playtime_min_minutes);
        if !self.overlay_open && self.settings.data.overlay.trainer_button {
            if let Some((key, name, RunState::Running)) = self.running_game() {
                let pids: Vec<u32> = self.procs.get(&key).map(|v| v.iter().map(|p| p.pid).collect()).unwrap_or_default();
                crate::trainercheats::auto_apply(&key, &name, &pids);
            }
        }
        // A started game gets the focus (otherwise it can stay behind Morpheus and run badly until Alt+Tab).
        let running_now: Vec<String> = self
            .procs
            .iter()
            .filter(|(_, v)| !v.is_empty() && !v.iter().all(|p| p.stopped))
            .map(|(k, _)| k.clone())
            .collect();
        crate::windows::watch_game_focus(&running_now, self.settings.data.focus_game);
        crate::perflog::watch(&running_now, self.settings.data.perf_log);
        let running = steamopts::steam_running();
        if self.steam_running && !running {
            self.steam_sync_at = Some(Instant::now()); // Steam just closed: apply what was waiting
        }
        self.steam_running = running;
        self.goverlay = launch::find_in_path("goverlay").is_some();
        self.last_poll = Instant::now();
        crate::cursor::set_game_running(!live.is_empty());
        self.close_trainers_of_quit_games(&live);
    }

    /// The game quit but its trainer keeps the Wine prefix (and so "running") alive: close the trainer too.
    /// Only for a trainer that runs while the game was seen running, and only after two polls in a row without the game.
    fn close_trainers_of_quit_games(&mut self, live: &std::collections::HashSet<String>) {
        self.trainer_watch.retain(|k, _| live.contains(k));
        for key in live {
            let trainer = crate::trainer::get(key).map(|t| t.label());
            let ce = std::path::Path::new(&launch::cheat_engine_exe(&self.settings.data.cheat_engine)).file_name().map(|n| n.to_string_lossy().into_owned());
            let names: Vec<String> = [trainer, ce].into_iter().flatten().filter(|n| !procs::trainer_pids(key, n).is_empty()).collect();
            if names.is_empty() {
                self.trainer_watch.remove(key);
                continue;
            }
            let Some(entry) = self.entries.iter().find(|e| &e.key() == key) else { continue };
            let needle = match entry {
                Entry::Steam(g) => g.install_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                Entry::Local(g) => {
                    let c = g.command.trim();
                    let p = std::path::Path::new(c);
                    if p.is_file() { p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() } else { String::new() }
                }
            };
            if needle.is_empty() {
                continue;
            }
            if procs::game_alive(key, &needle, &names) {
                self.trainer_watch.insert(key.clone(), 0);
            } else if let Some(n) = self.trainer_watch.get_mut(key) {
                *n += 1;
                if *n >= 2 {
                    self.trainer_watch.remove(key);
                    let (k, all) = (key.clone(), names.clone());
                    std::thread::spawn(move || {
                        for n in all {
                            procs::stop_trainer(&k, &n);
                        }
                    });
                    self.say(format!("{} closed: the game quit", names.join(", ")));
                }
            }
        }
    }

    /// A hotkey went off. True when the running games may have changed.
    fn on_hot(&mut self, msg: HotMsg) -> bool {
        match msg {
            HotMsg::Toast(text) => {
                self.say(text);
                true
            }
            HotMsg::Volume(text) => {
                self.say(text);
                false
            }
            HotMsg::ToggleWindow => {
                crate::advanced::overlay_log(&format!(
                    "hotkey: show / hide message (overlay_menu={} game_running={} overlay_was_open={})",
                    self.settings.data.overlay_menu,
                    self.running_game().is_some(),
                    self.overlay_open
                ));
                if self.settings.data.overlay_menu && self.running_game().is_some() {
                    self.overlay_open = !self.overlay_open; // the game keeps the screen; Morpheus's window stays put
                    self.ov_close_frames = 8;
                    crate::hotkey::GUIDE_OVERLAY_OPEN.store(self.overlay_open, Ordering::Relaxed);
                    if self.overlay_open {
                        crate::hotkey::note_overlay_opened();
                        self.ov_pad = crate::cursor::pad_recent(3000); // opened with the controller: start without a pointer
                    }
                } else {
                    crate::windows::USER_WANTS_MORPHEUS.store(true, std::sync::atomic::Ordering::Relaxed);
                    self.toggle_window = true;
                }
                false
            }
            HotMsg::GuideOpen => {
                // Guide with a game in front: the overlay opens over it. Without the overlay setting, or when
                // Morpheus doesn't track the game, nothing happens; Morpheus's window is never minimized by this button.
                let want = self.settings.data.overlay_menu && self.running_game().is_some();
                crate::advanced::overlay_log(&format!("guide: open message handled (wanted={want} was_open={})", self.overlay_open));
                if want && !self.overlay_open {
                    self.overlay_open = true;
                    crate::hotkey::note_overlay_opened();
                    self.ov_pad = crate::cursor::pad_recent(3000);
                }
                crate::hotkey::GUIDE_OVERLAY_OPEN.store(self.overlay_open, Ordering::Relaxed);
                crate::hotkey::GUIDE_PENDING.store(false, Ordering::Relaxed);
                self.ov_close_frames = 8; // keep frames coming so the window / overlay state settles at once
                false
            }
            HotMsg::GuideClose => {
                crate::advanced::overlay_log(&format!("guide: close message handled (was_open={})", self.overlay_open));
                if self.overlay_open {
                    self.overlay_open = false;
                    self.ov_ach = None;
                }
                crate::hotkey::GUIDE_OVERLAY_OPEN.store(self.overlay_open, Ordering::Relaxed);
                crate::hotkey::GUIDE_PENDING.store(false, Ordering::Relaxed);
                self.ov_close_frames = 8;
                false
            }
            HotMsg::FocusWindow => {
                crate::windows::USER_WANTS_MORPHEUS.store(true, std::sync::atomic::Ordering::Relaxed);
                self.focus_window = true;
                false
            }
        }
    }

    /// (key, name, state) of the first running game, if any.
    fn running_game(&self) -> Option<(String, String, RunState)> {
        self.entries.iter().find_map(|e| {
            let st = self.run_state(e);
            (st != RunState::Idle).then(|| {
                overlay::note_title(&e.key(), e.name());
                (e.key(), e.name().to_string(), st)
            })
        })
    }

    /// FPS limiter from the overlay: same steps as the details panel (settings, GOverlay's MangoHud.conf,
    /// Morpheus's per-game MangoHud file, which MangoHud reloads by itself in the running game).
    fn overlay_set_fps(&mut self, key: &str, name: &str, fps: Option<Option<f64>>, method: Option<FpsMethod>) {
        let prev = self.settings.toggles_for(key);
        let mut t = prev.clone();
        if let Some(f) = fps {
            t.fps = f;
        }
        if let Some(m) = method {
            t.fps_method = m;
        }
        self.settings.set_toggles(key, t.clone());
        if let Err(e) = self.settings.save() {
            self.say(format!("Could not save settings: {e}"));
            return;
        }
        let mut msg = format!("{name} · FPS {}", settings::fps_label(t.fps));
        if let Some(p) = crate::goverlay::live_mangohud_conf(&t) {
            if let Err(e) = crate::goverlay::write_profile_fps(&p, t.fps, t.fps_method, t.vsync, t.graph) {
                msg.push_str(&format!(" · GOverlay MangoHud.conf: {e}"));
            }
        }
        match settings::write_mangohud_for(key, &t) {
            Ok(_) if prev.fps.is_none() && t.fps.is_some() => msg.push_str(" · game started without the limiter, applies from next launch"),
            Ok(_) => msg.push_str(" · applied live (Morpheus limiter, early/late/hybrid switch included, nothing reloads)"),
            Err(e) => msg.push_str(&format!(" · write failed: {e}")),
        }
        self.say(msg);
        self.steam_sync_at = Some(Instant::now());
    }

    /// The achievement pop-up (Steamstation 5 style, see toast.rs): its own undecorated, transparent,
    /// always-on-top window that doesn't take the focus or the mouse, one toast at a time.
    fn achievement_toast_window(&mut self, ctx: &egui::Context) {
        let n = self.settings.data.notifications;
        if self.ach_toast.is_none() && n.achievements {
            if let Some(t) = crate::toast::pop() {
                self.ach_toast = Some((t, Instant::now()));
            }
        }
        let Some((t, since)) = self.ach_toast.clone() else {
            crate::toast::idle(ctx);
            return;
        };
        let total = Duration::from_millis(n.clamped().achievement_ms as u64);
        let elapsed = since.elapsed();
        if elapsed >= total {
            self.ach_toast = None;
            ctx.request_repaint();
            return;
        }
        crate::toast::mark_showing();
        let (focused, minimized) = ctx.input(|i| (i.viewport().focused.unwrap_or(true), i.viewport().minimized.unwrap_or(false)));
        if focused && !minimized {
            // Morpheus itself is in front: draw the card inside its window, in the chosen corner. No extra
            // window, so no flicker and no dependence on the window manager honouring a position.
            let screen = ctx.content_rect();
            let pos = crate::toast::position(n.toast_corner, screen.size(), t.size()) + screen.min.to_vec2();
            egui::Area::new(egui::Id::new("morpheus_ach_toast")).order(egui::Order::Tooltip).fixed_pos(pos).interactable(false).show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(t.size(), Sense::hover());
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                crate::toast::paint(&mut child, &t, elapsed, total);
            });
            ctx.request_repaint_after(Duration::from_millis(33));
            return;
        }
        // Something else (the game) is in front: a small always-on-top window over it.
        let monitor = ctx.input(|i| i.viewport().monitor_size).unwrap_or(vec2(1920.0, 1080.0));
        let pos = crate::toast::position(n.toast_corner, monitor, t.size());
        let builder = egui::ViewportBuilder::default()
            .with_title("Morpheus achievement")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_window_type(egui::X11WindowType::Notification)
            .with_taskbar(false)
            .with_resizable(false)
            .with_active(false)
            .with_mouse_passthrough(true)
            .with_inner_size(t.size())
            .with_position(pos);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("morpheus_achievement_toast"), builder, |ctx, _class| {
            if elapsed < Duration::from_millis(600) {
                // Some window managers place a new window first and only then take the position.
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
            }
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                crate::toast::paint(ui, &t, elapsed, total);
            });
        });
        ctx.request_repaint_after(Duration::from_millis(33));
    }

    /// True while any of Morpheus's own windows or questions is open.
    fn window_open(&self) -> bool {
        self.settings_open || self.wizard.is_some() || self.options_open || self.editor.is_some() || self.game_edit.is_some() || self.reshade_open.is_some() || self.fps_open.is_some() || self.tool_open.is_some() || self.trainer_open.is_some() || self.confirm_apply_all || self.install.is_open() || self.quick_open || self.manage_open()
    }

    /// Manage Achievements is up (a dialog of the main window).
    fn manage_open(&self) -> bool {
        self.ach_win.as_ref().is_some_and(|w| w.edit_only)
    }

    /// One line saying where the controller is, for pad.log.
    fn pad_state(&self, ctx: &egui::Context) -> String {
        let focus = match ctx.memory(|m| m.focused()) {
            Some(id) => match ctx.read_response(id) {
                Some(r) => format!("{id:?} at {:.0},{:.0} {:.0}x{:.0} {:?}", r.rect.left(), r.rect.top(), r.rect.width(), r.rect.height(), r.layer_id.order),
                None => format!("{id:?} (not drawn)"),
            },
            None => "none".into(),
        };
        format!(
            "focus={focus} popup={} window={} page={:?} selected={:?} pad_menu={:?}",
            egui::Popup::is_any_open(ctx),
            self.window_open(),
            self.page,
            self.selected,
            self.menu_open_for.as_ref().map(|m| (&m.key, m.opened))
        )
    }

    /// Logs what a press led to, on the frames after it, each time it changes.
    fn log_pad_result(&mut self, ctx: &egui::Context) {
        if !self.settings.data.pad_log || self.last_pad.elapsed() > Duration::from_millis(1500) {
            return;
        }
        let now = self.pad_state(ctx);
        if now != self.pad_logged {
            crate::advanced::pad_log(&format!("  now {now}"));
            self.pad_logged = now;
        }
    }

    /// Full screen when a controller appears, and back when the last one goes (or the option is turned off).
    fn tick_pad_fullscreen(&mut self, ctx: &egui::Context) {
        let want = self.settings.data.pad_fullscreen && self.pad.connected() > 0;
        if want != self.pad_fullscreen_on {
            self.pad_fullscreen_on = want;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(want));
            crate::advanced::pad_log(&format!("full screen {}", if want { "on" } else { "off" }));
        }
    }

    /// The game whose card the controller starts on: the selected one, else the first.
    fn pad_start_key(&self) -> Option<String> {
        let visible = self.visible();
        let selected = self.selected.as_deref().filter(|k| visible.iter().any(|e| e.key() == *k));
        selected.map(String::from).or_else(|| visible.first().map(|e| e.key()))
    }

    /// The layers the controller is held in right now (see `padnav`).
    fn pad_scope(&self, ctx: &egui::Context) -> Option<Vec<egui::LayerId>> {
        let popup = egui::Popup::is_any_open(ctx);
        if self.notices_open && !popup && !self.window_open() {
            return Some(vec![egui::LayerId::new(egui::Order::Foreground, egui::Id::new("notices-panel"))]);
        }
        padnav::scope(ctx, popup, self.window_open(), self.page != pages::Page::Library)
    }

    /// A window that opens while the controller is in use takes the focus at once.
    fn pad_enter_window(&mut self, ctx: &egui::Context) {
        // Notifications opened from the bell: the focus goes into the panel.
        let on_bell = ctx.memory(|m| m.focused()) == Some(egui::Id::new("bell-button"));
        if self.pad_active && self.notices_open && on_bell && !self.window_open() && !egui::Popup::is_any_open(ctx) {
            if let Some(first) = self.pad_scope(ctx).and_then(|l| padnav::first(&padnav::targets(ctx, &l), true)) {
                self.pad_focus_next = Some(first);
                ctx.request_repaint();
            }
            return;
        }
        if !self.pad_active || !self.window_open() || egui::Popup::is_any_open(ctx) || ctx.memory(|m| m.focused()).is_some() {
            return;
        }
        if let Some(first) = self.pad_scope(ctx).and_then(|l| padnav::first(&padnav::targets(ctx, &l), false)) {
            self.pad_focus_next = Some(first);
            ctx.request_repaint();
        }
    }

    /// One direction inside a menu, window or page. From outside it, goes to its first control.
    fn pad_move(&mut self, ctx: &egui::Context, d: Dir, layers: &[egui::LayerId], inject: &mut Vec<egui::Event>) {
        let list = padnav::targets(ctx, layers);
        let focused = ctx.memory(|m| m.focused());
        let current = list.iter().find(|t| Some(t.id) == focused);
        let target = match current {
            Some(t) if t.slider && matches!(d, Dir::Left | Dir::Right) => {
                let key = if d == Dir::Left { egui::Key::ArrowLeft } else { egui::Key::ArrowRight };
                self.guard.nav_key(key, false);
                inject.extend(key_press(key, false));
                return;
            }
            Some(t) => padnav::next(&list, t.rect, d),
            None => padnav::first(&list, !self.window_open() && !egui::Popup::is_any_open(ctx)),
        };
        if target.is_some() {
            self.pad_focus_next = target;
            ctx.request_repaint();
        }
    }

    /// LB / RB in a window: the next or previous control in reading order.
    fn pad_step(&mut self, ctx: &egui::Context, layers: &[egui::LayerId], delta: i32) {
        let list = padnav::targets(ctx, layers);
        if list.is_empty() {
            return;
        }
        let focused = ctx.memory(|m| m.focused());
        let i = match list.iter().position(|t| Some(t.id) == focused) {
            Some(i) => (i as i32 + delta).rem_euclid(list.len() as i32) as usize,
            None => 0,
        };
        self.pad_focus_next = Some(list[i].id);
        ctx.request_repaint();
    }

    /// First controller press after the mouse or keyboard: the focus ring comes back where it was;
    /// with nothing focused, it starts on the selected game (or the first field of an open window).
    fn pad_reveal(&mut self, ctx: &egui::Context, inject: &mut Vec<egui::Event>) {
        let focused = ctx.memory(|m| m.focused());
        if let Some(layers) = self.pad_scope(ctx) {
            let list = padnav::targets(ctx, &layers);
            if !list.iter().any(|t| Some(t.id) == focused) {
                self.pad_focus_next = padnav::first(&list, !self.window_open() && !egui::Popup::is_any_open(ctx));
                ctx.request_repaint();
            }
            return;
        }
        if focused.is_some() {
            return;
        }
        if self.window_open() {
            self.guard.nav_key(egui::Key::Tab, false);
            inject.extend(key_press(egui::Key::Tab, false));
        } else if let Some(key) = self.pad_start_key() {
            ctx.memory_mut(|m| m.request_focus(card_id(&key)));
        }
    }

    /// The top bar is walked by hand: Left / Right step through its buttons in order, Down goes back to
    /// the games, and Up from the first row of the list lands on it. True when the press was used.
    fn pad_top_nav(&mut self, ctx: &egui::Context, d: Dir) -> bool {
        let Some(cur) = ctx.memory(|m| m.focused()) else { return false };
        if let Some(pos) = self.top_ids.iter().position(|i| *i == cur) {
            let target = match d {
                Dir::Left => pos.checked_sub(1).map(|p| self.top_ids[p]),
                Dir::Right => self.top_ids.get(pos + 1).copied(),
                Dir::Down => self.pad_start_key().map(|k| card_id(&k)),
                Dir::Up => None,
            };
            if let Some(id) = target {
                ctx.memory_mut(|m| m.request_focus(id));
            }
            return true;
        }
        if d == Dir::Up && self.list_first.get() == Some(cur) {
            if let Some(id) = self.nav_top.get().or_else(|| self.top_ids.first().copied()) {
                ctx.memory_mut(|m| m.request_focus(id));
                return true;
            }
        }
        false
    }

    /// One controller press. Directions and A become the keys egui already navigates with; the rest
    /// is handled here or queued for `update`. The buttons follow Playnite's desktop mode:
    /// B opens the game's menu (and goes back out of the top bar, a group header or the details),
    /// LB / RB step along the top bar, LT / RT jump over its gap, Start opens the main menu.
    fn on_pad(&mut self, ctx: &egui::Context, ev: PadEvent, inject: &mut Vec<egui::Event>) {
        let hidden = !self.pad_active;
        self.pad_active = true;
        self.last_pad = Instant::now();
        let in_window = self.window_open();
        let nothing_focused = ctx.memory(|m| m.focused().is_none());
        let popup = egui::Popup::is_any_open(ctx);
        // The notifications panel keeps the controller until B closes it.
        if self.notices_open && !in_window && !popup {
            match ev {
                PadEvent::B => {
                    self.notices_open = false;
                    ctx.memory_mut(|m| m.request_focus(egui::Id::new("bell-button")));
                    ctx.request_repaint();
                    return;
                }
                PadEvent::Dir(d) if !hidden && !nothing_focused => {
                    if let Some(layers) = self.pad_scope(ctx) {
                        self.pad_move(ctx, d, &layers, inject);
                    }
                    return;
                }
                PadEvent::LB | PadEvent::RB => {
                    if let Some(layers) = self.pad_scope(ctx) {
                        self.pad_step(ctx, &layers, if ev == PadEvent::LB { -1 } else { 1 });
                    }
                    return;
                }
                PadEvent::LT | PadEvent::RT | PadEvent::X | PadEvent::Y => return,
                _ => {}
            }
        }
        match ev {
            PadEvent::Dir(d @ (Dir::Left | Dir::Right)) if !hidden && self.focused_group(ctx).is_some() => {
                // On a group header: Left folds it, Right unfolds it.
                if let Some(key) = self.focused_group(ctx) {
                    if d == Dir::Left {
                        self.collapsed.insert(key);
                    } else {
                        self.collapsed.remove(&key);
                    }
                }
            }
            PadEvent::Dir(d) if !hidden && !nothing_focused && !in_window && self.pad_top_nav(ctx, d) => {}
            PadEvent::Dir(d) => {
                if hidden || nothing_focused {
                    // The first press only shows where you are (it would otherwise move before you can see).
                    self.pad_reveal(ctx, inject);
                } else if let Some(layers) = self.pad_scope(ctx) {
                    self.pad_move(ctx, d, &layers, inject);
                } else {
                    let key = match d {
                        Dir::Up => egui::Key::ArrowUp,
                        Dir::Down => egui::Key::ArrowDown,
                        Dir::Left => egui::Key::ArrowLeft,
                        Dir::Right => egui::Key::ArrowRight,
                    };
                    self.guard.nav_key(key, false);
                    inject.extend(key_press(key, false));
                }
            }
            PadEvent::A => {
                if hidden || nothing_focused {
                    self.pad_reveal(ctx, inject);
                } else {
                    inject.extend(key_press(egui::Key::Enter, false));
                    if !popup {
                        self.menu_probe = 4; // a menu opened by this press gets the focus next frame
                    }
                }
            }
            PadEvent::B => self.pad_b(ctx, hidden, popup, inject),
            // An open menu or dropdown keeps the bumpers and triggers to itself.
            PadEvent::LB | PadEvent::RB | PadEvent::LT | PadEvent::RT if popup => {}
            // Settings: LB / RB go to the previous / next section, LT / RT to the top / the Close button.
            PadEvent::LB | PadEvent::RB if in_window && self.settings_on_top() => self.pad_section(ctx, if ev == PadEvent::LB { -1 } else { 1 }),
            PadEvent::LT | PadEvent::RT if in_window && self.settings_on_top() => self.pad_settings_jump(ctx, ev == PadEvent::RT),
            // Every other window: the bumpers step through its fields, like Tab.
            PadEvent::LB | PadEvent::RB if in_window => {
                if let Some(layers) = self.pad_scope(ctx) {
                    self.pad_step(ctx, &layers, if ev == PadEvent::LB { -1 } else { 1 });
                }
            }
            PadEvent::LT | PadEvent::RT if in_window => {}
            // The library: LB / RB step along the top bar, LT / RT jump between its two groups of icons.
            PadEvent::LB => self.pad_top_step(ctx, -1),
            PadEvent::RB => self.pad_top_step(ctx, 1),
            PadEvent::LT => self.pad_top_jump(ctx, -1),
            PadEvent::RT => self.pad_top_jump(ctx, 1),
            _ => self.pad_actions.push(ev),
        }
    }

    /// B. An open menu or dropdown closes first. In a text field it lets go of the field, in a window it
    /// closes the window on top. In the library it goes back out of the top bar, a group header or the
    /// details panel to the game list, and on a game it opens that game's menu (play, folder, FPS ...).
    fn pad_b(&mut self, ctx: &egui::Context, hidden: bool, popup: bool, inject: &mut Vec<egui::Event>) {
        if popup {
            egui::Popup::close_all(ctx);
            return;
        }
        // Only a real text field: `wants_keyboard_input` is true for any focused control, which made
        // the first B just drop the focus.
        if self.text_typing {
            inject.extend(key_press(egui::Key::Escape, false));
            return;
        }
        if self.window_open() {
            self.pad_actions.push(PadEvent::B);
            return;
        }
        if self.page != pages::Page::Library {
            self.page = pages::Page::Library;
            if let Some(key) = self.pad_start_key() {
                self.pad_focus_next = Some(card_id(&key));
            }
            ctx.request_repaint();
            return;
        }
        let focused = ctx.memory(|m| m.focused());
        if let Some(f) = focused {
            if self.top_ids.contains(&f) || self.focused_group(ctx).is_some() || self.focus_in_details(ctx) {
                if let Some(key) = self.pad_start_key() {
                    ctx.memory_mut(|m| m.request_focus(card_id(&key)));
                }
                return;
            }
        }
        // A game card with the focus opens its menu at once, also on the first press after the mouse or a window
        // switch (that press used to only show the ring, which felt like B doing nothing). With nothing focused
        // yet the menu is the selected game's.
        let key = match focused {
            Some(f) => self.visible().iter().map(|e| e.key()).find(|k| card_id(k) == f),
            None => self.pad_start_key(),
        };
        let Some(key) = key else {
            crate::advanced::overlay_log("pad B: no game under the focus, only showing the ring");
            if hidden {
                self.pad_reveal(ctx, inject);
            }
            return;
        };
        let card = card_id(&key);
        ctx.memory_mut(|m| m.request_focus(card));
        self.selected = Some(key.clone());
        self.menu_open_for = Some(PadMenu { key, opened: false });
        self.menu_return = Some(MenuReturn::new(card));
        self.menu_probe = 4;
        ctx.request_repaint();
    }

    /// LB / RB in the library: one icon further along the top bar. The first press enters the bar.
    fn pad_top_step(&mut self, ctx: &egui::Context, delta: i32) {
        let cur = ctx.memory(|m| m.focused()).and_then(|f| self.top_btns.iter().position(|i| *i == f));
        if let Some(i) = top_step_target(self.top_btns.len(), cur, delta) {
            ctx.memory_mut(|m| m.request_focus(self.top_btns[i]));
        }
    }

    /// LT / RT in the library: over the gap in the top bar. Left of it are the menu, the filters;
    /// right of it the tool icons.
    fn pad_top_jump(&mut self, ctx: &egui::Context, dir: i32) {
        let spans: Vec<(f32, f32)> = self.top_btns.iter().filter_map(|id| ctx.read_response(*id)).map(|r| (r.rect.left(), r.rect.right())).collect();
        if spans.len() != self.top_btns.len() {
            return;
        }
        let cur = ctx.memory(|m| m.focused()).and_then(|f| self.top_btns.iter().position(|i| *i == f));
        if let Some(i) = top_jump_target(&spans, cur, dir) {
            ctx.memory_mut(|m| m.request_focus(self.top_btns[i]));
        }
    }

    /// True when Settings is the window on top (no question or tool window above it).
    fn settings_on_top(&self) -> bool {
        self.settings_open && self.wizard.is_none() && self.editor.is_none() && self.reshade_open.is_none() && self.fps_open.is_none() && self.tool_open.is_none() && self.trainer_open.is_none() && !self.options_open && !self.confirm_apply_all
    }

    /// LB / RB in Settings: the previous / next section header of the page. A page with a single
    /// section steps through the tabs on the left instead.
    fn pad_section(&mut self, ctx: &egui::Context, delta: i32) {
        let rects: Vec<Rect> = self.settings_heads.iter().filter_map(|id| ctx.read_response(*id)).map(|r| r.rect).collect();
        if rects.len() == self.settings_heads.len() && rects.len() > 1 {
            let focus = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)).map(|r| r.rect);
            let tops: Vec<f32> = rects.iter().map(|r| r.top()).collect();
            // A focus on the tab list at the left is in no section.
            let at = focus.filter(|f| f.center().x >= rects[0].left()).map(|f| f.top());
            if let Some(i) = section_target(&tops, at, delta) {
                ctx.memory_mut(|m| m.request_focus(self.settings_heads[i]));
            }
            return;
        }
        let group = match self.settings_sel {
            SetSel::Group(g) => g,
            SetSel::Page(p) => settings_page_info(p).0,
        };
        let next = (group as i32 + delta).clamp(0, SETTINGS_TREE.len() as i32 - 1) as usize;
        if next != group {
            self.settings_sel = SetSel::Group(next);
            self.settings_section = None;
        }
    }

    /// LT / RT in Settings: back to the top of the page, or down to the Close button.
    fn pad_settings_jump(&mut self, ctx: &egui::Context, to_bottom: bool) {
        if to_bottom {
            if let Some(id) = self.settings_close.get() {
                ctx.memory_mut(|m| m.request_focus(id));
            }
        } else if let Some(&id) = self.settings_heads.first() {
            let group = match self.settings_sel {
                SetSel::Group(g) => g,
                SetSel::Page(p) => settings_page_info(p).0,
            };
            self.settings_focus = SETTINGS_TREE[group].pages.first().map(|p| p.0);
            ctx.memory_mut(|m| m.request_focus(id));
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        // The hotkeys in the settings are the active ones, with no restart.
        self.hotkey.apply(&self.settings.data.suspend_hotkey, &self.settings.data.window_hotkey);
        // Not while a Guide open / close message is still on its way: that would put the old state back.
        if !crate::hotkey::GUIDE_PENDING.load(Ordering::Relaxed) {
            crate::hotkey::GUIDE_OVERLAY_OPEN.store(self.overlay_open, Ordering::Relaxed);
        }
        crate::hotkey::GUIDE_OVERLAY.store(self.settings.data.overlay_menu, Ordering::Relaxed);
        crate::notify::apply(&self.settings.data.notifications);
        crate::hltb::apply(&self.settings.data.hltb);
        self.hotkey.apply_volume(&self.settings.data.volume_up_hotkey, &self.settings.data.volume_down_hotkey, &self.settings.data.volume_mute_hotkey);
        {
            let d = &self.settings.data;
            self.pad.set_hotkeys(&d.pad_hotkey_suspend, &d.pad_hotkey_window, &d.pad_hotkey_vol_up, &d.pad_hotkey_vol_down, &d.pad_hotkey_vol_mute);
        }
        // Results of hotkey presses (handled on a background thread).
        let mut pressed = false;
        while let Ok(msg) = self.hotkey.rx.try_recv() {
            pressed |= self.on_hot(msg);
        }
        // Every 3 s normally; while a game runs and Morpheus is not in front, every 6 s (it has nothing to show).
        let quiet = !crate::hotkey::MAIN_FOCUSED.load(Ordering::Relaxed) && self.procs.values().any(|v| !v.is_empty());
        let poll_every = Duration::from_secs(if quiet { 6 } else { 3 });
        if pressed || self.last_poll.elapsed() >= poll_every {
            self.refresh_running();
        }
        // SteamGridDB finished a game.
        while let Ok(out) = self.sgdb_rx.try_recv() {
            self.sgdb_cache.borrow_mut().remove(&out.key);
            if let Some(e) = out.error {
                self.sgdb_queued.borrow_mut().remove(&out.key);
                if !std::mem::replace(&mut self.sgdb_error_shown, true) {
                    self.say(format!("SteamGridDB: {e}"));
                }
            }
        }
        // The library read finished.
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(steam) => {
                    self.steam = steam;
                    self.entries = library::merge(&self.visible_steam(), &self.local.games);
        for e in &mut self.entries {
            let rec = crate::gameedit::get(&e.key());
            if let Entry::Steam(g) = e {
                if let Some(v) = rec.get("installed") {
                    g.installed = v == "1";
                }
            }
            if let Some(n) = rec.get("name").filter(|n| !n.is_empty()) {
                match e {
                    Entry::Steam(g) => g.name = n.to_string(),
                    Entry::Local(g) => g.name = n.to_string(),
                }
            }
        }
        self.entries.sort_by_cached_key(|e| crate::gameedit::get(&e.key()).get("sort").filter(|s| !s.is_empty()).unwrap_or(e.name()).to_lowercase());
                    // The achievement watcher must learn about the Steam games too (it only knew the
                    // local ones from startup), or it never looks at their files.
                    self.ach_sync();
                    self.seed_rt_tweaks();
                    self.loading = None;
                    self.loaded = true;
                    // The splash waits for this first sync, so it starts at once instead of after the usual pause.
                    self.steam_sync_at = Some(if self.ui_ready { Instant::now() } else { Instant::now().checked_sub(Duration::from_millis(1200)).unwrap_or_else(Instant::now) });
                    if std::mem::take(&mut self.rescan_msg) {
                        let n = self.steam.len();
                        self.say(format!("Found {n} installed Steam game{}", if n == 1 { "" } else { "s" }));
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.loading = None;
                    self.loaded = true;
                }
            }
        }
        // The per-game sync finished.
        if let Some(rx) = &self.sync_job {
            match rx.try_recv() {
                Ok(out) => {
                    self.sync_job = None;
                    if let Some(out) = out {
                        self.finish_sync(out, false);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.sync_job = None,
            }
        }
        // The RCJIT build: collect its log lines; the last message says how it went.
        if let Some(rx) = &self.rcjit_build {
            let mut finished = None;
            let mut gone = false;
            loop {
                let m = match rx.try_recv() {
                    Ok(m) => m,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        gone = true;
                        break;
                    }
                };
                match m {
                    rcjit::BuildMsg::Line(l) => {
                        self.rcjit_build_log.push(l);
                        let n = self.rcjit_build_log.len();
                        if n > 2000 {
                            self.rcjit_build_log.drain(..n - 2000);
                        }
                    }
                    rcjit::BuildMsg::Done(r) => finished = Some(r),
                }
            }
            if finished.is_some() || gone {
                self.rcjit_build = None;
                let m = match finished {
                    Some(Ok(d)) => format!("Built. rcjit files: {}", d.display()),
                    Some(Err(e)) => e,
                    None => "the build stopped unexpectedly".into(),
                };
                self.rcjit_build_log.push(String::new());
                self.rcjit_build_log.push(m.clone());
                self.say(m);
            }
        }
        // HelixSR Vulkan kernels build.
        if let Some(rx) = &self.hlxvk_build {
            let mut finished = None;
            let mut gone = false;
            loop {
                match rx.try_recv() {
                    Ok(hlxvk::Msg::Line(l)) => {
                        self.hlxvk_log.push(l);
                        let n = self.hlxvk_log.len();
                        if n > 2000 {
                            self.hlxvk_log.drain(..n - 2000);
                        }
                    }
                    Ok(hlxvk::Msg::Done(r)) => finished = Some(r),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        gone = true;
                        break;
                    }
                }
            }
            if finished.is_some() || gone {
                self.hlxvk_build = None;
                let m = match finished {
                    Some(Ok(d)) => format!("HelixSR setup finished in {}", d.display()),
                    Some(Err(e)) => e,
                    None => "the build stopped unexpectedly".into(),
                };
                self.hlxvk_log.push(String::new());
                self.hlxvk_log.push(m.clone());
                self.say(m);
            }
        }
        // The search for games with an upscaler library finished.
        if let Some(rx) = &self.support_job {
            match rx.try_recv() {
                Ok(found) => {
                    self.support_job = None;
                    self.finish_apply_global(Some(found));
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.support_job = None,
            }
        }
        // Instant Play program lookups that finished.
        let done: Vec<(String, Option<String>)> = self
            .instant_pending
            .iter()
            .filter_map(|(k, rx)| match rx.try_recv() {
                Ok(t) => Some((k.clone(), Some(t))),
                Err(mpsc::TryRecvError::Disconnected) => Some((k.clone(), None)),
                Err(mpsc::TryRecvError::Empty) => None,
            })
            .collect();
        for (k, t) in done {
            self.instant_pending.remove(&k);
            if let Some(t) = t {
                self.instant_info.insert(k, t);
            }
        }
        // Game information that came in.
        let mut meta_changed = false;
        while let Ok(out) = self.meta_rx.try_recv() {
            let background = self.bg_inflight.as_deref() == Some(out.id.as_str());
            if background {
                self.bg_inflight = None;
                if let Err(e) = &out.result {
                    // ask again after a pause; one the store keeps refusing must not hold up the rest
                    let refused = self.bg_refused.entry(out.id.clone()).or_default();
                    if e == metadata::BUSY {
                        *refused += 1;
                    }
                    if *refused < 3 {
                        self.bg_tried.remove(&out.id);
                    }
                    self.bg_next = Instant::now() + Duration::from_secs(if e == metadata::BUSY { 90 } else { 300 });
                    self.bg_why = if e == metadata::BUSY { "Steam's request limit reached" } else { "No connection, will try again" };
                }
            } else {
                self.meta_pending = self.meta_pending.saturating_sub(1);
            }
            if let Err(e) = &out.result {
                if !background && e != metadata::BUSY && e != "offline" && !self.meta_error_shown {
                    self.meta_error_shown = true;
                    self.say(format!("Game info: {e}"));
                }
            }
            if let Some(appid) = out.id.strip_prefix("steam:").and_then(|a| a.parse::<u32>().ok()) {
                if let Ok(r) = &out.result {
                    metadata::store_steam(appid, r.as_ref().map(|f| f.meta.clone()), metadata::now());
                }
                continue;
            }
            if let Some(g) = self.local.games.iter_mut().find(|g| g.id == out.id) {
                if metadata::apply(g, &out, metadata::now()) {
                    meta_changed = true;
                }
                // say why a page that asked for its missing facts is still bare
                if self.facts_asked.contains(&g.id) && g.meta.developer.is_empty() && g.meta.genres.is_empty() {
                    let why = crate::wiki::take_problem().unwrap_or(match &out.result {
                        Err(_) => "the lookup couldn't be completed",
                        Ok(None) => "no page was found under this name",
                        Ok(Some(_)) => "the source lists neither",
                    });
                    let text = format!("{}: no developer or genre ({why})", g.name);
                    self.say(text);
                }
            }
        }
        if meta_changed {
            let _ = self.local.save();
            self.rebuild();
        }
        // The scan of the game folders finished.
        if let Some(rx) = &self.scan_job {
            match rx.try_recv() {
                Ok(found) => {
                    self.scan_job = None;
                    let say_none = self.scan_say_none;
                    self.add_found(found, say_none);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.scan_job = None,
            }
        }
        // Once the library is in: scan the game folders and look up games that were never looked up.
        if self.loaded && !self.startup_done {
            self.startup_done = true;
            if self.settings.data.fetch_metadata {
                let ids: Vec<String> = self.local.games.iter().filter(|g| g.meta.checked == 0).map(|g| g.id.clone()).collect();
                self.queue_meta(&ids, false);
            }
            let launchers = localadd::scanned_launchers(&self.local.games, &localadd::load_history(&localadd::history_path()));
            if !launchers.is_empty() {
                for id in &launchers {
                    self.local.remove(id);
                }
                if let Err(e) = self.local.save() {
                    self.say(format!("Could not save: {e}"));
                }
                self.rebuild();
            }
            if self.settings.data.scan_on_start && !self.settings.data.game_folders.is_empty() {
                self.start_folder_scan(false);
            }
            if self.settings.data.recomp_import {
                self.import_recomp(false, false);
            }
            if self.settings.data.heroic_import {
                self.start_heroic_import(false);
            }
        }
        self.finish_heroic_import();
        if self.loaded && self.sync_job.is_none() && self.steam_sync_at.is_some_and(|at| at.elapsed() >= Duration::from_millis(1200)) {
            self.start_sync_bg();
        }
        if !self.loaded || !self.ui_ready || self.sync_job.is_some() || self.support_job.is_some() || self.loading.is_some() || self.scan_job.is_some() || self.rcjit_build.is_some() || self.hlxvk_build.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        } else {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    /// Puts the global launch options into Steam's per-game launch options, when Steam is closed.
    /// While Steam runs it only works out what is waiting. A line that doesn't parse changes nothing.
    fn prepare_goverlay(&self, entry: &Entry, t: &settings::GameToggles) -> crate::goverlay::Prepared {
        let (appid, dir) = match entry {
            Entry::Steam(g) => (Some(g.appid), Some(g.install_dir.clone())),
            Entry::Local(_) => (None, None),
        };
        let name = entry.name().to_string();
        let mh = settings::mangohud_conf(&entry.key(), &t);
        let gg = crate::goverlay::Game { name: &name, steam_appid: appid, install_dir: dir.as_deref() };
        crate::goverlay::prepare(&gg, t, mh.as_deref())
    }

    /// Upscaler switched off: delete the DLLs bgmod copied into the game folder.
    fn remove_upscaler_files(&self, entry: &Entry) -> String {
        let Some(dir) = entry_dir(entry) else { return "No game folder known for this game".into() };
        let (appid, name) = match entry {
            Entry::Steam(g) => (Some(g.appid), g.name.clone()),
            Entry::Local(_) => (None, entry.name().to_string()),
        };
        let gg = crate::goverlay::Game { name: &name, steam_appid: appid, install_dir: Some(&dir) };
        let gone = crate::goverlay::full_cleanup(&dir);
        crate::goverlay::set_deployed(&gg, false);
        if gone.is_empty() {
            "No upscaler files found in the game folder".to_string()
        } else {
            format!("Removed or restored {} upscaler file(s): {}", gone.len(), gone.join(", "))
        }
    }

    fn sync_steam(&mut self) {
        self.sync_steam_force(false);
    }

    /// The Proton the compatibility tool runs underneath: the chosen one, else the first found.
    fn compat_real(&self) -> Option<std::path::PathBuf> {
        let chosen = std::path::PathBuf::from(&self.settings.data.compat_proton);
        if !self.settings.data.compat_proton.is_empty() && crate::compat::is_proton(&chosen) {
            return Some(chosen);
        }
        crate::compat::installed_protons().into_iter().next()
    }

    /// Makes Steam run every game through the Morpheus tool (see compatmap.rs). Needs Steam closed.
    fn compat_force_all(&mut self, ctx: &egui::Context) {
        let files = crate::compatmap::config_files(&crate::steam::steam_roots());
        if files.is_empty() {
            self.say_popup("Steam's config/config.vdf was not found");
            return;
        }
        let c = ctx.clone();
        if crate::compatmap::run_in_background(files, crate::compat::TOOL_NAME, move || c.request_repaint()) {
            self.say_popup(if crate::steamopts::steam_running() { "Closing Steam, switching every game, then starting Steam again…" } else { "Switching every game…" });
        } else {
            self.say_popup("Already working on it");
        }
    }

    /// Installs or refreshes the Steam compatibility tool (when it is switched on).
    fn compat_install(&mut self) {
        if !self.settings.data.compat_tool {
            return;
        }
        let Some(real) = self.compat_real() else {
            self.say_compat("No Proton found to run underneath. Install one in Steam (or GE-Proton / proton-cachyos) first");
            return;
        };
        match crate::compat::install(&real) {
            Ok(_) => {
                let name = real.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.say_compat(format!("Morpheus compatibility tool ready (runs {name}). Restart Steam once, then pick “{}” under Settings → Compatibility → Run other titles with", crate::compat::TOOL_NAME));
            }
            Err(e) => self.say_compat(format!("Could not install the compatibility tool: {e}")),
        }
    }

    /// What the per-game sync works from, or `None` when the global options don't parse (a half-typed
    /// line changes nothing). Installs the compatibility tool first when it is on and missing.
    fn sync_job_input(&mut self) -> Option<SyncJob> {
        options::parse(&self.options.text).ok()?;
        if self.settings.data.compat_tool && !crate::compat::is_installed() {
            self.compat_install(); // first run, or the tool's script changed with a Morpheus update
        }
        Some(SyncJob { steam: self.steam.clone(), settings: self.settings.clone(), options_text: self.options.text.clone() })
    }

    /// The automatic sync (start, after a settings change): done on a background thread so the window
    /// stays responsive. If one is still running, the next poll tries again.
    fn start_sync_bg(&mut self) {
        if self.sync_job.is_some() {
            return;
        }
        self.steam_sync_at = None;
        let Some(job) = self.sync_job_input() else { return };
        let (tx, rx) = mpsc::channel();
        let c = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(compute_sync(job));
            c.request_repaint();
        });
        self.sync_job = Some(rx);
    }

    /// When `force` is true, overwrite Steam launch options even if the user set them.
    /// Always writes, even while Steam is running.
    /// Done right now (before a launch, or for a button press): waits for a running background sync first.
    fn sync_steam_force(&mut self, force: bool) {
        // the launch options depend on the performance log's switch (frame times come from the limiter layer)
        crate::advanced::PERF_ON.store(self.settings.data.perf_log, std::sync::atomic::Ordering::Relaxed);
        if self.settings.data.perf_log {
            let _ = crate::limiter::available();
        }
        self.steam_sync_at = None;
        if let Some(rx) = self.sync_job.take() {
            if let Ok(Some(out)) = rx.recv() {
                self.finish_sync(out, false);
            }
        }
        let Some(job) = self.sync_job_input() else { return };
        if let Some(out) = compute_sync(job) {
            self.finish_sync(out, force);
        }
    }

    /// Steam's side of the sync: writes the launch lines into `localconfig.vdf` and reports.
    fn finish_sync(&mut self, out: SyncOut, force: bool) {
        if let Some(w) = out.warnings.first() {
            self.say(w.clone());
        }
        let desired = out.desired;
        let files = steamopts::config_files(&steam::steam_roots());
        let running = steamopts::steam_running();
        self.steam_running = running;
        // Launch options are always written, also while Steam is open.
        let do_write = true;
        let before = self.applied.clone();
        let mut report = steamopts::sync(&files, &desired, &mut self.applied, do_write, force);
        if do_write {
            let done: Vec<u32> = report.changed.drain(..).collect();
            report.in_sync.extend(done.iter().copied());
            if self.applied != before {
                if let Err(e) = steamopts::save_applied(&steamopts::applied_path(), &self.applied) {
                    self.say(format!("Could not save: {e}"));
                }
            }
            if !done.is_empty() {
                let n = done.len();
                let how = if force {
                    " (forced overwrite)"
                } else if running {
                    " (Steam open — may re-apply on next launch)"
                } else {
                    ""
                };
                self.say(format!(
                    "Launch options applied to {n} Steam game{}{how}",
                    if n == 1 { "" } else { "s" }
                ));
            }
        }
        if let Some(e) = report.errors.first() {
            self.say(format!("Steam launch options: {e}"));
        }
        self.steam_report = report;
    }


    // ---- adding local games

    /// The games without a description that have not been asked about yet, as jobs.
    fn background_jobs(&self) -> impl Iterator<Item = metadata::Job> + '_ {
        let dir = metadata::covers_dir();
        self.entries.iter().filter_map(move |e| {
            let (id, appid, cover) = match e {
                Entry::Steam(g) => (format!("steam:{}", g.appid), g.appid, false),
                Entry::Local(g) => (g.id.clone(), 0, g.cover.trim().is_empty() || metadata::is_ours(&g.cover, &dir)),
            };
            let known = match e {
                Entry::Steam(g) => metadata::steam_meta(g.appid).is_some_and(|m| metadata::settled(&m, metadata::now())),
                Entry::Local(g) => metadata::settled(&g.meta, metadata::now()),
            };
            (!known && !self.bg_tried.contains(&id)).then(|| metadata::Job { id, name: e.name().to_string(), refresh: false, want_cover: cover, appid, quiet: true })
        })
    }

    fn background_left(&self) -> usize {
        self.background_jobs().count() + usize::from(self.bg_inflight.is_some())
    }

    /// The bar at the bottom: which game, and how many are left.
    fn show_background(&mut self, running: bool) {
        let left = self.background_left();
        if left == 0 {
            self.bg_bar = None;
            return;
        }
        let (bar, total) = self.bg_bar.get_or_insert_with(|| (crate::progress::begin("Downloading game info"), left));
        *total = (*total).max(left);
        let what = if running {
            "Paused while a game is running"
        } else if !self.bg_why.is_empty() {
            self.bg_why
        } else {
            self.bg_name.as_str()
        };
        let wait = self.bg_next.saturating_duration_since(Instant::now()).as_secs();
        let retry = if !running && !self.bg_why.is_empty() && wait > 0 { format!(", retrying in {wait} s") } else { String::new() };
        bar.stage(format!("{what}{retry}  —  {left} game{} left", if left == 1 { "" } else { "s" }));
        bar.frac(Some((*total - left) as f32 / *total as f32));
    }

    /// One game every two seconds (the store limits how fast it answers), never while a game runs.
    /// Looks for new versions of OptiScaler, ReShade and GE-Proton a little after the start and then every
    /// six hours, and adds one line per new version to the bell's list (no pop-ups).
    /// A line in the bell's list (top bar); it stays until dismissed.
    fn add_notice(&mut self, text: impl AsRef<str>) {
        if crate::notices::add(&mut self.notices, text.as_ref()) {
            crate::notices::save(&self.notices);
        }
    }

    /// A bell line for a newer component; its card opens Settings → Updates and offers "Update now".
    fn add_update_notice(&mut self, text: impl AsRef<str>, id: &str) {
        // one line per component: a newer version replaces the line about the older one
        self.notices.retain(|n| n.update.as_deref() != Some(id));
        crate::notices::add_for(&mut self.notices, text.as_ref(), Some(id));
        crate::notices::save(&self.notices);
    }

    /// Starts the download of a component from the bell, without opening Settings → Updates.
    fn update_now(&mut self, id: &str) {
        let Some(item) = self.updates.iter().find(|i| i.id() == id && i.outdated()).cloned() else {
            self.say("That update is no longer available; check again in Settings → Updates");
            return;
        };
        self.say(format!("Updating {}…", item.name));
        crate::updates::start_install(item);
    }

    /// Playnite's notification panel: over the left side, "Dismiss All" on top, one card per line with a cross.
    fn notices_panel(&mut self, ctx: &egui::Context) {
        if !self.notices_open {
            return;
        }
        let top = self.rect_top.get().bottom();
        let height = (ctx.content_rect().bottom() - top).max(100.0);
        let mut dismiss: Option<u64> = None;
        let mut all = false;
        let mut close = false;
        let mut open_updates = false;
        let mut update_now: Option<(u64, String)> = None;
        egui::Area::new(egui::Id::new("notices-panel")).order(egui::Order::Foreground).fixed_pos(egui::pos2(0.0, top)).show(ctx, |ui| {
            egui::Frame::NONE.fill(pal().bar).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                ui.set_width(240.0);
                ui.set_min_height(height - 20.0);
                ui.horizontal(|ui| {
                    let dismiss_all = ui.add(egui::Button::new(RichText::new("Dismiss All").size(14.0)).frame(false));
                    if dismiss_all.has_focus() {
                        focus_rim(ui.painter(), dismiss_all.rect, 3.0);
                    }
                    if dismiss_all.clicked() && !self.notices.is_empty() {
                        all = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = cross_button(ui).on_hover_text("Close").clicked();
                    });
                });
                ui.add_space(8.0);
                if self.notices.is_empty() {
                    ui.label(RichText::new("No notifications").weak());
                }
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    for n in &self.notices {
                        // "Update now" only while that update is still pending
                        let can_update = n.update.as_deref().is_some_and(|id| self.updates.iter().any(|i| i.id() == id && i.outdated()));
                        // clicks on the buttons inside the card must not count as a click on the card
                        let mut on_button = false;
                        let card = egui::Frame::NONE.fill(Color32::from_gray(52)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_top(|ui| {
                                // a plain wrapping label in its own column (a "sized" label is centred and
                                // justified, which spread the letters of the first line apart)
                                ui.allocate_ui_with_layout(vec2(196.0, 0.0), Layout::top_down(Align::Min), |ui| {
                                    ui.set_width(196.0);
                                    ui.add(egui::Label::new(RichText::new(&n.text).size(13.5).color(pal().text)).wrap().selectable(false));
                                });
                                let x = cross_button(ui).on_hover_text("Dismiss");
                                if x.clicked() {
                                    dismiss = Some(n.id);
                                }
                                on_button |= x.hovered() || x.clicked();
                            });
                            if can_update {
                                ui.add_space(4.0);
                                let b = ui.button("Update now").on_hover_text("Download and install it now");
                                if b.clicked() {
                                    update_now = Some((n.id, n.update.clone().unwrap_or_default()));
                                }
                                on_button |= b.hovered() || b.clicked();
                            }
                        });
                        if !on_button {
                            let r = card.response.interact(Sense::click());
                            if r.hovered() {
                                ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
                            }
                            if r.clicked() {
                                open_updates = true;
                            }
                        }
                    }
                });
            });
        });
        if close {
            self.notices_open = false;
        }
        if let Some((nid, cid)) = update_now {
            self.update_now(&cid);
            self.notices.retain(|n| n.id != nid);
            crate::notices::save(&self.notices);
        }
        if open_updates {
            self.notices_open = false;
            self.open_global_settings(SetPage::Updates);
        }
        if all {
            self.notices.clear();
        } else if let Some(id) = dismiss {
            self.notices.retain(|n| n.id != id);
        }
        if all || dismiss.is_some() {
            crate::notices::save(&self.notices);
        }
    }

    fn tick_updates(&mut self, ctx: &egui::Context) {
        if let Some(r) = crate::updates::take_result() {
            match r {
                // a finished install needs no message: its row on the Updates page shows it
                Ok(_) => {}
                Err(e) => {
                    self.add_notice(format!("Update failed: {e}"));
                    self.say(format!("Update failed: {e}"));
                }
            }
            if !self.updates_checking {
                self.updates_checking = true;
                crate::updates::start_check();
            }
        }
        if let Some(items) = crate::updates::take_checked() {
            self.updates_checking = false;
            self.updates_checked = true;
            let mut found_new = false;
            for i in items.iter().filter(|i| i.outdated() && i.kind != crate::updates::Kind::HelixSr) {
                if self.settings.data.updates_told.get(i.id()) != Some(&i.latest) {
                    found_new = true;
                    self.add_update_notice(format!("{}: update available ({} → {}).", i.name, i.installed, i.latest), i.id());
                    self.settings.data.updates_told.insert(i.id().to_string(), i.latest.clone());
                }
            }
            // lines saved by an older version don't know their component yet: match them by name
            let mut linked = false;
            for n in self.notices.iter_mut().filter(|n| n.update.is_none() && n.text.contains("update available")) {
                if let Some(i) = items.iter().find(|i| n.text.starts_with(&format!("{}:", i.name))) {
                    n.update = Some(i.id().to_string());
                    n.text = n.text.replace(" Settings → Updates.", "").trim().to_string();
                    linked = true;
                }
            }
            // one line per component, and only for updates that are still pending: drop the lines about
            // versions that were installed or replaced by a newer one, and keep the newest of the rest
            let before = self.notices.len();
            let mut seen = std::collections::HashSet::new();
            self.notices.retain(|n| match n.update.as_deref() {
                None => true,
                Some(id) => items.iter().any(|i| i.id() == id && i.outdated()) && seen.insert(id.to_string()),
            });
            for n in self.notices.iter_mut() {
                if let Some(i) = n.update.as_deref().and_then(|id| items.iter().find(|i| i.id() == id)) {
                    n.text = format!("{}: update available ({} → {}).", i.name, i.installed, i.latest);
                }
            }
            if linked || self.notices.len() != before {
                crate::notices::save(&self.notices);
            }
            self.updates = items;
            // No pop-up for a new version: the bell's list is the only place it is announced.
            if found_new {
                let _ = self.settings.save();
            }
        }
        let due = Instant::now() >= self.updates_next;
        if due && !self.updates_checking && self.settings.data.check_updates {
            self.updates_checking = true;
            crate::updates::start_check();
        }
        if due && self.settings.data.check_updates {
            crate::selfupdate::check(ctx, true);
        }
        if due {
            self.updates_next = Instant::now() + Duration::from_secs(6 * 60 * 60);
        }
        ctx.request_repaint_after(Duration::from_secs(5));
    }

    fn tick_background_meta(&mut self, ctx: &egui::Context) {
        if self.bg_bar.as_ref().is_some_and(|(b, _)| b.cancelled()) {
            self.settings.data.meta_background = false;
            let _ = self.settings.save();
        }
        if !self.settings.data.meta_background || !self.loaded {
            self.bg_bar = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_secs(2));
        let running = self.procs.values().any(|v| !v.is_empty());
        self.show_background(running);
        if running {
            // also leaves a pause after the game is closed
            self.bg_next = Instant::now() + Duration::from_secs(30);
            return;
        }
        if self.bg_inflight.is_some() || self.meta_pending > 0 || Instant::now() < self.bg_next {
            return;
        }
        self.bg_next = Instant::now() + Duration::from_secs(2);
        let next = self.background_jobs().min_by_key(|j| self.bg_refused.get(&j.id).copied().unwrap_or(0));
        if let Some(job) = next {
            self.bg_why = "";
            self.bg_name = job.name.clone();
            let id = job.id.clone();
            if self.meta_tx.send(job).is_ok() {
                self.bg_tried.insert(id.clone());
                self.bg_inflight = Some(id);
            }
        }
    }

    /// Asks for game information for these local games (in the background).
    fn queue_meta(&mut self, ids: &[String], refresh: bool) {
        if !refresh && !self.settings.data.fetch_metadata {
            return;
        }
        let dir = metadata::covers_dir();
        for id in ids {
            let Some(g) = self.local.games.iter().find(|g| &g.id == id) else { continue };
            let job = metadata::Job {
                id: g.id.clone(),
                name: g.name.clone(),
                refresh,
                want_cover: g.cover.trim().is_empty() || metadata::is_ours(&g.cover, &dir),
                appid: 0,
                quiet: false,
            };
            metadata::queued();
            if self.meta_tx.send(job).is_ok() {
                self.meta_pending += 1;
            }
        }
    }

    /// Adds games found on disk (dropped, picked or scanned) and starts looking them up.
    fn add_found(&mut self, found: Vec<exefind::Candidate>, say_none: bool) {
        if found.is_empty() {
            if say_none {
                self.say("No new games found");
            }
            return;
        }
        let taken: std::collections::HashSet<String> = self.local.games.iter().map(|g| g.id.clone()).collect();
        let games = localadd::to_games(&found, &taken);
        let exes: Vec<std::path::PathBuf> = found.iter().map(|c| c.exe.clone()).collect();
        let ids: Vec<String> = games.iter().map(|g| g.id.clone()).collect();
        let first = games[0].name.clone();
        for g in games {
            self.local.upsert(g);
        }
        if let Err(e) = self.local.save() {
            self.say(format!("Could not save: {e}"));
            return;
        }
        localadd::append_history(&localadd::history_path(), &exes);
        self.rebuild();
        self.selected = ids.last().map(|id| format!("local:{id}"));
        self.queue_meta(&ids, false);
        let more = ids.len() - 1;
        self.say(if more == 0 { format!("Added {first}") } else { format!("Added {first} and {more} more") });
    }

    /// Adds what was dropped on the window or picked in a dialog: a program, a game folder or a folder of games.
    fn add_paths(&mut self, paths: Vec<std::path::PathBuf>) {
        let (links, paths): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| crate::shortcut::is_shortcut(p));
        if !links.is_empty() {
            self.add_shortcuts(links);
            if paths.is_empty() {
                return;
            }
        }
        let known = localadd::Known::from_games(&self.local.games);
        let (new, already) = localadd::from_dropped(&paths, &known);
        if new.is_empty() {
            self.say(if already > 0 {
                "Already in your library"
            } else {
                "No game found there (Morpheus looks for .exe files, AppImages and start scripts)"
            });
            return;
        }
        self.add_found(new, false);
    }

    fn add_shortcuts(&mut self, links: Vec<std::path::PathBuf>) {
        let (mut added, mut already, mut failed) = (Vec::new(), 0, 0);
        for link in links {
            let Some(mut game) = crate::shortcut::resolve(&link) else {
                failed += 1;
                continue;
            };
            if self.local.games.iter().any(|g| g.command == game.command && g.args == game.args) {
                already += 1;
                continue;
            }
            game.id = crate::library::new_id();
            added.push((game.id.clone(), game.name.clone()));
            self.local.upsert(game);
        }
        let Some((last, name)) = added.last().cloned() else {
            self.say(if failed > 0 { "Could not follow that shortcut: drop the game's .exe instead" } else if already > 0 { "Already in your library" } else { "Nothing to add" });
            return;
        };
        if let Err(e) = self.local.save() {
            self.say(format!("Could not save: {e}"));
            return;
        }
        self.rebuild();
        self.selected = Some(format!("local:{last}"));
        let ids: Vec<String> = added.into_iter().map(|a| a.0).collect();
        self.queue_meta(&ids, false);
        self.say(if ids.len() == 1 { format!("Added {name}") } else { format!("Added {} games", ids.len()) });
    }

    /// Scans the folders from Settings → Library for new games, in the background.
    fn start_folder_scan(&mut self, say_none: bool) {
        if self.scan_job.is_some() {
            return;
        }
        let folders = self.settings.data.game_folders.clone();
        if folders.iter().all(|f| f.trim().is_empty()) {
            if say_none {
                self.say("Add a games folder first (Add game → Scan a games folder, or Settings → Library)");
            }
            return;
        }
        let known = localadd::Known::from_games(&self.local.games);
        let history = localadd::load_history(&localadd::history_path());
        let (tx, rx) = mpsc::channel();
        let c = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(localadd::scan_folders(&folders, &known, &history));
            c.request_repaint();
        });
        self.scan_job = Some(rx);
        self.scan_say_none = say_none;
    }

    /// The ROM folders, the old single-folder setting included.
    fn rom_folders(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for f in std::iter::once(&self.settings.data.emu_roms_path).chain(self.settings.data.emu_rom_folders.iter()) {
            let f = f.trim().to_string();
            if !f.is_empty() && !v.contains(&f) {
                v.push(f);
            }
        }
        v
    }

    /// Adds the ROMs in every ROM folder (see `emu.rs`).
    fn import_roms(&mut self) {
        let folders = self.rom_folders();
        if folders.is_empty() {
            self.say("Add a ROM folder first");
            return;
        }
        let (mut n, mut missing, mut errors) = (0usize, Vec::<&str>::new(), Vec::<String>::new());
        for path in &folders {
            match crate::emu::scan(&library::expand_tilde(path), &self.local.games) {
                Ok(found) => {
                    n += found.games.len();
                    for g in found.games {
                        self.local.upsert(g);
                    }
                    for m in found.missing {
                        if !missing.contains(&m) {
                            missing.push(m);
                        }
                    }
                }
                Err(e) => errors.push(format!("{path}: {e}")),
            }
        }
        if n > 0 {
            if let Err(e) = self.local.save() {
                self.say(format!("Could not save: {e}"));
                return;
            }
            self.rebuild();
        }
        let mut msg = format!("Imported {n} ROM{} from {} folder{}", if n == 1 { "" } else { "s" }, folders.len(), if folders.len() == 1 { "" } else { "s" });
        if !missing.is_empty() {
            msg.push_str(&format!(". No emulator installed for: {}", missing.join(", ")));
        }
        if !errors.is_empty() {
            msg.push_str(&format!(". {}", errors.join("; ")));
        }
        self.say(msg);
    }

    /// Epic and GOG games from Heroic (see `heroic.rs`), in the background. `force` (the button) also brings
    /// back removed ones and reports the result.
    fn start_heroic_import(&mut self, force: bool) {
        if self.heroic_job.is_some() {
            return;
        }
        let have: std::collections::HashSet<String> = self.local.games.iter().map(|g| g.id.clone()).collect();
        let (tx, rx) = mpsc::channel();
        let c = self.ctx.clone();
        std::thread::spawn(move || {
            let mut found = crate::heroic::scan();
            for g in found.games.iter_mut().filter(|g| !have.contains(&g.game.id)) {
                g.game.cover = crate::heroic::cover(&g.game.id, &g.art);
            }
            let _ = tx.send((found, force));
            c.request_repaint();
        });
        self.heroic_job = Some(rx);
    }

    fn finish_heroic_import(&mut self) {
        let Some(Ok((found, force))) = self.heroic_job.as_ref().map(|r| r.try_recv()) else { return };
        self.heroic_job = None;
        let mut seen = crate::heroic::load_seen();
        let old_platform: Vec<_> = self.local.games.iter().filter(|g| crate::heroic::store_name(&g.id).is_some() && crate::heroic::OLD_PLATFORMS.contains(&g.platform.as_str())).cloned().collect();
        let repaired = old_platform.len();
        for mut g in old_platform {
            g.platform = String::new();
            self.local.upsert(g);
        }
        let installed: std::collections::HashSet<String> = found.games.iter().map(|g| g.game.id.clone()).collect();
        let gone: Vec<String> = self.local.games.iter().filter(|g| found.read.iter().any(|p| g.id.starts_with(p)) && !installed.contains(&g.id)).map(|g| g.id.clone()).collect();
        for id in &gone {
            self.local.remove(id);
            seen.remove(id);
        }
        let (mut added, mut updated) = (0, 0);
        for g in found.games {
            let id = g.game.id.clone();
            // installed, uninstalled or moved in Heroic since the last import: only how it starts changes
            let link = crate::heroic::LINK;
            if let Some(mut old) = self.local.games.iter().find(|x| x.id == id && (x.command.starts_with(link) != g.game.command.starts_with(link) || (!x.command.starts_with(link) && x.command != g.game.command && !std::path::Path::new(&x.command).exists()))).cloned() {
                (old.command, old.args, old.workdir) = (g.game.command.clone(), g.game.args.clone(), g.game.workdir.clone());
                self.local.upsert(old);
                updated += 1;
            }
            let known = self.local.games.iter().any(|x| x.id == id || x.command == g.game.command);
            if !known && (force || !seen.contains(&id)) {
                self.local.upsert(g.game);
                added += 1;
            }
            seen.insert(id);
        }
        crate::heroic::save_seen(&seen);
        if added + updated + repaired + gone.len() > 0 {
            if let Err(e) = self.local.save() {
                self.say(format!("Could not save: {e}"));
                return;
            }
            self.rebuild();
        }
        if force {
            self.say(if found.read.is_empty() { "No Heroic games found".to_string() } else { format!("Heroic: {added} added, {} removed", gone.len()) });
        }
    }

    /// Adds the games installed in RecompLauncher (see `recomp.rs`). `force` also brings back games that were
    /// imported before and removed again; `say` reports the result (the automatic runs stay quiet).
    fn import_recomp(&mut self, force: bool, say: bool) {
        let skip = if force { std::collections::HashSet::new() } else { recomp::load_seen() };
        let found = match recomp::scan(&self.settings.data.recomp_library_path, &self.local.games, &skip) {
            Ok(f) => f,
            Err(e) => {
                if say {
                    self.say(e);
                }
                return;
            }
        };
        let stale = if self.settings.data.recomp_prune { recomp::stale(&self.local.games, &found) } else { Vec::new() };
        for id in &stale {
            self.local.remove(id);
        }
        // Games imported before platforms were read get theirs now.
        let mut filled = 0;
        for (id, platform) in &found.platforms {
            if let Some(g) = self.local.games.iter().find(|g| &g.id == id) {
                let g = crate::library::LocalGame { platform: platform.clone(), ..g.clone() };
                self.local.upsert(g);
                filled += 1;
            }
        }
        if filled > 0 {
            if let Err(e) = self.local.save() {
                self.say(format!("Could not save: {e}"));
            }
            self.rebuild();
        }
        if found.games.is_empty() && stale.is_empty() {
            recomp::append_seen(&found.all_ids);
            if say {
                self.say(if found.all_ids.is_empty() { "RecompLauncher has no installed games" } else { "No new RecompLauncher games" });
            }
            return;
        }
        let ids: Vec<String> = found.games.iter().map(|g| g.id.clone()).collect();
        let n = found.games.len();
        for g in found.games {
            self.local.upsert(g);
        }
        if let Err(e) = self.local.save() {
            self.say(format!("Could not save: {e}"));
            return;
        }
        recomp::append_seen(&found.all_ids);
        self.rebuild();
        self.queue_meta(&ids, false);
        let mut msg = Vec::new();
        if n > 0 {
            msg.push(format!("imported {n} RecompLauncher game{}", if n == 1 { "" } else { "s" }));
        }
        if !stale.is_empty() {
            msg.push(format!("removed {} uninstalled", stale.len()));
        }
        let m = msg.join(", ");
        let m = m[..1].to_uppercase() + &m[1..];
        self.say(m);
    }

    fn add_game_folder(&mut self, folder: &str) {
        let folder = folder.trim().to_string();
        if folder.is_empty() {
            return;
        }
        if !self.settings.data.game_folders.contains(&folder) {
            self.settings.data.game_folders.push(folder);
            let _ = self.settings.save();
        }
        self.start_folder_scan(true);
    }

    fn apply(&mut self, action: Action) {
        match action {
            Action::RefreshMeta(key) => {
                if let Some(id) = key.strip_prefix("local:") {
                    self.queue_meta(&[id.to_string()], true);
                    self.say("Looking the game up…");
                }
            }
            Action::Select(key) => {
                self.selected = Some(key);
            }
            Action::OpenFps(k) => self.fps_open = Some(k),
            Action::OpenTool(k, tool) => self.tool_open = Some((k, tool)),
            Action::OpenFolder(dir) => open_in_dolphin(&dir),
            Action::Trainer(key, op) => self.trainer_op(&key, op),
            Action::SetFps(k, fps) => {
                if let Some(e) = self.entries.iter().find(|e| e.key() == k).cloned() {
                    let prev = self.settings.toggles_for(&k);
                    let mut t = prev.clone();
                    t.fps = fps;
                    self.fps_commit(&e, &k, &prev, t);
                }
            }
            Action::Launch(key) => {
                self.bg_next = Instant::now() + Duration::from_secs(90);
                if let Some(Entry::Steam(g)) = self.entries.iter().find(|e| e.key() == key) {
                    if !g.installed {
                        let msg = match launch::install(g.appid) {
                            Ok(()) => format!("Opening Steam to install {}", g.name),
                            Err(e) => format!("Couldn't open Steam: {e}"),
                        };
                        self.say(msg);
                        return;
                    }
                }
                if let Some(Entry::Local(g)) = self.entries.iter().find(|e| e.key() == key) {
                    if g.command.starts_with(crate::heroic::LINK) {
                        let msg = match crate::heroic::open_link(&g.command) {
                            Ok(()) => format!("Opening Heroic to install {}", g.name),
                            Err(e) => format!("Couldn't open Heroic: {e}"),
                        };
                        self.say(msg);
                        return;
                    }
                }
                if let Some(entry) = self.entries.iter().find(|e| e.key() == key).cloned() {
                    let mut lt = crate::launchlog::Timer::new(&format!("Play {} ({key})", entry.name()));
                    if let Some(d) = entry_dir(&entry) {
                        crate::launchlog::storage("game folder", &d);
                    }
                    let mut rc_warn: Vec<String> = Vec::new();
                    let toggles = crate::rcjit::effective(&key, entry_dir(&entry).as_deref(), &self.settings.toggles_for(&key), &mut rc_warn);
                    lt.step("per-game toggles resolved (AVX2/RCJIT install, Vulkan ReShade check)");
                    let prep = self.prepare_goverlay(&entry, &toggles);
                    lt.step("GOverlay / upscaler files prepared (bgmod, OptiScaler ini, HLX, DittoSR)");
                    // Morpheus's own ReShade DLL only when neither GOverlay nor vkBasalt is handling it.
                    let vulkan = toggles.reshade && toggles.rs_plan.vulkan;
                    let via_goverlay = toggles.reshade && !vulkan && prep.launcher.is_some() && crate::goverlay::reshade_via_goverlay();
                    let own_dll = !vulkan && !via_goverlay;
                    let mut rs = self.reshade.get(&key);
                    // The game's ReShade switch is the only truth: the stored "installed" flag follows it both ways.
                    if rs.enabled != toggles.reshade && (own_dll || !toggles.reshade) {
                        rs.enabled = toggles.reshade;
                        let _ = self.reshade.set(&key, rs.clone());
                    }
                    if toggles.reshade && own_dll {
                        // Follow the game's API (dxgi / d3d9 / ...) unless a hook was picked by hand, and make sure every
                        // shader in the library is in the merged folder the game reads.
                        rs.hook = toggles.rs_plan.hook;
                        if self.reshade_lib.refresh_shaders_if_stale() {
                            lt.step("shader library rebuilt (files had changed)");
                        }
                        let loader = reshade::Loader {
                            on: toggles.reshade && toggles.rs_plan.loader,
                            seed: crate::goverlay::optiscaler_ini_seed(&toggles),
                            replace_opti: reshade::opti_moved(&toggles, rs.hook),
                        };
                        match reshade::resolve_target(&entry, &rs).and_then(|tg| {
                            reshade::install(&self.reshade_lib, &tg, &rs, false, &loader)
                        }) {
                            Ok(notes) => {
                                if !notes.is_empty() {
                                    self.say(format!("ReShade: {}", notes.join(" · ")));
                                }
                            }
                            Err(e) => self.say(format!("ReShade: {e}")),
                        }
                    } else if !toggles.reshade || vulkan {
                        // Off, or loaded as a Vulkan layer: a ReShade DLL left in the game folder would still load.
                        if let Ok(tg) = reshade::resolve_target(&entry, &rs) {
                            let notes = reshade::switch_off(&self.reshade_lib, &tg.dir);
                            if !notes.is_empty() {
                                crate::launchlog::log(&format!("  ReShade off: {}", notes.join(" · ")));
                            }
                        }
                    }
                    lt.step(&format!("ReShade handled (enabled={}, vulkan={vulkan}, via_goverlay={via_goverlay})", rs.enabled));

                    // Instant Play needs Steam running (the game talks to it); without, start the usual way.
                    let first_run = match &entry {
                        Entry::Steam(g) => self.settings.instant_for(&key) && !self.settings.instant_for_run(&key, g.last_played),
                        Entry::Local(_) => false,
                    };
                    if first_run {
                        crate::launchlog::log("  Instant Play: this game has never been run, so it starts through Steam this time");
                        self.say("First run: starting through Steam. Instant Play from the next run");
                    }
                    let use_instant = matches!(&entry, Entry::Steam(_))
                        && self.settings.instant_for(&key)
                        && !first_run
                        && if steamopts::steam_running() {
                            true
                        } else {
                            self.say("Instant Play needs Steam running — starting through Steam instead");
                            false
                        };
                    lt.step(&format!("Instant Play decision: use_instant={use_instant} (steam running check included)"));
                    let extras = match &entry {
                        Entry::Steam(_) if use_instant => {
                            settings::apply_toggles(&self.options.resolved(), &toggles, prep.launcher.as_deref(), toggles.fps.map(|_| settings::mangohud_file(&key)).as_deref())
                        }
                        Entry::Steam(g) => {
                            // Only when a change is still waiting (or being worked out): the library-wide
                            // pass walks every game folder and would freeze the window on each Play.
                            if self.steam_sync_at.is_some() || self.sync_job.is_some() {
                                self.sync_steam();
                            }
                            let _ = g;
                            Resolved::default()
                        }
                        Entry::Local(_) => {
                            settings::apply_toggles(&self.options.resolved(), &toggles, prep.launcher.as_deref(), toggles.fps.map(|_| settings::mangohud_file(&key)).as_deref())
                        }
                    };
                    if let Some(w) = rc_warn.first().or(prep.warnings.first()) {
                        self.say(w.clone());
                    }
                    lt.step("launch options / per-game toggles turned into the launch line");
                    let proton = self.proton_for(&key);
                    lt.step(&format!("Proton for this game: {}", if proton.is_empty() { "(automatic)" } else { proton.as_str() }));
                    let result = match &entry {
                        Entry::Steam(g) if use_instant => {
                            let exe = self.settings.data.instant_exe.get(&key).map(String::as_str);
                            match launch::launch_instant(g, exe, &proton, &extras, &mut lt) {
                                Ok(msg) => Ok(msg),
                                // Whatever is wrong (no program found, no Proton), Steam can still start it.
                                Err(why) => {
                                    crate::launchlog::log(&format!("  Instant Play failed, falling back to Steam: {why}"));
                                    launch::launch(&entry, &Resolved::default(), &proton).map(|m| format!("{m} (Instant Play: {why})"))
                                }
                            }
                        }
                        _ => launch::launch(&entry, &extras, &proton),
                    };
                    lt.step(&format!("launch call returned: {}", match &result { Ok(m) => m.as_str(), Err(e) => e.as_str() }));
                    match result {
                        Ok(msg) => self.start_trainer_with_game(&entry, msg),
                        Err(err) => self.say(format!("Launch failed: {err}")),
                    }
                }
            }
            Action::OpenGoverlay => match launch::open_program("goverlay") {
                Ok(()) => self.say("Opening GOverlay"),
                Err(e) => self.say(e),
            },
            Action::OpenSettings => self.settings_open = true,
            Action::OpenAchievements(key) => {
                self.ach_win = Some(achwin::AchWin::new(key));
            }
            Action::OpenAchievementsEdit(key, which) => {
                self.ach_win = Some(achwin::AchWin::editing(key, which));
                self.ach_rescan.set(true);
            }
            Action::OpenAchievementsAt(key, id) => {
                self.ach_win = Some(if id.is_empty() { achwin::AchWin::new(key) } else { achwin::AchWin::focused(key, id) });
            }
            Action::ApplyGlobalToAll => self.confirm_apply_all = true,
            Action::Edit(key) => { let ctx = self.ctx.clone(); self.open_game_edit(&ctx, &key) },
            Action::EditCommand(key) => {
                if let Some(Entry::Local(g)) = self.entries.iter().find(|e| e.key() == key) {
                    self.editor = Some(Editor {
                        id: Some(g.id.clone()),
                        name: g.name.clone(),
                        command: g.command.clone(),
                        args: g.args.clone(),
                        workdir: g.workdir.clone(),
                        cover: g.cover.clone(),
                        platform: g.platform.clone(),
                        error: None,
                    });
                }
            }
            Action::Uninstall(key) => match self.entries.iter().find(|e| e.key() == key).cloned() {
                Some(_) if self.run_state_of(&key) => self.say("Quit the game first"),
                Some(Entry::Steam(g)) => match crate::install::steam("uninstall", g.appid) {
                    Ok(()) => self.say(format!("Steam asks to confirm removing {}. Rescan when it is done", g.name)),
                    Err(e) => self.say(e),
                },
                Some(Entry::Local(g)) => {
                    let home = dirs::home_dir().unwrap_or_default();
                    match crate::install::local_target(&g, &self.local.games, &self.settings.data.recomp_library_path, &home) {
                        Ok(path) => self.install.confirm = Some((g.id, g.name, path)),
                        Err(e) => self.say(format!("Not uninstalled: {e}")),
                    }
                }
                None => {}
            },
            Action::Remove(key) => {
                let mut result = Ok(());
                if let Some(id) = key.strip_prefix("local:") {
                    self.local.remove(id);
                    result = self.local.save();
                }
                // Steam and scanned games would come back on the next scan, so remember them.
                if !key.starts_with("local:") || crate::vulkan::is_emulator_key(&key) || key.starts_with(&format!("local:{}", crate::recomp::ID_PREFIX)) {
                    crate::favs::removed::set(&key, true);
                }
                crate::favs::pinned::set(&key, false);
                match result {
                    Ok(()) => self.say("Game removed from Morpheus (files untouched)"),
                    Err(e) => self.say(format!("Could not save: {e}")),
                }
                self.rebuild();
            }
            Action::Stop(key, name) => {
                match procs::terminate(&key) {
                    Ok(_) => self.say(format!("{name}: asked to quit")),
                    Err(e) => self.say(e),
                }
                self.refresh_running();
            }
            Action::SetInstant(key, on) => {
                self.settings.set_instant(&key, on);
                let _ = self.settings.save();
                self.instant_info.remove(&key);
            }
            Action::ChooseProgram(key) => {
                if let Some(p) = pick_path(false, "Pick the game's program") {
                    self.settings.data.instant_exe.insert(key.clone(), p.trim().to_string());
                    let _ = self.settings.save();
                    self.instant_info.remove(&key);
                }
            }
            Action::AutoProgram(key) => {
                self.settings.data.instant_exe.remove(&key);
                let _ = self.settings.save();
                self.instant_info.remove(&key);
            }
            Action::RefreshArt(key) => {
                sgdb::clear(&key);
                self.sgdb_cache.borrow_mut().remove(&key);
                self.sgdb_queued.borrow_mut().remove(&key);
            }
            Action::EditLaunch(key) => self.edit_launch(key),
            Action::Suspend(key, name, want) => {
                if want && self.overlay_open {
                    // The overlay's KWin guard un-minimizes the game, so the overlay has to be gone first.
                    // Focus is left alone, or closing it would bring the game back up.
                    crate::windows::KEEP_FOCUS.store(true, std::sync::atomic::Ordering::Relaxed);
                    self.overlay_open = false;
                    self.ctx.request_repaint();
                    let windows = self.settings.data.minimize_on_suspend;
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(500));
                        let msg = match procs::suspend_game(&key, true, windows) {
                            Ok(r) => format!("{name}: suspended{}", r.window_note(true)),
                            Err(e) => format!("{name}: suspend failed: {e}"),
                        };
                        crate::advanced::overlay_log(&msg);
                    });
                    return;
                }
                match procs::suspend_game(&key, want, self.settings.data.minimize_on_suspend) {
                    Ok(r) => {
                        self.say(format!(
                            "{name}: {} ({} process{}){}",
                            if want { "suspended" } else { "resumed" },
                            r.count,
                            if r.count == 1 { "" } else { "es" },
                            r.window_note(want),
                        ));
                    }
                    Err(e) => self.say(format!("Suspend failed: {e}")),
                }
                self.refresh_running(); // show the new state right away
            }
            Action::AddNew => self.editor = Some(Editor::default()),
            Action::Rescan => {
                self.start_folder_scan(false);
                self.start_scan();
                self.rescan_msg = true;
                self.local = LocalStore::load();
                if crate::emulators::migrate(&mut self.local.games) {
                    let _ = self.local.save();
                }
                self.options = OptionsStore::load();
                self.settings = Settings::load();
                crate::advanced::apply_log_switches(&self.settings.data.logs_off);
                self.applied = steamopts::load_applied(&steamopts::applied_path());
                self.rebuild();
                if self.settings.data.recomp_import {
                    self.import_recomp(false, false);
                }
            }
        }
    }

    // ---- panels

    /// HelixSR: install / update, then its options. `full` (Settings) adds the folder picker.
    pub(super) fn helixsr_options(&mut self, ui: &mut egui::Ui, dirty: &mut bool, full: bool) {
        // Needs GOverlay's files for bgmod; its window never has to be opened.
        let installed = crate::launch::find_in_path("goverlay").is_some()
            || dirs::home_dir().is_some_and(|h| h.join(".var/app/io.github.benjamimgois.goverlay").is_dir());
        let gov = crate::goverlay::base_dir().or_else(|| {
            let flatpak = dirs::home_dir()?.join(".var/app/io.github.benjamimgois.goverlay/data");
            if crate::launch::find_in_path("goverlay").is_none() && flatpak.is_dir() {
                return Some(flatpak.join("goverlay"));
            }
            dirs::data_dir().map(|d| d.join("goverlay"))
        });
        let gov = gov.filter(|b| installed || crate::goverlay::launcher(b).is_some());
        let dir = gov.as_ref().map(|g| g.join("optiscaler-helixsr"));
        let ready = dir.as_ref().is_some_and(|d| hlxvk::is_built(d));
        let version = dir.as_ref().map(|d| hlxvk::installed_version(d)).unwrap_or_default();
        let newer = ready && self.updates.iter().any(|i| i.kind == crate::updates::Kind::HelixSr && i.outdated());
        let building = self.hlxvk_build.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("HelixSR").strong());
            let mut run = false;
            if building {
                ui.spinner();
                ui.label("Installing…");
            } else if gov.is_none() {
                if ui.add_enabled(!crate::deps::busy(), egui::Button::new("Install GOverlay first")).clicked() {
                    crate::deps::install(vec![&crate::deps::GOVERLAY], ui.ctx().clone());
                }
            } else if ready {
                ui.colored_label(Color32::from_rgb(120, 200, 140), format!("✔ Installed {version}"));
                if newer {
                    run = ui.button("Update").clicked();
                } else {
                    run = ui.small_button("Rebuild").clicked();
                }
            } else {
                run = ui.button("Install").clicked();
            }
            if run {
                if let Some(g) = gov.clone() {
                    self.hlxvk_log.clear();
                    self.hlxvk_build = Some(hlxvk::install(g));
                }
            }
        });
        if ready {
            *dirty |= toggle_row(ui, &mut self.settings.data.hlx_preset_k, "Preset K (for OptiScaler's Helix DLSS)").changed();
                    // The switch: no rebuild or download, the Vulkan entry is taken out of / put back into the pack.
                    let dirs = hlxvk::source_dirs(&self.settings.data.hlx_dir);
                    let (vk_on, vk_off) = crate::memo::get(&format!("hlx-state:{dirs:?}"), std::time::Duration::from_secs(3), || hlxvk::state(&dirs));
                    let mut use_vk = vk_on;
                    ui.add_enabled_ui((vk_on || vk_off) && self.hlxvk_build.is_none(), |ui| {
                        if toggle_row(ui, &mut use_vk, "Vulkan kernels").changed() {
                            let mut all = dirs.clone();
                            all.extend(self.entries.iter().filter_map(entry_dir));
                            let (n, errors) = hlxvk::set(&all, use_vk);
                            crate::memo::clear();
                            self.say(if errors.is_empty() {
                                format!("Vulkan kernels {}: {n} HelixSR copies changed", if use_vk { "on" } else { "off" })
                            } else {
                                format!("Vulkan kernels: {}", errors.join("; "))
                            });
                        }
                    });
            let script = crate::memo::get(&format!("hlx-find:{}", self.settings.data.hlx_dir), std::time::Duration::from_secs(3), || hlxvk::find(&self.settings.data.hlx_dir));
            if !vk_on && !vk_off && ui.add_enabled(!building && script.is_some(), egui::Button::new("Build Vulkan kernels")).on_hover_text("Takes a long time").clicked() {
                if let Some(s) = script {
                    self.hlxvk_log.clear();
                    self.hlxvk_build = Some(hlxvk::start(s, true));
                }
            }
        }
        if full {
            ui.horizontal_wrapped(|ui| {
                ui.label("HelixSR folder:");
                *dirty |= ui.add(egui::TextEdit::singleline(&mut self.settings.data.hlx_dir).hint_text("auto").desired_width(260.0)).changed();
                if ui.button("Pick…").clicked() {
                    if let Some(p) = pick_path(true, "Pick the HelixSR folder") {
                        self.settings.data.hlx_dir = p.trim().to_string();
                        *dirty = true;
                    }
                }
            });
        }
                    if !self.hlxvk_log.is_empty() {
                        egui::ScrollArea::vertical().id_salt("hlxvk_log").max_height(220.0).stick_to_bottom(true).show(ui, |ui| {
                            for l in &self.hlxvk_log {
                                ui.label(RichText::new(l).monospace().small());
                            }
                        });
                    }
    }

    /// The menus of the gamepad logo. Left click: Add game, Rescan, Settings. Right click: Apply global to all,
    /// GOverlay.
    pub(super) fn app_menu(&self, logo: &egui::Response, actions: &mut Vec<Action>) {
        egui::Popup::menu(logo).show(|ui| {
            if ui.button("Add game").clicked() {
                actions.push(Action::AddNew);
                ui.close();
            }
            if ui.button("Rescan").clicked() {
                actions.push(Action::Rescan);
                ui.close();
            }
            ui.separator();
            if ui.button("Settings").on_hover_text("FPS presets, Steam write behavior, defaults").clicked() {
                actions.push(Action::OpenSettings);
                ui.close();
            }
        });
        // Right click: the tools. Its own id, or it would share the left-click menu's open state.
        egui::Popup::context_menu(logo).id(logo.id.with("tools")).show(|ui| {
            if ui.button("Apply global to all").on_hover_text("Give every game the global defaults from Settings").clicked() {
                actions.push(Action::ApplyGlobalToAll);
                ui.close();
            }
            if self.goverlay && ui.button("GOverlay").on_hover_text("Open GOverlay (full MangoHud / vkBasalt UI)").clicked() {
                actions.push(Action::OpenGoverlay);
                ui.close();
            }
        });
    }

    fn top_bar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        // State of the selected game's tools, for the lit icons.
        let tools: Option<[bool; 6]> = self.selected_entry().map(|e| e.key()).map(|k| {
            let t = self.settings.toggles_for(&k);
            [t.fps.is_some(), t.reshade, t.upscaler != settings::Upscaler::Off, t.avx2_compat, !t.tweaks.is_empty(), crate::trainer::get(&k).is_some()]
        });
        self.top_ids.clear();
        self.top_btns.clear();
        let panel = egui::TopBottomPanel::top("top")
            .exact_height(50.0)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(pal().bar).inner_margin(egui::Margin::symmetric(5, 0)))
            .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                // Helium's top panel: 50 px high, a 26 px logo (here the bookshelf of the library), the search box as wide
                // as the library list, then 35 x 38 items 8 px apart.
                let top_rail = self.settings.data.show_rail && self.settings.data.rail_pos == 1;
                if !top_rail {
                let logo = helium_item(ui, ic::GAMEPAD, 26.0, 28.0, HeliumInk::Plain);
                logo.clone().on_hover_text("Menu (right-click for more)");
                self.app_menu(&logo, actions);
                self.top_ids.push(logo.id);
                self.top_btns.push(logo.id);
                ui.add_space(8.0);
                }
                // the search box: dark, 3 px corners, a magnifier on the left and a clear cross on the right
                let box_w = (self.lib_right.get() - ui.cursor().left()).max(150.0);
                let (rect, _) = ui.allocate_exact_size(vec2(box_w, 38.0), Sense::hover());
                let hot = ui.rect_contains_pointer(rect) || ui.ctx().memory(|m| m.has_focus(search_id()));
                ui.painter().rect_filled(rect, 3.0, if hot { pal().top_search.lerp_to_gamma(Color32::WHITE, 0.05) } else { pal().top_search });
                ui.painter().text(egui::pos2(rect.left() + 13.0, rect.center().y), Align2::CENTER_CENTER, "\u{ed12}", FontId::new(14.0, egui::FontFamily::Name(HELIUM_ICO.into())), pal().text_dim);
                let field = Rect::from_min_max(egui::pos2(rect.left() + 28.0, rect.top()), egui::pos2(rect.right() - 26.0, rect.bottom()));
                let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(field).layout(Layout::left_to_right(Align::Center)));
                inner.add(egui::TextEdit::singleline(&mut self.search).id(search_id()).frame(false).desired_width(field.width()).vertical_align(Align::Center));
                self.top_ids.push(search_id());
                if !self.search.is_empty() {
                    let x = Rect::from_center_size(egui::pos2(rect.right() - 14.0, rect.center().y), vec2(20.0, 20.0));
                    let xr = ui.interact(x, egui::Id::new("morpheus-search-clear"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().text(x.center(), Align2::CENTER_CENTER, "\u{eee1}", FontId::new(14.0, egui::FontFamily::Name(HELIUM_ICO.into())), if xr.hovered() { Color32::WHITE } else { pal().text_dim });
                    if xr.clicked() {
                        self.search.clear();
                    }
                }
                ui.add_space(10.0);
                // search: the search window listing every game
                let r = helium_item(ui, '\u{ed12}', 20.0, 35.0, HeliumInk::Plain);
                self.top_ids.push(r.id);
                self.top_btns.push(r.id);
                if r.on_hover_text("Search").clicked() {
                    self.open_quick_search();
                }
                // group
                let by = self.settings.data.group_by;
                let group_menu = helium_item(ui, ic::GROUP, 20.0, 35.0, HeliumInk::Plain);
                egui::Popup::menu(&group_menu).show(|ui| {
                    for item in std::iter::once(GroupBy::None).chain(grouping::MENU.iter().copied()) {
                        // The tick is drawn by hand: the font has no check mark and showed an empty square.
                        let r = ui.button(format!("      {}", item.title()));
                        if item == by {
                            let c = egui::pos2(r.rect.left() + 11.0, r.rect.center().y);
                            let pts = vec![c + vec2(-4.0, 0.0), c + vec2(-1.0, 3.0), c + vec2(5.0, -4.0)];
                            ui.painter().add(egui::Shape::line(pts, egui::Stroke::new(1.8, ui.visuals().text_color())));
                        }
                        if r.clicked() {
                            if item != by {
                                self.settings.data.group_by = item;
                                if let Err(e) = self.settings.save() {
                                    eprintln!("morpheus: could not save settings: {e}");
                                }
                            }
                            ui.close();
                        }
                        if item == GroupBy::None {
                            ui.separator();
                        }
                    }
                });
                group_menu.clone().on_hover_text(format!("Group: {}", by.title()));
                self.top_ids.push(group_menu.id);
                self.nav_top.set(Some(group_menu.id));
                self.top_btns.push(group_menu.id);
                // sort
                let (sort, desc) = (self.settings.data.sort_by, self.settings.data.sort_descending);
                let sort_menu = helium_item(ui, ic::SORT, 20.0, 35.0, HeliumInk::Plain);
                egui::Popup::menu(&sort_menu).show(|ui| {
                    for (down, label) in [(false, "Ascending"), (true, "Descending")] {
                        if ui.radio(desc == down, label).clicked() {
                            self.settings.data.sort_descending = down;
                            self.save_view();
                            ui.close();
                        }
                    }
                    ui.separator();
                    for item in SortBy::ALL {
                        if ui.radio(sort == item, item.title()).clicked() {
                            self.settings.data.sort_by = item;
                            self.save_view();
                            ui.close();
                        }
                    }
                });
                sort_menu.clone().on_hover_text(format!("Sort: {}", sort.title()));
                self.top_ids.push(sort_menu.id);
                self.top_btns.push(sort_menu.id);
                // a random game
                ui.add_space(14.0);
                let rnd = helium_item(ui, '\u{ef03}', 20.0, 35.0, HeliumInk::Plain);
                self.top_ids.push(rnd.id);
                self.top_btns.push(rnd.id);
                if rnd.on_hover_text("Select a random game").clicked() {
                    let keys: Vec<String> = self.visible().iter().map(|e| e.key()).filter(|k| Some(k) != self.selected.as_ref()).collect();
                    if !keys.is_empty() {
                        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos() as usize).unwrap_or(0);
                        let k = keys[(nanos / 7 + keys.len() / 2) % keys.len()].clone();
                        self.selected = Some(k.clone());
                        self.scroll_to = Some(k);
                    }
                }
                // filters: 32 x 32 box, 10 px from the items
                ui.add_space(10.0);
                let r = filter_toggle(ui, self.filter_panel, self.settings.data.filters.active());
                if r.clicked() {
                    self.filter_panel = !self.filter_panel;
                }
                self.top_ids.push(r.id);
                self.top_btns.push(r.id);
                // Helium hides the notifications button while there is nothing to read
                if !self.notices.is_empty() || self.notices_open {
                    ui.add_space(10.0);
                    let bell = bell_button(ui, self.notices.len(), self.notices_open);
                    if bell.clicked() {
                        self.notices_open = !self.notices_open;
                    }
                    self.top_ids.push(bell.id);
                    self.top_btns.push(bell.id);
                }
                // Free space = the window's drag handle; then the window buttons (the system title bar is off).
                let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
                let show_avx = avx_tool_shown();
                let n_tools = if show_avx { 6.0 } else { 5.0 };
                let top_rail = self.settings.data.show_rail && self.settings.data.rail_pos == 1;
                let drag_w = (ui.available_width() - if top_rail { 0.0 } else { 3.0 * 32.0 } - n_tools * 38.0 - 14.0 - 12.0).max(0.0);
                let (drag_rect, _) = ui.allocate_exact_size(vec2(drag_w, 28.0), Sense::hover());
                let drag = ui.interact(drag_rect, egui::Id::new("morpheus-drag"), Sense::click_and_drag());
                if drag.drag_started() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if drag.double_clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                }
                ui.spacing_mut().item_spacing.x = 2.0;
                for (i, (label, tip)) in [
                    ("FPS", "FPS limiter for the selected game (MangoHud)"),
                    ("FX", "Effects (ReShade / vkBasalt)"),
                    ("UP", "Upscaler (FSR / OptiScaler)"),
                    ("AVX", "AVX2 compatibility (for CPUs without AVX2)"),
                    ("TW", "Tweaks (GameMode, Proton flags, ...)"),
                    ("TR", "Trainer (FLiNG): download, import, start"),
                ]
                .into_iter()
                .enumerate()
                .filter(|(i, _)| *i != 3 || show_avx)
                {
                    let on = tools.map(|t| t[i]).unwrap_or(false);
                    let tool_resp = bar_tool(ui, label, tip, on, tools.is_some());
                    self.top_ids.push(tool_resp.id);
                    if tools.is_some() {
                        self.top_btns.push(tool_resp.id); // a dimmed icon has nothing to press
                    }
                    if tool_resp.clicked() {
                        if let Some(k) = self.selected_entry().map(|e| e.key()) {
                            match i {
                                0 => self.fps_open = Some(k),
                                1 => self.tool_open = Some((k, Tool::Fx)),
                                2 => self.tool_open = Some((k, Tool::Up)),
                                3 => self.tool_open = Some((k, Tool::Avx)),
                                4 => self.tool_open = Some((k, Tool::Tweaks)),
                                _ => self.trainer_open = Some(k),
                            }
                        }
                    }
                }
                ui.add_space(12.0);
                ui.spacing_mut().item_spacing.x = 0.0;
                for kind in 0..if top_rail { 0 } else { 3u8 } {
                    let (rect, _) = ui.allocate_exact_size(vec2(32.0, 28.0), Sense::hover());
                    let wb = win_button(ui, rect, kind, maximized);
                    self.top_ids.push(wb.id);
                    if wb.clicked() {
                        match kind {
                            0 => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                            1 => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized)),
                            _ => crate::tray::close_from_button(ui.ctx()),
                        }
                    }
                }
            });
        });
        self.rect_top.set(panel.response.rect);
    }

    /// What the first screen is still waiting for (the splash says it), or `None` when everything is loaded.
    /// Game info lookups from the internet are not waited for: they fill in afterwards.
    fn startup_stage(&self, ctx: &egui::Context) -> Option<&'static str> {
        if !self.loaded {
            return Some("Reading your Steam library");
        }
        if !self.startup_done || self.scan_job.is_some() {
            return Some("Scanning game folders");
        }
        if self.steam_sync_at.is_some() || self.sync_job.is_some() {
            return Some("Applying game settings");
        }
        if !achievements::first_pass_done() {
            return Some("Checking achievements");
        }
        // The covers of the first screen (and the selected game's banner) are decoded in the background.
        let mut pending = false;
        let mut look = |p: &std::path::Path| {
            let img = egui::Image::new(format!("file://{}", p.display()));
            if matches!(img.load_for_size(ctx, vec2(160.0, 240.0)), Ok(egui::load::TexturePoll::Pending { .. })) {
                pending = true;
            }
        };
        for e in self.visible().into_iter().take(24) {
            if let (Some(cover), _) = self.art(e) {
                look(&cover);
            }
        }
        let selected = self.selected.as_ref().and_then(|k| self.entries.iter().find(|e| &e.key() == k));
        if let (_, Some(hero)) = selected.map(|e| self.art(e)).unwrap_or((None, None)) {
            look(&hero);
        }
        if pending {
            return Some("Loading covers");
        }
        None
    }

    /// Shown until everything the first screen needs is loaded, so the window never looks frozen or half drawn.
    /// The name and the spinner: no stage text or timer.
    fn splash(&self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() * 0.42).max(40.0));
                ui.label(RichText::new("Morpheus").size(40.0).strong());
                ui.add_space(14.0);
                ui.spinner();
            });
        });
    }

    /// What is downloading or installing right now: one row per job, with a bar when the percentage is known.
    fn progress_panel(&self, ctx: &egui::Context) {
        let tasks = crate::progress::all();
        if tasks.is_empty() {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        egui::TopBottomPanel::bottom("progress")
            .frame(egui::Frame::NONE.fill(pal().bar).inner_margin(egui::Margin::symmetric(12, 6)).stroke(Stroke::NONE))
            .show(ctx, |ui| {
                for t in tasks {
                    ui.horizontal(|ui| {
                        match t.frac {
                            Some(f) => {
                                ui.add(egui::ProgressBar::new(f).desired_width(170.0).text(format!("{:.0}%", f * 100.0)));
                            }
                            None => {
                                ui.spinner();
                            }
                        }
                        ui.strong(&t.title);
                        ui.add(egui::Label::new(egui::RichText::new(&t.stage).weak()).truncate());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if t.cancellable && ui.button("Cancel").clicked() {
                                crate::progress::cancel(t.id);
                            }
                            ui.weak(crate::progress::clock(t.elapsed));
                        });
                    });
                }
            });
    }

    fn status_bar(&self, ctx: &egui::Context) {
        // The bar only appears for an error: a failed action (message) or something that cannot work
        // (suspend hotkey off, hotkey not applied, controller without access). No progress, no info.
        let orange = Color32::from_rgb(240, 160, 50);
        let err_toast = self
            .toast
            .as_ref()
            .filter(|(m, at)| at.elapsed() < Duration::from_secs(8) && is_error_message(m))
            .map(|(m, _)| m.as_str());
        let hotkey_off = self.hotkey.status.as_ref().err();
        let hotkey_err = self.hotkey.error.as_ref();
        let pad_no_access = self.pad.connected() == 0 && self.pad.no_access();
        if err_toast.is_none() && hotkey_off.is_none() && hotkey_err.is_none() && !pad_no_access {
            return;
        }
        egui::TopBottomPanel::bottom("status")
            .frame(egui::Frame::NONE.fill(pal().bar).inner_margin(egui::Margin::symmetric(12, 5)).stroke(Stroke::NONE))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let mut first = true;
                    let mut sep = |ui: &mut egui::Ui| {
                        if !std::mem::replace(&mut first, false) {
                            ui.separator();
                        }
                    };
                    if let Some(why) = hotkey_off {
                        sep(ui);
                        ui.colored_label(orange, format!("Suspend hotkey off: {why}"));
                    }
                    if let Some(e) = hotkey_err {
                        sep(ui);
                        ui.colored_label(orange, format!("Not applied — {e}"));
                    }
                    if pad_no_access {
                        sep(ui);
                        ui.colored_label(orange, "Controller found, but no access (Settings → Controller)");
                    }
                    if let Some(m) = err_toast {
                        sep(ui);
                        ui.colored_label(Color32::from_rgb(235, 100, 90), m);
                    }
                });
            });
    }

    /// Button hints along the bottom while the controller is the thing in use (like the overlay's prompts).
    fn pad_hints(&self, ctx: &egui::Context) {
        if !self.pad_active || self.pad.connected() == 0 {
            return;
        }
        let sony = match self.settings.data.overlay.prompt_style {
            crate::ovfs::PromptStyle::Auto => self.pad.sony(),
            crate::ovfs::PromptStyle::Xbox => false,
            crate::ovfs::PromptStyle::PlayStation => true,
        };
        let [a, b, x, y] = if sony { ["\u{2715}", "\u{25CB}", "\u{25A1}", "\u{25B3}"] } else { ["A", "B", "X", "Y"] };
        let (lb_rb, lt_rt) = if sony { ("L1 R1", "L2 R2") } else { ("LB RB", "LT RT") };
        let items: Vec<(&str, &str)> = if egui::Popup::is_any_open(ctx) {
            vec![("↕", "CHOOSE"), (a, "SELECT"), (b, "CLOSE MENU")]
        } else if self.settings_on_top() {
            vec![(a, "SELECT"), (b, "CLOSE"), (lb_rb, "SECTION"), (lt_rt, "TOP / CLOSE BUTTON"), ("Start", "CLOSE")]
        } else if self.window_open() {
            vec![(a, "SELECT"), (b, "CLOSE"), (lb_rb, "FIELD")]
        } else {
            vec![(a, "SELECT / PLAY"), (b, "GAME MENU / BACK"), (x, "FOLD"), (y, "ACHIEVEMENTS"), (lb_rb, "TOP BAR"), (lt_rt, "ACROSS TOP BAR"), ("Start", "MAIN MENU")]
        };
        let items: Vec<(String, &str)> = items.into_iter().map(|(k, what)| (k.to_string(), what)).collect();
        let k = 1.25 * (ctx.screen_rect().height() / 1080.0).max(1.0);
        egui::TopBottomPanel::bottom("pad_hints")
            .frame(egui::Frame::NONE.fill(pal().bar).inner_margin(egui::Margin::symmetric(16, 10)))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| ovwin::prompt_chips(ui, &items, k));
            });
    }

    /// The focus ring: drawn around the widget the keyboard / controller is on, only while the
    /// controller is in use. While a window is open, focus stays inside it.
    fn pad_finish(&self, ctx: &egui::Context) {
        if FocusGuard::on_junk(ctx) {
            ctx.request_repaint(); // the guard moves off it before the next frame
        }
        if !self.pad_active {
            return;
        }
        if self.window_open() {
            if let Some(layer) = ctx.top_layer_id() {
                ctx.memory_mut(|m| m.set_modal_layer(layer));
            }
        }
        let Some(r) = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)) else { return };
        if !r.interact_rect.is_positive() || is_junk(&r) {
            return;
        }
        // Kept quiet on purpose: a faint lift plus a thin grey edge, close to Playnite's own focus.
        let rect = r.interact_rect.expand(1.0);
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("pad_ring")));
        p.rect_filled(rect, 3.0, Color32::from_white_alpha(14));
    }

    /// "steam" or "sgdb": which source is the main one for this game.
    fn art_source(&self, key: &str) -> &str {
        match self.settings.data.art_source_games.get(key).map(String::as_str) {
            Some(s) if !s.is_empty() => s,
            _ => &self.settings.data.art_source,
        }
    }

    /// Cover and banner for a game, from the preferred source with the other filling the gaps.
    fn art(&self, entry: &Entry) -> (Option<std::path::PathBuf>, Option<std::path::PathBuf>) {
        let (picked_cover, picked_hero) = self.chosen_art(&entry.key());
        let (c, h) = self.auto_art(entry);
        (picked_cover.or(c), picked_hero.or(h))
    }

    /// Cover and banner from the sources only (what the user picked is added by `art`).
    fn auto_art(&self, entry: &Entry) -> (Option<std::path::PathBuf>, Option<std::path::PathBuf>) {
        let key = entry.key();
        let steam_cover = entry.cover();
        let steam_hero = match entry {
            Entry::Steam(g) => self
                .hero_cache
                .borrow_mut()
                .entry(key.clone())
                .or_insert_with(|| g.cover.as_deref().and_then(|c| steam::hero_for(c, g.appid)))
                .clone(),
            Entry::Local(_) => None,
        };
        if self.settings.data.sgdb_key.trim().is_empty() {
            return (steam_cover, steam_hero);
        }
        let first = self.art_source(&key) == "sgdb";
        let (sc, sh) = self.sgdb_cache.borrow_mut().entry(key).or_insert_with_key(|k| sgdb::cached(k)).clone();
        if first {
            (sc.or(steam_cover), sh.or(steam_hero))
        } else {
            (steam_cover.or(sc), steam_hero.or(sh))
        }
    }

    /// Asks SteamGridDB for a game's art when it is the preferred source or the other source has gaps.
    fn want_art(&self, entry: &Entry) {
        let api = self.settings.data.sgdb_key.trim();
        if api.is_empty() {
            return;
        }
        let key = entry.key();
        if self.sgdb_queued.borrow().contains(&key) {
            return;
        }
        let first = self.art_source(&key) == "sgdb";
        let (sc, sh) = self.sgdb_cache.borrow_mut().entry(key.clone()).or_insert_with_key(|k| sgdb::cached(k)).clone();
        let steam_cover = entry.cover();
        let steam_hero = match entry {
            Entry::Steam(g) => self.hero_cache.borrow().get(&key).cloned().flatten().or_else(|| g.cover.as_deref().and_then(|c| steam::hero_for(c, g.appid))),
            Entry::Local(_) => None,
        };
        let missing = steam_cover.is_none() || steam_hero.is_none();
        let have_all = sc.is_some() && sh.is_some();
        if (!first && !missing) || have_all || sgdb::attempted(&key) {
            self.sgdb_queued.borrow_mut().insert(key);
            return;
        }
        self.sgdb_queued.borrow_mut().insert(key.clone());
        let appid = match entry {
            Entry::Steam(g) => g.appid,
            Entry::Local(g) => g.meta.steam_appid,
        };
        let _ = self.sgdb_tx.send((api.to_string(), sgdb::Job { key, appid, name: entry.name().to_string() }));
    }

    /// Left column: the games, grouped by the "Group by" setting (like Playnite's list).
    fn sidebar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let mut toggle: Option<String> = None;
        let pad_menu = self.menu_open_for.clone();
        let mut pad_menu_out = pad_menu.clone();
        self.list_first.set(None);
        let searching = !self.search.trim().is_empty();
        // Owned copies: drawing the rows needs `&mut self`.
        let owned: Vec<Entry> = self.visible().into_iter().cloned().collect();
        let games: Vec<&Entry> = owned.iter().collect();
        // no grey line along the list's edge (the resize handle still shows when hovered)
        let edge_line = ctx.style().visuals.widgets.noninteractive.bg_stroke;
        ctx.style_mut(|st| st.visuals.widgets.noninteractive.bg_stroke = Stroke::NONE);
        let lib_panel = egui::SidePanel::left("library")
            .resizable(true)
            .default_width(280.0)
            .width_range(200.0..=520.0)
            .frame(egui::Frame::NONE.fill(pal().panel))
            .show(ctx, |ui| {
                if games.is_empty() {
                    let text = if self.entries.is_empty() {
                        "No games yet. Install a game on Steam, drag a game's .exe or folder onto the window, or use “Add game”."
                    } else {
                        "No games match your search or filters."
                    };
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.add(egui::Label::new(RichText::new(text).weak()).wrap());
                    });
                    return;
                }
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    let by = self.settings.data.group_by;
                    let (pins, rest): (Vec<&Entry>, Vec<&Entry>) = games.iter().copied().partition(|e| crate::favs::pinned::is(&e.key()));
                    let has_pins = !pins.is_empty();
                    let mut groups = grouping::group(&rest, by, |k| crate::playtime::total(k).as_secs());
                    if has_pins {
                        groups.insert(0, (String::new(), pins)); // no header of its own
                    }
                    self.group_keys.clear();
                    for (i, (label, group)) in groups.into_iter().enumerate() {
                        let key = group_key(by, &label);
                        let pin_block = has_pins && i == 0;
                        let headed = by != GroupBy::None && !pin_block;
                        if has_pins && i == 1 && !headed {
                            ui.separator();
                        }
                        if headed {
                            self.group_keys.push(key.clone());
                        }
                        let collapsed = headed && !searching && self.collapsed.contains(&key);
                        if headed {
                            if self.list_first.get().is_none() {
                                self.list_first.set(Some(group_id(&key)));
                            }
                            if group_header(ui, &label, &key, group.len(), collapsed).clicked() {
                                toggle = Some(key.clone());
                            }
                        } else if let Some(first) = group.first() {
                            if self.list_first.get().is_none() {
                                self.list_first.set(Some(card_id(&first.key())));
                            }
                        }
                        if collapsed {
                            continue;
                        }
                        for entry in group {
                            let key = entry.key();
                            let selected = self.selected.as_deref() == Some(key.as_str());
                            let state = self.run_state(entry);
                            let cover = self.art(entry).0;
                            let resp = list_row(ui, entry, cover.as_deref(), selected, state, achievements::summary(&key));
                            if self.scroll_to.as_deref() == Some(key.as_str()) {
                                resp.scroll_to_me(Some(Align::Center));
                                self.scroll_to = None;
                            }
                            if ui.is_rect_visible(resp.rect) {
                                self.want_art(entry);
                            }
                            // Right-click: select the game and show its menu (play, folder, FPS, effects, upscaler ...).
                            if resp.secondary_clicked() {
                                actions.push(Action::Select(key.clone()));
                            }
                            // B with the controller opens the same menu, beside the row.
                            let mut popup = egui::Popup::context_menu(&resp);
                            if let Some(m) = pad_menu.as_ref().filter(|m| m.key == key) {
                                popup = popup.at_position(resp.rect.right_center());
                                if !m.opened {
                                    popup = popup.open_memory(egui::SetOpenCommand::Bool(true));
                                    pad_menu_out = Some(PadMenu { opened: true, ..m.clone() });
                                } else if !egui::Popup::is_id_open(ctx, egui::Popup::default_response_id(&resp)) {
                                    pad_menu_out = None; // it was closed
                                }
                            }
                            popup.show(|ui| self.game_menu(ui, entry, &key, state, actions));
                            // Keyboard / controller: the game under the focus is the selected one, and
                            // Enter (A) plays it.
                            let enter = resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if resp.double_clicked() || (enter && state == RunState::Idle) {
                                actions.push(Action::Launch(key));
                            } else if resp.clicked() || (resp.has_focus() && !selected) {
                                actions.push(Action::Select(key));
                            }
                        }
                    }
                    follow_focus(ui);
                });
            });
        ctx.style_mut(|st| st.visuals.widgets.noninteractive.bg_stroke = edge_line);
        self.lib_right.set(lib_panel.response.rect.right());
        if let Some(k) = toggle {
            if !self.collapsed.remove(&k) {
                self.collapsed.insert(k);
            }
        }
        self.menu_open_for = pad_menu_out;
    }

    fn details(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let Some(entry) = self.selected_entry().cloned() else {
            let panel = egui::CentralPanel::default().frame(egui::Frame::NONE.fill(pal().bg)).show(ctx, |ui| {
                ui.centered_and_justified(|ui| {
                    ui.label(RichText::new("Select a game").size(18.0).weak());
                });
            });
            self.rect_details.set(panel.response.rect);
            return;
        };
        let state = self.run_state(&entry);
        let running = state != RunState::Idle;
        let key = entry.key();
        let has_global = !self.options.resolved().is_empty();
        let game_toggles = self.settings.toggles_for(&key);
        let has_toggles = !game_toggles.is_empty();
        let has_options = has_global || has_toggles;
        let steam_state = match &entry {
            Entry::Steam(g) if has_options => self.steam_report.state_of(g.appid),
            _ => None,
        };
        let _steam_running = self.steam_running;
        // A Steam game that is being installed right now: the button and the Status line say so.
        let installing: Option<crate::steam::Downloading> = match &entry {
            Entry::Steam(g) if !g.installed => crate::steam::downloading(g.appid),
            _ => None,
        };
        if installing.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_secs(2));
        }

        self.want_art(&entry);
        let (cover_art, hero) = self.art(&entry);
        let panel = egui::CentralPanel::default().frame(egui::Frame::NONE.fill(pal().bg)).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                // ---- banner with the action row sitting on its lower edge ----
                let w = ui.available_width();
                let hero_h = (w * 0.27).clamp(310.0, 440.0); // Helium: header images grid, at least 310
                let strip_h = 66.0; // 45 px buttons + 10 px padding
                let (full_rect, hero_resp) = ui.allocate_exact_size(vec2(w, hero_h + strip_h), Sense::click());
                egui::Popup::context_menu(&hero_resp).show(|ui| self.art_menu(ui, &entry, sgdb::Kind::Hero));
                let strip = Rect::from_min_max(egui::pos2(full_rect.left(), full_rect.top() + hero_h), full_rect.right_bottom());
                paint_details_backdrop(ui, full_rect, strip, &entry, hero.as_deref());
                // Helium: header row padding 20,10,30,10
                let bar = Rect::from_min_size(egui::pos2(strip.left() + 20.0, strip.top() + 10.0), vec2((strip.width() - 50.0).max(100.0), 45.0));
                let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(Align::Center)));
                {
                    let ui = &mut bar_ui;
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let play = play_button(ui, running, !entry.is_installed(), installing);
                    // dropdown segment next to Play
                    {
                        ui.add_space(3.0);
                        let (drect, dresp) = ui.allocate_exact_size(vec2(25.0, 45.0), Sense::click());
                        let stops: Vec<(f32, Color32)> = match (running, dresp.hovered()) {
                            (true, true) => vec![(0.0, Color32::from_rgb(0x46, 0x8C, 0xE8)), (1.0, Color32::from_rgb(0x46, 0x8C, 0xE8))],
                            (true, false) => vec![(0.0, Color32::from_rgb(0x2D, 0x73, 0xD6)), (1.0, Color32::from_rgb(0x2D, 0x73, 0xD6))],
                            (false, true) => vec![(0.0, Color32::from_rgb(0x6B, 0xD4, 0x1F)), (0.5, Color32::from_rgb(0x52, 0xC9, 0x2D)), (1.0, Color32::from_rgb(0x38, 0xBE, 0x3C))],
                            (false, false) => vec![(0.0, Color32::from_rgb(0x18, 0xB1, 0x4E)), (1.0, Color32::from_rgb(0x18, 0xB1, 0x4E))],
                        };
                        let stops = if !running && !entry.is_installed() {
                            vec![(0.0, Color32::from_rgb(0x2D, 0x73, 0xD6)), (1.0, Color32::from_rgb(0x2D, 0x73, 0xD6))]
                        } else {
                            stops
                        };
                        paint_rounded_gradient(ui.painter(), drect, 3.0, &stops);
                        ui.painter().text(drect.center(), Align2::CENTER_CENTER, ic::CARET_DOWN.to_string(), ico_font(18.0), Color32::from_gray(235));
                        if dresp.has_focus() {
                            focus_rim(ui.painter(), drect, 3.0);
                        }
                        egui::Popup::menu(&dresp).show(|ui| {
                            if running && ui.button("Stop game").clicked() {
                                actions.push(Action::Stop(entry.key(), entry.name().to_string()));
                                ui.close();
                            }
                            if ui.button(if crate::favs::is(&entry.key()) { "Remove from favorites" } else { "Add to favorites" }).clicked() {
                                crate::favs::toggle(&entry.key());
                                ui.close();
                            }
                            if ui.button(if crate::favs::hidden::is(&entry.key()) { "Unhide game" } else { "Hide game" }).clicked() {
                                crate::favs::hidden::toggle(&entry.key());
                                ui.close();
                            }
                        });
                    }
                    if play.clicked() {
                        if running {
                            actions.push(Action::Stop(entry.key(), entry.name().to_string()));
                        } else if installing.is_some_and(|d| d.started) {
                            // Steam already has it in its queue: show its Downloads page
                            if let Err(e) = rail::steam_open("steam://open/downloads") {
                                self.say(e);
                            }
                        } else {
                            if let Entry::Steam(g) = &entry {
                                if !g.installed {
                                    crate::steam::note_install_requested(g.appid);
                                }
                            }
                            actions.push(Action::Launch(entry.key()));
                        }
                    }
                    if running {
                        play.clone().on_hover_text("Asks the game to quit");
                    }
                    if running {
                        ui.add_space(8.0);
                        let label = if state == RunState::Suspended { "Resume" } else { "Suspend" };
                        let suspend = ui.add(egui::Button::new(RichText::new(label).size(15.0)).min_size(vec2(100.0, 46.0)).corner_radius(3.0));
                        if suspend.clicked() {
                            actions.push(Action::Suspend(entry.key(), entry.name().to_string(), state != RunState::Suspended));
                        }
                        suspend.on_hover_text(format!("Freezes the game's processes. Hotkey: {}.", self.hotkey.label));
                    }
                    // Helium's header stats: 20 px apart, every one on the same two text lines.
                    ui.add_space(30.0);
                    header_stat(ui, StatIcon::Glyph(ic::HISTORY), "TIME PLAYED", &playtime_now(&entry.key()), None, Sense::hover());
                    ui.add_space(22.0);
                    // the same list the Achievements block below counts; the watcher's summary only covers
                    // games that already have achievement files on disk
                    let counts = self.ach_view(ui.ctx(), &entry).0.filter(|v| !v.defs.is_empty()).map(|v| (v.done(), v.defs.len()));
                    let ach = achwin::stat(ui, counts.or_else(|| achievements::summary(&entry.key())));
                    if ach.clicked() {
                        actions.push(Action::OpenAchievements(entry.key()));
                    }
                    egui::Popup::context_menu(&ach).show(|ui| {
                        if ui.button("Open achievements").clicked() {
                            actions.push(Action::OpenAchievements(entry.key()));
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Manage Achievements…").on_hover_text("Steam app id, API key, notifications, save folder override, refresh options").clicked() {
                            actions.push(Action::OpenAchievementsEdit(entry.key(), 1));
                            ui.close();
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let fav = crate::favs::is(&entry.key());
                        let (srect, sresp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                        ui.painter().rect_filled(srect, 3.0, header_button_fill(sresp.hovered()));
                        ui.painter().text(srect.center(), Align2::CENTER_CENTER, if fav { "★" } else { "☆" }, FontId::proportional(18.0), header_button_ink(sresp.hovered()));
                        if sresp.has_focus() {
                            focus_rim(ui.painter(), srect, 3.0);
                        }
                        if sresp.on_hover_text(if fav { "Remove from favorites" } else { "Add to favorites" }).clicked() {
                            crate::favs::toggle(&entry.key());
                        }
                        let gear = icon_button(ui, "Game settings");
                        egui::Popup::menu(&gear).show(|ui| {
                            ui.label(RichText::new("Artwork source").small().weak());
                            let key = entry.key();
                            let cur = self.settings.data.art_source_games.get(&key).cloned().unwrap_or_default();
                            let has_key = !self.settings.data.sgdb_key.trim().is_empty();
                            let mut pick: Option<&str> = None;
                            if ui.selectable_label(cur.is_empty(), format!("Default ({})", if self.settings.data.art_source == "sgdb" { "SteamGridDB" } else { "Steam" })).clicked() {
                                pick = Some("");
                            }
                            if ui.selectable_label(cur == "steam", "Steam (SteamGridDB as fallback)").clicked() {
                                pick = Some("steam");
                            }
                            if ui
                                .add_enabled(has_key, egui::Button::selectable(cur == "sgdb", "SteamGridDB (Steam as fallback)"))
                                .on_disabled_hover_text("Add a SteamGridDB API key in Settings first")
                                .clicked()
                            {
                                pick = Some("sgdb");
                            }
                            if let Some(v) = pick {
                                if v.is_empty() {
                                    self.settings.data.art_source_games.remove(&key);
                                } else {
                                    self.settings.data.art_source_games.insert(key.clone(), v.to_string());
                                }
                                let _ = self.settings.save();
                                self.sgdb_queued.borrow_mut().remove(&key);
                            }
                            if has_key && ui.button("Refresh artwork").clicked() {
                                sgdb::clear(&key);
                                self.sgdb_cache.borrow_mut().remove(&key);
                                self.sgdb_queued.borrow_mut().remove(&key);
                                ui.close();
                            }
                            ui.separator();
                            let folder = match &entry {
                                Entry::Steam(g) if g.installed => Some(g.install_dir.clone()),
                                Entry::Steam(_) => None,
                                Entry::Local(g) => crate::sizes::folder(g, &self.settings.data.recomp_library_path),
                            };
                            if let Some(f) = folder {
                                if ui.button("Open install folder").clicked() {
                                    open_in_dolphin(&f);
                                    ui.close();
                                }
                            }
                            {
                                let log_app = match &entry {
                                    Entry::Steam(g) => Some(g.appid),
                                    Entry::Local(g) => Some(g.meta.steam_appid).filter(|&a| a > 0),
                                };
                                let log_file = log_app.map(crate::advanced::proton_log_file).filter(|f| f.is_file());
                                let tip = match &log_file {
                                    Some(f) => format!("Shows {} in Dolphin", f.display()),
                                    None => format!("{} (this game has no steam-<id>.log yet: turn on PROTON_LOG=1 in its tweaks and start it)", crate::advanced::proton_log_dir().display()),
                                };
                                if ui.button("Open Proton log folder").on_hover_text(tip).clicked() {
                                    match &log_file {
                                        Some(f) => {
                                            if std::process::Command::new("dolphin").arg("--select").arg(f).spawn().is_err() {
                                                open_in_dolphin(f);
                                            }
                                        }
                                        None => open_in_dolphin(&crate::advanced::proton_log_dir()),
                                    }
                                    ui.close();
                                }
                            }
                            if ui.button("Edit…").clicked() {
                                actions.push(Action::Edit(entry.key()));
                                ui.close();
                            }
                            if matches!(entry, Entry::Local(_)) && ui.button("Command and cover…").clicked() {
                                actions.push(Action::EditCommand(entry.key()));
                                ui.close();
                            }
                        });
                    });
                }

                // ---- everything under the banner sits in a padded column ----
                egui::Frame::NONE.inner_margin(egui::Margin { left: 20, right: 30, top: 8, bottom: 8 }).show(ui, |ui| {
                ui.add_space(14.0);

                // cover | description | facts, on Helium's GameInfoContainer (#33000000, padding 15,10)
                egui::Frame::NONE.fill(Color32::from_black_alpha(0x33)).inner_margin(egui::Margin::symmetric(15, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 15.0;
                    let (rect, cover_resp) = ui.allocate_exact_size(vec2(140.0, 210.0), Sense::click());
                    paint_cover(ui, rect, &entry, cover_art.as_deref());
                    egui::Popup::context_menu(&cover_resp).show(|ui| self.art_menu(ui, &entry, sgdb::Kind::Cover));
                    let meta_info: Option<library::Meta> = match &entry {
                        Entry::Local(g) => {
                            let m = &g.meta;
                            let bare = !m.facts_done && m.steam_appid == 0 && (m.genres.is_empty() || m.developer.is_empty());
                            if bare && !m.description.is_empty() && self.facts_asked.insert(g.id.clone()) {
                                self.queue_meta(std::slice::from_ref(&g.id), false);
                            }
                            Some(m.clone())
                        }
                        Entry::Steam(g) => {
                            if self.settings.data.fetch_metadata {
                                metadata::want_steam(&self.meta_tx, g.appid, &g.name);
                            }
                            metadata::steam_meta(g.appid)
                        }
                    };
                    let rec = crate::gameedit::get(&entry.key());
                    let meta_info = {
                        let mut m = meta_info.unwrap_or_default();
                        rec.apply_meta(&mut m);
                        Some(m)
                    };
                    let desc = meta_info.as_ref().map(|m| m.description.clone()).unwrap_or_default();
                    let mut left: Vec<(&str, String)> = Vec::new();
                    let mut right: Vec<(&str, String)> = Vec::new();
                    left.push(("Platform", rec.get("platform").unwrap_or(entry.platform()).to_string()));
                    match &entry {
                        Entry::Steam(g) => {
                            if g.size_on_disk > 0 {
                                right.push(("Install Size", human_size(g.size_on_disk)));
                            }
                            if g.installed {
                                right.push(("Installation Folder", g.install_dir.display().to_string()));
                            } else {
                                right.push((
                                    "Status",
                                    match installing {
                                        Some(d) => match d.frac() {
                                            Some(f) => format!("Steam is installing: about {:.0}% ({} of {}). Click the button for live progress.", f * 100.0, human_size(d.done), human_size(d.total)),
                                            None if d.started => "Steam is downloading. Click the button to see live progress in Steam.".to_string(),
                                            None => "Confirm the install in the Steam window.".to_string(),
                                        },
                                        None => "Not installed".to_string(),
                                    },
                                ));
                            }
                        }
                        Entry::Local(g) => {
                            if !g.meta.release.is_empty() {
                                left.insert(0, ("Release Date", g.meta.release.clone()));
                            }
                            let data = &self.settings.data.recomp_library_path;
                            crate::sizes::request(g, data);
                            match crate::sizes::get(&g.id) {
                                Some(0) => {}
                                Some(n) => right.push(("Install Size", human_size(n))),
                                None => {
                                    right.push(("Install Size", "Calculating…".into()));
                                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
                                }
                            }
                            if let Some(f) = crate::sizes::folder(g, data) {
                                right.push(("Installation Folder", f.display().to_string()));
                            }
                        }
                    }
                    if let Some(m) = &meta_info {
                        if !m.release.is_empty() && !left.iter().any(|(k, _)| *k == "Release Date") {
                            left.insert(0, ("Release Date", m.release.clone()));
                        }
                        if !m.developer.is_empty() {
                            left.push(("Developer", m.developer.clone()));
                        }
                        if !m.publisher.is_empty() {
                            left.push(("Publisher", m.publisher.clone()));
                        }
                    }
                    for (field, label) in [("series", "Series"), ("age", "Age Rating"), ("region", "Region"), ("source", "Source"), ("categories", "Categories"), ("features", "Features"), ("tags", "Tags"), ("community", "Community Score")] {
                        if let Some(v) = rec.get(field).filter(|v| !v.is_empty()) {
                            left.push((label, v.to_string()));
                        }
                    }
                    if let Some(n) = rec.get("size").and_then(|s| s.parse::<u64>().ok()) {
                        right.retain(|(k, _)| *k != "Install Size");
                        right.insert(0, ("Install Size", human_size(n)));
                    }
                    let key = entry.key();
                    // Playnite's columns: description | facts | size and folder, as tall as the cover
                    let column = |ui: &mut egui::Ui, id: &str, width: f32, add: &mut dyn FnMut(&mut egui::Ui)| {
                        ui.allocate_ui_with_layout(vec2(width, 210.0), Layout::top_down(Align::Min), |ui| {
                            ui.spacing_mut().scroll = egui::style::ScrollStyle { bar_width: 4.0, ..egui::style::ScrollStyle::solid() };
                            egui::ScrollArea::vertical().id_salt((id, &key)).max_height(210.0).min_scrolled_height(210.0).auto_shrink([false, false]).show(ui, |ui| add(ui));
                        });
                    };
                    if !desc.is_empty() {
                        column(ui, "details-desc", 300.0, &mut |ui| {
                            ui.add(egui::Label::new(RichText::new(&desc).size(14.0).color(Color32::from_gray(215))).wrap());
                        });
                    }
                    for (rows, id, width) in [(&left, "facts-left", 270.0_f32), (&right, "facts-right", 0.0_f32)] {
                        if rows.is_empty() {
                            continue;
                        }
                        let width = if width > 0.0 { width } else { ui.available_width().max(260.0) };
                        column(ui, id, width, &mut |ui| {
                            egui::Grid::new(id).num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                                for (k, v) in rows {
                                    ui.label(RichText::new(*k).size(13.5).color(pal().text_dim));
                                    ui.vertical(|ui| {
                                        ui.set_max_width((width - 140.0).max(110.0));
                                        let text = egui::Label::new(RichText::new(v).size(13.5).color(pal().text)).wrap();
                                        if *k == "Installation Folder" {
                                            let link = ui.add(text.sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                                            if link.on_hover_text("Open in Dolphin").clicked() {
                                                open_in_dolphin(std::path::Path::new(v));
                                            }
                                        } else {
                                            ui.add(text);
                                        }
                                    });
                                    ui.end_row();
                                }
                            });
                        });
                    }
                });
                });
                ui.add_space(18.0);

                // ---- links bar: icon + name, no buttons; which ones is set in Settings → Links ----
                let appid = match &entry {
                    Entry::Steam(g) => Some(g.appid),
                    Entry::Local(g) => achievements::local_appid(g, None, Entry::local_folder(g, "").as_deref()),
                };
                let links = self.game_links(ui.ctx(), &entry, appid);
                if crate::links::pending() {
                    // a link page is being looked up: look again when the answer is in
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(1200));
                }
                let custom = crate::gameedit::get(&entry.key()).links;
                // (name, target, kind)
                let bar: Vec<(String, String, crate::links::Kind)> = match &custom {
                    Some(c) => c.iter().map(|l| {
                        let kind = crate::links::Kind::ALL.into_iter().find(|k| k.id() == l.kind).unwrap_or(crate::links::Kind::SteamStore);
                        (l.name.clone(), l.url.strip_prefix("file://").unwrap_or(&l.url).to_string(), kind)
                    }).collect(),
                    None => links.iter().map(|l| (l.label().to_string(), l.target.clone(), l.kind)).collect(),
                };
                if !bar.is_empty() {
                    egui::Frame::NONE.fill(Color32::from_white_alpha(9)).inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        // Helium's links row: items packed from the left with a fixed gap, not spread over equal columns
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.add_space(24.0); // left inset (10 px frame margin + 24 = Helium's 34 px)
                            ui.spacing_mut().item_spacing.x = 70.0;
                            for (name, target, kind) in &bar {
                                let kind = *kind;
                                let resp = link_item(ui, link_icon(ui.ctx(), target, kind), name);
                                let tip = match kind {
                                    crate::links::Kind::Vortex => "Opens Vortex, or its download page if it isn't installed",
                                    _ => target.as_str(),
                                };
                                if resp.on_hover_text(tip).clicked() {
                                    if kind == crate::links::Kind::Vortex {
                                        crate::vortex::open();
                                    } else if !target.contains("://") {
                                        open_in_dolphin(std::path::Path::new(target));
                                    } else {
                                        let _ = std::process::Command::new("xdg-open").arg(target).spawn();
                                    }
                                }
                            }
                        });
                    });
                    ui.add_space(18.0);
                }

                // ---- optional blocks under the links (Settings → Game links) ----
                if self.settings.data.links.rating_strip {
                    // rating / status / notes strip (ported from the ThemeExtras Playnite extension)
                    extrasbar::show(ui, &entry.key(), entry.source_label(), entry.platform());
                    ui.add_space(18.0);
                }
                // Steam's Achievements block of the game page: it sits in the narrow right-hand column
                // (below, next to the genres), not across the whole page
                let ach_rows: Option<Vec<ovwin::OvRow>> = if self.settings.data.links.achievements_panel {
                    let (view, _) = self.ach_view(ui.ctx(), &entry);
                    view.filter(|v| !v.defs.is_empty()).map(|v| ovwin::build_rows(&v, &achievements::pins(&entry.key())))
                } else {
                    None
                };

                // ---- genres (left) | HowLongToBeat (right) ----
                let genres: Vec<String> = {
                    let mut m = match &entry {
                        Entry::Local(g) => g.meta.clone(),
                        Entry::Steam(g) => metadata::steam_meta(g.appid).unwrap_or_default(),
                    };
                    crate::gameedit::get(&entry.key()).apply_meta(&mut m);
                    m.genres
                };
                let hltb_on = self.settings.data.hltb.enabled;
                let hltb_state = if hltb_on { crate::hltb::get(&entry.key(), entry.name(), ui.ctx()) } else { crate::hltb::State::Loading };
                let mut hltb_retry = false;
                let row_w = ui.available_width();
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 40.0;
                    ui.vertical(|ui| {
                        ui.set_width(((row_w - 40.0) * 2.0 / 3.0).max(200.0));
                        if !genres.is_empty() {
                            ui.label(RichText::new("GENRE").size(12.5).color(pal().text_dim));
                            ui.add_space(6.0);
                            egui::Frame::NONE.fill(Color32::from_black_alpha(0x33)).inner_margin(egui::Margin::symmetric(15, 10)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(30.0, 8.0);
                                    for g in &genres {
                                        ui.label(RichText::new(g).size(14.0).color(pal().text));
                                    }
                                });
                            });
                        }
                    });
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        if let Some(rows) = ach_rows.as_ref() {
                            if let Some(id) = achwin::steam_panel(ui, rows) {
                                actions.push(Action::OpenAchievementsAt(entry.key(), id));
                            }
                            ui.add_space(18.0);
                        }
                        if hltb_on {
                            hltb_retry = hltb_panel(ui, hltb_state);
                        }
                    });
                });
                if hltb_retry {
                    crate::hltb::forget(&entry.key());
                    ui.ctx().request_repaint();
                }
                ui.add_space(18.0);

                follow_focus(ui);
                });
            });
        });
        self.rect_details.set(panel.response.rect);
    }

    /// The links to show for a game: all that apply to it, minus the ones switched off in Settings → Links.
    fn game_links(&self, ctx: &egui::Context, entry: &Entry, appid: Option<u32>) -> Vec<crate::links::Link> {
        let places = link_places(entry, appid);
        // Worked out off the UI thread (see links::for_game_cached): switching games must not wait for the disk.
        let all = crate::links::for_game_cached(&entry.key(), entry.name(), appid, places, ctx);
        let pc = is_pc_platform(entry.platform());
        let mut shown: Vec<crate::links::Link> = all
            .into_iter()
            .filter(|l| self.settings.data.links.is_on(l.kind))
            // PCGamingWiki only documents PC games.
            .filter(|l| pc || !matches!(l.kind, crate::links::Kind::PcGamingWiki | crate::links::Kind::ProtonDb))
            .collect();
        // Vortex manages Nexus Mods downloads: without a Nexus link there is nothing for it to do.
        if !shown.iter().any(|l| l.kind == crate::links::Kind::NexusMods) {
            shown.retain(|l| l.kind != crate::links::Kind::Vortex);
        }
        shown
    }

    /// Settings → Advanced: writes (or removes) the typed launch option in Steam for every game
    /// of the library, installed or not. Steam must be closed, it rewrites the file on exit.
    fn apply_steam_direct(&mut self, add: bool) {
        let line = self.settings.data.steam_direct.trim().to_string();
        if line.is_empty() {
            self.say_popup("Type the launch option first");
            return;
        }
        let roots = steam::steam_roots();
        let files = steamopts::config_files(&roots);
        if files.is_empty() {
            self.say_popup("No Steam account found (userdata/<id>/config/localconfig.vdf)");
            return;
        }
        let _ = self.settings.save();
        let overwrite = self.settings.data.steam_direct_overwrite;
        let c = self.ctx.clone();
        let steam_files = files.clone();
        let work = move || write_steam_direct(&roots, &files, &line, add, overwrite);
        if crate::compatmap::in_background(steam_files, work, move || c.request_repaint()) {
            self.say_popup(if steamopts::steam_running() { "Closing Steam, writing the option, then starting Steam again…" } else { "Writing the option…" });
        } else {
            self.say_popup("Already working on it");
        }
    }

    fn restart_steam(&mut self) {
        self.say("Restarting Steam…");
        let _ = std::process::Command::new("steam").arg("-shutdown").spawn();
        // Give Steam a moment, then start again
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(3));
            let _ = std::process::Command::new("steam").spawn();
        });
    }

    fn egui_key_to_hotkey_text(key: egui::Key, mods: egui::Modifiers) -> Option<String> {
        let k = match key {
            egui::Key::Insert => "insert",
            egui::Key::Delete => "delete",
            egui::Key::Home => "home",
            egui::Key::End => "end",
            egui::Key::PageUp => "pageup",
            egui::Key::PageDown => "pagedown",
            egui::Key::Tab => "tab",
            egui::Key::Enter => "enter",
            egui::Key::Backspace => "backspace",
            egui::Key::Space => "space",
            egui::Key::ArrowUp => "up",
            egui::Key::ArrowDown => "down",
            egui::Key::ArrowLeft => "left",
            egui::Key::ArrowRight => "right",
            egui::Key::Backtick => "grave",
            egui::Key::Backslash => "backslash",
            egui::Key::OpenBracket => "bracketleft",
            egui::Key::CloseBracket => "bracketright",
            egui::Key::Semicolon => "semicolon",
            egui::Key::Quote => "apostrophe",
            egui::Key::Comma => "comma",
            egui::Key::Period => "period",
            egui::Key::Slash => "slash",
            egui::Key::Minus => "minus",
            egui::Key::Equals => "equals",
            egui::Key::F1 => "f1",
            egui::Key::F2 => "f2",
            egui::Key::F3 => "f3",
            egui::Key::F4 => "f4",
            egui::Key::F5 => "f5",
            egui::Key::F6 => "f6",
            egui::Key::F7 => "f7",
            egui::Key::F8 => "f8",
            egui::Key::F9 => "f9",
            egui::Key::F10 => "f10",
            egui::Key::F11 => "f11",
            egui::Key::F12 => "f12",
            egui::Key::A => "a",
            egui::Key::B => "b",
            egui::Key::C => "c",
            egui::Key::D => "d",
            egui::Key::E => "e",
            egui::Key::F => "f",
            egui::Key::G => "g",
            egui::Key::H => "h",
            egui::Key::I => "i",
            egui::Key::J => "j",
            egui::Key::K => "k",
            egui::Key::L => "l",
            egui::Key::M => "m",
            egui::Key::N => "n",
            egui::Key::O => "o",
            egui::Key::P => "p",
            egui::Key::Q => "q",
            egui::Key::R => "r",
            egui::Key::S => "s",
            egui::Key::T => "t",
            egui::Key::U => "u",
            egui::Key::V => "v",
            egui::Key::W => "w",
            egui::Key::X => "x",
            egui::Key::Y => "y",
            egui::Key::Z => "z",
            egui::Key::Num0 => "0",
            egui::Key::Num1 => "1",
            egui::Key::Num2 => "2",
            egui::Key::Num3 => "3",
            egui::Key::Num4 => "4",
            egui::Key::Num5 => "5",
            egui::Key::Num6 => "6",
            egui::Key::Num7 => "7",
            egui::Key::Num8 => "8",
            egui::Key::Num9 => "9",
            _ => return None,
        };
        // Ignore pure modifier presses
        if matches!(
            key,
            egui::Key::Escape
        ) {
            return None;
        }
        let mut parts = Vec::new();
        if mods.ctrl {
            parts.push("ctrl");
        }
        if mods.alt {
            parts.push("alt");
        }
        if mods.shift {
            parts.push("shift");
        }
        if mods.command {
            parts.push("super");
        }
        parts.push(k);
        Some(parts.join("+"))
    }

    /// The question behind the top bar's "Apply global to all", and the work when it is answered yes.
    fn apply_all_window(&mut self, ctx: &egui::Context) {
        if !self.confirm_apply_all {
            return;
        }
        let n = self.entries.len();
        let (mut go, mut cancel) = (false, false);
        egui::Window::new("Apply global settings to all games")
            .collapsible(!self.pad_active) // the collapse button and title bar are dead stops for a controller
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(format!(
                    "This gives all {n} games the global defaults from Settings: FPS limit, ReShade / vkBasalt method, upscaler, tweaks and OptiScaler.ini options."
                ));
                ui.label(
                    RichText::new("Per-game changes will be replaced.")
                        .small()
                        .weak(),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(format!("Apply to {n} games")).clicked() {
                        go = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel || go {
            self.confirm_apply_all = false;
        }
        if go {
            self.apply_global_to_all();
        }
    }

    /// Passes a change of the global settings on to the games, leaving what was changed per game. Waits until
    /// a drag or typing has ended, so the values in between don't sweep games along.
    fn follow_global_changes(&mut self, ctx: &egui::Context) {
        let Some(old) = self.last_defaults.clone() else {
            self.last_defaults = Some(self.settings.data.defaults.clone());
            return;
        };
        if old == self.settings.data.defaults || ctx.input(|i| i.pointer.any_down()) || ctx.wants_keyboard_input() || self.entries.is_empty() {
            return;
        }
        self.last_defaults = Some(self.settings.data.defaults.clone());
        let keys: Vec<String> = self.entries.iter().map(|e| e.key()).collect();
        let dirs: std::collections::HashMap<String, std::path::PathBuf> = self.entries.iter().filter_map(|e| Some((e.key(), entry_dir(e)?))).collect();
        let changed = self.settings.follow_defaults(&old, &keys, &|key, prev, t| {
            let dir = dirs.get(key);
            // an injected upscaler only suits games that ship a DLSS / FSR / XeSS library
            if t.upscaler != prev.upscaler && t.upscaler.needs_bgmod() && !dir.is_some_and(|d| crate::support::has_upscaler_lib(d)) {
                t.upscaler = prev.upscaler;
                t.opti = prev.opti.clone();
            } else if t.opti != prev.opti {
                if let Some(d) = dir {
                    crate::optiini::keep_hand_edits(&prev.opti, &mut t.opti, d);
                }
            }
        });
        if let Err(e) = self.settings.save() {
            self.say(format!("Could not save settings: {e}"));
            return;
        }
        for (key, prev) in &changed {
            let t = self.settings.toggles_for(key);
            if (t.fps != prev.fps || t.fps_method != prev.fps_method || t.vsync != prev.vsync || t.graph != prev.graph) && settings::write_mangohud_for(key, &t).is_err() {
                self.say("Could not write an FPS limit file");
            }
        }
        self.steam_sync_at = Some(Instant::now());
    }

    /// Starts "apply global to all". An injected upscaler only suits games that ship a DLSS / FSR /
    /// XeSS library, and looking through the game folders takes a while, so that runs in the background.
    fn apply_global_to_all(&mut self) {
        if self.support_job.is_some() {
            self.say("Still looking through the game folders…");
            return;
        }
        if !self.settings.data.defaults.upscaler.needs_bgmod() {
            self.finish_apply_global(None);
            return;
        }
        let games: Vec<(String, Option<std::path::PathBuf>)> = self.entries.iter().map(|e| (e.key(), entry_dir(e))).collect();
        let (tx, rx) = mpsc::channel();
        let c = self.ctx.clone();
        std::thread::spawn(move || {
            let found: std::collections::BTreeSet<String> = games
                .into_iter()
                .filter(|(_, dir)| dir.as_deref().is_some_and(crate::support::has_upscaler_lib))
                .map(|(key, _)| key)
                .collect();
            let _ = tx.send(found);
            c.request_repaint();
        });
        self.support_job = Some(rx);
        self.say("Looking for the games that have a DLSS / FSR / XeSS library…");
    }

    /// `found`: the games with an upscaler library (None = the global upscaler needs none).
    fn finish_apply_global(&mut self, found: Option<std::collections::BTreeSet<String>>) {
        let keys: Vec<String> = self.entries.iter().map(|e| e.key()).collect();
        let changed = self.settings.apply_defaults_to(&keys, &|k| found.as_ref().is_none_or(|f| f.contains(k)));
        if let Err(e) = self.settings.save() {
            self.say(format!("Could not save settings: {e}"));
            return;
        }
        // Per-game MangoHud limit files, the same way a change in the game's own panel writes them.
        let mut failed = 0;
        for (key, prev) in &changed {
            let t = self.settings.toggles_for(key);
            if (t.fps != prev.fps || t.fps_method != prev.fps_method || (t.vsync != prev.vsync || t.graph != prev.graph)) && settings::write_mangohud_for(key, &t).is_err() {
                failed += 1;
            }
        }
        self.steam_sync_at = Some(Instant::now());
        let mut msg = format!("Global settings applied: {} of {} games changed, the rest already matched", changed.len(), keys.len());
        if let Some(f) = &found {
            let skipped = keys.iter().filter(|k| !f.contains(*k)).count();
            if skipped > 0 {
                msg.push_str(&format!(" · {skipped} without a DLSS / FSR / XeSS library didn't get the {}", self.settings.data.defaults.upscaler.label()));
            }
        }
        if failed > 0 {
            msg.push_str(&format!(" · {failed} FPS limit file(s) could not be written"));
        }
        self.say(msg);
    }

    /// A text field + Capture button for one keyboard hotkey. True when the text changed.
    fn key_hotkey_row(&mut self, ui: &mut egui::Ui, slot: KeySlot) -> bool {
        let mut dirty = false;
        ui.horizontal(|ui| {
            let text = match slot {
                KeySlot::Suspend => &mut self.settings.data.suspend_hotkey,
                KeySlot::Window => &mut self.settings.data.window_hotkey,
                KeySlot::VolUp => &mut self.settings.data.volume_up_hotkey,
                KeySlot::VolDown => &mut self.settings.data.volume_down_hotkey,
                KeySlot::VolMute => &mut self.settings.data.volume_mute_hotkey,
                KeySlot::MangoHud => &mut self.settings.data.mangohud_hotkey,
            };
            if ui.add(egui::TextEdit::singleline(text).desired_width(150.0)).changed() {
                dirty = true;
            }
            if self.capture_key == Some(slot) {
                if ui.button("Press a key… (Esc cancel)").clicked() {
                    self.capture_key = None;
                }
            } else if ui.button("Capture").on_hover_text("Click, then press the key or combo (e.g. Pause, Ctrl+Alt+S).").clicked() {
                self.capture_key = Some(slot);
                self.say("Press the key (Esc to cancel)…");
            }
            let (label, reset) = match slot {
                KeySlot::Suspend => ("Reset", "ctrl+alt+s"),
                KeySlot::Window => ("Reset", hotkey::DEFAULT_WINDOW),
                KeySlot::VolUp => ("Reset", settings::DEFAULT_VOL_UP),
                KeySlot::VolDown => ("Reset", settings::DEFAULT_VOL_DOWN),
                KeySlot::VolMute => ("Reset", settings::DEFAULT_VOL_MUTE),
                KeySlot::MangoHud => ("Reset", settings::DEFAULT_MANGOHUD_HOTKEY),
            };
            if ui.button(label).clicked() {
                match slot {
                    KeySlot::Suspend => self.settings.data.suspend_hotkey = reset.into(),
                    KeySlot::Window => self.settings.data.window_hotkey = reset.into(),
                    KeySlot::VolUp => self.settings.data.volume_up_hotkey = reset.into(),
                    KeySlot::VolDown => self.settings.data.volume_down_hotkey = reset.into(),
                    KeySlot::VolMute => self.settings.data.volume_mute_hotkey = reset.into(),
                    KeySlot::MangoHud => self.settings.data.mangohud_hotkey = reset.into(),
                }
                dirty = true;
            }
        });
        dirty
    }

    /// The controller combo of one action: what it is, Capture, Clear.
    fn pad_hotkey_row(&mut self, ui: &mut egui::Ui, slot: PadSlot) {
        let current = match slot {
            PadSlot::Suspend => self.settings.data.pad_hotkey_suspend.clone(),
            PadSlot::Window => self.settings.data.pad_hotkey_window.clone(),
            PadSlot::VolUp => self.settings.data.pad_hotkey_vol_up.clone(),
            PadSlot::VolDown => self.settings.data.pad_hotkey_vol_down.clone(),
            PadSlot::VolMute => self.settings.data.pad_hotkey_vol_mute.clone(),
        };
        ui.horizontal(|ui| {
            let recording = self.capture_pad.as_ref().filter(|c| c.slot == slot).map(|c| c.peak);
            if let Some(peak) = recording {
                let held = if peak == 0 { "Hold the buttons, then let go…".to_string() } else { pad::label(&pad::format(peak)) };
                ui.label(RichText::new(held).strong());
                if ui.button("Cancel").clicked() {
                    self.cancel_captures();
                }
                return;
            }
            ui.label(RichText::new(pad::label(&current)).strong());
            let can = self.pad.connected() > 0 && self.capture_pad.is_none();
            if ui
                .add_enabled(can, egui::Button::new("Capture"))
                .on_hover_text("Click, hold the buttons of the combo, then let go. Needs a connected controller.")
                .clicked()
            {
                self.capture_key = None;
                self.capture_pad = Some(PadCapture { slot, peak: 0, started: Instant::now() });
                self.pad.set_capture(true);
            }
            if !current.is_empty() && ui.button("Clear").clicked() {
                self.set_pad_combo(slot, String::new());
            }
        });
    }

    /// The Guide button warning and the Select + Start alternative, under the overlay's controller hotkey.
    /// True when the combo was changed here.
    pub(super) fn guide_notes(&mut self, ui: &mut egui::Ui) -> bool {
        let amber = Color32::from_rgb(240, 160, 50);
        ui.colored_label(amber, "Warning: Steam also uses the Guide button. For Guide to open this overlay properly, switch these off in Steam:");
        ui.label("• Settings → Controller: \"Guide Button Focuses Steam\"");
        ui.label("• Settings → Controller: \"Enable Guide Button Chords\"");
        ui.label("• Settings → In Game: \"Enable the Steam Overlay while in-game\", if Steam's overlay still opens on Guide");
        ui.label("Or use Select + Start, which needs no Steam changes.");
        let mut changed = false;
        ui.horizontal(|ui| {
            for (text, combo) in [("Use Guide", "Guide"), ("Use Select + Start", "Back+Start")] {
                if ui.selectable_label(self.settings.data.pad_hotkey_window == combo, text).clicked() {
                    self.set_pad_combo(PadSlot::Window, combo.to_string());
                    changed = true;
                }
            }
        });
        changed
    }

    /// Close the per-game tool windows and open Settings on the given tab.
    fn open_global_settings(&mut self, page: SetPage) {
        self.tool_open = None;
        self.fps_open = None;
        self.trainer_open = None;
        self.settings_sel = SetSel::Page(page);
        self.settings_open = true;
    }

    /// Takes the next key press while a keyboard hotkey is being recorded.
    fn poll_key_capture(&mut self, ctx: &egui::Context) {
        if let Some(slot) = self.capture_key {
            let mut got = None;
            ctx.input(|i| {
                for ev in &i.events {
                    if let egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } = ev
                    {
                        if *key == egui::Key::Escape {
                            got = Some(None);
                            break;
                        }
                        if let Some(text) = Self::egui_key_to_hotkey_text(*key, *modifiers) {
                            got = Some(Some(text));
                            break;
                        }
                    }
                }
            });
            if let Some(opt) = got {
                self.capture_key = None;
                if let Some(text) = opt {
                    if hotkey::parse(&text).is_ok() {
                        match slot {
                            KeySlot::Suspend => self.settings.data.suspend_hotkey = text.clone(),
                            KeySlot::Window => self.settings.data.window_hotkey = text.clone(),
                            KeySlot::VolUp => self.settings.data.volume_up_hotkey = text.clone(),
                            KeySlot::VolDown => self.settings.data.volume_down_hotkey = text.clone(),
                            KeySlot::VolMute => self.settings.data.volume_mute_hotkey = text.clone(),
                            KeySlot::MangoHud => self.settings.data.mangohud_hotkey = text.clone(),
                        }
                        let _ = self.settings.save();
                        self.say(format!("Hotkey set to {text}"));
                    } else {
                        self.say(format!("Could not use that key: {text}"));
                    }
                } else {
                    self.say("Hotkey capture cancelled");
                }
            }
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        let mut dirty = false;
        let mut scan_now = false;
        self.poll_key_capture(ctx);
        let mut say_dl = false;
        let mut open_setup = false;
        let mut rs_msg: Option<String> = None;
        let mut close = false;
        self.settings_heads.clear();
        self.settings_close.set(None);

        let screen = ctx.content_rect().size();
        egui::Window::new("Settings")
            .collapsible(!self.pad_active) // the collapse button and title bar are dead stops for a controller
            .open(&mut open)
            .default_size([920.0_f32.min(screen.x - 40.0), 620.0_f32.min(screen.y - 80.0)])
            .min_width(640.0_f32.min(screen.x - 40.0))
            .min_height(380.0_f32.min(screen.y - 80.0))
            .max_size(screen - vec2(24.0, 48.0))
            .resizable(true)
            .show(ctx, |ui| {
                // Footer: one button, bottom right. Every change is saved the moment it is made.
                egui::TopBottomPanel::bottom("settings_footer")
                    .frame(egui::Frame::new().fill(pal().bar).inner_margin(egui::Margin::symmetric(12, 10)))
                    .show_inside(ui, |ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let close_btn = ui.add(egui::Button::new("Close").min_size(vec2(84.0, 30.0)));
                            self.settings_close.set(Some(close_btn.id)); // where RT lands
                            if close_btn.clicked() {
                                close = true;
                            }
                        });
                    });
                // Left: the tree of tabs, like Playnite's add-on settings.
                egui::SidePanel::left("settings_nav")
                    .resizable(false)
                    .exact_width((ui.available_width() * 0.28).clamp(180.0, 240.0))
                    .frame(egui::Frame::new().fill(pal().panel).inner_margin(egui::Margin::symmetric(8, 10)))
                    .show_inside(ui, |ui| {
                        egui::ScrollArea::vertical().id_salt("settings_nav_scroll").auto_shrink([false, false]).show(ui, |ui| {
                            self.settings_nav(ui);
                            follow_focus(ui);
                        });
                    });
                // Right: the chosen tab.
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().fill(pal().panel).inner_margin(egui::Margin::symmetric(22, 14)))
                    .show_inside(ui, |ui| {
                        if let SetSel::Page(p) = self.settings_sel {
                            self.settings_sel = SetSel::Group(settings_page_info(p).0);
                            self.settings_section = Some(p);
                            self.settings_focus = Some(p);
                        }
                        let sel = self.settings_sel;
                        let gi = match sel {
                            SetSel::Group(g) => g,
                            SetSel::Page(p) => settings_page_info(p).0,
                        };
                        egui::ScrollArea::vertical().id_salt(("settings_page", sel, self.settings_section)).auto_shrink([false, false]).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 8.0;
                            let page = self.settings_section.filter(|p| settings_page_info(*p).0 == gi).unwrap_or(SETTINGS_TREE[gi].pages[0].0);
                            self.settings_section = Some(page);
                            let label = SETTINGS_TREE[gi].pages.iter().find(|(q, _, _)| *q == page).map(|t| t.1).unwrap_or("");
                            if self.settings_focus.take().is_some() {
                                ui.scroll_to_cursor(Some(Align::TOP));
                            }
                            // Playnite-style group box: a header bar with an accent stripe, then the body.
                            style_settings_page(ui);
                            page_heading(ui, label);
                            egui::Frame::new()
                                .inner_margin(egui::Margin::symmetric(2, 0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.spacing_mut().item_spacing.y = 9.0;
                                    {
                                match page {
                                    SetPage::Monitors => {

                let mut changed = false;
                ui.horizontal_wrapped(|ui| {
                    ui.label("Limit by:");
                    for (u, l) in [(settings::LimitUnit::Fps, "FPS"), (settings::LimitUnit::FrameTime, "Frametime (ms)")] {
                        if ui.selectable_label(self.settings.data.limit_unit == u, l).clicked() && self.settings.data.limit_unit != u {
                            self.settings.data.limit_unit = u;
                            dirty = true;
                        }
                    }
                });
                let ft = self.settings.data.limit_unit == settings::LimitUnit::FrameTime;
                let unit = if ft { "ms" } else { "FPS" };
                let mut mons = crate::monitors::cached();
                ui.horizontal_wrapped(|ui| {
                    ui.label("Detected monitors:");
                    if ui.button("Refresh monitors").clicked() {
                        mons = crate::monitors::refresh();
                        changed = true;
                        note(format!("Monitors refreshed ({} found)", mons.len()));
                    }
                });
                if mons.iter().all(|m| m.rates.is_empty()) {
                    ui.colored_label(Color32::from_rgb(240, 160, 50), "No refresh rate detected (xrandr is missing?). Install xorg-xrandr (it also works under Wayland through XWayland), or type the refresh rate below: the presets are built from it.");
                }
                if mons.len() > 1 {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Preferred monitor for games:");
                        let cur = crate::monitors::preferred(&mons, &self.settings.data.preferred_monitor).map(|m| m.name.clone()).unwrap_or_default();
                        egui::ComboBox::from_id_salt("pref_mon").selected_text(cur).show_ui(ui, |ui| {
                            for m in &mons {
                                if ui.selectable_label(self.settings.data.preferred_monitor == m.name, &m.name).clicked() {
                                    self.settings.data.preferred_monitor = m.name.clone();
                                    changed = true;
                                }
                            }
                        });
                    });
                }
                for m in &mons {
                    let mut cfg = self.settings.data.monitor_cfg.get(&m.name).cloned().unwrap_or_default();
                    let before = cfg.clone();
                    egui::CollapsingHeader::new(&m.name).id_salt(("mon", &m.name)).default_open(mons.len() == 1).show(ui, |ui| {
                        // Display type, independent for every monitor.
                        ui.label(RichText::new("Display type").strong());
                        let mut auto = cfg.fixed_refresh.is_none();
                        let mut fixed = crate::monitors::is_fixed(&cfg, m);
                        ui.horizontal_wrapped(|ui| {
                            let a = ui.radio_value(&mut fixed, false, "VRR (FreeSync / G-Sync)").changed();
                            let b = ui.radio_value(&mut fixed, true, "Fixed refresh").changed();
                            if a || b {
                                cfg.fixed_refresh = Some(fixed);
                                auto = false;
                            }
                        });
                        if toggle_row(ui, &mut auto, "Detect automatically").changed() {
                            cfg.fixed_refresh = if auto { None } else { Some(fixed) };
                        }
                        let det = match m.vrr {
                            Some(true) => "Detected: VRR (vrr_capable = 1)",
                            Some(false) => "Detected: fixed refresh (vrr_capable = 0)",
                            None => "Detected: the display server doesn't report VRR, treated as fixed refresh",
                        };
                        ui.label(RichText::new(det).small().weak());
                        let modes = if m.rates.is_empty() {
                            "Refresh modes: not detected".to_string()
                        } else {
                            format!("Refresh modes: {} Hz", m.rates.iter().map(|r| settings::format_fps(*r)).collect::<Vec<_>>().join(" / "))
                        };
                        ui.label(RichText::new(modes).small().weak());
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Refresh rate (Hz), 0 = detected:");
                            ui.add(egui::DragValue::new(&mut cfg.hz_override).range(0.0..=1000.0).speed(0.01).max_decimals(3));
                        });
                        let hz = crate::monitors::effective_hz(&cfg, m);
                        if crate::monitors::is_fixed(&cfg, m) {
                            ui.add_space(4.0);
                            ui.label(RichText::new("Preset buttons").strong());
                            toggle_row(ui, &mut cfg.match_presets, "Match presets to refresh rate (Hz, Hz/2, Hz/3 … down to 28 FPS)");
                            if cfg.match_presets {
                                ui.indent(("mon_opts", &m.name), |ui| {
                                    toggle_row(ui, &mut cfg.all_modes, "Use all refresh modes");
                                    toggle_row(ui, &mut cfg.low_lag, "Low-lag VSync (each preset 0.01 FPS below the exact step)");
                                    if toggle_row(ui, &mut self.settings.data.keep_own_presets, "Also keep my own presets (merged with these)").changed() {
                                        changed = true;
                                    }
                                    let p = crate::monitors::presets_for_rates(&crate::monitors::preset_rates(&cfg, m), cfg.low_lag);
                                    let txt = if p.is_empty() {
                                        "no preset reaches 28 FPS (or the refresh rate is unknown)".to_string()
                                    } else {
                                        p.iter().rev().map(|v| crate::monitors::fmt_limit(*v, ft)).collect::<Vec<_>>().join(" / ") + " " + unit
                                    };
                                    ui.label(RichText::new(txt).small().weak());
                                });
                            }
                        } else {
                            ui.add_space(4.0);
                            if hz <= 0.0 {
                                ui.label("VRR-safe cap: refresh rate not detected");
                            } else {
                                let cap = crate::monitors::vrr_safe_cap(hz);
                                toggle_row(ui, &mut cfg.vrr_cap_preset, "Add the VRR-safe cap as a preset button (highest refresh mode)");
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(format!("VRR-safe cap: {} {unit} ({} Hz)", crate::monitors::fmt_limit(cap, ft), settings::format_fps(hz)));
                                    if ui.button("Use for all games").on_hover_text("Sets the limit for all games").clicked() {
                                        self.settings.data.defaults.fps = Some(cap);
                                        dirty = true;
                                        note(format!("FPS limit for all games set to {}", crate::monitors::fmt_limit(cap, ft)));
                                    }
                                });
                            }
                        }
                    });
                    if cfg != before {
                        self.settings.data.monitor_cfg.insert(m.name.clone(), cfg);
                        changed = true;
                    }
                }
                if changed {
                    crate::monitors::rebuild_matched(&mut self.settings.data);
                    dirty = true;
                }

                                    }
                                    SetPage::Sidebar => {
                                        dirty |= self.sidebar_settings(ui);
                                    }
                                    SetPage::Startup => {

                let mut startup_changed = false;
                startup_changed |= toggle_row(ui, &mut self.settings.data.autostart, "Open Morpheus automatically when you log in")
                    .on_hover_text("Adds ~/.config/autostart/morpheus.desktop")
                    .changed();
                ui.add_enabled_ui(self.settings.data.autostart, |ui| {
                    ui.indent("autostart_min", |ui| {
                        startup_changed |= toggle_row(ui, &mut self.settings.data.start_minimized, "At login, open minimized to the taskbar")
                            .on_hover_text("Only for the login start; opening Morpheus yourself shows the window as usual")
                            .changed();
                    });
                });
                dirty |= toggle_row(ui, &mut self.settings.data.start_in_tray, "Always open hidden in the system tray")
                    .on_hover_text("Morpheus starts hidden; click the tray icon to show it")
                    .changed();
                dirty |= toggle_row(ui, &mut self.settings.data.close_to_tray, "Closing the window keeps Morpheus running in the tray")
                    .on_hover_text("Quit from the tray icon's menu")
                    .changed();
                if startup_changed {
                    dirty = true;
                    if let Err(e) = crate::autostart::sync(self.settings.data.autostart, self.settings.data.start_minimized) {
                        self.toast = Some((format!("Autostart failed: {e}"), Instant::now()));
                    }
                }

                
                                    }
                                    SetPage::Steam => {

                if ui
                    .button("Restart Steam")
                    .on_hover_text("steam -shutdown, then start Steam again after a few seconds")
                    .clicked()
                {
                    self.restart_steam();
                }

                let gone = crate::favs::removed::count();
                if gone > 0 && ui.button(format!("Restore removed games ({gone})")).clicked() {
                    crate::favs::removed::clear();
                    self.rebuild();
                    self.start_scan();
                }
                if toggle_row(ui, &mut self.settings.data.show_uninstalled, "Show uninstalled Steam games")
                    .changed()
                {
                    dirty = true;
                    self.rebuild();
                    self.start_scan();
                }
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(RichText::new("Instant Play").strong());

                        dirty |= toggle_row(ui, &mut self.settings.data.instant_play, "Instant Play for Steam games").changed();
                        dirty |= toggle_row(ui, &mut self.settings.data.instant_after_first_run, "Only after a game's first run")
                            .on_hover_text("A game that has never been run (not through Steam, not through Morpheus) starts the normal way once, so Steam can set it up (its Proton prefix, redistributables, cloud sync). Every run after that is an Instant Play.")
                            .changed();
                let mut compat_changed = false;
                let mut compat_force = false;
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(RichText::new("Morpheus compatibility tool (Steam games)").strong());
                if toggle_row(ui, &mut self.settings.data.compat_tool, "Use the Morpheus compatibility tool instead of launch options")
                    .changed()
                {
                    dirty = true;
                    compat_changed = true;
                }
                if self.settings.data.compat_tool {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Reinstall").on_hover_text("Rewrite the tool's files in Steam's compatibilitytools.d").clicked() {
                            compat_changed = true;
                            note("Reinstalling the Morpheus compatibility tool…");
                        }
                        if ui
                            .button("Use for all games")
                            .on_hover_text("Make Steam run every game through the Morpheus tool: \"Run other titles with\" and each game set to a Proton. A running Steam is closed and started again for you")
                            .clicked()
                        {
                            compat_force = true;
                            note("Making Steam run every game through the Morpheus tool…");
                        }
                    });
                    let state = if crate::memo::get("compat", std::time::Duration::from_secs(3), crate::compat::is_installed) {
                        "Installed. In Steam: Settings → Compatibility → Run other titles with → Morpheus (restart Steam once so it shows up). A game with its own compatibility tool chosen in Steam keeps that one."
                    } else {
                        "Not installed yet."
                    };
                    ui.label(RichText::new(state).small().weak());
                }
                if self.settings.data.compat_tool || crate::memo::get("compat", std::time::Duration::from_secs(3), crate::compat::is_installed) {
                    // two clicks: games that Steam has set to this tool stop starting once it is gone
                    let ask = egui::Id::new("compat_remove_ask");
                    let asked = ui.data(|d| d.get_temp::<bool>(ask)).unwrap_or(false);
                    let label = if asked { "Click again to remove" } else { "Remove" };
                    let button = ui.button(label).on_hover_text("Delete the Morpheus tool from Steam and go back to launch options. Game saves are not touched");
                    if asked {
                        ui.label(RichText::new("Games set to Proton-Morpheus in Steam won't start until you pick another tool for them.").small());
                    }
                    if button.clicked() {
                        ui.data_mut(|d| d.insert_temp(ask, !asked));
                        if asked {
                            match crate::compat::uninstall() {
                                Ok(()) => {
                                    self.settings.data.compat_tool = false;
                                    compat_changed = true;
                                    dirty = true;
                                    note("Morpheus tool removed. Restart Steam and pick another tool under Settings → Compatibility");
                                }
                                Err(e) => note(&format!("Could not remove the tool: {e}")),
                            }
                        }
                    }
                }
                if compat_changed {
                    let _ = self.settings.save();
                    self.compat_install();
                }
                if compat_force {
                    self.compat_install();
                    let c = ui.ctx().clone();
                    self.compat_force_all(&c);
                }
                                    }
                                    SetPage::SteamCompat => {

                let mut browse_msg: Option<String> = None;
                let mut compat_changed = false;
                ui.label(RichText::new("Proton for Windows games").strong());
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Proton:");
                        let current = if self.settings.data.compat_proton.is_empty() {
                            "Automatic".to_string()
                        } else {
                            std::path::Path::new(&self.settings.data.compat_proton).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                        };
                        egui::ComboBox::from_id_salt("compat_proton").selected_text(current).show_ui(ui, |ui| {
                            if ui.selectable_label(self.settings.data.compat_proton.is_empty(), "Automatic (the one Steam uses for the game)").clicked() {
                                self.settings.data.compat_proton.clear();
                                dirty = true;
                                compat_changed = true;
                            }
                            let mut list = crate::compat::installed_protons();
                            let cur = std::path::PathBuf::from(&self.settings.data.compat_proton);
                            if !self.settings.data.compat_proton.is_empty() && !list.contains(&cur) && crate::compat::is_proton(&cur) {
                                list.insert(0, cur); // a Proton picked by hand, outside the usual folders
                            }
                            for p in list {
                                let path = p.to_string_lossy().into_owned();
                                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                                if ui.selectable_label(self.settings.data.compat_proton == path, name).clicked() {
                                    self.settings.data.compat_proton = path;
                                    dirty = true;
                                    compat_changed = true;
                                }
                            }
                        });
                        if ui
                            .button("Browse…")
                            .on_hover_text("Pick any Proton folder (GE-Proton, proton-cachyos, a build you unpacked yourself). It must contain `proton` and `toolmanifest.vdf`")
                            .clicked()
                        {
                            if let Some(path) = pick_path(true, "Proton folder (has `proton` and toolmanifest.vdf)") {
                                let pb = std::path::PathBuf::from(library::expand_tilde(path.trim()));
                                if crate::compat::is_proton(&pb) {
                                    self.settings.data.compat_proton = pb.to_string_lossy().into_owned();
                                    dirty = true;
                                    compat_changed = true;
                                } else {
                                    browse_msg = Some("That folder isn't a Proton: it needs `proton` and `toolmanifest.vdf` inside".into());
                                }
                            }
                        }
                    });
                if let Some(m) = browse_msg.take() {
                    self.say(m);
                }
                if compat_changed {
                    let _ = self.settings.save();
                    self.compat_install();
                }


                    
                                    }
                                    SetPage::GpuBooster => crate::gpubooster::ui(ui),
                                    SetPage::DriveSleep => crate::drivesleep::ui(ui),
                                    SetPage::SteamLaunchOption => {

                let mut direct_action: Option<bool> = None;
                ui.label(RichText::new("Most people don't need this.").strong());
                if ui
                    .add(egui::TextEdit::singleline(&mut self.settings.data.steam_direct).hint_text("Insert your command").desired_width(f32::INFINITY))
                    .changed()
                {
                    dirty = true;
                }
                if toggle_row(ui, &mut self.settings.data.steam_direct_overwrite, "Also replace launch options a game already has")
                    .changed()
                {
                    dirty = true;
                }
                ui.add_enabled_ui(!crate::compatmap::busy(), |ui| ui.horizontal_wrapped(|ui| {
                    if ui.button("Apply to all games").on_hover_text("Writes this launch option into Steam for every game in the library. An open Steam is restarted, which also closes a running Steam game").clicked() {
                        direct_action = Some(true);
                    }
                    if ui.button("Remove from all games").on_hover_text("Clears it from every game whose launch options are exactly this. An open Steam is restarted, which also closes a running Steam game").clicked() {
                        direct_action = Some(false);
                    }
                }));
                if crate::compatmap::busy() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Working on Steam\u{2026}");
                    });
                }
                if let Some(add) = direct_action {
                    self.apply_steam_direct(add);
                }


                    
                                    }
                                    SetPage::LocalGames => {

                        let mut remove: Option<usize> = None;
                        for (i, f) in self.settings.data.game_folders.iter().enumerate() {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(f);
                                if ui.button("Remove").clicked() {
                                    remove = Some(i);
                                }
                            });
                        }
                        if let Some(i) = remove {
                            self.settings.data.game_folders.remove(i);
                            dirty = true;
                        }
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Add folder…").clicked() {
                                if let Some(p) = pick_path(true, "Pick a folder with your games") {
                                    let p = p.trim().to_string();
                                    if !p.is_empty() && !self.settings.data.game_folders.contains(&p) {
                                        self.settings.data.game_folders.push(p);
                                        dirty = true;
                                        scan_now = true;
                                    }
                                }
                            }
                            if ui.button("Scan now").clicked() {
                                scan_now = true;
                            }
                            if ui
                                .button("Forget scan history")
                                .on_hover_text("Games you removed are not added again by a scan. This lets the next scan find them again.")
                                .clicked()
                            {
                                localadd::clear_history(&localadd::history_path());
                                self.say("Scan history cleared");
                            }
                        });
                        dirty |= toggle_row(ui, &mut self.settings.data.scan_on_start, "Scan these folders when Morpheus starts").changed();
                        dirty |= toggle_row(ui, &mut self.settings.data.fetch_metadata, "Download game info and covers for local games")
                            .on_hover_text("From Steam's public store: description, developer, genres, release date, cover. Only the game's name is sent (through curl).")
                            .changed();
                        dirty |= toggle_row(ui, &mut self.settings.data.meta_background, "Download info in the background for all games")
                            .on_hover_text("One game every two seconds, for every game without a description. Pauses while a game is running. Cancel on the bar turns this off.")
                            .changed();
                        let left = self.background_left();
                        ui.label(RichText::new(if left == 0 { "Every game has its info (or was already tried this run).".to_string() } else { format!("{left} games left to download") }).small().weak());
                        ui.add_space(6.0);
                        dirty |= toggle_row(ui, &mut self.settings.data.recomp_import, "Import installed RecompLauncher games")
                            .on_hover_text("New games are added when Morpheus starts and on Rescan. A game you remove stays removed until you press Import now.")
                            .changed();
                        dirty |= toggle_row(ui, &mut self.settings.data.recomp_prune, "Remove games uninstalled in RecompLauncher")
                            .changed();
                        ui.horizontal_wrapped(|ui| {
                            ui.label("RecompLauncher data folder:");
                            dirty |= ui
                                .add(egui::TextEdit::singleline(&mut self.settings.data.recomp_library_path).hint_text("default (~/.local/share/com.recomplauncher.app)").desired_width(280.0_f32.min(ui.available_width() - 90.0).max(80.0)))
                                .changed();
                            if ui.button("Pick…").clicked() {
                                if let Some(p) = pick_path(true, "Pick RecompLauncher's data folder (the one with library.json)") {
                                    self.settings.data.recomp_library_path = p.trim().to_string();
                                    dirty = true;
                                }
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Import now").on_hover_text("Adds every installed RecompLauncher game Morpheus doesn't have, including ones you removed").clicked() {
                                self.import_recomp(true, true);
                            }
                            if ui.button("Forget import history").on_hover_text("Lets the automatic import add games you removed again").clicked() {
                                recomp::clear_seen();
                                self.say("RecompLauncher import history cleared");
                            }
                        });
                                    }
                                    SetPage::Heroic => {
                        ui.label(RichText::new("Epic Games and GOG (Heroic)").strong());
                        dirty |= toggle_row(ui, &mut self.settings.data.heroic_import, "Import my Heroic games").changed();
                        if ui.button("Import now").clicked() {
                            self.start_heroic_import(true);
                        }
                        ui.label(RichText::new("Epic and GOG achievements are experimental and may not work with every game.").small().weak());
                                    }
                                    SetPage::Emulators => {
                        if !self.settings.data.emu_roms_path.trim().is_empty() {
                            let old = std::mem::take(&mut self.settings.data.emu_roms_path);
                            if !self.settings.data.emu_rom_folders.contains(&old) {
                                self.settings.data.emu_rom_folders.insert(0, old);
                            }
                            dirty = true;
                        }
                        ui.label("ROM folders:");
                        let mut remove: Option<usize> = None;
                        for (i, f) in self.settings.data.emu_rom_folders.iter_mut().enumerate() {
                            ui.horizontal_wrapped(|ui| {
                                dirty |= ui.add(egui::TextEdit::singleline(f).desired_width(280.0_f32.min(ui.available_width() - 90.0).max(80.0))).changed();
                                if ui.button("Pick…").clicked() {
                                    if let Some(p) = pick_path(true, "Pick your ROM folder") {
                                        *f = p.trim().to_string();
                                        dirty = true;
                                    }
                                }
                                if ui.button("Remove").clicked() {
                                    remove = Some(i);
                                }
                            });
                        }
                        if let Some(i) = remove {
                            self.settings.data.emu_rom_folders.remove(i);
                            dirty = true;
                        }
                        if ui.button("Add folder…").clicked() {
                            if let Some(p) = pick_path(true, "Pick a ROM folder") {
                                let p = p.trim().to_string();
                                if !p.is_empty() && !self.settings.data.emu_rom_folders.contains(&p) {
                                    self.settings.data.emu_rom_folders.push(p);
                                    dirty = true;
                                }
                            }
                        }
                        if ui.button("Import ROMs").clicked() {
                            self.import_roms();
                        }
                        if let Some(m) = self.emulators.show(ui) {
                            self.say_popup(m);
                        }
                                    }
                                    SetPage::Artwork => {

                        ui.horizontal_wrapped(|ui| {
                            ui.label("API key:");
                            dirty |= ui.add(egui::TextEdit::singleline(&mut self.settings.data.sgdb_key).password(true).desired_width(260.0_f32.min(ui.available_width() - 90.0).max(80.0))).changed();
                        });
                        let sg = self.settings.data.art_source == "sgdb";
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Main source:");
                            if ui.selectable_label(!sg, "Steam").on_hover_text("Steam's own artwork first; SteamGridDB fills what Steam doesn't have (and local games)").clicked() {
                                self.settings.data.art_source = "steam".into();
                                dirty = true;
                            }
                            if ui.selectable_label(sg, "SteamGridDB").on_hover_text("SteamGridDB first; Steam's artwork is the fallback").clicked() {
                                self.settings.data.art_source = "sgdb".into();
                                dirty = true;
                            }
                        });
                        if self.settings.data.sgdb_key.trim().is_empty() {
                            ui.label(RichText::new("No key: SteamGridDB isn't used.").small().weak());
                        } else if ui.button("Fetch again for all games").on_hover_text("Forgets what was found (and what wasn't) and asks again as games come into view").clicked() {
                            let _ = std::fs::remove_dir_all(sgdb::cache_root());
                            self.sgdb_cache.borrow_mut().clear();
                            self.sgdb_queued.borrow_mut().clear();
                            self.sgdb_error_shown = false;
                        }
                    
                                    }
                                    SetPage::FpsLimit => {

                {
                    let presets: Vec<f64> = self.settings.shown_presets();
                    let d = &mut self.settings.data.defaults;
                    ui.horizontal_wrapped(|ui| {
                        if ui.selectable_label(d.fps.is_none(), "Off").clicked() {
                            d.fps = None;
                            dirty = true;
                        }
                        if ui.selectable_label(d.fps == Some(0.0), "Unlimited").clicked() {
                            d.fps = Some(0.0);
                            dirty = true;
                        }
                        for n in presets {
                            let selected = d.fps.map(|v| (v - n).abs() < 1e-6).unwrap_or(false);
                            if ui.selectable_label(selected, settings::format_fps(n)).clicked() {
                                d.fps = Some(n);
                                dirty = true;
                            }
                        }
                    });
                    if method_row(ui, &mut d.fps_method) {
                        dirty = true;
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label("VSync:");
                        for v in settings::Vsync::ALL {
                            if ui.selectable_label(d.vsync == v, v.label()).on_hover_text(v.hint()).clicked() {
                                d.vsync = v;
                                dirty = true;
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Frametime graph:");
                        for g in settings::HudGraph::ALL {
                            if ui.selectable_label(d.graph == g, g.label()).on_hover_text(g.hint()).clicked() {
                                d.graph = g;
                                dirty = true;
                            }
                        }
                    });
                }
                ui.add_space(8.0);
                ui.separator();
                ui.label(RichText::new("Preset buttons").strong());

                let mut remove_i = None;
                for (i, n) in self.settings.data.fps_presets.iter().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(settings::format_fps(*n));
                        if ui.button("×").clicked() {
                            remove_i = Some(i);
                        }
                    });
                }
                if let Some(i) = remove_i {
                    self.settings.data.fps_presets.remove(i);
                    dirty = true;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label("Add:");
                    ui.text_edit_singleline(&mut self.new_preset);
                    if ui.button("Add preset").clicked() {
                        if let Ok(v) = self.new_preset.trim().parse::<f64>() {
                            if v > 0.0 && !self.settings.data.fps_presets.iter().any(|x| (x - v).abs() < 1e-6) {
                                self.settings.data.fps_presets.push(v);
                                self.settings.data.fps_presets.sort_by(|a, b| a.partial_cmp(b).unwrap());
                                self.new_preset.clear();
                                dirty = true;
                            }
                        }
                    }
                    if ui.button("Reset list").clicked() {
                        self.settings.data.fps_presets = vec![30.0, 60.0, 120.0, 144.0, 165.0, 240.0];
                        dirty = true;
                    }
                });


                    
                                    }
                                    SetPage::Upscaler => {
let d = &mut self.settings.data.defaults;

                    card(ui, |ui| {
                        ui.label(RichText::new("Default upscaler").strong());
                        ui.horizontal_wrapped(|ui| {
                            let cur_up = d.upscaler;
                            for u in Upscaler::ALL.into_iter().filter(move |u| *u == cur_up || *u == Upscaler::HelixSr || crate::goverlay::upscaler_installed(*u)) {
                                if ui.selectable_label(d.upscaler == u, u.label()).clicked() {
                                    d.upscaler = u;
                                    dirty = true;
                                }
                            }
                        });
                    });
                    if d.upscaler.needs_bgmod() {
                        dirty |= opti_ini_ui(ui, "defaults", d.upscaler, &mut d.opti, None);
                    }
                    // HelixSR's own settings: on its tab only. The tab is always offered, so it can be installed there.
                    if self.settings.data.defaults.upscaler == Upscaler::HelixSr {
                        self.helixsr_options(ui, &mut dirty, true);
                    }
                                    }
                                    SetPage::UpscalerHotkeys => {
let k = &mut self.settings.data.keybinds;
if key_row(ui, "Menu", "Insert", &mut k.opti_menu, false) { dirty = true; }
                    if key_row(ui, "Frame generation on/off", "End", &mut k.opti_fg, false) { dirty = true; }
                
                                    }
                                    SetPage::ReshadeDefaults => {
let d = &mut self.settings.data.defaults;

                    let mut changed = toggle_row(ui, &mut d.reshade, "ReShade for all games").changed();
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Method:");
                        for m in ReshadeMethod::ALL {
                            if ui.selectable_label(d.reshade_method == m, m.label()).clicked() {
                                d.reshade_method = m;
                                changed = true;
                            }
                        }
                    });
                    if changed {
                        self.settings.reshade_for_all();
                        dirty = true;
                    }
                    let d = &mut self.settings.data.defaults;
                    if crate::memo::get("vkbasalt", std::time::Duration::from_secs(3), vulkan::layer_installed) {
                        ui.colored_label(Color32::from_rgb(120, 200, 140), "✔ vkBasalt is installed");
                    } else {
                        ui.colored_label(Color32::from_rgb(240, 160, 50), "vkBasalt is not installed");
                    }
                    if d.reshade_method == ReshadeMethod::Native {
                        crate::nativers::ui(ui);
                    } else if d.reshade_method != ReshadeMethod::Dll {
                        ui.label(RichText::new(crate::memo::get("layer", std::time::Duration::from_secs(3), vulkan::layer_status)).small().weak());
                    }
                    ui.separator();
                    vkbasalt_overlay_download_ui(ui);
                                    }
                                    SetPage::ReshadeLibrary => {
                    let tab_id = egui::Id::new("shader_library_tab");
                    let mut vk_tab = ui.data_mut(|d| d.get_temp::<bool>(tab_id).unwrap_or(false));
                    ui.horizontal_wrapped(|ui| {
                        if ui.selectable_label(!vk_tab, "ReShade").clicked() {
                            vk_tab = false;
                        }
                        if ui.selectable_label(vk_tab, "vkBasalt").clicked() {
                            vk_tab = true;
                        }
                    });
                    ui.data_mut(|d| d.insert_temp(tab_id, vk_tab));
                    ui.separator();
                    if vk_tab {
                        if let Some(m) = vkbasalt_library_ui(ui, &self.reshade_lib, &mut self.import_vk_path) {
                            rs_msg = Some(m);
                        }
                    } else {

                    let lib = self.reshade_lib.clone();
                    if lib.is_installed() {
                        ui.colored_label(
                            Color32::from_rgb(120, 200, 140),
                            format!("Library OK — version {}", lib.version().unwrap_or_else(|| "?".into())),
                        );
                    } else {
                        ui.colored_label(Color32::from_rgb(230, 170, 90), "Library not installed yet");
                    }
                    let missing = crate::memo::get("rs-tools", std::time::Duration::from_secs(3), reshade::missing_tools);
                    if !missing.is_empty() {
                        ui.label(RichText::new(format!("Need packages: {}", missing.join(", "))).small());
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(if lib.is_installed() { "Update ReShade library" } else { "Download ReShade library" }).clicked() {
                            reshade::start_download(lib.clone(), self.reshade_progress.clone(), lib.is_installed());
                            say_dl = true;
                        }
                        if let Some(sel) = self.selected.clone() {
                            if ui.button("Open ReShade setup for selected game").clicked() {
                                self.reshade_open = Some(sel);
                                self.settings_open = false;
                            }
                        }
                    });

                    if let Some(m) = reshade_library_ui(ui, &lib, &mut self.import_shader_path, &mut self.import_preset_path) {
                        rs_msg = Some(m);
                    }
                    }
                                    }
                                    SetPage::ReshadeHotkeys => {
let k = &mut self.settings.data.keybinds;
if key_row(ui, "Menu", "Home", &mut k.rs_menu, true) { dirty = true; }
                    if key_row(ui, "Effects on/off", "Scroll Lock", &mut k.rs_effects, true) { dirty = true; }
                    if key_row(ui, "Screenshot", "PrintScreen", &mut k.rs_screenshot, true) { dirty = true; }
                    if key_row(ui, "Reload effects", "none", &mut k.rs_reload, true) { dirty = true; }
                    if key_row(ui, "Next preset", "none", &mut k.rs_next_preset, true) { dirty = true; }
                    if key_row(ui, "Previous preset", "none", &mut k.rs_prev_preset, true) { dirty = true; }
                    
                                    }
                                    SetPage::Tweaks => {
                                        let intro = "The same toggles as a game's Tweaks window (GOverlay Tweaks / EnvVars), used for every game. A game's own panel still overrides these.";
                                        let d = &mut self.settings.data.defaults;
                                        dirty |= ui
                                            .checkbox(&mut d.mod_dlls_on, "WINEDLLOVERRIDES")
                                            .on_hover_text("At every launch, looks next to the game's exes and adds name=n,b to WINEDLLOVERRIDES for each mod DLL found. A game's own Tweaks window still overrides this.")
                                            .changed();
                                        dirty |= dll_bars(ui, &[], &mut d.mod_dlls_extra, &mut d.mod_dlls_off, None);
                                        ui.add_space(6.0);
                                        dirty |= tweaks_panel(ui, &mut d.tweaks, "global", intro);
                                    }
                                    SetPage::Suspend => {

                ui.label("Keyboard");
                if self.key_hotkey_row(ui, KeySlot::Suspend) { dirty = true; }
                ui.label("Controller");
                self.pad_hotkey_row(ui, PadSlot::Suspend);
                if toggle_row(ui, 
                        &mut self.settings.data.focus_game,
                        "Give the game the focus when it starts",
                    )
                    .on_hover_text("Fixes games that run badly until you press Alt+Tab once: for a few seconds after a launch Morpheus hands the keyboard focus to the game window (KDE Plasma built in, otherwise needs xdotool).")
                    .changed()
                {
                    dirty = true;
                }
                if toggle_row(ui, 
                        &mut self.settings.data.minimize_on_suspend,
                        "Minimize game windows when suspending",
                    )
                    .on_hover_text("Minimizes the game window before freezing it, and brings it back on resume. KDE Plasma: built in (Wayland and X11). Other desktops: needs xdotool (X11 / XWayland).")
                    .changed()
                {
                    dirty = true;
                }
                if toggle_row(ui, &mut self.settings.data.lact_on_suspend, "Switch LACT to a plain profile while a game is suspended")
                    .on_hover_text("With a LACT profile that is tied to GameMode, a frozen game keeps the GPU on its gaming clocks. While any game is suspended Morpheus switches LACT to the profile below (and pauses LACT's automatic switching); on resume, when the game quits or when Morpheus closes, LACT is put back the way it was. Uses `lact cli`, so your user must be allowed by the LACT daemon (admin_user / admin_group in /etc/lact/config.yaml).")
                    .changed()
                {
                    dirty = true;
                }
                if self.settings.data.lact_on_suspend {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("LACT profile while suspended");
                        if ui.add(egui::TextEdit::singleline(&mut self.settings.data.lact_suspend_profile).desired_width(180.0)).changed() {
                            dirty = true;
                        }
                    });
                    if crate::lact::available() {
                    } else {
                        ui.colored_label(Color32::from_rgb(0xE0, 0x90, 0x30), "`lact` was not found in PATH, so nothing is switched.");
                    }
                }
                    
                                    }
                                    SetPage::ShowHide => {

                ui.label("Open / close the overlay");
                ui.label("Keyboard");
                if self.key_hotkey_row(ui, KeySlot::Window) { dirty = true; }
                ui.label("Controller");
                self.pad_hotkey_row(ui, PadSlot::Window);
                dirty |= self.guide_notes(ui);
                ui.add_space(8.0);
                ui.label("MangoHud overlay");
                if self.key_hotkey_row(ui, KeySlot::MangoHud) { dirty = true; }
                    
                                    }
                                    SetPage::Volume => {

                if overlay::get_volume().is_none() {
                    ui.colored_label(Color32::from_rgb(240, 160, 50), "wpctl was not found, so the volume hotkeys can't work.");
                }
                if let Some(e) = &self.hotkey.volume_error {
                    ui.colored_label(Color32::from_rgb(240, 160, 50), e);
                }
                ui.label("Volume up");
                if self.key_hotkey_row(ui, KeySlot::VolUp) { dirty = true; }
                ui.label("Controller");
                self.pad_hotkey_row(ui, PadSlot::VolUp);
                ui.add_space(6.0);
                ui.label("Volume down");
                if self.key_hotkey_row(ui, KeySlot::VolDown) { dirty = true; }
                ui.label("Controller");
                self.pad_hotkey_row(ui, PadSlot::VolDown);
                ui.add_space(6.0);
                ui.label("Mute / unmute");
                if self.key_hotkey_row(ui, KeySlot::VolMute) { dirty = true; }
                ui.label("Controller");
                self.pad_hotkey_row(ui, PadSlot::VolMute);
                ui.add_space(8.0);
                ui.label(RichText::new("MangoHud overlay").strong());
                if self.key_hotkey_row(ui, KeySlot::MangoHud) { dirty = true; }

                                    }
                                    SetPage::Achievements => {

                ui.add_space(6.0);
                ui.label(RichText::new("Game page").strong());
                let mut panel = self.settings.data.links.achievements_panel;
                toggle_row(ui, &mut panel, "Show the Achievements block (Steam style)")
                    .on_hover_text("Steam's Achievements block on the game page: progress, the newest unlocked achievement, and the unlocked and locked ones as icons. Click any of them to open the list on it.");
                if panel != self.settings.data.links.achievements_panel {
                    self.settings.data.links.achievements_panel = panel;
                    dirty = true;
                }
                ui.add_space(8.0);
                let style = &mut self.settings.data.overlay.achievement_style;
                let was = *style;
                egui::ComboBox::from_label("Achievement browser")
                    .selected_text(style.label())
                    .show_ui(ui, |ui| {
                        for a in crate::ovfs::AchStyle::ALL {
                            ui.selectable_value(style, a, a.label());
                        }
                    });
                if *style != was {
                    dirty = true;
                }
                ui.add_space(8.0);
                let old = self.settings.data.notifications;
                let mut n = old;
                ui.label(RichText::new("Unlock pop-up").strong());
                ui.scope(|ui| {
                    toggle_row(ui, &mut n.achievements, "Show a pop-up when I unlock an achievement");
                    ui.add_enabled_ui(n.achievements, |ui| {
                        ui.indent("ach_pop", |ui| {
                            toggle_row(ui, &mut n.achievement_sound, "Play a sound");
                            ui.horizontal_wrapped(|ui| {
                                if ui.small_button("Test the sound").clicked() {
                                    std::thread::spawn(crate::achievements::play_sound);
                                }
                                let r = crate::achievements::last_sound_result();
                                if !r.is_empty() {
                                    ui.label(RichText::new(r).small().weak());
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                use crate::notify::ToastLook;
                                ui.label("Preset");
                                if ui.selectable_value(&mut n.toast_look, ToastLook::Steamstation5, "Steamstation 5").clicked() {
                                    n.achievement_ms = crate::notify::NotifySettings::default().achievement_ms;
                                }
                                if ui.selectable_value(&mut n.toast_look, ToastLook::Steam, "Steam Style").clicked() {
                                    n.achievement_ms = crate::toast::STEAM_MS;
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Position");
                                egui::ComboBox::from_id_salt("toast_corner_ach").selected_text(n.toast_corner.label()).show_ui(ui, |ui| {
                                    for c in crate::notify::ToastCorner::ALL {
                                        ui.selectable_value(&mut n.toast_corner, c, c.label());
                                    }
                                });
                                ui.label("Stay for");
                                let mut secs = n.achievement_ms as f32 / 1000.0;
                                if ui.add(egui::Slider::new(&mut secs, 2.0..=15.0).suffix(" s")).changed() {
                                    n.achievement_ms = (secs * 1000.0).round() as u32;
                                }
                            });
                        });
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Preview achievement pop-up").clicked() {
                        let mut sample = crate::toast::sample();
                        sample.look = n.toast_look;
                        show_preview(sample, n.achievement_sound);
                    }
                    if ui.button("Reset").clicked() {
                        n.achievements = true;
                        n.achievement_sound = true;
                        n.toast_look = Default::default();
                        n.toast_corner = Default::default();
                        n.achievement_ms = crate::notify::NotifySettings::default().achievement_ms;
                    }
                });
                // The same pop-up with a real game's achievement: its icon, texts and rarity.
                ui.horizontal_wrapped(|ui| {
                    let pick_id = egui::Id::new("preview_game");
                    let mut key: String = ui.data_mut(|d| d.get_temp(pick_id)).or_else(|| self.selected.clone()).unwrap_or_default();
                    let name = self.entries.iter().find(|e| e.key() == key).map(|e| e.name().to_string()).unwrap_or_else(|| "Choose a game".into());
                    egui::ComboBox::from_id_salt("preview_game_box").width(240.0).selected_text(name).show_ui(ui, |ui| {
                        for e in &self.entries {
                            let k = e.key();
                            if ui.selectable_label(k == key, e.name()).clicked() {
                                key = k;
                            }
                        }
                    });
                    ui.data_mut(|d| d.insert_temp(pick_id, key.clone()));
                    let entry = self.entries.iter().find(|e| e.key() == key).cloned();
                    if ui.add_enabled(entry.is_some(), egui::Button::new("Preview with this game")).clicked() {
                        if let Some(entry) = entry {
                            let (view, _) = self.ach_view(ui.ctx(), &entry);
                            let defs = view.map(|v| v.defs).unwrap_or_default();
                            let turn_id = egui::Id::new("preview_turn");
                            let turn: usize = ui.data_mut(|d| d.get_temp(turn_id)).unwrap_or(0);
                            ui.data_mut(|d| d.insert_temp(turn_id, turn + 1));
                            match defs.get(turn % defs.len().max(1)).cloned() {
                                None => self.say_popup("No achievements for this game yet. Try again in a moment, or pick another"),
                                Some(a) => {
                                    let (look, sound) = (n.toast_look, n.achievement_sound);
                                    // the icon may still need downloading
                                    std::thread::spawn(move || {
                                        let icon = crate::achievements::icon_file_wait(&a.icon, std::time::Duration::from_secs(5));
                                        show_preview(crate::toast::Toast { title: a.name, desc: a.desc, icon, percent: a.percent, look }, sound);
                                    });
                                }
                            }
                        }
                    }
                });
                if n != old {
                    self.settings.data.notifications = n;
                    dirty = true;
                }

                ui.add_space(12.0);
                ui.label(RichText::new("Steam Web API key").strong());
                let mut key = self.ach_store.steam_api_key.clone();
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut key).password(true).hint_text("32-character key").desired_width(320.0_f32.min(ui.available_width() - 90.0).max(80.0)));
                    ui.hyperlink_to("Get a key", "https://steamcommunity.com/dev/apikey");
                });
                if key != self.ach_store.steam_api_key {
                    self.ach_store.steam_api_key = key.trim().to_string();
                    if let Err(e) = self.ach_store.save() {
                        self.say(format!("Could not save the API key: {e}"));
                    }
                    self.ach_rescan.set(true);
                }

                ui.add_space(12.0);
                ui.label(RichText::new("RetroAchievements").strong());
                let (mut ra_user, mut ra_key) = (self.ach_store.ra_user.clone(), self.ach_store.ra_key.clone());
                ui.horizontal_wrapped(|ui| {
                    ui.label("User name:");
                    ui.add(egui::TextEdit::singleline(&mut ra_user).hint_text("your RetroAchievements name").desired_width(200.0_f32.min(ui.available_width() - 90.0).max(80.0)));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Web API key:");
                    ui.add(egui::TextEdit::singleline(&mut ra_key).password(true).hint_text("32-character key").desired_width(240.0_f32.min(ui.available_width() - 90.0).max(80.0)));
                    ui.hyperlink_to("Get a key", "https://retroachievements.org/controlpanel.php");
                });
                if ra_user.trim() != self.ach_store.ra_user || ra_key.trim() != self.ach_store.ra_key {
                    self.ach_store.ra_user = ra_user.trim().to_string();
                    self.ach_store.ra_key = ra_key.trim().to_string();
                    if let Err(e) = self.ach_store.save() {
                        self.say(format!("Could not save the RetroAchievements account: {e}"));
                    }
                    self.ach_sync();
                    self.ach_views.borrow_mut().clear();
                    self.ach_rescan.set(true);
                }
                // Is the account good? Checked with RetroAchievements itself.
                {
                    let c = ui.ctx().clone();
                    let acc = crate::retroach::Account { user: self.ach_store.ra_user.clone(), key: self.ach_store.ra_key.clone() };
                    let status = crate::retroach::login(&acc, move || c.request_repaint());
                    let (text, col) = match &status {
                        crate::retroach::Login::None => ("Not signed in: enter both the user name and the Web API key.".to_string(), Color32::from_gray(150)),
                        crate::retroach::Login::Checking => ("Checking with RetroAchievements\u{2026}".to_string(), Color32::from_gray(170)),
                        crate::retroach::Login::Ok { user, points } => (format!("\u{2714}  Signed in as {user} ({points} points)"), Color32::from_rgb(0x5B, 0xC2, 0x5B)),
                        crate::retroach::Login::Failed(e) => (format!("\u{2716}  {e}"), Color32::from_rgb(0xE0, 0x6A, 0x5A)),
                    };
                    ui.add(egui::Label::new(RichText::new(text).color(col)).wrap());
                    if status == crate::retroach::Login::Checking {
                        ui.ctx().request_repaint_after(Duration::from_millis(400));
                    }
                }

                if self.emulator_settings(ui) {
                    if let Err(e) = self.ach_store.save() {
                        self.say(format!("Could not save the emulator settings: {e}"));
                    }
                    self.ach_sync();
                    self.ach_views.borrow_mut().clear();
                    self.ach_rescan.set(true);
                }

                ui.add_space(12.0);
                ui.label(RichText::new("Data").strong());
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Scan every game again").on_hover_text("Looks for achievement files again and reloads every list.").clicked() {
                        self.ach_views.borrow_mut().clear();
                        self.ach_rescan.set(true);
                        self.ach_sync();
                        self.say("Scanning for achievement files again");
                    }
                    if ui.button("Clear cached icons and lists").on_hover_text("Deletes the downloaded achievement icons and schemas; they are fetched again when needed.").clicked() {
                        achievements::clear_cache();
                        crate::retroach::clear_cache();
                        self.ach_views.borrow_mut().clear();
                        self.ach_rescan.set(true);
                        self.say("Cleared the achievement cache");
                    }
                });
                                    }
                                    SetPage::Updates => {
                crate::selfupdate::ui(ui);
                ui.separator();
                let mut on = self.settings.data.check_updates;
                if toggle_row(ui, &mut on, "Check for updates automatically").changed() {
                    self.settings.data.check_updates = on;
                    dirty = true;
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!self.updates_checking, egui::Button::new("Check now")).clicked() {
                        self.updates_checking = true;
                        crate::updates::start_check();
                    }
                    if self.updates_checking {
                        ui.spinner();
                        ui.label("Checking…");
                    }
                });
                ui.add_space(6.0);
                if self.updates.is_empty() && !self.updates_checking {
                    let text = if self.updates_checked { "Nothing could be looked up (no internet?). Press Check now to try again." } else { "Not checked yet." };
                    ui.label(RichText::new(text).weak());
                }
                // ---- upscalers: shown only; GOverlay installs and updates them ----
                let managed = {
                    let id = egui::Id::new("managed-upscalers");
                    match ui.ctx().data(|d| d.get_temp::<(Instant, Vec<crate::updates::Managed>)>(id)) {
                        Some((t, v)) if t.elapsed() < Duration::from_secs(5) => v,
                        _ => {
                            let v = crate::updates::managed(&self.settings.data.hlx_dir);
                            ui.ctx().data_mut(|d| d.insert_temp(id, (Instant::now(), v.clone())));
                            v
                        }
                    }
                };
                let mut pick: Option<crate::updates::Item> = None;
                ui.add_space(4.0);
                for m in &managed {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(m.name).strong());
                        if !m.found {
                            ui.colored_label(Color32::from_rgb(150, 150, 160), "not installed");
                            return;
                        }
                        if m.version.is_empty() {
                            let txt = if m.changed.is_empty() { "installed (no version recorded)".to_string() } else { format!("installed (no version recorded, files from {})", m.changed) };
                            ui.colored_label(Color32::from_rgb(120, 200, 140), txt);
                        } else {
                            ui.colored_label(Color32::from_rgb(120, 200, 140), &m.version);
                        }
                        // a newer OptiScaler build exists: Morpheus can update it itself
                        if let Some(u) = self.updates.iter().find(|u| Some(u.kind) == m.kind && matches!(u.kind, crate::updates::Kind::OptiStable | crate::updates::Kind::OptiEdge)) {
                            if u.present && u.outdated() {
                                ui.colored_label(Color32::from_rgb(230, 170, 90), format!("newer: {}", u.latest));
                                if ui.add_enabled(!crate::progress::any(), egui::Button::new("Update")).clicked() {
                                    pick = Some(u.clone());
                                }
                            }
                        }
                        // DittoSR is not GOverlay's: Morpheus carries it and still updates it
                        if let Some(u) = self.updates.iter().find(|u| u.kind == crate::updates::Kind::DittoSr && m.kind == Some(u.kind)) {
                            if u.outdated() {
                                ui.colored_label(Color32::from_rgb(230, 170, 90), format!("newer: {}", u.latest));
                                if ui.button("Update").clicked() {
                                    pick = Some(u.clone());
                                }
                            }
                        }
                    });
                }
                ui.add_space(10.0);
                ui.label(RichText::new("OTHER COMPONENTS (updated here)").size(12.5).color(pal().text_dim));
                ui.add_space(4.0);
                for i in &self.updates {
                    // OptiScaler, HelixSR and DittoSR are listed above
                    if matches!(i.kind, crate::updates::Kind::OptiStable | crate::updates::Kind::OptiEdge | crate::updates::Kind::HelixSr | crate::updates::Kind::DittoSr) {
                        continue;
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&i.name).strong());
                        if !i.present {
                            ui.colored_label(Color32::from_rgb(150, 150, 160), format!("not installed (latest {})", i.latest));
                            if ui.button("Install").clicked() {
                                pick = Some(i.clone());
                            }
                        } else if i.outdated() {
                            ui.colored_label(Color32::from_rgb(230, 170, 90), format!("{} → {}", i.installed, i.latest));
                            if ui.button("Update").clicked() {
                                pick = Some(i.clone());
                            }
                        } else if i.installed.is_empty() {
                            ui.colored_label(Color32::from_rgb(120, 200, 140), "installed (version unknown)");
                            if ui.button(format!("Install {}", i.latest)).on_hover_text("Downloads the newest release over the installed copy").clicked() {
                                pick = Some(i.clone());
                            }
                        } else {
                            ui.colored_label(Color32::from_rgb(120, 200, 140), format!("up to date ({})", i.installed));
                        }
                    });
                }
                if let Some(i) = pick {
                    crate::updates::start_install(i);
                }
                ui.add_space(8.0);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    let have = launch::find_in_path("goverlay").is_some();
                    if ui.add_enabled(have, egui::Button::new("Open GOverlay")).on_disabled_hover_text("GOverlay isn't installed (package goverlay)").clicked() {
                        match launch::open_program("goverlay") {
                            Ok(()) => self.say("Opening GOverlay"),
                            Err(e) => self.say(e),
                        }
                    }
                    if !have {
                        ui.label(RichText::new("GOverlay isn't installed.").small().weak());
                    }
                });
                ui.add_space(6.0);
                                    }
                                    SetPage::Controller => {

                if toggle_row(ui, &mut self.settings.data.pad_nav, "Move around Morpheus with a controller")
                    .on_hover_text("Like Playnite's desktop mode. D-pad or left stick moves, A selects / plays, B opens the game's menu (and goes back out of the top bar or the details), X folds a group (or suspends a running game), Y searches, LB / RB step along the top bar, LT / RT jump across it, Start opens the main menu. Only while Morpheus has the focus.")
                    .changed()
                {
                    dirty = true;
                }
                if toggle_row(ui, &mut self.settings.data.pad_fullscreen, "Full screen while a controller is connected")
                    .on_hover_text("Covers the whole screen, taskbar included. Goes back when the controller is disconnected.")
                    .changed()
                {
                    dirty = true;
                }
                if toggle_row(ui, &mut self.settings.data.pad_log, "Log controller input")
                    .on_hover_text(format!("Writes every press and what it did to {}", crate::advanced::pad_log_path().display()))
                    .changed()
                {
                    dirty = true;
                }
                if toggle_row(ui, &mut self.settings.data.pad_excludes_mouse, "Ignore the mouse in Morpheus while using a controller")
                    .on_hover_text("Avoids a second highlight or click from the mouse. Shake the mouse, or leave the controller idle for a few seconds, to use it again.")
                    .changed()
                {
                    dirty = true;
                }
                if toggle_row(ui, &mut self.settings.data.hide_cursor, "Hide the mouse pointer while using a controller")
                    .on_hover_text("In Morpheus, its overlay and over a running game (games that run through X11 / XWayland, which covers Proton). The pointer comes back when you move the mouse.")
                    .changed()
                {
                    dirty = true;
                }
                let names = self.pad.names();
                if names.is_empty() {
                } else {
                    for n in &names {
                        ui.label(ico_text(ic::GAMEPAD, 14.0, n, 12.0, pal().text_dim));
                    }
                }
                if self.pad.no_access() {
                    ui.colored_label(Color32::from_rgb(240, 160, 50), "A controller was found but can't be read. Add yourself to the input group (sudo usermod -aG input $USER), then log out and in.");
                }
                    
                                    }
                                    SetPage::Links => {

                ui.add_space(4.0);
                let mut links = self.settings.data.links.clone();
                for kind in crate::links::Kind::ALL {
                    let mut on = links.is_on(kind);
                    let text = RichText::new(kind.label()).size(14.0).color(pal().text);
                    if toggle_row(ui, &mut on, text).on_hover_text(kind.description()).changed() {
                        links.set(kind, on);
                    }
                    ui.label(RichText::new(kind.description()).small().weak());
                    ui.add_space(2.0);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Reset").clicked() {
                        links.reset();
                    }
                    if ui
                        .button("Clean up links")
                        .on_hover_text("Forgets what Morpheus remembered about which sites have a page for your games (Nexus Mods, GameBanana) and looks again. Use it if a link shows for a game that has no page there.")
                        .clicked()
                    {
                        crate::links::clear_caches();
                        self.say("Links cleaned up; they are looked up again");
                    }
                });
                ui.add_space(10.0);
                ui.label(RichText::new("Block under the links").size(14.0).color(pal().text));
                ui.add_space(4.0);
                toggle_row(ui, &mut links.rating_strip, "Your rating, status and notes").on_hover_text("The star rating, completion status and notes strip.");
                if links != self.settings.data.links {
                    self.settings.data.links = links;
                    dirty = true;
                }

                                    }
                                    SetPage::Hltb => {

                if crate::launch::find_in_path("curl").is_none() {
                    ui.colored_label(Color32::from_rgb(240, 160, 50), "curl was not found, so HowLongToBeat can not be asked. Install curl.");
                }
                let old = self.settings.data.hltb;
                let mut h = old;
                toggle_row(ui, &mut h.enabled, "Show HowLongToBeat in the game details").on_hover_text("Off: the block is hidden and nothing is looked up.");
                ui.add_enabled_ui(h.enabled, |ui| {
                    ui.indent("hltb_opts", |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Ask again about games it did not know after");
                            ui.add(egui::DragValue::new(&mut h.retry_days).range(1..=90).suffix(" days"));
                        }).response.on_hover_text("A game that is not on HowLongToBeat is checked again after this long. Times that were found are kept.");
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Give up on a request after");
                            ui.add(egui::DragValue::new(&mut h.timeout_s).range(4..=40).suffix(" s"));
                        });
                    });
                });
                if ui.button("Reset").clicked() {
                    h = Default::default();
                }
                if h != old {
                    self.settings.data.hltb = h;
                    dirty = true;
                }

                ui.add_space(6.0);
                ui.label(RichText::new("Cache").strong());
                ui.label(RichText::new(format!("{} game(s) cached in {}", crate::memo::get("hltb-count", std::time::Duration::from_secs(3), crate::hltb::cached_count), crate::hltb::cache_path())).small().weak());
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Forget \"not found\" answers").on_hover_text("They are asked again the next time the game is opened. Found times stay.").clicked() {
                        crate::memo::clear();
                        let n = crate::hltb::clear_cache(true);
                        self.say(format!("HowLongToBeat: {n} \"not found\" answer(s) cleared"));
                    }
                    if ui.button("Clear the whole cache").on_hover_text("Every game is looked up again when opened.").clicked() {
                        crate::memo::clear();
                        let n = crate::hltb::clear_cache(false);
                        self.say(format!("HowLongToBeat: {n} cached answer(s) cleared"));
                    }
                });

                ui.add_space(6.0);
                ui.label(RichText::new("Connection").strong());
                ui.label(RichText::new(format!("Route in use: {}", crate::hltb::route_label())).small().weak());
                let sel_name = self.selected_entry().map(|e| e.name().to_string());
                let test_name = sel_name.unwrap_or_else(|| "Hades".to_string());
                let running = matches!(crate::hltb::test_state(), crate::hltb::Test::Running);
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!running, egui::Button::new(format!("Test with \"{test_name}\""))).on_hover_text("Asks HowLongToBeat right now, without the cache, and shows what happened.").clicked() {
                        crate::hltb::start_test(&test_name, ctx);
                    }
                    if running {
                        ui.spinner();
                    }
                });
                match crate::hltb::test_state() {
                    crate::hltb::Test::Done(t) => {
                        let ok = t.starts_with("OK");
                        let col = if ok { Color32::from_rgb(64, 190, 66) } else { Color32::from_rgb(240, 160, 50) };
                        let mut lines = t.lines();
                        if let Some(first) = lines.next() {
                            ui.colored_label(col, first);
                        }
                        for l in lines {
                            ui.label(RichText::new(l.trim()).small().weak().monospace());
                        }
                    }
                    _ => {
                        let t = crate::hltb::last_trace();
                        if !t.trim().is_empty() {
                            ui.label(RichText::new("Last lookup").small().weak());
                            for l in t.lines() {
                                ui.label(RichText::new(l.trim_end()).small().weak().monospace());
                            }
                        }
                    }
                }

                                    }
                                    SetPage::Overlay => {
                let mut menu = self.settings.data.overlay_menu;
                if toggle_row(ui, &mut menu, "Use the in-game overlay").changed() {
                    self.settings.data.overlay_menu = menu;
                    dirty = true;
                }

                ui.add_space(6.0);
                ui.label(RichText::new("Fullscreen games").strong());
                let old = self.settings.data.overlay;
                let mut o = old;
                egui::ComboBox::from_label("Step the game aside")
                    .selected_text(o.step_aside.label())
                    .show_ui(ui, |ui| {
                        for m in crate::ovfs::StepAside::ALL {
                            ui.selectable_value(&mut o.step_aside, m, m.label());
                        }
                    });
                if o.step_aside == crate::ovfs::StepAside::Auto && !crate::ovfs::wayland() {
                    let (xd, xp) = crate::ovfs::tools_found();
                    if !(xd && xp) {
                        ui.colored_label(Color32::from_rgb(240, 160, 50), "Automatic detection needs xdotool and xprop (not found). Install them, or choose \"Always\".");
                    }
                }
                toggle_row(ui, &mut o.restore_game, "Bring the game back when the overlay closes");
                toggle_row(ui, &mut o.game_backdrop, "Blurred game artwork as the backdrop").on_hover_text("Off: a plain dark backdrop. Only used when the game stepped aside.");
                if o.game_backdrop {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Blur amount");
                        let mut v = o.backdrop_blur as u32;
                        ui.add(egui::Slider::new(&mut v, 0..=100));
                        o.backdrop_blur = v as u8;
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Image size");
                        let mut v = o.backdrop_size as u32;
                        ui.add(egui::Slider::new(&mut v, 30..=100).suffix(" %"));
                        o.backdrop_size = v as u8;
                    });
                    egui::ComboBox::from_label("Image layout")
                        .selected_text(o.backdrop_layout.label())
                        .show_ui(ui, |ui| {
                            for l in crate::ovfs::BackdropLayout::ALL {
                                ui.selectable_value(&mut o.backdrop_layout, l, l.label());
                            }
                        });
                }

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Backdrop darkness");
                    let mut d = o.darkness as u32;
                    ui.add(egui::Slider::new(&mut d, 20..=98).suffix(" %"));
                    o.darkness = d as u8;
                });
                toggle_row(ui, &mut o.achievement_card, "Recent achievement card under the menu");
                ui.add_space(6.0);
                ui.label(RichText::new("Controller and buttons").strong());
                toggle_row(ui, &mut o.pad_prompts, "Show gamepad button prompts").on_hover_text("A hint bar in the overlay with the controller buttons for moving, selecting and going back.");
                toggle_row(ui, &mut o.extension_controls, "Controls like the Playnite Game Overlay extension").on_hover_text("On: LB / RB go to the previous or next item and LT / RT to the previous or next panel. Off: LB / RB change the FPS limit and LT / RT the volume.");
                egui::ComboBox::from_label("Button prompt style")
                    .selected_text(o.prompt_style.label())
                    .show_ui(ui, |ui| {
                        for m in crate::ovfs::PromptStyle::ALL {
                            ui.selectable_value(&mut o.prompt_style, m, m.label());
                        }
                    });
                toggle_row(ui, &mut o.stats_button, "Performance button (shows / hides the MangoHud HUD)");
                toggle_row(ui, &mut o.friends_button, "Steam Friends button (only when Steam is installed)");
                toggle_row(ui, &mut o.trainer_button, "Trainer button in the overlay").on_hover_text("Also covers \"start with the game\".");
                if toggle_row(ui, &mut self.settings.data.keep_numlock, "Always keep Num Lock on").changed() {
                    dirty = true;
                }
                toggle_row(ui, &mut o.suspend_button, "Suspend button");
                toggle_row(ui, &mut o.discord_button, "Discord button");
                toggle_row(ui, &mut o.browser_button, "Web browser button");
                toggle_row(ui, &mut o.screenshots_button, "Screenshot folder button (Pictures/Screenshots)");
                toggle_row(ui, &mut o.battery, "Battery");
                for (label, keys) in [("Record gameplay shortcut", &mut self.settings.data.record_keys), ("Record recent shortcut", &mut self.settings.data.replay_keys), ("Streaming shortcut", &mut self.settings.data.stream_keys)] {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(label);
                        if ui.add(egui::TextEdit::singleline(keys).hint_text("e.g. Alt+F9, empty = no button").desired_width(220.0)).changed() {
                            dirty = true;
                        }
                        if !keys.trim().is_empty() && crate::hotkey::shortcut_codes(keys).is_none() {
                            ui.colored_label(Color32::from_rgb(240, 160, 50), "Not a shortcut");
                        }
                    });
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Panels").strong());
                toggle_row(ui, &mut o.fps_panel, "FPS limiter");
                toggle_row(ui, &mut o.sound_panel, "Sound panel");
                ui.add_space(6.0);
                ui.label(RichText::new("Playtime").strong());
                if toggle_row(ui, &mut self.settings.data.playtime_skip_suspended, "Subtract suspended time").changed() {
                    dirty = true;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label("Exclude sessions shorter than (minutes, 0 = keep all)");
                    if ui.add(egui::DragValue::new(&mut self.settings.data.playtime_min_minutes).range(0..=120)).changed() {
                        dirty = true;
                    }
                });
                if ui.button("Reset").clicked() {
                    // the browser style is set on the Achievements tab, so Reset here leaves it alone
                    let style = o.achievement_style;
                    o = Default::default();
                    o.achievement_style = style;
                }
                let o = o.clamped();
                if o != old {
                    self.settings.data.overlay = o;
                    dirty = true;
                }

                                    }
                                    SetPage::GOverlay => {

                let gb = crate::goverlay::base_dir();
                match gb.as_deref().and_then(crate::goverlay::launcher) {
                    Some(p) => ui.colored_label(Color32::from_rgb(120, 200, 140), format!("bgmod found: {}", p.display())),
                    None => ui.colored_label(
                        Color32::from_rgb(230, 170, 90),
                        "GOverlay's bgmod isn't set up (~/.local/share/goverlay/bgmod/bgmod). Install goverlay and open it once.",
                    ),
                };
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Install OptiScaler, HelixSR…").clicked() {
                        self.settings_sel = SetSel::Page(SetPage::Updates);
                        self.updates_checking = true;
                        crate::updates::start_check();
                    }
                });


                
ui.add_space(8.0);
                                    }
                                    SetPage::Setup => {
                                        if ui.button("Run the setup wizard").clicked() {
                                            open_setup = true;
                                        }
                                    }
                                    SetPage::Deps => {
                                        ui.add_space(6.0);
                                        for d in crate::deps::DEPS {
                                            let ok = crate::deps::present(d);
                                            ui.horizontal_wrapped(|ui| {
                                                let (mark, col) = if ok { ("✔", Color32::from_rgb(120, 200, 140)) } else if d.needed { ("✖", Color32::from_rgb(230, 100, 90)) } else { ("○", Color32::from_rgb(230, 170, 90)) };
                                                ui.colored_label(col, mark);
                                                ui.label(RichText::new(d.bin).strong());
                                                ui.label(RichText::new(d.what).small().weak());
                                            });
                                        }
                                        ui.add_space(8.0);
                                        let n = crate::deps::missing().len();
                                        ui.horizontal_wrapped(|ui| {
                                            let busy = crate::deps::busy();
                                            if ui.add_enabled(n > 0 && !busy, egui::Button::new(if n > 0 { format!("Install {n} missing") } else { "All installed".to_string() })).clicked() {
                                                crate::deps::install_missing(ui.ctx().clone());
                                            }
                                            if busy {
                                                ui.spinner();
                                                ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
                                            }
                                        });
                                        let st = crate::deps::status();
                                        if !st.is_empty() {
                                            ui.label(RichText::new(st).small());
                                        }
                                    }
                                    SetPage::Logs => self.logs_page(ui),
                                    SetPage::Folders => {
                                        ui.add_space(6.0);
                                        for (name, dir) in crate::advanced::folders() {
                                            ui.add_enabled_ui(dir.is_dir(), |ui| path_row(ui, name, &dir));
                                        }
                                    }
                                    SetPage::Rcjit => {

                let cur = rcjit::usable_src();
                match &cur {
                    Some(p) => ui.colored_label(Color32::from_rgb(120, 200, 140), format!("rcjit files: {}", p.display())),
                    None => ui.colored_label(Color32::from_rgb(230, 170, 90), "Not set. Pick the folder (or .zip) with RCJITInject.exe and RuntimeCompatJIT.dll (or the older RuCoJIT.dll)."),
                };
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.rcjit_src_path).hint_text("folder or rcjit .zip").desired_width(260.0_f32.min(ui.available_width() - 90.0).max(80.0)));
                    if ui.button("Browse folder…").clicked() {
                        if let Some(p) = pick_path(true, "Folder with RCJITInject.exe") {
                            self.rcjit_src_path = p;
                        }
                    }
                    if ui.button("Browse .zip…").clicked() {
                        if let Some(p) = pick_path(false, "rcjit .zip") {
                            self.rcjit_src_path = p;
                        }
                    }
                });
                if ui.add_enabled(!self.rcjit_src_path.trim().is_empty(), egui::Button::new("Save location")).clicked() {
                    let m = match rcjit::set_src(&library::expand_tilde(self.rcjit_src_path.trim())) {
                        Ok(d) => {
                            self.rcjit_src_path.clear();
                            format!("rcjit files: {}", d.display())
                        }
                        Err(e) => e,
                    };
                    self.say(m);
                }

                ui.add_space(8.0);
                ui.separator();
                ui.label(RichText::new("Build from source").strong());
                let building = self.rcjit_build.is_some();
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!building, egui::Button::new(if building { "Building…" } else { "Build from source" })).clicked() {
                        self.rcjit_build_log.clear();
                        self.rcjit_build = Some(rcjit::start_build(self.rcjit_build_fresh));
                    }
                    ui.add_enabled(!building, egui::Checkbox::new(&mut self.rcjit_build_fresh, "Download everything again"))
                        .on_hover_text("Delete the cached sources and objects first. Off: re-use them and just update the repo.");
                    if building {
                        ui.spinner();
                    }
                });
                if !self.rcjit_build_log.is_empty() {
                    egui::ScrollArea::vertical().id_salt("rcjit_build_log").max_height(220.0).stick_to_bottom(true).show(ui, |ui| {
                        for l in &self.rcjit_build_log {
                            ui.label(RichText::new(l).monospace().small());
                        }
                    });
                }

                                    }

                                }
                                ui.add_space(10.0);
                                                                }
                                });

                            follow_focus(ui);
                        });
                    });
            });

        if say_dl {
            self.say("ReShade download started in the background…");
        }
        if let Some(m) = rs_msg {
            self.say(m);
        }
        if dirty {
            if let Err(e) = self.settings.save() {
                self.say(format!("Could not save settings: {e}"));
            }
            self.steam_sync_at = Some(Instant::now());
        }
        if scan_now {
            self.start_folder_scan(true);
        }
        if open_setup {
            self.open_wizard();
        }
        if !open || close {
            self.settings_open = false;
            self.cancel_captures();
        }
    }

    /// Settings → Advanced → Logs: one row per log; "View" shows its end below the list.
    fn logs_page(&mut self, ui: &mut egui::Ui) {
        let read = |p: &std::path::Path| crate::advanced::tail(p).unwrap_or_else(|e| format!("Could not read the log: {e}"));
        ui.add_space(6.0);
        ui.add_space(6.0);
        let perf_hint = "While a game runs, writes a detailed report every second to perf.log: FPS and frame times, CPU (cores, speed, heat), GPU (load, clocks, heat, power, video memory), RAM, swap, disk, other busy programs, window focus and driver errors, with a summary at the end. Switch it on BEFORE starting the game (Steam games: close Steam once so the launch options are written). Switch it off after the test. Off by default.";
        let mut off_changed = false;
        for (id, name, path) in crate::advanced::logs() {
            let meta = std::fs::metadata(&path).ok().filter(|m| m.is_file());
            let is_perf = id == crate::advanced::PERF_ID;
            let mut on = if is_perf { self.settings.data.perf_log } else { !self.settings.data.logs_off.iter().any(|o| o == id) };
            ui.horizontal(|ui| {
                let mut sw = switch(ui, &mut on);
                if is_perf {
                    sw = sw.on_hover_text(perf_hint);
                } else {
                    sw = sw.on_hover_text(if on { "Writing this log" } else { "Not writing this log" });
                }
                if sw.changed() {
                    if is_perf {
                        self.settings.data.perf_log = on;
                        self.steam_sync_at = Some(Instant::now());
                    } else {
                        self.settings.data.logs_off.retain(|o| o != id);
                        if !on {
                            self.settings.data.logs_off.push(id.to_string());
                        }
                    }
                    off_changed = true;
                }
                if ui.add_enabled(meta.is_some(), egui::Button::new("View")).clicked() {
                    self.log_view = Some((path.clone(), read(&path)));
                }
                if ui.add_enabled(meta.is_some(), egui::Button::new("Open folder")).clicked() {
                    open_in_dolphin(&path);
                }
                let label = ui.label(RichText::new(name).strong());
                if is_perf {
                    label.on_hover_text(perf_hint);
                }
                let info = meta.as_ref().map(|m| human_size(m.len())).unwrap_or_else(|| "not written yet".into());
                ui.label(RichText::new(info).small().weak());
            });
        }
        if off_changed {
            crate::advanced::apply_log_switches(&self.settings.data.logs_off);
            let _ = self.settings.save();
        }
        let Some((path, text)) = self.log_view.clone() else { return };
        ui.add_space(8.0);
        ui.label(RichText::new(path.display().to_string()).small().weak());
        ui.horizontal(|ui| {
            if ui.button("Refresh").clicked() {
                self.log_view = Some((path.clone(), read(&path)));
            }
            if ui.button("Copy").clicked() {
                ui.ctx().copy_text(text.clone());
                self.say("Log copied");
            }
            if ui.button("Hide").clicked() {
                self.log_view = None;
            }
        });
        egui::Frame::new().fill(pal().bar).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            egui::ScrollArea::both().id_salt(("log_view", &path)).max_height(300.0).auto_shrink([false, true]).stick_to_bottom(true).show(ui, |ui| {
                let shown = if text.is_empty() { "(empty)" } else { text.as_str() };
                ui.add(egui::Label::new(RichText::new(shown).monospace().small()).wrap_mode(egui::TextWrapMode::Extend));
            });
        });
    }

    /// The left-hand tree, like Playnite's settings: a group with several tabs is a row with an arrow that
    /// opens its tabs underneath; a group with one tab is a plain row. The tab on show is highlighted.
    fn settings_nav(&mut self, ui: &mut egui::Ui) {
        let cur_group = match self.settings_sel {
            SetSel::Group(g) => g,
            SetSel::Page(p) => settings_page_info(p).0,
        };
        let cur_page = self.settings_section.filter(|p| settings_page_info(*p).0 == cur_group).unwrap_or(SETTINGS_TREE[cur_group].pages[0].0);
        for (gi, g) in SETTINGS_TREE.iter().enumerate() {
            let open = gi == cur_group;
            if g.pages.len() == 1 {
                if nav_row(ui, g.name, 0.0, None, open).clicked() && !open {
                    self.settings_sel = SetSel::Group(gi);
                    self.settings_section = Some(g.pages[0].0);
                    self.settings_focus = Some(g.pages[0].0);
                }
                if g.pages[0].0 == SetPage::Updates {
                    ui.separator();
                }
                continue;
            }
            if nav_row(ui, g.name, 0.0, Some(open), false).clicked() && !open {
                self.settings_sel = SetSel::Group(gi);
                self.settings_section = Some(g.pages[0].0);
                self.settings_focus = Some(g.pages[0].0);
            }
            if open {
                for &(page, label, _) in g.pages {
                    if page == SetPage::Rcjit && crate::gpu::cpu_has_avx2() {
                        continue;
                    }
                    if nav_row(ui, label, 16.0, None, page == cur_page).clicked() && page != cur_page {
                        self.settings_section = Some(page);
                        self.settings_focus = Some(page);
                    }
                }
            }
        }
    }

    fn reshade_window(&mut self, ctx: &egui::Context) {
        let Some(key) = self.reshade_open.clone() else { return };
        let Some(entry) = self.entries.iter().find(|e| e.key() == key).cloned() else {
            self.reshade_open = None;
            return;
        };
        let lib = self.reshade_lib.clone();
        let installed = lib.is_installed();
        let mut cfg = self.reshade.get(&key);
        let before = cfg.clone();
        let target = reshade::resolve_target(&entry, &cfg);
        let mut open = true;
        let mut apply = false;
        let mut remove = false;
        let mut download = false;

        egui::Window::new(format!("ReShade · {}", entry.name()))
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .collapsible(!self.pad_active) // the collapse button and title bar are dead stops for a controller
            .open(&mut open)
            .default_width(480.0)
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if ui.checkbox(&mut cfg.enabled, "Use ReShade for this game").changed() {}

                    ui.add_space(6.0);
                    ui.label(RichText::new("Library").strong());
                    if installed {
                        ui.colored_label(Color32::from_rgb(120, 200, 140), format!("Installed: {}", lib.version().unwrap_or_else(|| "?".into())));
                    } else {
                        ui.colored_label(Color32::from_rgb(230, 170, 90), "ReShade not downloaded yet");
                    }
                    let missing = crate::memo::get("rs-tools", std::time::Duration::from_secs(3), reshade::missing_tools);
                    if !missing.is_empty() {
                        ui.label(format!("Install tools: {}", missing.join(", ")));
                    }
                    if ui.button(if installed { "Update ReShade" } else { "Download ReShade" }).clicked() {
                        download = true;
                    }

                    ui.add_space(6.0);
                    ui.label(RichText::new("API hook").strong());
                    if ui.selectable_label(!cfg.hook_manual && cfg.hook == Hook::Dxgi, "Automatic (from the game's exe)").clicked() {
                        cfg.hook = Hook::Dxgi;
                        cfg.hook_manual = false;
                    }
                    for h in Hook::ALL {
                        if ui.selectable_label(cfg.hook_manual && cfg.hook == h || (!cfg.hook_manual && cfg.hook == h && h != Hook::Dxgi), h.label()).clicked() {
                            cfg.hook = h;
                            cfg.hook_manual = true;
                        }
                    }

                    ui.add_space(6.0);
                    ui.label(RichText::new("Game folder (optional override)").strong());
                    ui.text_edit_singleline(&mut cfg.exe_dir);
                    match &target {
                        Ok(tg) => ui.label(format!("→ {}", tg.dir.display())),
                        Err(e) => ui.colored_label(Color32::from_rgb(230, 170, 90), e),
                    };

                    ui.add_space(6.0);
                    ui.label(RichText::new("Preset").strong());
                    let global = lib.global_preset();
                    ui.horizontal_wrapped(|ui| {
                        let follow = match &global {
                            Some(g) => format!("Global ({})", g.trim_end_matches(".ini")),
                            None => "Global (none set)".to_string(),
                        };
                        if ui.selectable_label(cfg.preset.is_empty(), follow).clicked() {
                            cfg.preset.clear();
                        }
                        if ui.selectable_label(cfg.preset == reshade::OWN_PRESET, "Game's own").clicked() {
                            cfg.preset = reshade::OWN_PRESET.into();
                        }
                        for p in lib.presets() {
                            if ui.selectable_label(cfg.preset == p, p.trim_end_matches(".ini")).clicked() {
                                cfg.preset = p;
                            }
                        }
                    });

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(target.is_ok() && installed, egui::Button::new("Re-apply now")).clicked() {
                            apply = true;
                        }
                        if ui.add_enabled(target.is_ok(), egui::Button::new("Remove from game folder")).clicked() {
                            remove = true;
                        }
                    });
                    for n in &self.reshade_notes {
                        ui.label(RichText::new(n).small());
                    }
                    follow_focus(ui);
                });
            });

        // No Apply button needed: a change made here (on / off, API hook, preset) lands in the game folder at once.
        // (Not while the folder path is being typed: the target above is still the old one.)
        if cfg != before && cfg.exe_dir == before.exe_dir && installed && target.is_ok() {
            if cfg.enabled {
                apply = true;
            } else if before.enabled {
                remove = true;
            }
        }
        if download {
            let progress = self.reshade_progress.clone();
            reshade::start_download(lib.clone(), progress, installed);
            self.reshade_notes = vec!["Download started in background…".into()];
        }
        if apply {
            if let Ok(tg) = &target {
                cfg.enabled = true;
                let mut t = self.settings.toggles_for(&key);
                if !t.reshade {
                    t.reshade = true;
                    self.settings.set_toggles(&key, t.clone());
                    let _ = self.settings.save();
                    self.steam_sync_at = Some(Instant::now());
                }
                let mut icfg = cfg.clone();
                if let Some(exe) = tg.exe.as_deref() {
                    icfg.hook = cfg.resolved_hook(reshade::guess_api(exe));
                }
                if !crate::goverlay::reshade_via_goverlay() {
                    if let Some(name) = reshade::opti_proxy_for_dll(&t, icfg.hook) {
                        t.opti.proxy_dll = Some(name.into()); // same move as at launch: OptiScaler gives way to ReShade's hook
                    }
                }
                let loader = reshade::Loader {
                    on: false, // ReShade keeps its own hook DLL, OptiScaler doesn't load it
                    seed: crate::goverlay::optiscaler_ini_seed(&t),
                    replace_opti: reshade::opti_moved(&t, icfg.hook),
                };
                self.reshade_notes = match reshade::install(&lib, tg, &icfg, true, &loader) {
                    Ok(mut notes) => {
                        notes.insert(0, format!("Applied to {}", tg.dir.display()));
                        notes
                    }
                    Err(e) => vec![format!("Could not apply: {e}")],
                };
            }
        }
        if remove {
            if let Ok(tg) = &target {
                let n = reshade::uninstall(&lib, &tg.dir);
                cfg.enabled = false;
                let mut t = self.settings.toggles_for(&key);
                if t.reshade {
                    t.reshade = false;
                    self.settings.set_toggles(&key, t);
                    let _ = self.settings.save();
                    self.steam_sync_at = Some(Instant::now());
                }
                self.reshade_notes = vec![format!("Removed {n} link(s) from {}", tg.dir.display())];
            }
        }
        if cfg != before {
            let _ = self.reshade.set(&key, cfg);
        }
        if !open {
            self.reshade_open = None;
        }
    }

    fn options_window(&mut self, ctx: &egui::Context) {
        if !self.options_open {
            return;
        }
        let mut open = true;
        let mut text = self.options.text.clone();
        let parsed = options::parse(&text);
        let (mut tidy, mut clear) = (false, false);
        egui::Window::new("Launch options · all games")
            .collapsible(!self.pad_active) // the collapse button and title bar are dead stops for a controller
            .id(egui::Id::new("options_window"))
            .open(&mut open)
            .collapsible(false)
            .default_size([560.0, 420.0])
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .desired_rows(6)
                        .desired_width(f32::INFINITY)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("MANGOHUD=1 DXVK_ASYNC=1 gamemoderun %command% -novid -windowed"),
                );
                ui.add_space(6.0);
                match &parsed {
                    Err(e) => {
                        ui.colored_label(Color32::from_rgb(230, 110, 100), e.as_str());
                    }
                    Ok(p) => {
                        ui.label(RichText::new("How Morpheus reads this").strong());
                        let r = &p.resolved;
                        egui::Grid::new("options_breakdown").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                            ui.label(RichText::new("Variables").weak());
                            if r.env.is_empty() {
                                ui.label(RichText::new("none").weak());
                            } else {
                                ui.vertical(|ui| {
                                    for (k, v) in &r.env {
                                        ui.label(RichText::new(format!("{k} = {v}")).monospace());
                                    }
                                });
                            }
                            ui.end_row();
                            ui.label(RichText::new("Starts as").weak());
                            let words: Vec<String> = r.words.iter().map(|w| if w == options::PLACEHOLDER { "‹game›".to_string() } else { options::quote(w) }).collect();
                            let shown = if r.has_command() {
                                words.join(" ")
                            } else if words.is_empty() {
                                "‹game›".to_string()
                            } else {
                                format!("‹game› {}", words.join(" "))
                            };
                            ui.label(RichText::new(shown).monospace());
                            ui.end_row();
                        });
                        for n in &p.notes {
                            ui.colored_label(Color32::from_rgb(240, 160, 50), n.as_str());
                        }
                        if let Some(w) = launch::missing_program(r) {
                            ui.colored_label(Color32::from_rgb(240, 160, 50), format!("{w} isn't installed, so local games won't start until you fix or remove it."));
                        }
                        ui.add_space(4.0);
                        ui.label(RichText::new("As one line (the Steam format):").small().weak());
                        ui.label(RichText::new(options::to_line(r)).monospace());
                    }
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(matches!(&parsed, Ok(p) if p.resolved != Resolved::default()), egui::Button::new("Tidy up")).on_hover_text("Rewrite the text as one clean line").clicked() {
                        tidy = true;
                    }
                    if ui.add_enabled(!text.is_empty(), egui::Button::new("Clear")).clicked() {
                        clear = true;
                    }
                });
                ui.add_space(4.0);
            });
        if tidy {
            if let Ok(p) = &parsed {
                text = options::to_line(&p.resolved);
            }
        }
        if clear {
            text.clear();
        }
        if text != self.options.text {
            self.options.text = text;
            self.steam_sync_at = Some(Instant::now());
            if let Err(e) = self.options.save() {
                self.say(format!("Could not save launch options: {e}"));
            }
        }
        if !open {
            self.options_open = false;
        }
    }

    fn editor_window(&mut self, ctx: &egui::Context) {
        let Some(mut ed) = self.editor.take() else { return };
        let mut open = true;
        let mut save = false;
        let mut cancel = false;
        let mut pick_program = false;
        let mut pick_folder = false;
        let title = if ed.id.is_some() { "Edit game" } else { "Add a local game" };
        egui::Window::new(title).open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            if ed.id.is_none() {
                ui.horizontal(|ui| {
                    if ui.button("Pick a program…").on_hover_text("A game's .exe, AppImage or start script").clicked() {
                        pick_program = true;
                    }
                    if ui.button("Scan a games folder…").on_hover_text("Every subfolder becomes a game; new ones are picked up on each start").clicked() {
                        pick_folder = true;
                    }
                });
                ui.add_space(6.0);
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
                return;
            }
                egui::Grid::new("editor").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                    let field = |ui: &mut egui::Ui, label: &str, text: &mut String, hint: &str| {
                        ui.label(label);
                        ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(380.0));
                        ui.end_row();
                    };
                    field(ui, "Name", &mut ed.name, "My Game");
                    field(ui, "Command", &mut ed.command, "/path/to/game  or  wine /path/game.exe");
                    field(ui, "Arguments", &mut ed.args, "optional");
                    field(ui, "Working dir", &mut ed.workdir, "optional (default: the game's folder)");
                    field(ui, "Cover image", &mut ed.cover, "optional .png / .jpg path");
                    field(ui, "Platform", &mut ed.platform, "optional (default: PC), e.g. Sony PlayStation 2");
                });
                if let Some(err) = &ed.error {
                    ui.colored_label(Color32::from_rgb(230, 110, 100), err);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
        });
        if !open || cancel {
            return;
        }
        if pick_program {
            if let Some(p) = pick_path(false, "Pick the game's program") {
                self.add_paths(vec![library::expand_tilde(p.trim())]);
                return;
            }
        }
        if pick_folder {
            if let Some(p) = pick_path(true, "Pick a folder with your games") {
                self.add_game_folder(&p);
                return;
            }
        }
        if save {
            if ed.name.trim().is_empty() {
                ed.error = Some("Give the game a name.".into());
            } else if ed.command.trim().is_empty() {
                ed.error = Some("Enter the command or path to run.".into());
            } else {
                let id = ed.id.clone().unwrap_or_else(library::new_id);
                // Editing keeps what was found out about the game.
                let mut game = self.local.games.iter().find(|g| g.id == id).cloned().unwrap_or_default();
                game.id = id.clone();
                game.name = ed.name.trim().into();
                game.command = ed.command.trim().into();
                game.args = ed.args.trim().into();
                game.workdir = ed.workdir.trim().into();
                game.cover = ed.cover.trim().into();
                game.platform = ed.platform.trim().into();
                self.local.upsert(game);
                match self.local.save() {
                    Ok(()) => self.say(format!("Saved {}", ed.name.trim())),
                    Err(e) => self.say(format!("Could not save: {e}")),
                }
                self.rebuild();
                self.selected = Some(format!("local:{id}"));
                return;
            }
        }
        self.editor = Some(ed);
    }
}

impl App {
    /// Keeps the tray icon in step with the settings and handles hiding to it.
    fn tick_tray(&mut self, ctx: &egui::Context) {
        let want = self.settings.data.start_in_tray || self.settings.data.close_to_tray;
        self.tray.sync(ctx, want);
        if self.tray_start {
            // eframe shows the window after its first frames; hiding earlier would be undone.
            if self.started.elapsed() < Duration::from_millis(700) {
                ctx.request_repaint_after(Duration::from_millis(100));
            } else {
                self.tray_start = false;
                if self.tray.available() {
                    self.tray.hide(ctx);
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
            }
        }
        if crate::instance::take_wake() {
            self.tray.show(ctx); // a second start (taskbar icon, menu entry) asked this Morpheus to come up
        }
        match self.tray.take_action() {
            Some(crate::tray::Action::Show) => self.tray.show(ctx),
            Some(crate::tray::Action::Quit) => {
                self.tray.quitting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            None => {}
        }
        if ctx.input(|i| i.viewport().close_requested()) && crate::tray::take_own_close() && self.settings.data.close_to_tray && !self.tray.quitting && self.tray.available() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.tray.hide(ctx);
        }
    }
}

impl eframe::App for App {
    /// eframe clears every window, the transparent overlay included, with the theme's opaque panel colour
    /// unless told otherwise. Under the overlay's dimming that shows up as solid black blocks (most visible
    /// when the compositor draws something on top, like the system volume pop-up). While the overlay is
    /// open the clear colour is fully transparent; the main window paints its own opaque panels anyway.
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self.overlay_open || self.ov_blank_until.is_some() {
            [0.0; 4]
        } else {
            visuals.panel_fill.to_normalized_gamma_f32()
        }
    }

    /// Runs before every frame, on the raw input: the controller's presses become key presses here,
    /// so egui's own focus navigation (arrows, Enter, Escape, Tab) does the moving.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // The controller in use: the mouse is left out (see `padmouse`).
        self.pad_mouse.set_enabled(self.settings.data.pad_excludes_mouse && self.settings.data.pad_nav);
        self.pad_mouse.filter(raw);
        // Mouse or keyboard in use: they take the highlight back from the controller.
        let mut used = !raw.focused;
        for ev in &raw.events {
            match ev {
                egui::Event::PointerMoved(p) => match self.last_pointer {
                    None => self.last_pointer = Some(*p),
                    Some(last) if (p.x - last.x).abs() >= 3.0 || (p.y - last.y).abs() >= 3.0 => {
                        self.last_pointer = Some(*p);
                        used = true;
                    }
                    Some(_) => {}
                },
                egui::Event::Key { key, pressed, modifiers, .. } => {
                    used = true;
                    if *pressed && matches!(key, egui::Key::Tab | egui::Key::ArrowUp | egui::Key::ArrowDown | egui::Key::ArrowLeft | egui::Key::ArrowRight) {
                        self.guard.nav_key(*key, modifiers.shift);
                    }
                }
                egui::Event::PointerButton { .. } | egui::Event::MouseWheel { .. } | egui::Event::Text(_) => used = true,
                _ => {}
            }
        }
        if used {
            self.pad_active = false;
        }
        // Navigation only moves Morpheus while it has the focus; hotkeys work from anywhere.
        let accept = (raw.focused || self.overlay_open) && self.settings.data.pad_nav && self.capture_pad.is_none();
        let mut inject = self.guard.step(ctx);
        // A menu opened with the controller has closed: the focus goes back to where it was.
        if let Some(r) = &mut self.menu_return {
            r.frames = r.frames.saturating_add(1);
            if egui::Popup::is_any_open(ctx) {
                r.seen = true;
            } else if r.seen || r.frames > 30 {
                let id = r.id;
                self.menu_return = None;
                if self.pad_active && !self.window_open() {
                    ctx.memory_mut(|m| m.request_focus(id));
                }
            }
        }
        if self.menu_probe > 0 {
            self.menu_probe -= 1;
            if egui::Popup::is_any_open(ctx) {
                // A menu just opened from a button: step the focus into it, then Up / Down move inside.
                let list = self.pad_scope(ctx).map(|l| padnav::targets(ctx, &l)).unwrap_or_default();
                if let Some(first) = padnav::first(&list, false) {
                    self.menu_probe = 0;
                    self.pad_focus_next = Some(first);
                    ctx.request_repaint();
                }
            }
        }
        while let Ok(msg) = self.pad.rx.try_recv() {
            match msg {
                Msg::Hot(h) => {
                    if self.on_hot(h) {
                        self.last_poll = Instant::now().checked_sub(Duration::from_secs(10)).unwrap_or_else(Instant::now);
                    }
                }
                Msg::Nav(ev) => {
                    crate::advanced::pad_log(&format!("press {ev:?} accepted={accept} window_focused={} overlay={} | {}", raw.focused, self.overlay_open, self.pad_state(ctx)));
                    if self.overlay_open {
                        crate::advanced::overlay_log(&format!("pad while overlay is up: {ev:?} accepted={accept}"));
                    }
                    let ach_pad = self.ach_win.is_some() && !self.manage_open() && !self.overlay_open && (raw.focused || self.ach_focused);
                    if ach_pad && self.settings.data.pad_nav && self.capture_pad.is_none() {
                        self.ach_events.push(ev);
                        ctx.request_repaint();
                    } else if accept && self.overlay_open {
                        self.ov_pad = true; // the overlay never goes through on_pad, so pad_active stays false there
                        self.ov_events.push(ev); // the overlay reads these itself
                        ctx.request_repaint();
                    } else if accept {
                        self.on_pad(ctx, ev, &mut inject);
                    } else if ev == PadEvent::B {
                        crate::advanced::overlay_log(&format!(
                            "pad B dropped: window_focused={} pad_nav={} capturing={}",
                            raw.focused,
                            self.settings.data.pad_nav,
                            self.capture_pad.is_some()
                        ));
                    }
                }
            }
        }
        raw.events.extend(inject);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(id) = self.pad_focus_next.take() {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        crate::winstate::track(ctx);
        // The Guide button reads this: with Morpheus in front it brings the game forward, it never opens the overlay.
        crate::hotkey::MAIN_FOCUSED.store(ctx.input(|i| i.viewport().focused).unwrap_or(false), Ordering::Relaxed);
        if self.ov_close_frames > 0 {
            self.ov_close_frames -= 1;
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        if self.overlay_open {
            // The overlay is drawn from this window's frame; keep frames coming so Guide / B (read in this loop)
            // can always close it, even when the window manager sends no input to the window behind it.
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if !self.ach_started {
            self.ach_started = true;
            self.ach_sync();
            let c = ctx.clone();
            achievements::start_watcher(move || c.request_repaint());
        }
        if std::mem::take(&mut self.minimize_pending) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        self.poll(ctx);
        if let Some(none) = crate::support::take_without() {
            if none != self.settings.data.no_upscaler_libs {
                self.settings.data.no_upscaler_libs = none;
                if let Err(e) = self.settings.save() {
                    self.say(format!("Could not save settings: {e}"));
                }
                self.steam_sync_at = Some(Instant::now());
            }
        }
        self.tick_tray(ctx);
        self.tick_pad_capture(ctx);
        crate::advanced::PAD_LOG_ON.store(self.settings.data.pad_log, std::sync::atomic::Ordering::Relaxed);
        self.tick_pad_fullscreen(ctx);
        if std::mem::take(&mut self.focus_window) {
            self.tray.show(ctx);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if std::mem::take(&mut self.toggle_window) {
            if self.tray.hidden() {
                self.tray.show(ctx);
            } else if ctx.input(|i| i.viewport().focused).unwrap_or(false) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
        if !self.ui_ready {
            let stage = if self.started.elapsed() < Duration::from_secs(15) { self.startup_stage(ctx) } else { None };
            match stage {
                Some(_) => {
                    self.pad_actions.clear();
                    self.splash(ctx);
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return;
                }
                None => self.ui_ready = true,
            }
        }
        let mut dropped: Vec<std::path::PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        dropped.extend(crate::wldnd::take()); // Wayland
        if !dropped.is_empty() {
            self.add_paths(dropped);
        }
        // Start on the game that was open last time (or the first one).
        if !std::mem::replace(&mut self.selection_restored, true) && self.selected.is_none() {
            let saved = self.settings.data.last_selected.clone();
            self.selected = self
                .entries
                .iter()
                .map(|e| e.key())
                .find(|k| *k == saved)
                .or_else(|| self.visible().first().map(|e| e.key()));
        }
        let mut actions = Vec::new();
        self.run_pad_actions(ctx, &mut actions);
        // Ctrl+F opens the search window (it looks through every game)
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            if self.quick_open {
                self.quick_focus = true;
            } else {
                self.open_quick_search();
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            actions.push(Action::Rescan);
            self.say("Rescanning the library…");
        }
        self.tick_background_meta(ctx);
        self.tick_updates(ctx);
        // The rail along the top is the first row (logo, icons, window buttons); the search / tools bar sits under it.
        let rail_first = self.settings.data.show_rail && self.settings.data.rail_pos == 1;
        if rail_first {
            self.rail(ctx, &mut actions);
        }
        self.top_bar(ctx, &mut actions);
        self.progress_panel(ctx);
        self.status_bar(ctx);
        let notes: Vec<String> = NOTES.lock().map(|mut n| std::mem::take(&mut *n)).unwrap_or_default();
        if let Some(m) = notes.into_iter().last() {
            self.say(m);
        }
        self.toast_overlay(ctx);
        self.pad_hints(ctx);
        self.filters_sidebar(ctx);
        self.notices_panel(ctx);
        if !rail_first {
            self.rail(ctx, &mut actions);
        }
        if self.page == pages::Page::Library || !self.settings.data.show_rail {
            self.sidebar(ctx, &mut actions);
            self.details(ctx, &mut actions);
        } else {
            self.page_view(ctx, &mut actions);
        }
        drop_hint(ctx);
        edge_resize(ctx);
        self.editor_window(ctx);
        self.game_edit_window(ctx);
        self.options_window(ctx);
        self.settings_window(ctx);
        self.wizard_window(ctx);
        self.apply_all_window(ctx);
        self.follow_global_changes(ctx);
        self.overlay_window(ctx, &mut actions);
        self.achievement_toast_window(ctx);
        self.achievements_veil(ctx);
        self.achievements_window(ctx);
        self.launch_edit_window(ctx);
        self.art_pick_window(ctx);
        self.reshade_window(ctx);
        self.fps_window(ctx);
        self.tool_window(ctx);
        self.trainer_window(ctx);
        self.quick_search_window(ctx, &mut actions);
        for m in crate::emulators::finished() {
            // A fresh install is set up right away.
            if m.starts_with("RetroArch installed") {
                crate::emulators::set_up_retroarch(self.settings.data.emu_rom_folders.first().cloned());
            }
            self.say_popup(m);
        }
        if let Some(m) = crate::compatmap::take_result() {
            self.say_popup(m);
        }
        if crate::emulators::any_job() {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
        let (message, removed) = self.install.show(ctx);
        if let Some(m) = message {
            self.say(m);
        }
        if let Some(id) = removed {
            self.local.remove(&id);
            if let Err(e) = self.local.save() {
                self.say(format!("Could not save: {e}"));
            }
            self.rebuild();
        }
        for done in crate::trainer::finished() {
            self.say(done.unwrap_or_else(|e| e));
        }
        if crate::trainer::any_job() {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
        self.pad_finish(ctx);
        self.text_typing = ctx.output(|o| o.ime.is_some());
        self.pad_enter_window(ctx);
        self.log_pad_result(ctx);
        crate::cursor::set_enabled(self.settings.data.hide_cursor);
        crate::cursor::set_overlay_open(self.overlay_open);
        crate::numlock::set_enabled(self.settings.data.keep_numlock);
        if (self.pad_active || self.pad_mouse.blocking()) && self.settings.data.hide_cursor {
            ctx.set_cursor_icon(egui::CursorIcon::None); // controller in use: no mouse pointer over Morpheus
        }
        for a in actions {
            self.apply(a);
        }
        if let Some(k) = self.selected.clone() {
            if self.settings.data.last_selected != k {
                self.settings.data.last_selected = k;
                let _ = self.settings.save();
            }
        }
    }
}

impl App {
    /// Controller presses that are not plain key presses.
    fn run_pad_actions(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        for ev in std::mem::take(&mut self.pad_actions) {
            match ev {
                PadEvent::B => self.pad_back(),
                PadEvent::Start => {
                    if self.settings_open {
                        self.settings_open = false;
                        self.cancel_captures();
                    } else if !self.window_open() {
                        self.pad_main_menu(ctx);
                    }
                }
                PadEvent::X => {
                    // On a group header (or a game that is not running): fold / unfold the group.
                    // On a running game: freeze / thaw it.
                    let on_header = self.focused_group(ctx).is_some();
                    let running = self.selected_entry().cloned().map(|e| self.run_state(&e) != RunState::Idle).unwrap_or(false);
                    if on_header || !running {
                        self.pad_toggle_group(ctx);
                    } else if let Some(entry) = self.selected_entry().cloned() {
                        let state = self.run_state(&entry);
                        if state != RunState::Idle {
                            actions.push(Action::Suspend(entry.key(), entry.name().to_string(), state != RunState::Suspended));
                        }
                    }
                }
                PadEvent::Y => {
                    if !self.window_open() {
                        if let Some(entry) = self.selected_entry() {
                            actions.push(Action::OpenAchievements(entry.key()));
                        }
                    }
                }
                PadEvent::A | PadEvent::Dir(_) | PadEvent::LB | PadEvent::RB | PadEvent::LT | PadEvent::RT => {}
            }
        }
    }

    /// Start: opens the main menu (the "Morpheus" button at the left of the top bar, with Add game,
    /// Rescan, Settings), or closes it when a menu is open. Like Playnite's.
    fn pad_main_menu(&mut self, ctx: &egui::Context) {
        let Some(&button) = self.top_ids.first() else { return };
        if egui::Popup::is_any_open(ctx) {
            egui::Popup::close_all(ctx);
            return;
        }
        let back = ctx.memory(|m| m.focused()).filter(|id| *id != button).unwrap_or(button);
        self.menu_return = Some(MenuReturn::new(back));
        ctx.memory_mut(|m| m.request_focus(button));
        egui::Popup::open_id(ctx, button.with("popup"));
        self.menu_probe = 4;
    }

    /// B: closes the window (or question) on top.
    fn pad_back(&mut self) {
        if self.confirm_apply_all {
            self.confirm_apply_all = false;
        } else if self.reshade_open.is_some() {
            self.reshade_open = None;
        } else if self.tool_open.is_some() {
            self.tool_open = None;
        } else if self.trainer_open.is_some() {
            self.trainer_open = None;
        } else if self.fps_open.is_some() {
            self.fps_open = None;
        } else if self.game_edit.is_some() {
            self.game_edit = None;
        } else if self.editor.is_some() {
            self.editor = None;
        } else if self.options_open {
            self.options_open = false;
        } else if self.wizard.is_some() {
            self.wizard_back();
        } else if self.settings_open {
            self.settings_open = false;
            self.cancel_captures();
        } else if self.install.is_open() {
            self.install.close();
        } else if self.manage_open() {
            self.ach_win = None;
        }
    }

    /// The group header the focus is on, if any (its `group_key`).
    fn focused_group(&self, ctx: &egui::Context) -> Option<String> {
        let id = ctx.memory(|m| m.focused())?;
        self.group_keys.iter().find(|k| group_id(k) == id).cloned()
    }

    fn focus_in_details(&self, ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.focused())
            .and_then(|id| ctx.read_response(id))
            .is_some_and(|r| self.rect_details.get().contains(r.rect.center()) && !self.window_open())
    }

    /// X on a group header or on a game that is not running: fold / unfold that group. The focus
    /// goes to the header when a group folds, so it is not lost with the rows.
    fn pad_toggle_group(&mut self, ctx: &egui::Context) -> bool {
        let key = match self.focused_group(ctx) {
            Some(k) => k,
            None => match self.selected_entry() {
                Some(e) if ctx.memory(|m| m.focused()) == Some(card_id(&e.key())) => {
                    let by = self.settings.data.group_by;
                    if by == GroupBy::None {
                        return false;
                    }
                    let played = crate::playtime::total(&e.key()).as_secs();
                    group_key(by, &grouping::label(e, by, played))
                }
                _ => return false,
            },
        };
        if self.collapsed.remove(&key) {
            return true;
        }
        self.collapsed.insert(key.clone());
        ctx.memory_mut(|m| m.request_focus(group_id(&key)));
        true
    }

    fn cancel_captures(&mut self) {
        self.capture_key = None;
        if self.capture_pad.take().is_some() {
            self.pad.set_capture(false);
        }
    }

    /// While a controller combo is recorded: collect the buttons held, and take the combo once they
    /// are all let go.
    fn tick_pad_capture(&mut self, ctx: &egui::Context) {
        let Some(c) = self.capture_pad.as_mut() else { return };
        ctx.request_repaint_after(Duration::from_millis(30));
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.cancel_captures();
            self.say("Controller hotkey capture cancelled");
            return;
        }
        let held = self.pad.held();
        if held != 0 {
            c.peak |= held;
        } else if c.peak != 0 {
            let (slot, peak) = (c.slot, c.peak);
            self.capture_pad = None;
            self.pad.set_capture(false);
            self.set_pad_combo(slot, pad::format(peak));
        } else if c.started.elapsed() > Duration::from_secs(10) {
            self.cancel_captures();
            self.say("Controller hotkey capture timed out");
        }
    }

    fn set_pad_combo(&mut self, slot: PadSlot, text: String) {
        let d = &mut self.settings.data;
        match slot {
            PadSlot::Suspend => d.pad_hotkey_suspend = text.clone(),
            PadSlot::Window => d.pad_hotkey_window = text.clone(),
            PadSlot::VolUp => d.pad_hotkey_vol_up = text.clone(),
            PadSlot::VolDown => d.pad_hotkey_vol_down = text.clone(),
            PadSlot::VolMute => d.pad_hotkey_vol_mute = text.clone(),
        }
        let _ = self.settings.save();
        self.say(if text.is_empty() { "Controller hotkey cleared".to_string() } else { format!("Controller hotkey set to {}", pad::label(&text)) });
    }
}

fn filter_entries<'a>(entries: &'a [Entry], filter: Filter, query: &str) -> Vec<&'a Entry> {
    let q = query.trim().to_lowercase();
    entries
        .iter()
        .filter(|e| match filter {
            Filter::All => true,
            Filter::Steam => matches!(e, Entry::Steam(_)),
            Filter::Local => matches!(e, Entry::Local(_)),
        })
        .filter(|e| q.is_empty() || e.name().to_lowercase().contains(&q))
        .collect()
}

// ---- drawing helpers

/// egui lets the keyboard focus rest on a window's edges, its resize corner and its title bar (drag-only
/// widgets). For someone moving with a controller those are dead stops, so they are skipped: Tab keeps
/// going, an arrow goes back to the last real widget.
#[derive(Default)]
struct FocusGuard {
    /// The last navigation key (Tab / arrow, shift held) and how many more times it may be repeated to get past junk.
    key: Option<(egui::Key, bool)>,
    budget: u8,
    /// The last focused widget that was not junk.
    good: Option<egui::Id>,
}

/// A game's menu opened with B. egui anchors a context menu where the pointer was; with the controller
/// there is no pointer, so the menu is pinned beside the row on every frame while it is open.
#[derive(Clone)]
struct PadMenu {
    key: String,
    /// The open command was given (it must only be given once).
    opened: bool,
}

/// Where the focus returns to once a menu opened with the controller (B on a game, Start) closes.
struct MenuReturn {
    id: egui::Id,
    /// The menu was seen open (it takes a frame or two to appear).
    seen: bool,
    frames: u8,
}

impl MenuReturn {
    fn new(id: egui::Id) -> Self {
        MenuReturn { id, seen: false, frames: 0 }
    }
}

/// LB / RB on the top bar: one icon further, stopping at the ends. The first press enters the bar
/// (RB on its first icon, LB on its last), like Playnite's.
fn top_step_target(count: usize, cur: Option<usize>, delta: i32) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(match cur {
        None if delta > 0 => 0,
        None => count - 1,
        Some(i) => (i as i32 + delta).clamp(0, count as i32 - 1) as usize,
    })
}

/// LT / RT on the top bar: jump over its widest gap. `spans` are the icons' left and right edges, left
/// to right. The icons split into a left and a right group at the widest gap (over 100 points). RT goes to
/// the first icon of the right group, or the last icon when already in it; LT to the last icon of the left
/// group, or the first icon when already in it. With no gap it is the end of the bar.
fn top_jump_target(spans: &[(f32, f32)], cur: Option<usize>, dir: i32) -> Option<usize> {
    let last = spans.len().checked_sub(1)?;
    let mut split = None;
    let mut widest = 100.0;
    for i in 0..last {
        let gap = spans[i + 1].0 - spans[i].1;
        if gap > widest {
            widest = gap;
            split = Some(i + 1);
        }
    }
    Some(match split {
        None => if dir > 0 { last } else { 0 },
        Some(s) if dir > 0 => if cur.is_some_and(|c| c >= s) { last } else { s },
        Some(s) => if cur.is_some_and(|c| c < s) { 0 } else { s - 1 },
    })
}

/// LB / RB in Settings: the previous / next section. `tops` are the headers' heights, top to bottom, `at`
/// is the height of the focus when it is inside the page (None when it is somewhere else). With no
/// section in front of the focus, RB goes to the first header and LB to the last.
fn section_target(tops: &[f32], at: Option<f32>, delta: i32) -> Option<usize> {
    if tops.is_empty() {
        return None;
    }
    let cur = at.and_then(|y| tops.iter().rposition(|t| *t <= y + 0.5));
    Some(match cur {
        None if delta > 0 => 0,
        None => tops.len() - 1,
        Some(i) => (i as i32 + delta).clamp(0, tops.len() as i32 - 1) as usize,
    })
}

fn is_junk(r: &egui::Response) -> bool {
    let top = r.ctx.memory(|m| m.area_rect(r.layer_id.id)).map(|a| a.top());
    padnav::junk(r.id, r.layer_id, r.rect, r.sense, top)
}

impl FocusGuard {
    fn nav_key(&mut self, key: egui::Key, shift: bool) {
        self.key = Some((key, shift));
        self.budget = 10;
    }

    /// True while the focus sits on a junk widget.
    fn on_junk(ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)).is_some_and(|r| is_junk(&r))
    }

    /// Run before each frame; the keys to send to get off a junk widget.
    fn step(&mut self, ctx: &egui::Context) -> Vec<egui::Event> {
        let Some(id) = ctx.memory(|m| m.focused()) else { return Vec::new() };
        let Some(r) = ctx.read_response(id) else { return Vec::new() };
        if !is_junk(&r) {
            self.good = Some(id);
            return Vec::new();
        }
        match self.key {
            Some((key, shift)) if self.budget > 0 && (key == egui::Key::Tab || self.good.is_none()) => {
                self.budget -= 1;
                key_press(key, shift).to_vec()
            }
            _ => {
                // Only back to a control that is still there in this window: the menu item that
                // opened a window is gone, and asking for it again dropped the focus on every press.
                match self.good.filter(|g| ctx.read_response(*g).is_some_and(|g| g.layer_id == r.layer_id)) {
                    Some(good) => ctx.memory_mut(|m| m.request_focus(good)),
                    None => ctx.memory_mut(|m| m.surrender_focus(id)),
                }
                Vec::new()
            }
        }
    }
}

/// Total playtime for the details panel: what was recorded before plus the running session.
fn playtime_now(key: &str) -> String {
    crate::playtime::summary_text(crate::playtime::total(key) + crate::playtime::session(key).unwrap_or_default())
}

/// Collapsed state and widget ids of a group header: the mode is part of the key, so folding "Steam"
/// under Source doesn't fold a group of the same name under another mode.
fn group_key(by: GroupBy, label: &str) -> String {
    format!("{by:?}:{label}")
}

fn group_id(key: &str) -> egui::Id {
    egui::Id::new(("morpheus-group", key))
}

fn card_id(key: &str) -> egui::Id {
    egui::Id::new(("morpheus-card", key))
}

fn search_id() -> egui::Id {
    egui::Id::new("morpheus-search")
}

/// A key going down and up again in one frame, as if typed.
fn key_press(key: egui::Key, shift: bool) -> [egui::Event; 2] {
    let modifiers = egui::Modifiers { shift, ..Default::default() };
    let event = |pressed| egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers };
    [event(true), event(false)]
}

/// Call at the end of a scroll area's content: when the keyboard / controller focus just moved to a
/// widget inside it, scroll so the widget is in view.
fn follow_focus(ui: &egui::Ui) {
    let ctx = ui.ctx();
    let Some(id) = ctx.memory(|m| m.focused()) else { return };
    if let Some(r) = ctx.read_response(id) {
        if r.gained_focus() && r.layer_id == ui.layer_id() && ui.min_rect().contains(r.rect.center()) {
            r.scroll_to_me(None);
        }
    }
}

/// Shown over the window while a file is dragged over it.
fn drop_hint(ctx: &egui::Context) {
    if ctx.input(|i| i.raw.hovered_files.is_empty()) && !crate::wldnd::hovering() {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("morpheus-drop")));
    let rect = ctx.content_rect();
    painter.rect_filled(rect, 0.0, Color32::from_black_alpha(190));
    painter.text(rect.center(), Align2::CENTER_CENTER, "Drop a game's program, shortcut or folder to add it", FontId::proportional(22.0), Color32::WHITE);
}

/// A vertical colour ramp (colours are straight alpha, so a fade to transparent stays clean).
fn vgradient(ui: &egui::Ui, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Paints an image so that it fills `rect` (cropped, never stretched). `anchor` says which part is
/// kept: (0.5, 0.0) = centred horizontally, top edge. False while it is still loading or unreadable.
fn paint_image_fill(ui: &egui::Ui, rect: Rect, path: &std::path::Path, anchor: egui::Vec2) -> bool {
    let img = egui::Image::new(format!("file://{}", path.display()));
    match img.load_for_size(ui.ctx(), rect.size()) {
        Ok(egui::load::TexturePoll::Ready { texture }) => {
            let ts = texture.size;
            if ts.x <= 0.0 || ts.y <= 0.0 || rect.height() <= 0.0 {
                return false;
            }
            let (ra, ta) = (rect.width() / rect.height(), ts.x / ts.y);
            let (uw, uh) = if ta > ra { (ra / ta, 1.0) } else { (1.0, ta / ra) };
            let (u0, v0) = ((1.0 - uw) * anchor.x, (1.0 - uh) * anchor.y);
            let uv = Rect::from_min_max(egui::pos2(u0, v0), egui::pos2(u0 + uw, v0 + uh));
            egui::Image::from_texture(texture).uv(uv).paint_at(ui, rect);
            true
        }
        Ok(egui::load::TexturePoll::Pending { .. }) => {
            ui.ctx().request_repaint();
            false
        }
        Err(_) => false,
    }
}

/// A blurred copy of a picture, made once per (path, strength) and cached. The picture is only shrunk to
/// `side` pixels, so the gaussian does the softening and the stretch on screen doesn't turn into blocks.
///
/// Decoding the artwork and blurring it takes tens of milliseconds, so it is done on a background thread
/// (once per picture, for both strengths): the frame that switches games only draws what is ready and
/// the blur fades in a moment later. Doing it inline made every first visit to a game stutter.
fn blur_texture(ctx: &egui::Context, path: &std::path::Path, side: u32, sigma: f32) -> Option<egui::TextureHandle> {
    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;
    type Ready = HashMap<(std::path::PathBuf, u32), Option<egui::ColorImage>>;
    static READY: Mutex<Option<Ready>> = Mutex::new(None);
    static BUSY: Mutex<Option<HashSet<std::path::PathBuf>>> = Mutex::new(None);
    const STRENGTHS: [(u32, f32); 2] = [(640, 3.0), (320, 12.0)];

    let id = egui::Id::new(("hero-blur", path.to_path_buf(), side));
    if let Some(t) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) {
        return t;
    }
    // finished in the background: turn it into a texture (on this thread) and remember it
    let done = READY.lock().unwrap().as_mut().and_then(|m| m.remove(&(path.to_path_buf(), side)));
    if let Some(img) = done {
        let made = img.map(|ci| ctx.load_texture(format!("blur{side}:{}", path.display()), ci, egui::TextureOptions::LINEAR));
        ctx.data_mut(|d| d.insert_temp(id, made.clone()));
        return made;
    }
    // not started yet: one job makes every strength of this picture
    let start = BUSY.lock().unwrap().get_or_insert_with(HashSet::new).insert(path.to_path_buf());
    if start {
        let (path, ctx) = (path.to_path_buf(), ctx.clone());
        std::thread::spawn(move || {
            let decoded = image::open(&path).ok();
            let mut out: Vec<((std::path::PathBuf, u32), Option<egui::ColorImage>)> = Vec::new();
            for (side, sigma) in STRENGTHS {
                let made = decoded.as_ref().map(|img| {
                    let small = img.resize(side, side, image::imageops::FilterType::Triangle).to_rgba8();
                    let small = image::imageops::blur(&small, sigma);
                    let (w, h) = small.dimensions();
                    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], small.as_raw())
                });
                out.push(((path.clone(), side), made));
            }
            READY.lock().unwrap().get_or_insert_with(HashMap::new).extend(out);
            BUSY.lock().unwrap().get_or_insert_with(HashSet::new).remove(&path);
            ctx.request_repaint();
        });
    }
    let _ = sigma; // the strengths are fixed per side (STRENGTHS); the argument stays for the callers' readability
    None
}

/// The part of a texture that "cover"-fills `rect` (cropped, never stretched); `anchor` picks which part.
fn cover_uv(tex: egui::Vec2, rect: Rect, anchor: egui::Vec2) -> Rect {
    let (ra, ta) = (rect.width() / rect.height().max(1.0), tex.x / tex.y.max(1.0));
    let (uw, uh) = if ta > ra { (ra / ta, 1.0) } else { (1.0, ta / ra) };
    let (u0, v0) = ((1.0 - uw) * anchor.x, (1.0 - uh) * anchor.y);
    Rect::from_min_max(egui::pos2(u0, v0), egui::pos2(u0 + uw, v0 + uh))
}

/// Draws `rect` filled with (part of) a texture, with a colour per horizontal line: rows are
/// (fraction down the rect, tint). Tints are premultiplied, so alpha < 1 fades the picture out.
fn paint_tex_rows(ui: &egui::Ui, tex: egui::TextureId, rect: Rect, uv: Rect, flip_v: bool, rows: &[(f32, Color32)]) {
    let mut mesh = egui::Mesh::with_texture(tex);
    for &(t, col) in rows {
        let y = rect.top() + t * rect.height();
        let tv = if flip_v { 1.0 - t } else { t };
        let v = uv.top() + tv * uv.height();
        mesh.vertices.push(egui::epaint::Vertex { pos: egui::pos2(rect.left(), y), uv: egui::pos2(uv.left(), v), color: col });
        mesh.vertices.push(egui::epaint::Vertex { pos: egui::pos2(rect.right(), y), uv: egui::pos2(uv.right(), v), color: col });
    }
    for i in 0..rows.len().saturating_sub(1) as u32 {
        let k = i * 2;
        mesh.add_triangle(k, k + 1, k + 3);
        mesh.add_triangle(k, k + 3, k + 2);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Plain gradient rect with several stops (fraction down, colour).
fn paint_rows(ui: &egui::Ui, rect: Rect, rows: &[(f32, Color32)]) {
    let mut mesh = egui::Mesh::default();
    for &(t, col) in rows {
        let y = rect.top() + t * rect.height();
        mesh.colored_vertex(egui::pos2(rect.left(), y), col);
        mesh.colored_vertex(egui::pos2(rect.right(), y), col);
    }
    for i in 0..rows.len().saturating_sub(1) as u32 {
        let k = i * 2;
        mesh.add_triangle(k, k + 1, k + 3);
        mesh.add_triangle(k, k + 3, k + 2);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Darker Helium's game page background, top to bottom:
///  - `full` (banner + header row): the artwork, opaque to 75 % of the height, fading out by the bottom;
///  - below it: a blurred, flipped copy of the artwork (600 px, 25 % opacity, fading out from 80 %);
///  - the header row gets a blurred strip of the artwork + BackdropGlass1;
///  - under the header row: BackdropGlass2 (380 px) which keeps the info panels readable.
fn paint_details_backdrop(ui: &egui::Ui, full: Rect, strip: Rect, entry: &Entry, hero: Option<&std::path::Path>) {
    let (r, g, b) = pal().glass;
    let glass = |a: u8| Color32::from_rgba_unmultiplied(r, g, b, a);
    ui.painter().rect_filled(full, 0.0, pal().bg);
    // Helium: radius 24 behind the header row, radius 100 for the mirrored picture under it.
    let soft = hero.and_then(|p| blur_texture(ui.ctx(), p, 640, 3.0));
    let deep = hero.and_then(|p| blur_texture(ui.ctx(), p, 320, 12.0));
    let hero_rect = Rect::from_min_max(full.min, egui::pos2(full.right(), strip.top()));
    // sharp artwork over banner + header row
    let mut drawn = false;
    let inside = hero.map_or(Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), |p| picture_box(ui.ctx(), p));
    if let Some(p) = hero {
        let img = egui::Image::new(format!("file://{}", p.display()));
        if let Ok(egui::load::TexturePoll::Ready { texture }) = img.load_for_size(ui.ctx(), full.size()) {
            let uv = cover_uv_in(texture.size, inside, full, vec2(0.5, 0.15));
            paint_tex_rows(ui, texture.id, full, uv, false, &[(0.0, Color32::WHITE), (0.75, Color32::WHITE), (1.0, Color32::TRANSPARENT)]);
            drawn = true;
        } else {
            ui.ctx().request_repaint();
        }
    }
    if !drawn {
        paint_hero(ui, hero_rect, entry, None);
    }
    // blurred backdrop below the banner
    if let Some(t) = &deep {
        let area = Rect::from_min_size(egui::pos2(full.left(), hero_rect.bottom()), vec2(full.width(), 600.0));
        let uv = cover_uv_in(t.size_vec2(), inside, area, vec2(0.5, 0.5));
        let a = Color32::WHITE.gamma_multiply(0.25);
        paint_tex_rows(ui, t.id(), area, uv, true, &[(0.0, a), (0.8, a), (1.0, Color32::TRANSPARENT)]);
    }
    // header row: the same piece of the picture, blurred, fading exactly as the sharp one does
    if let Some(t) = &soft {
        let uv = cover_uv_in(t.size_vec2(), inside, full, vec2(0.5, 0.15));
        let top = (strip.top() - full.top()) / full.height();
        let sub = Rect::from_min_max(egui::pos2(uv.left(), uv.top() + uv.height() * top), uv.right_bottom());
        let alpha = |t: f32| Color32::WHITE.gamma_multiply(((1.0 - (top + t * (1.0 - top))) / 0.25).clamp(0.0, 1.0));
        let knee = ((0.75 - top) / (1.0 - top)).clamp(0.0, 1.0);
        ui.painter().rect_filled(strip, 0.0, pal().bg);
        paint_tex_rows(ui, t.id(), strip, sub, false, &[(0.0, alpha(0.0)), (knee, alpha(knee)), (1.0, alpha(1.0))]);
    }
    paint_rows(ui, strip, &[(0.0, glass(0x1A)), (1.0, glass(0xB3))]);
    // DetailsSectionBackgroundBrush
    paint_rows(ui, strip, &[(0.0, Color32::from_rgba_unmultiplied(0x2B, 0x39, 0x42, 0x33)), (0.9, Color32::TRANSPARENT), (1.0, Color32::TRANSPARENT)]);
    ui.painter().hline(strip.x_range(), strip.top() + 0.5, Stroke::new(1.0_f32, Color32::from_white_alpha(26)));
    // glass under the header row
    let under = Rect::from_min_size(strip.left_bottom(), vec2(strip.width(), 380.0));
    paint_rows(ui, under, &[(0.0, glass(0xB3)), (0.64, glass(0x4D)), (1.0, glass(0x00))]);
}

/// The part of a picture inside its black (or see-through) borders, as fractions 0..1. None = no border to cut.
fn content_box(img: &image::RgbaImage) -> Option<Rect> {
    let (w, h) = img.dimensions();
    if w < 32 || h < 32 {
        return None;
    }
    let blank = |x: u32, y: u32| {
        let p = img.get_pixel(x, y).0;
        p[3] < 8 || p[..3].iter().all(|c| *c <= 10)
    };
    // a line is border when (nearly) all of it is blank
    let col = |x: u32| (0..h).step_by(2).filter(|&y| !blank(x, y)).count() <= h as usize / 400;
    let row = |y: u32| (0..w).step_by(2).filter(|&x| !blank(x, y)).count() <= w as usize / 400;
    let left = (0..w).find(|&x| !col(x))?;
    let right = (0..w).rev().find(|&x| !col(x))? + 1;
    let top = (0..h).find(|&y| !row(y))?;
    let bottom = (0..h).rev().find(|&y| !row(y))? + 1;
    let cut = left > w / 200 || w - right > w / 200 || top > h / 200 || h - bottom > h / 200;
    // a mostly black picture is left as it is
    let enough = right.saturating_sub(left) > w / 2 && bottom.saturating_sub(top) > h / 2;
    (cut && enough).then(|| Rect::from_min_max(egui::pos2(left as f32 / w as f32, top as f32 / h as f32), egui::pos2(right as f32 / w as f32, bottom as f32 / h as f32)))
}

/// `content_box` of a file, worked out once in the background.
fn picture_box(ctx: &egui::Context, path: &std::path::Path) -> Rect {
    static SEEN: std::sync::Mutex<BTreeMap<std::path::PathBuf, Rect>> = std::sync::Mutex::new(BTreeMap::new());
    let all = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    let Ok(mut seen) = SEEN.lock() else { return all };
    if let Some(r) = seen.get(path) {
        return *r;
    }
    seen.insert(path.to_path_buf(), all);
    let (p, c) = (path.to_path_buf(), ctx.clone());
    std::thread::spawn(move || {
        let found = std::fs::read(&p).ok().and_then(|b| image::load_from_memory(&b).ok()).and_then(|i| content_box(&i.to_rgba8()));
        if let (Some(r), Ok(mut seen)) = (found, SEEN.lock()) {
            seen.insert(p, r);
            c.request_repaint();
        }
    });
    all
}

/// `cover_uv` within the part `inside` of the picture.
fn cover_uv_in(tex: egui::Vec2, inside: Rect, rect: Rect, anchor: egui::Vec2) -> Rect {
    let uv = cover_uv(tex * inside.size(), rect, anchor);
    let at = |p: egui::Pos2| inside.min + p.to_vec2() * inside.size();
    Rect::from_min_max(at(uv.min), at(uv.max))
}

/// The wide picture at the top of a game's page, fading into the page colour at its lower edge.
fn paint_hero(ui: &egui::Ui, rect: Rect, entry: &Entry, hero: Option<&std::path::Path>) {
    ui.painter().rect_filled(rect, 0.0, pal().bg);
    let drawn = hero.is_some_and(|p| paint_image_fill(ui, rect, p, vec2(0.5, 0.15)));
    if !drawn {
        let c = placeholder_color(entry.name());
        let top = Color32::from_rgb(((c.r() as f32) * 0.9) as u8, ((c.g() as f32) * 0.9) as u8, ((c.b() as f32) * 0.9) as u8);
        vgradient(ui, rect, top, pal().bg);
    }
}

/// Minimise / maximise (restore) / close, painted by hand (no font symbols needed). Thin one-pixel
/// strokes in grey, like the Windows caption buttons: a bar, one square or two overlapping squares, a thin X.
/// A small top-bar tool button (like Playnite's icon row). `on` = this option is active for the game.
/// A top-bar menu shown as a glyph only, like Helium's top panel items: no background until the pointer is
/// over it or its menu is open, the glyph in `top_item` grey and white when lit.
fn top_icon_menu<R>(ui: &mut egui::Ui, glyph: char, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<Option<R>> {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for (st, ink) in [(&mut w.inactive, pal().top_item), (&mut w.hovered, Color32::WHITE), (&mut w.active, Color32::WHITE), (&mut w.open, Color32::WHITE)] {
            st.weak_bg_fill = Color32::TRANSPARENT;
            st.bg_fill = Color32::TRANSPARENT;
            st.bg_stroke = Stroke::NONE;
            st.fg_stroke.color = ink;
        }
        w.hovered.weak_bg_fill = pal().group_hover;
        w.open.weak_bg_fill = pal().group_hover;
        ui.spacing_mut().button_padding = vec2(7.0, 4.0);
        ui.menu_button(ico(glyph, 20.0), add_contents)
    })
    .inner
}

/// How a Helium top bar item is coloured.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HeliumInk {
    /// TopPanelItemForegroundBrush at 75 % opacity, white under the pointer.
    Plain,
}

/// Whether a platform name is a PC one (Windows, Linux or macOS). "PC Engine" and the like are consoles.
fn is_pc_platform(platform: &str) -> bool {
    let p = platform.trim().to_lowercase();
    p == "pc" || p.starts_with("pc (") || p.starts_with("pc-") || p.contains("windows") || p == "linux" || p == "macos" || p == "mac" || p == "dos" || p == "ms-dos"
}

/// A picture resampled once to exactly `px` x `px` screen pixels (Lanczos, alpha premultiplied first so the
/// edges don't get a dark fringe). Drawing a big picture straight down to ~28 px makes the GPU skip most of
/// its pixels, which left the gamepad jagged and "chewed". `name` keys the cache.
fn icon_texture(ctx: &egui::Context, name: &'static str, bytes: &'static [u8], px: u32) -> egui::TextureHandle {
    let id = egui::Id::new(("icon-tex", name, px));
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let mut rgba = image::load_from_memory(bytes)
        .map(|i| i.to_rgba8())
        .unwrap_or_else(|_| image::RgbaImage::new(1, 1));
    for p in rgba.pixels_mut() {
        let a = p.0[3] as u32;
        for c in 0..3 {
            p.0[c] = ((p.0[c] as u32 * a + 127) / 255) as u8;
        }
    }
    let small = image::imageops::resize(&rgba, px, px, image::imageops::FilterType::Lanczos3);
    let ci = egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], small.as_raw());
    let tex = ctx.load_texture(format!("{name}-{px}"), ci, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

/// Paints `bytes` (a white-on-transparent picture) `side` points wide, centred on `centre`, on whole screen
/// pixels, tinted with `tint`.
fn paint_icon(ui: &egui::Ui, name: &'static str, bytes: &'static [u8], centre: egui::Pos2, side: f32, tint: Color32) {
    let ppp = ui.ctx().pixels_per_point();
    let px = ((side * ppp).round() as u32).max(8);
    let side = px as f32 / ppp;
    let min = egui::pos2(((centre.x - side / 2.0) * ppp).round() / ppp, ((centre.y - side / 2.0) * ppp).round() / ppp);
    let tex = icon_texture(ui.ctx(), name, bytes, px);
    ui.painter().image(tex.id(), Rect::from_min_size(min, vec2(side, side)), Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
}

/// One top panel item (Helium's TopPanelItem): `width` x 38, no background, only the glyph changes colour.
/// It sits 8 px after the item before it.
fn helium_item(ui: &mut egui::Ui, glyph: char, size: f32, width: f32, ink: HeliumInk) -> egui::Response {
    ui.add_space(8.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 38.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let color = match (ink, resp.hovered() || resp.has_focus()) {
        (HeliumInk::Plain, false) => pal().top_item.gamma_multiply(0.75),
        (HeliumInk::Plain, true) => Color32::WHITE,
    };
    if ui.is_rect_visible(rect) && glyph == ic::GAMEPAD {
        // Morpheus's own gamepad mark, white, at full strength.
        paint_icon(ui, "applogo", include_bytes!("assets/applogo.png"), rect.center(), size + 2.0, Color32::WHITE);
        if resp.has_focus() {
            focus_rim(ui.painter(), rect, 3.0);
        }
    } else if ui.is_rect_visible(rect) {
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph.to_string(), FontId::new(size, egui::FontFamily::Name(if glyph == ic::GAMEPAD { ICO_FAMILY } else { HELIUM_ICO }.into())), color);
        if resp.has_focus() {
            focus_rim(ui.painter(), rect, 3.0);
        }
    }
    resp
}

/// Helium's TopPanelFilterToggle: three shrinking bars on a small box. Blue while filters are active,
/// otherwise the dark grey box with grey bars; the panel being open lights the bars.
fn filter_toggle(ui: &mut egui::Ui, open: bool, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    let rgb = Color32::from_rgb;
    let (bg, ink) = if active {
        (rgb(0x1E, 0x90, 0xFF), Color32::from_white_alpha(0xCC))
    } else if open || resp.hovered() {
        (pal().btn_hover, Color32::WHITE)
    } else {
        (rgb(0x25, 0x27, 0x2D), rgb(0x80, 0x80, 0x80))
    };
    let p = ui.painter();
    p.rect_filled(rect, 2.0, bg);
    // the toggle's own path, on its 36 x 36 canvas drawn at 20 x 20
    let k = 20.0 / 36.0;
    let origin = rect.center() - vec2(10.0, 10.0);
    for (x0, x1, y0, y1) in [(2.0, 34.0, 7.0, 11.0), (6.0, 30.0, 16.0, 20.0), (10.0, 26.0, 25.0, 29.0)] {
        p.rect_filled(Rect::from_min_max(origin + vec2(x0 * k, y0 * k), origin + vec2(x1 * k, y1 * k)), 0.0, ink);
    }
    if resp.has_focus() {
        focus_rim(p, rect, 3.0);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if active { "Filters (on)" } else { "Filters" })
}

fn bar_tool(ui: &mut egui::Ui, label: &str, tip: &str, on: bool, enabled: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 28.0), Sense::click());
    if enabled && resp.hovered() {
        ui.painter().rect_filled(rect, 3.0, pal().group_hover);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let col = if !enabled { Color32::from_gray(70) } else if on { Color32::from_gray(245) } else { Color32::from_gray(138) };
    ui.painter().text(rect.center() - vec2(0.0, 1.0), Align2::CENTER_CENTER, label, FontId::proportional(12.5), col);
    if on {
        let u = Rect::from_center_size(egui::pos2(rect.center().x, rect.bottom() - 3.0), vec2(14.0, 2.0));
        ui.painter().rect_filled(u, 1.0, Color32::from_rgb(64, 190, 66));
    }
    if resp.has_focus() {
        focus_rim(ui.painter(), rect, 3.0);
    }
    resp.on_hover_text(tip)
}

fn hltb_hours(secs: u64) -> String {
    if secs == 0 {
        return "--".into();
    }
    let m = (secs + 30) / 60;
    if m >= 60 { format!("{}h {:02}m", m / 60, m % 60) } else { format!("{m}m") }
}

/// The details page's trainer line: what the game has, and find / import / start it.
/// The game's own Windows program among its processes: the biggest `.exe` that isn't part of Windows.
fn windows_game_process(pids: impl Iterator<Item = u32>) -> String {
    pids.filter_map(|p| {
        let cmd = std::fs::read(format!("/proc/{p}/cmdline")).ok()?;
        let first = String::from_utf8_lossy(cmd.split(|b| *b == 0).next()?).replace('\\', "/");
        let low = first.to_ascii_lowercase();
        if !low.ends_with(".exe") || low.contains("/windows/") || low.contains("cheatengine") || low.contains("trainer") {
            return None;
        }
        let status = std::fs::read_to_string(format!("/proc/{p}/status")).ok()?;
        let size: u64 = status.lines().find_map(|l| l.strip_prefix("VmRSS:"))?.split_whitespace().next()?.parse().ok()?;
        Some((size, first.rsplit('/').next()?.to_string()))
    })
    .max()
    .map(|x| x.1)
    .unwrap_or_default()
}

fn trainer_section(ui: &mut egui::Ui, entry: &Entry, cheat_engine: &str, actions: &mut Vec<Action>) {
    let key = entry.key();
    let info = crate::trainer::get(&key);
    let busy = crate::trainer::downloading(&key);
    let mut op: Option<TrainerOp> = None;
    ui.spacing_mut().item_spacing = vec2(10.0, 6.0);
    ui.label(match &info {
        _ if busy => "Downloading…".to_string(),
        Some(i) => i.label(),
        None => "No trainer downloaded for this game.".to_string(),
    });
    if let Some(i) = &info {
        let mut auto = i.auto;
        if toggle_row(ui, &mut auto, "Start with the game").changed() {
            crate::trainer::set_auto(&key, auto, i.delay_s);
        }
        if i.auto {
            let mut d = i.delay_s;
            if ui.add(egui::DragValue::new(&mut d).range(0..=crate::trainer::MAX_DELAY).suffix(" s after Play")).changed() {
                crate::trainer::set_auto(&key, true, d);
            }
        }
    }
    ui.horizontal_wrapped(|ui| {
        if busy {
            ui.spinner();
            return;
        }
        if ui.button(if info.is_some() { "Update from FLiNG" } else { "Download from FLiNG" }).clicked() {
            op = Some(TrainerOp::Download);
        }
        if ui.button("Find on FLiNG").clicked() {
            op = Some(TrainerOp::Find);
        }
        if ui.button("Import file…").clicked() {
            op = Some(TrainerOp::Import);
        }
        if info.is_some() {
            if ui.button("Start trainer").on_hover_text("Start the game first, most trainers look for its window.").clicked() {
                op = Some(TrainerOp::Start);
            }
            if ui.button("Remove trainer").clicked() {
                op = Some(TrainerOp::Remove);
            }
            if ui.button("Folder").clicked() {
                op = Some(TrainerOp::OpenFolder);
            }
        }
    });
    let list = crate::trainercheats::list(&key, entry.name());
    if !list.is_empty() {
        ui.label(RichText::new("Cheats are switched when the overlay closes. Numbers are saved for you to type into the trainer.").small().color(pal().text_dim));
        let mut saved = crate::trainercheats::load(&key);
        let mut changed = false;
        for c in list {
            let mut on = saved.on.contains(&c.keys);
            if toggle_row(ui, &mut on, c.name.clone()).changed() {
                if on { saved.on.insert(c.keys.clone()); } else { saved.on.remove(&c.keys); }
                changed = true;
            }
            if let Some(default) = c.default {
                let mut v = *saved.values.get(&c.keys).unwrap_or(&default);
                if ui.add_sized([110.0, 28.0], egui::DragValue::new(&mut v).range(0.0..=99_999_999.0)).changed() {
                    saved.values.insert(c.keys.clone(), v);
                    changed = true;
                }
            }
        }
        if changed {
            crate::trainercheats::save(&key, &saved);
        }
    }
    ui.separator();
    ui.label(RichText::new("Cheat Engine").strong());
    if crate::celinux::ui(ui) {
        crate::celinux::download(ui.ctx());
        op = Some(TrainerOp::CeDownload);
    }
    ui.horizontal_wrapped(|ui| {
        if ui.button("Find table").on_hover_text("Search FearLess (needs your account there). The next .CT that arrives in Downloads is added.").clicked() {
            op = Some(TrainerOp::CeFind);
        }
        if cheat_engine.is_empty() {
            let installer = cached_scan(ui.ctx(), egui::Id::new("ce-installer"), || dirs::download_dir().and_then(|d| launch::find_ce_installer(&d)));
            if let Some(file) = installer
                && ui.button("Install Cheat Engine").on_hover_text("Runs the installer from Downloads. Keep the folder it suggests, and decline any extra offers.").clicked()
            {
                op = Some(TrainerOp::CeInstall(file));
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(3));
            if ui.button("Choose program…").on_hover_text("cheatengine-x86_64.exe from an installed or unpacked Cheat Engine folder").clicked() {
                op = Some(TrainerOp::CePick);
            }
            return;
        }
        let table = crate::trainercheats::table_path(&key).is_file();
        if ui.button("Start Cheat Engine").on_hover_text("Start the game first.").clicked() {
            op = Some(TrainerOp::CeStart);
        }
        if ui.button(if table { "Replace cheat table…" } else { "Add cheat table…" }).clicked() {
            op = Some(TrainerOp::CeTable);
        }
        if table && ui.button("Remove table").clicked() {
            op = Some(TrainerOp::CeRemoveTable);
        }
        if ui.button("Change program…").clicked() {
            op = Some(TrainerOp::CePick);
        }
    });
    let items = crate::cheattable::list(&key);
    if !items.is_empty() {
        let states = crate::cheattable::states(&key, &items);
        for (item, mut on) in items.iter().zip(states) {
            let name = format!("{}{}", "    ".repeat(item.depth), item.name);
            if item.group {
                ui.label(RichText::new(name).strong());
            } else if toggle_row(ui, &mut on, name).changed() {
                crate::cheattable::set(&key, item, on);
            }
        }
        // keeps the switches in step with Cheat Engine
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }
    {
        ui.label(RichText::new("Single-player only. Online games may ban you.").small().color(pal().text_dim));
    }
    if let Some(op) = op {
        actions.push(Action::Trainer(key, op));
    }
}

/// Playnite's HowLongToBeat block: a bar of the three times and the numbers under it.
fn hltb_panel(ui: &mut egui::Ui, state: crate::hltb::State) -> bool {
    let mut retry = false;
    ui.label(RichText::new("HOWLONGTOBEAT").size(12.5).strong().color(pal().text_dim));
    ui.add_space(6.0);
    egui::Frame::NONE.fill(Color32::from_white_alpha(9)).inner_margin(egui::Margin::symmetric(10, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width().min(460.0));
        match state {
            crate::hltb::State::Done(t) => {
                let total = t.full.max(t.plus).max(t.main).max(1) as f32;
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
                let x = |secs: u64| r.left() + r.width() * (secs as f32 / total);
                let (a, b) = (x(t.main), x(t.plus.max(t.main)));
                let p = ui.painter();
                p.rect_filled(Rect::from_min_max(r.left_top(), egui::pos2(a, r.bottom())), 0.0, Color32::from_rgb(0, 150, 140));
                p.rect_filled(Rect::from_min_max(egui::pos2(a, r.top()), egui::pos2(b, r.bottom())), 0.0, Color32::from_rgb(52, 98, 230));
                p.rect_filled(Rect::from_min_max(egui::pos2(b, r.top()), r.right_bottom()), 0.0, Color32::from_rgb(34, 150, 34));
                ui.add_space(8.0);
                ui.columns(3, |cols| {
                    for (c, (name, v)) in cols.iter_mut().zip([("Main story", t.main), ("Main + extra", t.plus), ("Completionist", t.full)]) {
                        c.vertical_centered(|ui| {
                            ui.label(RichText::new(name).size(12.0).color(pal().text_dim));
                            ui.label(RichText::new(hltb_hours(v)).size(13.5).strong().color(pal().text));
                        });
                    }
                });
            }
            crate::hltb::State::Loading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Looking up…").color(pal().text_dim));
                });
            }
            crate::hltb::State::NotFound => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Not on HowLongToBeat").color(pal().text_dim));
                    retry = ui.small_button("Retry").clicked();
                });
            }
            crate::hltb::State::Unavailable => {
                ui.horizontal(|ui| {
                    retry = ui.small_button("Retry").on_hover_text("Settings > HowLongToBeat shows what was tried").clicked();
                });
            }
        }
    });
    retry
}

/// Title-bar button drawn like Playnite's: Marlett glyph, grey, white on hover, no background (not even for close).
fn win_button(ui: &mut egui::Ui, rect: Rect, kind: u8, maximized: bool) -> egui::Response {
    let resp = ui.interact(rect, egui::Id::new(("win_btn", kind)), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let col = if resp.hovered() || resp.has_focus() { Color32::WHITE } else { pal().win_btn };
    let st = Stroke::new(1.0_f32, col);
    // Whole pixels + 0.5 keep the one-pixel lines crisp.
    let (cx, cy) = (rect.center().x.round(), rect.center().y.round());
    let pt = |dx: f32, dy: f32| egui::pos2(cx + dx + 0.5, cy + dy + 0.5);
    let p = ui.painter();
    // Marlett's boxes have a 2 px top edge (the title bar of the little window).
    let boxed = |a: egui::Pos2, b: egui::Pos2| {
        p.rect_filled(Rect::from_min_max(a, egui::pos2(b.x, a.y + 2.0)), 0.0, col);
        p.rect_stroke(Rect::from_min_max(a, b), 0.0, st, StrokeKind::Middle);
    };
    match kind {
        0 => {
            p.rect_filled(Rect::from_min_max(pt(-4.5, 3.0), pt(4.5, 4.5)), 0.0, col);
        }
        1 if maximized => {
            // Back window (top + right edges), then the front one.
            p.rect_filled(Rect::from_min_max(pt(-2.0, -5.0), pt(5.0, -3.0)), 0.0, col);
            p.line_segment([pt(5.0, -5.0), pt(5.0, 1.0)], st);
            p.line_segment([pt(3.0, 1.0), pt(5.0, 1.0)], st);
            boxed(pt(-5.0, -2.0), pt(2.0, 4.0));
        }
        1 => {
            boxed(pt(-5.0, -4.0), pt(5.0, 4.0));
        }
        _ => {
            let st2 = Stroke::new(1.6_f32, col);
            p.line_segment([pt(-4.5, -4.5), pt(4.5, 4.5)], st2);
            p.line_segment([pt(-4.5, 4.5), pt(4.5, -4.5)], st2);
        }
    }
    resp
}

/// The box for older CPUs: facts that decide how much a slow CPU can do, and the shader cache tweak.
/// Name of a saved Proton folder for a combo box; a folder that is no longer there says so.
fn proton_label(saved: &str) -> String {
    let name = std::path::Path::new(saved).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if crate::compat::is_proton(std::path::Path::new(saved)) { name } else { format!("{name} (not installed)") }
}

/// The "Proton for this game" choice in a game's Tweaks window. `saved` is the game's own Proton folder
/// (empty = default). Only Protons that are installed are offered. True when it changed.
fn game_proton_picker(ui: &mut egui::Ui, saved: &mut String, default_name: &str, protons: &[std::path::PathBuf], note: Option<&str>) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Proton for this game:");
        let current = if saved.is_empty() { format!("Default ({default_name})") } else { proton_label(saved) };
        egui::ComboBox::from_id_salt("game_proton").selected_text(current).width(300.0).show_ui(ui, |ui| {
            if ui.selectable_label(saved.is_empty(), format!("Default ({default_name})")).clicked() && !saved.is_empty() {
                saved.clear();
                changed = true;
            }
            for p in protons {
                let path = p.to_string_lossy().into_owned();
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if ui.selectable_label(*saved == path, name).clicked() && *saved != path {
                    *saved = path;
                    changed = true;
                }
            }
        });
    });
    if !saved.is_empty() && !crate::compat::is_proton(std::path::Path::new(saved.as_str())) {
    }
    if let Some(n) = note {
        ui.label(RichText::new(n).small().color(Color32::from_rgb(0xE4, 0xAE, 0x39)));
    }
    ui.add_space(6.0);
    changed
}

fn cpu_tweaks_box(ui: &mut egui::Ui, tw: &mut settings::Tweaks) -> bool {
    let mut changed = false;
    let info = crate::gpu::cpu_info();
    let warn = Color32::from_rgb(0xE0, 0x90, 0x30);
    egui::Frame::new()
        .fill(Color32::from_rgb(0x1C, 0x1C, 0x1C))
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Older CPU").strong().size(15.0));
            let head = if info.model.is_empty() { "This CPU has no AVX2.".to_string() } else { format!("{}: no AVX2.", info.model) };
            ui.label(RichText::new(format!("{head} On an older CPU the CPU is often what limits the frame rate, so these are worth a look.")).small().weak());
            ui.add_space(4.0);

            // Clock governor: GameMode switches it to "performance" while a game runs.
            let gov = crate::gpu::governor();
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("CPU governor right now: {}", gov.as_deref().unwrap_or("unknown"))).small());
                if tw.gamemode {
                } else {
                    ui.colored_label(warn, RichText::new("GameMode is off, so the CPU may stay at lower clocks while you play.").small());
                    if ui.small_button("Turn on GameMode").clicked() {
                        tw.set("gamemode", true);
                        changed = true;
                    }
                }
            });

            // NTSYNC
            if tw.no_ntsync {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(warn, RichText::new("NTSYNC is switched off in the Performance tweaks, which makes games use more CPU.").small());
                    if ui.small_button("Switch it back on").clicked() {
                        tw.set("no_ntsync", false);
                        changed = true;
                    }
                });
            } else if info.ntsync {
            } else {
                ui.colored_label(warn, RichText::new("No /dev/ntsync: the kernel module is not loaded, so Wine falls back to a slower way of syncing. Try `sudo modprobe ntsync` (needs Linux 6.14+).").small());
            }

            // Proton builds made for newer CPUs
            if !info.newer_cpu_protons.is_empty() {
                ui.colored_label(
                    warn,
                    RichText::new(format!("Do not use these Proton builds, they need a newer CPU and crash on start: {}.", info.newer_cpu_protons.join(", "))).small(),
                );
            }

            // The one tweak that lives here.
            let mut cache = tw.is_on("mesa_cache_size");
            ui.horizontal(|ui| {
                if switch(ui, &mut cache).changed() {
                    tw.set("mesa_cache_size", cache);
                    changed = true;
                }
                ui.label(RichText::new("Bigger shader cache (10 GB)").size(14.0));
                ui.label(RichText::new("MESA_SHADER_CACHE_MAX_SIZE=10G").small().weak().monospace());
            })
            .response
            .on_hover_text("Mesa keeps compiled shaders in a cache of about 1 GB by default and throws the oldest out when it is full. With a slow CPU every recompile costs a stutter, so a bigger cache means fewer of them.");

            mitigations_row(ui, info.mitigations, warn);
        });
    changed
}

/// The kernel security fixes (Spectre, Meltdown, ...): shows their state and can turn them off or on
/// again through the boot options, after a warning. Takes effect after a restart.
fn mitigations_row(ui: &mut egui::Ui, active: bool, warn: Color32) {
    use crate::mitig::{self, Job};
    let ctx = ui.ctx().clone();
    let tgt_id = egui::Id::new("mitig_target");
    let set_id = egui::Id::new("mitig_set");
    let ask_id = egui::Id::new("mitig_ask");
    let msg_id = egui::Id::new("mitig_msg");
    let target: Option<mitig::Target> = ctx.data_mut(|d| d.get_temp_mut_or_insert_with(tgt_id, mitig::detect).clone());
    let mut saved: bool = ctx.data_mut(|d| d.get_temp_mut_or_insert_with(set_id, || target.as_ref().map(mitig::is_set).unwrap_or(false)).clone());
    let running_off = mitig::running_with_off();
    let mut ask: bool = ctx.data(|d| d.get_temp(ask_id)).unwrap_or(false);

    match mitig::state() {
        Job::Working => {
            ui.horizontal(|ui| {
                ui.spinner();
            });
            ctx.request_repaint_after(Duration::from_millis(300));
            return;
        }
        Job::Done(r) => {
            let text = match r {
                Ok(m) => m,
                Err(e) => format!("Not changed: {e}"),
            };
            ctx.data_mut(|d| {
                d.insert_temp(msg_id, text);
                d.remove::<bool>(set_id);
                d.insert_temp(ask_id, false);
            });
            mitig::clear();
            ask = false;
            saved = target.as_ref().map(mitig::is_set).unwrap_or(false);
            ctx.data_mut(|d| d.insert_temp(set_id, saved));
        }
        Job::Idle => {}
    }
    if let Some(m) = ctx.data(|d| d.get_temp::<String>(msg_id)) {
        ui.label(RichText::new(m).small());
    }

    if running_off {
        ui.colored_label(warn, RichText::new("The kernel's CPU security fixes are off right now (mitigations=off).").small());
    } else if saved {
        ui.colored_label(warn, RichText::new("mitigations=off is saved in the boot options. The security fixes go off after a restart.").small());
    } else if active {
        ui.label(RichText::new("Turning these off is faster but less secure.").small().weak());
    } else {
        return;
    }

    let Some(t) = target else {
        if !running_off && !saved {
            ui.label(RichText::new("Only GRUB and systemd-boot are supported.").small().weak());
            let why = ctx.data_mut(|d| d.get_temp_mut_or_insert_with(egui::Id::new("mitig_why"), mitig::diagnose).clone());
            ui.add(egui::Label::new(RichText::new(format!("What Morpheus checked: {why}.")).small().weak()).selectable(true));
        }
        return;
    };
    if running_off || saved {
        if ui.small_button("Turn the security fixes back on").on_hover_text(format!("Removes mitigations=off from {}. Asks for your password; takes effect after a restart.", t.name())).clicked() {
            mitig::start(t, false);
        }
    } else if !ask {
        if ui.small_button("Turn off the security fixes…").clicked() {
            ctx.data_mut(|d| d.insert_temp(ask_id, true));
        }
    } else {
        ui.colored_label(
            warn,
            RichText::new(format!(
                "This adds mitigations=off to {} for every boot, for every program on this computer, not only games. It can speed up an older CPU, but it leaves it open to attacks like Spectre and Meltdown (for example from a malicious web page script or program). Morpheus keeps a backup of the file (.morpheus-bak) and asks for your password. Takes effect after a restart.",
                t.name()
            ))
            .small(),
        );
        ui.horizontal(|ui| {
            if ui.small_button("Yes, turn them off").clicked() {
                ctx.data_mut(|d| d.insert_temp(ask_id, false));
                mitig::start(t.clone(), true);
            }
            if ui.small_button("Cancel").clicked() {
                ctx.data_mut(|d| d.insert_temp(ask_id, false));
            }
        });
    }
}

/// The square gear button on a game's action row.
/// The Tweaks panel, one look for a game's Tweaks window and for Settings → Tweaks: how many are on,
/// then a collapsible box per category (description, variable, switch) and the audio buffer.
/// `scope` keeps the widget ids of the two apart. Returns true when something changed.
fn tweaks_panel(ui: &mut egui::Ui, tw: &mut settings::Tweaks, scope: &str, intro: &str) -> bool {
    let mut changed = false;
    ui.label(RichText::new(format!("{} on", tw.active_count())).strong());
    ui.label(RichText::new(intro).small().weak());
    ui.add_space(6.0);
    // Presets for AMD Polaris cards (RX 4xx / 5xx): only on a machine that has one.
    if crate::gpu::has_polaris() {
        egui::Frame::new()
            .fill(Color32::from_rgb(0x1C, 0x1C, 0x1C))
            .corner_radius(4.0)
            .inner_margin(egui::Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("AMD Polaris presets").strong().size(15.0));
                ui.add_space(4.0);
                let mut active_desc: Option<&str> = None;
                ui.horizontal_wrapped(|ui| {
                    for p in settings::POLARIS_PRESETS {
                        let on = tw.preset_is_on(p);
                        if on {
                            active_desc = Some(p.desc);
                        }
                        if ui.selectable_label(on, p.name).on_hover_text(p.desc).clicked() {
                            if on {
                                tw.clear_presets();
                            } else {
                                tw.apply_preset(p);
                            }
                            changed = true;
                        }
                    }
                });
                if let Some(d) = active_desc {
                    ui.label(RichText::new(d).small().weak());
                }
            });
        ui.add_space(6.0);
    }
    // Older CPUs (no AVX2: Sandy / Ivy Bridge, Xeon E5 v1 / v2): what is worth checking and one tweak.
    if !crate::gpu::cpu_has_avx2() {
        changed |= cpu_tweaks_box(ui, tw);
        ui.add_space(6.0);
    }
    let mut cats: Vec<&str> = Vec::new();
    for d in settings::TWEAK_DEFS {
        if settings::CPU_BOX_TWEAKS.contains(&d.id) {
            continue;
        }
        if !cats.contains(&d.cat) {
            cats.push(d.cat);
        }
    }
    for cat in cats {
        let on_count = settings::TWEAK_DEFS.iter().filter(|d| d.cat == cat && tw.is_on(d.id) && !settings::CPU_BOX_TWEAKS.contains(&d.id)).count();
        let head = if on_count > 0 { format!("{cat}  ·  {on_count} on") } else { cat.to_string() };
        egui::CollapsingHeader::new(RichText::new(head).strong().size(15.0))
            .id_salt(("tweaks_cat", scope, cat))
            .default_open(false)
            .show(ui, |ui| {
                for d in settings::TWEAK_DEFS.iter().filter(|d| d.cat == cat && !settings::CPU_BOX_TWEAKS.contains(&d.id)) {
                    let mut on = tw.is_on(d.id);
                    if tweak_row(ui, d.desc, d.var, &mut on).changed() {
                        tw.set(d.id, on);
                        changed = true;
                    }
                }
            });
    }
    let audio_head = if tw.audio_latency_ms > 0 { format!("Audio  ·  {} ms buffer", tw.audio_latency_ms) } else { "Audio".to_string() };
    egui::CollapsingHeader::new(RichText::new(audio_head).strong().size(15.0))
        .id_salt(("tweaks_cat", scope, "Audio"))
        .default_open(false)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Audio buffer").size(14.0));
                ui.label(RichText::new("PULSE_LATENCY_MSEC").small().weak().monospace());
                let cur = tw.audio_latency_ms;
                let label = if cur == 0 { "Default".to_string() } else { format!("{cur} ms") };
                egui::ComboBox::from_id_salt(("tweaks_audio_latency", scope)).selected_text(label).show_ui(ui, |ui| {
                    for ms in settings::AUDIO_LATENCY_CHOICES {
                        let l = if ms == 0 { "Default".to_string() } else { format!("{ms} ms") };
                        if ui.selectable_value(&mut tw.audio_latency_ms, ms, l).changed() {
                            changed = true;
                        }
                    }
                });
            });
        });
    changed
}

/// A settings row as in Playnite: the label on the left in a dark bar, the on / off switch on the right.
/// Drop-in for `ui.checkbox(&mut value, label)`: `changed()` / `on_hover_text()` work on the result.
/// The small cross of a notification card and of the panel's header.
fn cross_button(ui: &mut egui::Ui) -> egui::Response {
    let r = ui.add(egui::Button::new("").frame(false).min_size(vec2(22.0, 22.0)));
    let c = r.rect.center();
    let pen = Stroke::new(1.6, if r.hovered() { Color32::WHITE } else { pal().text });
    ui.painter().line_segment([c + vec2(-4.0, -4.0), c + vec2(4.0, 4.0)], pen);
    ui.painter().line_segment([c + vec2(-4.0, 4.0), c + vec2(4.0, -4.0)], pen);
    if r.has_focus() {
        focus_rim(ui.painter(), r.rect, 3.0);
    }
    r
}

/// The bell of the top bar with the number of waiting notifications on a red badge.
fn bell_button(ui: &mut egui::Ui, count: usize, open: bool) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(vec2(38.0, 28.0), Sense::hover());
    let r = ui.interact(rect, egui::Id::new("bell-button"), Sense::click()).on_hover_text("Notifications");
    let p = ui.painter();
    if open || r.hovered() {
        p.rect_filled(rect, 3.0, if open { pal().btn_hover } else { pal().btn });
    }
    let c = rect.center() + vec2(-3.0, 0.0);
    let ink = if count > 0 { pal().text } else { pal().text_dim };
    // dome, flared rim and clapper
    let mut pts = vec![c + vec2(-7.0, 5.0), c + vec2(-5.5, 3.5), c + vec2(-5.0, -1.0)];
    for i in 0..=8 {
        let a = std::f32::consts::PI * (1.0 + i as f32 / 8.0);
        pts.push(c + vec2(5.0 * a.cos(), -1.0 + 5.5 * a.sin()));
    }
    pts.extend([c + vec2(5.0, -1.0), c + vec2(5.5, 3.5), c + vec2(7.0, 5.0)]);
    p.add(egui::Shape::convex_polygon(pts, ink, Stroke::NONE));
    p.circle_filled(c + vec2(0.0, 7.0), 1.8, ink);
    if count > 0 {
        let b = c + vec2(8.0, -6.0);
        p.circle_filled(b, 7.5, Color32::from_rgb(0xE5, 0x3A, 0x1F));
        p.text(b, egui::Align2::CENTER_CENTER, count.min(99).to_string(), egui::FontId::proportional(10.5), Color32::WHITE);
    }
    r
}

fn toggle_row(ui: &mut egui::Ui, on: &mut bool, label: impl Into<egui::WidgetText>) -> egui::Response {
    let label: egui::WidgetText = label.into();
    let mut sw: Option<egui::Response> = None;
    let row = egui::Frame::new()
        .fill(Color32::from_rgb(0x1C, 0x1C, 0x1C))
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(14, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // switch first (at the right), then the label in what is left, wrapping
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 20.0), Layout::right_to_left(Align::Center), |ui| {
                sw = Some(switch(ui, on));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(label).wrap());
                });
            });
        });
    if let Some(sw) = &sw {
        padnav::set_row(ui.ctx(), sw.id, row.response.rect);
    }
    sw.unwrap_or(row.response)
}

/// One tweak: the switch keeps its place at the right edge at any width. The variable's name sits
/// beside it in a column of its own, and is left to the tooltip when there is no room.
fn tweak_row(ui: &mut egui::Ui, desc: &str, var: &str, on: &mut bool) -> egui::Response {
    let width = ui.available_width().min(820.0);
    let var_w = if width < 520.0 { 0.0 } else { (width * 0.4).min(330.0) };
    let row = ui.allocate_ui_with_layout(vec2(width, 24.0), Layout::right_to_left(Align::Center), |ui| {
        let sw = switch(ui, on);
        ui.add_space(8.0);
        if var_w > 0.0 {
            ui.allocate_ui_with_layout(vec2(var_w, 22.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(var_w);
                ui.add(egui::Label::new(RichText::new(var).small().weak().monospace()).truncate()).on_hover_text(var);
            });
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(desc).size(14.0)).truncate()).on_hover_text(format!("{desc}\n{var}"));
        });
        sw
    });
    padnav::set_row(ui.ctx(), row.inner.id, row.response.rect);
    row.inner
}

/// A small on / off switch; `changed()` on the response when it was clicked (or activated with the pad).
fn switch(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(38.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let off_bg = Color32::from_gray(64);
    let on_bg = pal().focus_rim; // theme accent (OLED light grey), not green
    let bg = Color32::from_rgb(
        (off_bg.r() as f32 + (on_bg.r() as f32 - off_bg.r() as f32) * t) as u8,
        (off_bg.g() as f32 + (on_bg.g() as f32 - off_bg.g() as f32) * t) as u8,
        (off_bg.b() as f32 + (on_bg.b() as f32 - off_bg.b() as f32) * t) as u8,
    );
    let r = rect.height() / 2.0;
    ui.painter().rect_filled(rect, r, if resp.has_focus() { bg.gamma_multiply(1.3) } else if resp.hovered() { bg.gamma_multiply(1.15) } else { bg });
    let cx = egui::lerp((rect.left() + r)..=(rect.right() - r), t);
    let knob_off = Color32::from_gray(245);
    let knob_on = Color32::from_rgb(0x16, 0x18, 0x1D);
    let lerp_u8 = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
    let knob = Color32::from_rgb(lerp_u8(knob_off.r(), knob_on.r()), lerp_u8(knob_off.g(), knob_on.g()), lerp_u8(knob_off.b(), knob_on.b()));
    ui.painter().circle_filled(egui::pos2(cx, rect.center().y), r - 3.0, knob);
    if resp.has_focus() {
        // an outline around the switch: a brighter fill alone can't be seen on a switch that is on
        ui.painter().rect_stroke(rect.expand(2.5), r + 2.5, Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Outside);
    }
    resp
}

fn icon_button(ui: &mut egui::Ui, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    ui.painter().rect_filled(rect, 3.0, header_button_fill(resp.hovered()));
    let (c, r) = (rect.center(), 8.0_f32);
    let col = header_button_ink(resp.hovered());
    let p = ui.painter();
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        let d = vec2(a.cos(), a.sin());
        p.line_segment([c + d * (r * 0.7), c + d * r], Stroke::new(r * 0.38, col));
    }
    p.circle_stroke(c, r * 0.62, Stroke::new(2.2_f32, col));
    if resp.has_focus() {
        focus_rim(p, rect, 3.0);
    }
    resp.on_hover_text(tip)
}

/// With the system title bar off, the window's edges are resized by hand.
fn edge_resize(ctx: &egui::Context) {
    let (maximized, pos, pressed, rect) = ctx.input(|i| (i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false), i.pointer.hover_pos(), i.pointer.primary_pressed(), i.content_rect()));
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("morpheus-border")));
    // (no outline: Playnite's window has none either)
    let _ = (&painter, rect);
    let Some(p) = pos else { return };
    if maximized {
        return;
    }
    use egui::ResizeDirection as D;
    const E: f32 = 5.0;
    let (l, r, t, b) = (p.x - rect.left() < E, rect.right() - p.x < E, p.y - rect.top() < E, rect.bottom() - p.y < E);
    let (dir, icon) = match (l, r, t, b) {
        (true, _, true, _) => (D::NorthWest, egui::CursorIcon::ResizeNwSe),
        (_, true, true, _) => (D::NorthEast, egui::CursorIcon::ResizeNeSw),
        (true, _, _, true) => (D::SouthWest, egui::CursorIcon::ResizeNeSw),
        (_, true, _, true) => (D::SouthEast, egui::CursorIcon::ResizeNwSe),
        (true, ..) => (D::West, egui::CursorIcon::ResizeHorizontal),
        (_, true, ..) => (D::East, egui::CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (D::North, egui::CursorIcon::ResizeVertical),
        (_, _, _, true) => (D::South, egui::CursorIcon::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(icon);
    if pressed {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
}

fn group_header(ui: &mut egui::Ui, label: &str, key: &str, count: usize, collapsed: bool) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let resp = ui.interact(rect, group_id(key), Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    if resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, pal().row_hover);
    }
    if resp.has_focus() {
        focus_box(ui.painter(), rect, 3.0);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let p = ui.painter();
    p.text(rect.left_center() + vec2(15.0, 0.0), Align2::CENTER_CENTER, if collapsed { "+" } else { "–" }, FontId::proportional(14.0), pal().text);
    p.text(rect.left_center() + vec2(32.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(13.5), pal().text);
    let cg = p.layout_no_wrap(count.to_string(), FontId::proportional(11.5), pal().text_dim);
    let bw = (cg.size().x + 14.0).max(26.0);
    let badge = Rect::from_min_size(egui::pos2(rect.right() - 10.0 - bw, rect.center().y - 9.0), vec2(bw, 18.0));
    p.rect_filled(badge, 3.0, pal().group_hover);
    p.text(badge.center(), Align2::CENTER_CENTER, count.to_string(), FontId::proportional(11.5), pal().text_dim);
    resp
}

/// One game in the left list: a small icon, the name, a dot while it runs.
fn list_row(ui: &mut egui::Ui, entry: &Entry, cover: Option<&std::path::Path>, selected: bool, state: RunState, ach: Option<(usize, usize)>) -> egui::Response {
    const H: f32 = 26.0;
    // A stable id (not the position), so the keyboard / controller focus stays on a game when the list changes.
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), H), Sense::hover());
    let resp = ui.interact(rect, card_id(&entry.key()), Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    if selected {
        ui.painter().rect_filled(rect, 0.0, pal().row_sel);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, pal().row_hover);
    }
    if resp.has_focus() {
        focus_box(ui.painter(), rect, 3.0);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let icon = Rect::from_center_size(rect.left_center() + vec2(22.0, 0.0), vec2(18.0, 18.0));
    let drawn = cover.is_some_and(|p| paint_image_fill(ui, icon, p, vec2(0.5, 0.12)));
    if !drawn {
        ui.painter().rect_filled(icon, 2.0, placeholder_color(entry.name()));
        let initial: String = entry.name().chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
        ui.painter().text(icon.center(), Align2::CENTER_CENTER, initial, FontId::proportional(11.0), Color32::from_white_alpha(210));
    }
    let missing = !entry.is_installed();
    if missing {
        ui.painter().rect_filled(icon, 2.0, Color32::from_black_alpha(120));
    }
    let dot = match state {
        RunState::Idle => None,
        RunState::Running => Some(Color32::from_rgb(90, 200, 120)),
        RunState::Suspended => Some(Color32::from_rgb(240, 160, 50)),
    };
    let mut right_pad = if dot.is_some() { 26.0 } else { 10.0 };
    if crate::favs::is(&entry.key()) {
        ui.painter().text(rect.right_center() - vec2(right_pad + 6.0, 0.0), Align2::CENTER_CENTER, "★", FontId::proportional(13.0), Color32::from_gray(235));
        right_pad += 18.0;
    }
    if let Some(color) = dot {
        ui.painter().circle_filled(rect.right_center() - vec2(14.0, 0.0), 4.5, color);
    }
    if let Some((done, total)) = ach {
        let text = if total > 0 { format!("{done}/{total}") } else { done.to_string() };
        let color = if total > 0 && done >= total { Color32::from_rgb(90, 200, 120) } else { Color32::from_gray(130) };
        let g = ui.painter().layout_no_wrap(text, FontId::proportional(11.0), color);
        let w = g.size().x;
        let x = rect.right() - right_pad - w;
        ui.painter().galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, color);
        right_pad += w + 8.0;
    }
    let max_w = (rect.width() - 42.0 - right_pad).max(20.0);
    let name_col = if resp.has_focus() {
        Color32::WHITE
    } else if missing {
        Color32::from_gray(125) // not installed: greyed out, like Playnite
    } else {
        pal().text
    };
    let mut job = egui::text::LayoutJob::simple(entry.name().to_string(), FontId::proportional(13.5), name_col, max_w);
    job.wrap.max_rows = 1;
    let galley = ui.painter().layout_job(job);
    let y = rect.center().y - galley.size().y / 2.0;
    ui.painter().galley(egui::pos2(rect.left() + 42.0, y), galley, name_col);
    resp
}

fn paint_cover(ui: &egui::Ui, rect: Rect, entry: &Entry, cover: Option<&std::path::Path>) {
    match cover {
        Some(path) => {
            ui.painter().rect_filled(rect, 2.0, Color32::from_gray(30));
            egui::Image::new(format!("file://{}", path.display())).corner_radius(2.0).paint_at(ui, rect);
        }
        None => {
            ui.painter().rect_filled(rect, 2.0, placeholder_color(entry.name()));
            let initials: String = entry.name().split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase();
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, initials, FontId::proportional(rect.width() * 0.28), Color32::from_white_alpha(200));
        }
    }
}

fn placeholder_color(name: &str) -> Color32 {
    let h = name.bytes().fold(5381u32, |a, b| a.wrapping_mul(33) ^ b as u32);
    hsv_to_rgb((h % 360) as f32, 0.45, 0.42)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Color32 {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Color32::from_rgb(((r + m) * 255.0) as u8, ((g + m) * 255.0) as u8, ((b + m) * 255.0) as u8)
}

/// What is drawn in front of a link name.
enum LinkIconShape {
    Glyph(char, egui::FontFamily),
    Tex(egui::TextureHandle),
}

/// The icon for a link's address, found the way the ThemeExtras Playnite extension finds it (see
/// `crate::linkicons`). While it is still being looked up, and for links without one, it is the plain link glyph.
fn link_icon(ctx: &egui::Context, target: &str, kind: crate::links::Kind) -> LinkIconShape {
    use crate::linkicons::{Fam, Icon};
    let fallback = || LinkIconShape::Glyph(ic::LINK, egui::FontFamily::Name(ICO_FAMILY.into()));
    // Vortex's link points at a GitHub page (its download page), which would give it GitHub's icon: it has its own.
    if kind == crate::links::Kind::Vortex {
        let id = egui::Id::new("link_icon_tex_vortex");
        if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
            return LinkIconShape::Tex(t);
        }
        return match image::load_from_memory(crate::linkicons::VORTEX_PNG) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let ci = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
                let t = ctx.load_texture("link_icon_vortex", ci, egui::TextureOptions::LINEAR);
                ctx.data_mut(|d| d.insert_temp(id, t.clone()));
                LinkIconShape::Tex(t)
            }
            Err(_) => fallback(),
        };
    }
    let c = ctx.clone();
    match crate::linkicons::get(target, move || c.request_repaint()) {
        Some(Icon::Font(ch, Fam::FontAwesome)) => LinkIconShape::Glyph(ch, egui::FontFamily::Name("fa-brands".into())),
        Some(Icon::Font(ch, Fam::Brands)) => LinkIconShape::Glyph(ch, egui::FontFamily::Name("linkbrands".into())),
        Some(Icon::Image(bytes)) => {
            let Some(host) = crate::linkicons::host_of(target) else { return fallback() };
            let id = egui::Id::new(("link_icon_tex", host.clone()));
            if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
                return LinkIconShape::Tex(t);
            }
            match image::load_from_memory(&bytes) {
                Ok(img) => {
                    let rgba = img.to_rgba8();
                    let ci = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
                    let t = ctx.load_texture(format!("link_icon_{host}"), ci, egui::TextureOptions::LINEAR);
                    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
                    LinkIconShape::Tex(t)
                }
                Err(_) => fallback(),
            }
        }
        None => fallback(),
    }
}

/// The folders in which a game's config and saves may be.
fn link_places(entry: &Entry, appid: Option<u32>) -> crate::links::Places {
    let mut prefixes: Vec<std::path::PathBuf> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let home = dirs::home_dir();
    let dir = match entry {
        Entry::Steam(g) => {
            if let Some(id) = appid {
                prefixes.push(achievements::steam_prefix(&g.install_dir, id));
            }
            Some(g.install_dir.clone())
        }
        Entry::Local(g) => {
            prefixes.push(runner::prefix_dir(&g.id));
            // a prefix named on the game's own command line
            for word in g.command.split_whitespace().chain(g.args.split_whitespace()) {
                if let Some(p) = word.strip_prefix("WINEPREFIX=") {
                    prefixes.push(crate::library::expand_tilde(p.trim_matches('"')));
                }
            }
            prefixes.extend(home.iter().map(|h| h.join(".wine")));
            let exe = crate::library::expand_tilde(g.command.trim());
            if exe.is_file() {
                names.extend(crate::names::from_path(&exe));
            }
            Entry::local_folder(g, "")
        }
    };
    names.extend(dir.as_deref().and_then(std::path::Path::file_name).map(|n| n.to_string_lossy().into_owned()).filter(|n| !crate::names::is_generic(n)));
    let mut users = Vec::new();
    for p in prefixes {
        for users_dir in [p.join("pfx/drive_c/users"), p.join("drive_c/users")] {
            for e in std::fs::read_dir(users_dir).into_iter().flatten().flatten() {
                if e.file_name() != "Public" && e.path().is_dir() {
                    users.push(e.path());
                }
            }
        }
    }
    let userdata = crate::steam::steam_roots()
        .iter()
        .flat_map(|r| std::fs::read_dir(r.join("userdata")).into_iter().flatten().flatten().map(|e| e.path()))
        .collect();
    crate::links::Places { users, home, userdata, names }
}

/// One entry of the links row: its icon and name, plain text that lights up under the pointer.
fn link_item(ui: &mut egui::Ui, icon: LinkIconShape, label: &str) -> egui::Response {
    let font = FontId::proportional(14.0);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal().text);
    let (icon_w, gap) = (18.0_f32, 5.0_f32); // ThemeExtras: an 18 x 18 icon, 5 px before the name
    let (rect, resp) = ui.allocate_exact_size(vec2(icon_w + gap + galley.size().x, 30.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        let hot = resp.hovered() || resp.has_focus();
        let tier = match label {
            "Platinum" => Some(Color32::from_rgb(0xB4, 0xC7, 0xDC)),
            "Gold" => Some(Color32::from_rgb(0xCF, 0xB5, 0x3B)),
            "Silver" => Some(Color32::from_rgb(0xC0, 0xC0, 0xC0)),
            "Bronze" => Some(Color32::from_rgb(0xCD, 0x7F, 0x32)),
            "Borked" => Some(Color32::from_rgb(0xFF, 0x50, 0x50)),
            _ => None,
        };
        let color = if hot { Color32::WHITE } else { tier.unwrap_or(pal().text) };
        let p = ui.painter();
        let icon_rect = Rect::from_center_size(egui::pos2(rect.left() + icon_w / 2.0, rect.center().y), vec2(icon_w, icon_w));
        match icon {
            LinkIconShape::Glyph(ch, fam) => {
                p.text(icon_rect.center(), Align2::CENTER_CENTER, ch.to_string(), FontId::new(icon_w, fam), color);
            }
            LinkIconShape::Tex(t) => {
                p.image(t.id(), icon_rect, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            }
        }
        p.text(egui::pos2(rect.left() + icon_w + gap, rect.center().y), Align2::LEFT_CENTER, label, font, color);
        if resp.has_focus() {
            focus_rim(p, rect.expand2(vec2(6.0, 0.0)), 3.0);
        }
    }
    resp
}

/// Helium's PlayButton: 190x45, 3 px corners, a left-to-right green gradient, triangle + bold "PLAY".
fn play_button(ui: &mut egui::Ui, running: bool, install: bool, installing: Option<crate::steam::Downloading>) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(190.0, 45.0), Sense::click());
    let hot = resp.hovered();
    let rgb = Color32::from_rgb;
    let stops: [(f32, Color32); 3] = match (running, hot) {
        (false, false) => [(0.0, rgb(0x4F, 0xC8, 0x2F)), (0.75, rgb(0x2B, 0xB9, 0x43)), (1.0, rgb(0x18, 0xB1, 0x4E))],
        (false, true) => [(0.0, rgb(0x6F, 0xD5, 0x1D)), (0.75, rgb(0x4A, 0xC6, 0x32)), (1.0, rgb(0x38, 0xBE, 0x3C))],
        // Steam's "RUNNING": the blue button with a cross (a click still asks the game to quit)
        (true, false) => [(0.0, rgb(0x1A, 0x8E, 0xF2)), (0.6, rgb(0x2D, 0x8C, 0xE8)), (1.0, rgb(0x2D, 0x73, 0xD6))],
        (true, true) => [(0.0, rgb(0x3C, 0xA2, 0xFF)), (0.6, rgb(0x4A, 0xA2, 0xF5)), (1.0, rgb(0x46, 0x8C, 0xE8))],
    };
    // Steam's blue for a game that has to be installed first.
    let stops = match (install && !running, hot) {
        (false, _) => stops,
        (true, false) => [(0.0, rgb(0x06, 0xBF, 0xFF)), (0.6, rgb(0x2D, 0x8C, 0xE8)), (1.0, rgb(0x2D, 0x73, 0xD6))],
        (true, true) => [(0.0, rgb(0x2E, 0xCB, 0xFF)), (0.6, rgb(0x4A, 0xA2, 0xF5)), (1.0, rgb(0x46, 0x8C, 0xE8))],
    };
    paint_rounded_gradient(ui.painter(), rect, 3.0, &stops);
    let ink = Color32::from_gray(245);
    let p = ui.painter();
    let label = match (running, install, installing) {
        (true, _, _) => "RUNNING".to_string(),
        (false, true, Some(d)) => match d.frac() {
            Some(f) => format!("INSTALLING {:.0}%", f * 100.0),
            None if d.started => "DOWNLOADING…".to_string(),
            None => "STARTING…".to_string(),
        },
        (false, true, None) => "INSTALL".to_string(),
        _ => "PLAY".to_string(),
    };
    let text = p.layout_no_wrap(label, bold_font(20.0), ink);
    let (icon_w, gap) = (12.0_f32, 12.0_f32);
    let x = (rect.center().x - (icon_w + gap + text.size().x) / 2.0).round();
    let y = rect.center().y;
    if running {
        let pen = Stroke::new(2.4, ink);
        p.line_segment([egui::pos2(x + 1.0, y - 5.0), egui::pos2(x + icon_w - 1.0, y + 5.0)], pen);
        p.line_segment([egui::pos2(x + 1.0, y + 5.0), egui::pos2(x + icon_w - 1.0, y - 5.0)], pen);
    } else if install {
        // download arrow over a tray
        let c = x + icon_w / 2.0;
        let pen = Stroke::new(2.0, ink);
        p.line_segment([egui::pos2(c, y - 8.0), egui::pos2(c, y + 2.0)], pen);
        p.line_segment([egui::pos2(c - 5.0, y - 3.0), egui::pos2(c, y + 2.0)], pen);
        p.line_segment([egui::pos2(c + 5.0, y - 3.0), egui::pos2(c, y + 2.0)], pen);
        p.line_segment([egui::pos2(x, y + 7.0), egui::pos2(x + icon_w, y + 7.0)], pen);
    } else {
        p.add(egui::Shape::convex_polygon(vec![egui::pos2(x, y - 7.0), egui::pos2(x + icon_w, y), egui::pos2(x, y + 7.0)], ink, Stroke::NONE));
    }
    p.galley(egui::pos2(x + icon_w + gap, y - text.size().y / 2.0), text, ink);
    if resp.has_focus() {
        focus_rim(p, rect, 3.0);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A rounded rectangle filled with a horizontal gradient; `stops` are (fraction across, colour), 0 to 1.
fn paint_rounded_gradient(p: &egui::Painter, rect: Rect, radius: f32, stops: &[(f32, Color32)]) {
    let w = rect.width();
    // Columns: the corner arcs, plus every colour stop.
    let mut xs: Vec<f32> = Vec::new();
    for i in 0..=4 {
        let d = radius * (1.0 - (i as f32 * std::f32::consts::FRAC_PI_2 / 4.0).cos());
        xs.push(d);
        xs.push(w - d);
    }
    xs.extend(stops.iter().map(|s| s.0 * w));
    xs.sort_by(f32::total_cmp);
    let colour = |x: f32| {
        let t = x / w;
        for pair in stops.windows(2) {
            let ((a, ca), (b, cb)) = (pair[0], pair[1]);
            if t <= b {
                return ca.lerp_to_gamma(cb, ((t - a) / (b - a).max(0.001)).clamp(0.0, 1.0));
            }
        }
        stops.last().map_or(Color32::TRANSPARENT, |s| s.1)
    };
    let mut mesh = egui::Mesh::default();
    for &x in &xs {
        let edge = x.min(w - x).clamp(0.0, radius);
        let inset = radius - (radius * radius - (radius - edge) * (radius - edge)).max(0.0).sqrt();
        mesh.colored_vertex(egui::pos2(rect.left() + x, rect.top() + inset), colour(x));
        mesh.colored_vertex(egui::pos2(rect.left() + x, rect.bottom() - inset), colour(x));
    }
    for i in 0..xs.len().saturating_sub(1) as u32 {
        let k = i * 2;
        mesh.add_triangle(k, k + 2, k + 3);
        mesh.add_triangle(k, k + 3, k + 1);
    }
    p.add(egui::Shape::mesh(mesh));
}

/// DetailsSemiTransparentButton: #d3d8e0 at 14 %, its glyph at half strength until hovered.
fn header_button_fill(hot: bool) -> Color32 {
    Color32::from_rgba_unmultiplied(0xD3, 0xD8, 0xE0, if hot { 70 } else { 36 })
}

fn header_button_ink(hot: bool) -> Color32 {
    Color32::from_white_alpha(if hot { 235 } else { 140 })
}

enum StatIcon {
    None,
    Glyph(char),
    Medal,
}

/// One header stat: icon, then a bold CAPS title over its value. All of them are 36 px tall with the two
/// lines at fixed heights, so they line up with each other whatever icon or progress bar they carry.
fn header_stat(ui: &mut egui::Ui, icon: StatIcon, title: &str, value: &str, bar: Option<(usize, usize)>, sense: Sense) -> egui::Response {
    let title_g = ui.painter().layout_no_wrap(title.to_string(), bold_font(14.0), pal().text);
    let value_g = ui.painter().layout_no_wrap(value.to_string(), FontId::proportional(14.0), pal().text_dim);
    let icon_w = match icon {
        StatIcon::None => 0.0,
        _ => 29.0,
    };
    let bar_w = 69.0;
    let value_w = value_g.size().x + if bar.is_some() { 10.0 + bar_w } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(icon_w + title_g.size().x.max(value_w), 36.0), sense);
    let clickable = sense.senses_click();
    if clickable && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let lit = clickable && (resp.hovered() || resp.has_focus());
    let p = ui.painter();
    let grey = if lit { Color32::WHITE } else { Color32::from_gray(0x96) };
    match icon {
        StatIcon::None => {}
        StatIcon::Glyph(c) => {
            p.text(egui::pos2(rect.left() + 12.0, rect.center().y), Align2::CENTER_CENTER, c.to_string(), ico_font(25.0), grey);
        }
        StatIcon::Medal => achwin::paint_medal(p, egui::pos2(rect.left() + 12.0, rect.center().y - 3.0), grey),
    }
    let x = rect.left() + icon_w;
    let value_y = rect.top() + 27.0;
    let vw = value_g.size().x;
    p.galley(egui::pos2(x, rect.top() + 9.0 - title_g.size().y / 2.0), title_g, if lit { Color32::WHITE } else { pal().text });
    p.galley(egui::pos2(x, value_y - value_g.size().y / 2.0), value_g, pal().text_dim);
    if let Some((done, total)) = bar {
        let track = Rect::from_min_size(egui::pos2(x + vw + 10.0, value_y - 3.0), vec2(bar_w, 6.0));
        p.rect_filled(track, 3.0, Color32::from_gray(45));
        if done > 0 && total > 0 {
            let fill = (track.width() * done as f32 / total as f32).clamp(4.0, track.width());
            p.rect_filled(Rect::from_min_size(track.min, vec2(fill, track.height())), 3.0, Color32::from_gray(150));
        }
    }
    if resp.has_focus() {
        focus_rim(p, rect.expand2(vec2(4.0, 2.0)), 3.0);
    }
    resp
}

/// Opens a folder in Dolphin (KDE's file manager); without Dolphin, in whatever xdg-open picks.
fn open_in_dolphin(path: &std::path::Path) {
    let dir = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
    if std::process::Command::new("dolphin").arg(dir).spawn().is_err() {
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    }
}

/// A row whose value is a folder: a link that opens it in Dolphin.
fn path_row(ui: &mut egui::Ui, label: &str, path: &std::path::Path) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{label}:")).weak());
        if ui.link(path.display().to_string()).on_hover_text("Open in Dolphin").clicked() {
            open_in_dolphin(path);
        }
    });
}

fn info_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{label}:")).weak());
        ui.label(value);
    });
}

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if bytes >= 1_000_000_000_000 {
        format!("{:.1} TB", bytes as f64 / 1e12)
    } else if i == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

pub fn ago(ts: u64) -> String {
    if ts == 0 {
        return "never".into();
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let secs = now.saturating_sub(ts);
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86399 => format!("{} h ago", secs / 3600),
        _ => {
            let d = secs / 86400;
            format!("{d} day{} ago", if d == 1 { "" } else { "s" })
        }
    }
}

#[cfg(test)]
mod tests {
    // ---- controller navigation: egui's own focus movement, driven by the keys the pad sends

    fn frame(ctx: &egui::Context, events: Vec<egui::Event>, ui_fn: impl FnMut(&egui::Context)) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))),
            focused: true,
            events,
            ..Default::default()
        };
        let _ = ctx.run(raw, ui_fn);
    }

    /// Three "cards" in a row, like the grid draws them. Returns what was clicked.
    fn row(ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<usize> {
        let mut clicked = Vec::new();
        frame(ctx, events, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for n in 0..3 {
                        let (rect, _) = ui.allocate_exact_size(vec2(100.0, 140.0), Sense::hover());
                        let r = ui.interact(rect, card_id(&format!("steam:{n}")), Sense::click());
                        if r.clicked() {
                            clicked.push(n);
                        }
                    }
                });
            });
        });
        clicked
    }

    #[test]
    fn black_borders_of_a_background_are_found() {
        let img = image::RgbaImage::from_fn(200, 100, |x, y| if x < 180 && y >= 10 { image::Rgba([90, 90, 90, 255]) } else { image::Rgba([0, 0, 0, 255]) });
        let r = content_box(&img).unwrap();
        assert_eq!((r.min.x, r.min.y, r.max.x, r.max.y), (0.0, 0.1, 0.9, 1.0));
    }

    #[test]
    fn a_stale_menu_item_does_not_keep_a_new_window_from_taking_the_focus() {
        let ctx = egui::Context::default();
        let mut button = None;
        for _ in 0..3 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::Window::new("w").collapsible(false).show(ctx, |ui| button = Some(ui.button("one").id));
            });
        }
        // The title bar has the focus, and the last good control was a menu item that is gone.
        let title = ctx.viewport(|v| {
            let layers: Vec<_> = v.prev_pass.widgets.layer_ids().collect();
            layers.iter().flat_map(|l| v.prev_pass.widgets.get_layer(*l)).map(|w| w.id).collect::<Vec<_>>()
        });
        let title = title.into_iter().find(|id| ctx.read_response(*id).is_some_and(|r| r.sense.is_focusable() && r.sense.senses_click() && is_junk(&r))).unwrap();
        ctx.memory_mut(|m| m.request_focus(title));
        let gone = egui::Id::new("a menu item that was closed");
        let mut guard = FocusGuard { good: Some(gone), ..Default::default() };
        guard.nav_key(egui::Key::ArrowDown, false);
        guard.step(&ctx);
        assert_ne!(ctx.memory(|m| m.focused()), Some(gone));
        assert!(button.is_some());
    }

    #[test]
    fn tweak_switches_stay_inside_a_narrow_page() {
        for width in [330.0_f32, 480.0, 700.0, 1100.0] {
            let ctx = egui::Context::default();
            let mut on = false;
            let mut rect = Rect::NOTHING;
            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 300.0))), ..Default::default() };
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        rect = tweak_row(ui, "[GE] Force Xbox prompts on Steam Deck/Controller", "PROTON_DUALSENSE_HAPTICS_PREFER_NON_EVENT=1", &mut on).rect;
                    });
                });
            }
            assert!(rect.left() >= 0.0 && rect.right() <= width, "{width}: {rect:?}");
        }
    }

    #[test]
    fn pad_keys_move_the_focus_between_cards_and_enter_activates() {
        let ctx = egui::Context::default();
        row(&ctx, vec![]);
        // nothing focused yet: the first press reveals by focusing the start card
        ctx.memory_mut(|m| m.request_focus(card_id("steam:0")));
        row(&ctx, vec![]);
        assert_eq!(ctx.memory(|m| m.focused()), Some(card_id("steam:0")));
        row(&ctx, key_press(egui::Key::ArrowRight, false).to_vec());
        assert_eq!(ctx.memory(|m| m.focused()), Some(card_id("steam:1")));
        row(&ctx, key_press(egui::Key::ArrowRight, false).to_vec());
        assert_eq!(ctx.memory(|m| m.focused()), Some(card_id("steam:2")));
        row(&ctx, key_press(egui::Key::ArrowLeft, false).to_vec());
        assert_eq!(ctx.memory(|m| m.focused()), Some(card_id("steam:1")));
        // A = Enter clicks the focused card
        let clicked = row(&ctx, key_press(egui::Key::Enter, false).to_vec());
        assert_eq!(clicked, [1]);
        // B = Escape lets go of the focus
        row(&ctx, key_press(egui::Key::Escape, false).to_vec());
        assert_eq!(ctx.memory(|m| m.focused()), None);
    }

    #[test]
    fn focus_stays_inside_an_open_window_while_the_pad_is_used() {
        let ctx = egui::Context::default();
        let win_a = egui::Id::new("win-a");
        let win_b = egui::Id::new("win-b");
        let main_btn = egui::Id::new("main");
        let draw = |ctx: &egui::Context, events: Vec<egui::Event>| {
            frame(ctx, events, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(100.0, 30.0), Sense::hover());
                    ui.interact(rect, main_btn, Sense::click());
                });
                egui::Window::new("w").collapsible(false).fixed_pos(egui::pos2(300.0, 100.0)).show(ctx, |ui| {
                    let (r1, _) = ui.allocate_exact_size(vec2(100.0, 30.0), Sense::hover());
                    ui.interact(r1, win_a, Sense::click());
                    let (r2, _) = ui.allocate_exact_size(vec2(100.0, 30.0), Sense::hover());
                    ui.interact(r2, win_b, Sense::click());
                });
                // what `pad_finish` does
                if let Some(layer) = ctx.top_layer_id() {
                    ctx.memory_mut(|m| m.set_modal_layer(layer));
                }
            });
        };
        draw(&ctx, vec![]);
        draw(&ctx, vec![]);
        // Tab with nothing focused (the reveal): the guard skips the window's edges and title bar, so the
        // first stop is a real field, and further Tabs never reach the main screen
        let mut guard = FocusGuard::default();
        guard.nav_key(egui::Key::Tab, false);
        let mut events = key_press(egui::Key::Tab, false).to_vec();
        let mut seen = Vec::new();
        for _ in 0..30 {
            draw(&ctx, events);
            events = guard.step(&ctx);
            if events.is_empty() {
                if let Some(at) = ctx.memory(|m| m.focused()) {
                    // settled: remember where, then press Tab again
                    seen.push(at);
                    guard.nav_key(egui::Key::Tab, false);
                    events = key_press(egui::Key::Tab, false).to_vec();
                }
            }
        }
        assert_eq!(seen[0], win_a, "the first stop is a real field: {seen:?}");
        assert_eq!(seen[1], win_b);
        assert!(!seen.contains(&main_btn));
        // Left from a window field cannot escape to the main screen's button either
        draw(&ctx, key_press(egui::Key::Escape, false).to_vec()); // settle any Tab still pending in egui
        draw(&ctx, vec![]);
        ctx.memory_mut(|m| m.request_focus(win_a));
        draw(&ctx, vec![]);
        draw(&ctx, vec![]);
        assert_eq!(ctx.memory(|m| m.focused()), Some(win_a));
        let mut guard = FocusGuard::default();
        assert!(guard.step(&ctx).is_empty()); // runs every frame in the app, so it knows where the focus was
        guard.nav_key(egui::Key::ArrowLeft, false);
        let mut events = key_press(egui::Key::ArrowLeft, false).to_vec();
        for _ in 0..4 {
            draw(&ctx, events);
            events = guard.step(&ctx);
        }
        assert_eq!(ctx.memory(|m| m.focused()), Some(win_a), "the window's edge is not a stop");
        // Down reaches the window's next field
        guard.nav_key(egui::Key::ArrowDown, false);
        let mut events = key_press(egui::Key::ArrowDown, false).to_vec();
        for _ in 0..4 {
            draw(&ctx, events);
            events = guard.step(&ctx);
        }
        assert_eq!(ctx.memory(|m| m.focused()), Some(win_b));
    }

    use super::*;

    #[test]
    fn formats_sizes_and_times() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1_500_000), "1.5 MB");
        assert_eq!(human_size(9_876_543_210), "9.9 GB");
        assert_eq!(human_size(2_000_000_000_000), "2.0 TB");
        assert_eq!(ago(0), "never");
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        assert_eq!(ago(now - 3 * 86400), "3 days ago");
        assert_eq!(ago(now - 86400), "1 day ago");
        assert_eq!(ago(now - 120), "2 min ago");
    }

    #[test]
    fn filters_by_source_and_search_text() {
        let steam = |appid: u32, name: &str| {
            Entry::Steam(SteamGame {
                appid,
                name: name.into(),
                install_dir: Default::default(),
                size_on_disk: 0,
                last_played: 0,
                cover: None,
                installed: true,
            })
        };
        let local = |name: &str| Entry::Local(crate::library::LocalGame { id: name.into(), name: name.into(), ..Default::default() });
        let all = vec![steam(1, "Portal 2"), steam(2, "Hades"), local("Portable Thing"), local("Factorio")];
        let names = |v: Vec<&Entry>| v.iter().map(|e| e.name().to_string()).collect::<Vec<_>>();
        assert_eq!(names(filter_entries(&all, Filter::All, "")).len(), 4);
        assert_eq!(names(filter_entries(&all, Filter::All, "  PORT ")), ["Portal 2", "Portable Thing"]);
        assert_eq!(names(filter_entries(&all, Filter::Steam, "port")), ["Portal 2"]);
        assert_eq!(names(filter_entries(&all, Filter::Local, "")), ["Portable Thing", "Factorio"]);
        assert!(filter_entries(&all, Filter::All, "zzz").is_empty());
    }

    #[test]
    fn placeholder_colors_are_stable_and_distinct() {
        assert_eq!(placeholder_color("Hades"), placeholder_color("Hades"));
        assert_ne!(placeholder_color("Hades"), placeholder_color("Portal 2"));
    }
}


/// One small bar per DLL that goes into WINEDLLOVERRIDES (✖ takes it out), then "Add DLL". `found` is what the
/// scan sees in the game folder, `extra` is `mod_dlls_extra` and `off` is `mod_dlls_off`.
fn dll_bars(ui: &mut egui::Ui, found: &[String], extra: &mut String, off: &mut String, start: Option<&std::path::Path>) -> bool {
    let mut added = crate::moddll::parse_names(extra);
    let mut removed = crate::moddll::parse_names(off);
    let mut names = found.to_vec();
    names.extend(added.iter().filter(|n| !found.contains(n)).cloned());
    names.retain(|n| !removed.contains(n));
    let mut changed = false;
    for n in &names {
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::symmetric(8, 2)).show(ui, |ui| {
            ui.set_width(240.0);
            ui.horizontal(|ui| {
                ui.label(format!("{n}.dll"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("✖").on_hover_text("Don't load this DLL for the game (the file stays)").clicked() {
                        added.retain(|a| a != n);
                        if found.contains(n) {
                            removed.push(n.clone());
                        }
                        changed = true;
                    }
                });
            });
        });
    }
    ui.horizontal_wrapped(|ui| {
        if ui.button("Add DLL").on_hover_text("For a mod or fix that isn't loading: pick its .dll. The file has to sit next to the game's exe.").clicked()
            && let Some(path) = pick_path_at(false, "Pick the mod's .dll", start)
        {
            let file = std::path::Path::new(path.trim()).file_name().map(|f| f.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            if let Some(stem) = file.strip_suffix(".dll") {
                for n in crate::moddll::parse_names(stem) {
                    removed.retain(|r| *r != n);
                    if !added.contains(&n) {
                        added.push(n);
                    }
                    changed = true;
                }
            }
        }
        if !removed.is_empty() && ui.button(format!("Restore removed ({})", removed.len())).clicked() {
            removed.clear();
            changed = true;
        }
    });
    if changed {
        *extra = added.join(", ");
        *off = removed.join(", ");
    }
    changed
}

/// Asks the desktop for a file or folder (kdialog, then zenity). None if cancelled/unavailable.
impl App {
    /// Matching and log options of RetroAchievements, then one block per emulator. True when something changed.
    fn emulator_settings(&mut self, ui: &mut egui::Ui) -> bool {
        use crate::emuach as ea;
        let mut changed = false;
        let s = &mut self.ach_store;
        for (label, off) in [("Find games by ROM hash", &mut s.ra_no_hash), ("Find games by name", &mut s.ra_no_name)] {
            let mut on = !*off;
            if ui.checkbox(&mut on, label).changed() {
                *off = !on;
                changed = true;
            }
        }
        ui.add_space(8.0);
        ui.label(RichText::new("Instant unlocks (emulator log)").strong());
        for (id, name, _) in ea::LOGS {
            let mut path = s.emulator_logs.get(id).cloned().unwrap_or_default();
            let hint = ea::log_path(id).map(|p| p.display().to_string()).unwrap_or_else(|| "log not found".into());
            if pick_row(ui, name, &mut path, &hint, false) {
                s.emulator_logs.insert(id.into(), path);
                changed = true;
            }
        }
        for (id, name, _, _) in ea::EMULATORS {
            ui.add_space(10.0);
            ui.label(RichText::new(name).strong());
            let mut cfg = s.emulators.get(id).cloned().unwrap_or_default();
            let mut on = !cfg.off;
            let mut edited = ui.checkbox(&mut on, "Enable this platform").changed();
            cfg.off = !on;
            let roots = ea::roots(id);
            // counting walks the trophy folders, so it is remembered for a few seconds
            let key = egui::Id::new(("emu-sets", id, cfg.path.clone()));
            let now = ui.input(|i| i.time);
            let count = match ui.data(|d| d.get_temp::<(f64, usize)>(key)) {
                Some((t, n)) if now - t < 5.0 => n,
                _ => {
                    let n = roots.iter().map(|r| ea::sets(id, r).len()).sum();
                    ui.data_mut(|d| d.insert_temp(key, (now, n)));
                    n
                }
            };
            if count > 0 {
                ui.label(RichText::new(format!("\u{2714}  {count} trophy sets found")).color(Color32::from_rgb(0x5B, 0xC2, 0x5B)));
            } else {
                ui.label(RichText::new("\u{2716}  No trophy sets found").color(Color32::from_rgb(0xE0, 0x6A, 0x5A)));
            }
            let hint = roots.iter().find(|r| r.is_dir()).map(|p| p.display().to_string()).unwrap_or_else(|| "data folder not found".into());
            edited |= pick_row(ui, "Data folder", &mut cfg.path, &hint, true);
            if edited {
                s.emulators.insert(id.into(), cfg);
                changed = true;
            }
        }
        changed
    }
}

/// Label, Browse button and text field for a path. The button comes first, so a wide page can't push it out of
/// view. True when the path changed.
fn pick_row(ui: &mut egui::Ui, label: &str, path: &mut String, hint: &str, folder: bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_sized([90.0, 18.0], egui::Label::new(label));
        if ui.button("Browse…").clicked()
            && let Some(p) = pick_path(folder, label)
        {
            *path = p;
            changed = true;
        }
        changed |= ui.add(egui::TextEdit::singleline(path).hint_text(hint).desired_width((ui.available_width() - 10.0).clamp(120.0, 480.0))).changed();
    });
    changed
}

/// A file picker for other modules.
pub(crate) fn pick_program(title: &str) -> Option<String> {
    pick_path(false, title)
}

fn pick_path(folder: bool, title: &str) -> Option<String> {
    pick_path_at(folder, title, None)
}

/// Same, opening in `start` (the home folder when None).
fn pick_path_at(folder: bool, title: &str, start: Option<&std::path::Path>) -> Option<String> {
    let home = start.map(|h| h.to_string_lossy().into_owned()).or_else(|| dirs::home_dir().map(|h| h.to_string_lossy().into_owned())).unwrap_or_else(|| ".".into());
    let attempts: [(&str, Vec<String>); 2] = [
        (
            "kdialog",
            if folder {
                vec!["--title".into(), title.into(), "--getexistingdirectory".into(), home.clone()]
            } else {
                vec!["--title".into(), title.into(), "--getopenfilename".into(), home.clone()]
            },
        ),
        (
            "zenity",
            {
                let mut v = vec!["--file-selection".to_string(), format!("--title={title}")];
                if start.is_some() {
                    v.push(format!("--filename={}/", home.trim_end_matches('/')));
                }
                if folder {
                    v.push("--directory".into());
                }
                v
            },
        ),
    ];
    for (prog, args) in attempts {
        let Some(p) = launch::find_in_path(prog) else { continue };
        if let Ok(out) = std::process::Command::new(p).args(&args).output() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if out.status.success() && !s.is_empty() {
                return Some(s);
            }
            return None;
        }
    }
    None
}

/// Pick a folder, archive or .fx file and import it into the shader library. Returns a status message.
fn shader_import_ui(ui: &mut egui::Ui, lib: &reshade::Library, shader_path: &mut String) -> Option<String> {
    let mut msg = None;
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::TextEdit::singleline(shader_path).hint_text("folder, .zip/.7z or .fx file").desired_width(260.0));
        if ui.button("Browse folder…").clicked() {
            if let Some(p) = pick_path(true, "Shaders folder") {
                *shader_path = p;
            }
        }
        if ui.button("Browse file…").clicked() {
            if let Some(p) = pick_path(false, "Shader archive or .fx file") {
                *shader_path = p;
            }
        }
    });
        if ui.add_enabled(!shader_path.trim().is_empty(), egui::Button::new("Import shaders")).clicked() {
            msg = Some(match lib.import_shaders(&library::expand_tilde(shader_path.trim())) {
                Ok(m) => {
                    shader_path.clear();
                    format!("Shaders: {m}")
                }
                Err(e) => format!("Shader import failed: {e}"),
            });
        }
    msg
}

/// Global ReShade shaders + presets (Settings window). Returns a status message to show.
fn reshade_library_ui(ui: &mut egui::Ui, lib: &reshade::Library, shader_path: &mut String, preset_path: &mut String) -> Option<String> {
    let mut msg: Option<String> = None;

    ui.add_space(8.0);
    let mut all = lib.compile_all();
    if toggle_row(ui, &mut all, "Load every effect at start (not only the enabled ones)").on_hover_text("Off (default): ReShade compiles an effect when you switch it on. On: it builds the whole shader library at start (a few hundred effects, done again when the game resizes its window). That is slow and can freeze a game on a weaker GPU.").changed() {
        let _ = lib.set_compile_all(all);
        msg = Some(if all { "Every effect is loaded at start from the next launch".into() } else { "Only enabled effects are compiled from the next launch".into() });
    }
    ui.add_space(8.0);
    ui.label(RichText::new("Shaders (global folder)").strong());
    ui.label(
        RichText::new(format!(
            "Every game links to one shared shader tree. Your own shaders live in {} ({} files). Imported shaders are available to all games.",
            lib.custom_dir().display(),
            lib.custom_file_count()
        ))
        .small()
        .weak(),
    );
    msg = msg.or(shader_import_ui(ui, lib, shader_path));
    ui.horizontal(|ui| {
        if ui.button("Rebuild shader folder").on_hover_text("Re-merge after you added files to the custom folder by hand").clicked() {
            msg = Some(match reshade::merge_shaders(lib) {
                Ok(n) => format!("Shader folder rebuilt ({n} sources)"),
                Err(e) => format!("Rebuild failed: {e}"),
            });
        }
        if ui.button("Check shaders").on_hover_text("Lists effects that can't work because a file they need is missing").clicked() {
            msg = Some(reshade::merge_shaders(lib).map_err(|e| e.to_string()).map_or_else(|e| format!("Rebuild failed: {e}"), |_| crate::shaderimport::report(&lib.merged_dir().join("Shaders"))));
        }
        if ui.button("Open custom folder").clicked() {
            let _ = std::fs::create_dir_all(lib.custom_dir());
            let _ = std::process::Command::new("xdg-open").arg(lib.custom_dir()).spawn();
        }
    });

    ui.add_space(8.0);
    ui.label(RichText::new("Presets").strong());
    ui.label(RichText::new("A preset is a ReShade .ini. Games read it straight from the library, so edits made in the ReShade menu are saved there and shared.").small().weak());
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(preset_path).hint_text("preset .ini or folder of .ini").desired_width(260.0));
        if ui.button("Browse…").clicked() {
            if let Some(p) = pick_path(false, "ReShade preset (.ini)") {
                *preset_path = p;
            }
        }
        if ui.add_enabled(!preset_path.trim().is_empty(), egui::Button::new("Add preset")).clicked() {
            msg = Some(match lib.import_presets(&library::expand_tilde(preset_path.trim())) {
                Ok(v) => {
                    preset_path.clear();
                    format!("Added preset{}: {}", if v.len() == 1 { "" } else { "s" }, v.join(", "))
                }
                Err(e) => format!("Preset import failed: {e}"),
            });
        }
    });
    let presets = lib.presets();
    let global = lib.global_preset();
    ui.label("Global preset (used by every game that doesn't pick its own):");
    ui.horizontal_wrapped(|ui| {
        if ui.selectable_label(global.is_none(), "None").clicked() {
            let _ = lib.set_global_preset(None);
            msg = Some("Global preset: none".into());
        }
        for p in &presets {
            if ui.selectable_label(global.as_deref() == Some(p.as_str()), p.trim_end_matches(".ini")).clicked() {
                msg = Some(match lib.set_global_preset(Some(p.as_str())) {
                    Ok(()) => format!("Global preset: {p} (applies at next launch)"),
                    Err(e) => format!("Could not save: {e}"),
                });
            }
        }
    });
    if presets.is_empty() {
        ui.label(RichText::new("No presets yet.").small().weak());
    } else {
        egui::CollapsingHeader::new(format!("Manage presets ({})", presets.len())).id_salt("manage_presets").show(ui, |ui| {
            for p in &presets {
                ui.horizontal(|ui| {
                    ui.label(p);
                    if ui.small_button("Remove").clicked() {
                        msg = Some(match lib.remove_preset(p) {
                            Ok(()) => format!("Removed {p}"),
                            Err(e) => format!("Could not remove: {e}"),
                        });
                    }
                });
            }
        });
    }
    msg
}

/// Settings → ReShade / vkBasalt: the overlay fork is an optional download, never part of the install.
fn vkbasalt_overlay_download_ui(ui: &mut egui::Ui) {
    ui.label(RichText::new("vkBasalt overlay fork (optional)").strong());
    ui.label(RichText::new("Adds an in-game effects menu (End key). Downloaded from the AUR and built on this PC. It replaces classic vkBasalt; the terminal asks first.").small().weak());
    if vulkan::overlay_installed() {
        ui.label("Installed");
        return;
    }
    let error_id = egui::Id::new("vkbasalt_overlay_error");
    let can = vulkan::overlay_helper().is_some();
    if ui.add_enabled(can, egui::Button::new("Download and install")).clicked() {
        let error = vulkan::install_overlay().err().unwrap_or_default();
        ui.data_mut(|d| d.insert_temp(error_id, error));
    }
    if !can {
        ui.label(RichText::new("Needs Arch / CachyOS with paru or yay.").small().weak());
    }
    let error = ui.data_mut(|d| d.get_temp::<String>(error_id).unwrap_or_default());
    if !error.is_empty() {
        ui.label(RichText::new(error).small());
    }
}

/// Shader library → vkBasalt: import presets and pick the global one. Returns a status message to show.
fn vkbasalt_library_ui(ui: &mut egui::Ui, lib: &reshade::Library, path: &mut String) -> Option<String> {
    let mut msg: Option<String> = None;
    ui.add_space(8.0);
    ui.label(RichText::new("vkBasalt presets").strong());
    ui.label(RichText::new("A preset is a ReShade .ini or a vkBasalt .conf (such as one saved from the in-game overlay). Shaders are shared with the ReShade tab.").small().weak());
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(path).hint_text("preset .ini / .conf or a folder").desired_width(260.0));
        if ui.button("Browse file…").clicked() {
            let saved = crate::vkpatch::overlay_dir().join("configs");
            if let Some(p) = pick_path_at(false, "vkBasalt preset (.ini or .conf)", saved.is_dir().then_some(saved.as_path())) {
                *path = p;
            }
        }
        if ui.button("Browse folder…").clicked() {
            if let Some(p) = pick_path(true, "vkBasalt presets folder") {
                *path = p;
            }
        }
    });
    ui.horizontal(|ui| {
        if ui.add_enabled(!path.trim().is_empty(), egui::Button::new("Add preset")).clicked() {
            msg = Some(match lib.import_vk_presets(&library::expand_tilde(path.trim())) {
                Ok(v) => {
                    path.clear();
                    format!("Added vkBasalt preset: {}", v.join(", "))
                }
                Err(e) => format!("Preset import failed: {e}"),
            });
        }
        if ui.button("Open presets folder").clicked() {
            let _ = std::fs::create_dir_all(lib.vk_presets_dir());
            let _ = std::process::Command::new("xdg-open").arg(lib.vk_presets_dir()).spawn();
        }
    });
    let presets = lib.vk_presets();
    let global = lib.vk_global_preset();
    ui.add_space(8.0);
    ui.label("Global preset (used by vkBasalt games that don't pick their own):");
    ui.horizontal_wrapped(|ui| {
        if ui.selectable_label(global.is_none(), "Same as ReShade").clicked() {
            let _ = lib.set_vk_global_preset(None);
            msg = Some("vkBasalt follows the ReShade global preset".into());
        }
        for p in &presets {
            if ui.selectable_label(global.as_deref() == Some(p.as_str()), p).clicked() {
                msg = Some(match lib.set_vk_global_preset(Some(p.as_str())) {
                    Ok(()) => format!("vkBasalt global preset: {p} (applies at next launch)"),
                    Err(e) => format!("Could not save: {e}"),
                });
            }
        }
    });
    ui.label(RichText::new("A game whose vkBasalt config you saved or edited keeps it, unless that game is set to always take the preset.").small().weak());
    if presets.is_empty() {
        ui.label(RichText::new("No presets yet.").small().weak());
    } else {
        egui::CollapsingHeader::new(format!("Manage presets ({})", presets.len())).id_salt("manage_vk_presets").show(ui, |ui| {
            for p in &presets {
                ui.horizontal(|ui| {
                    ui.label(p);
                    if ui.small_button("Remove").clicked() {
                        msg = Some(match lib.remove_vk_preset(p) {
                            Ok(()) => format!("Removed {p}"),
                            Err(e) => format!("Could not remove: {e}"),
                        });
                    }
                });
            }
        });
    }
    msg
}

/// The folder a game lives in: Steam install dir, or a local game's working directory.
/// False once Steam has removed the game, even before the library is read again. Steam deletes the
/// app's manifest but may leave the folder behind.
fn still_installed(g: &SteamGame) -> bool {
    let manifest = g.install_dir.parent().and_then(|common| common.parent()).map(|apps| apps.join(format!("appmanifest_{}.acf", g.appid)));
    g.installed && manifest.is_none_or(|m| m.is_file())
}

/// The ROM of an emulated game (the one RetroAchievements is asked about).
/// The trophy search of a game run by RPCS3, shadPS4 or Vita3K (see `emuach`).
fn emu_spec(entry: &Entry, save: &str) -> Option<String> {
    match entry {
        Entry::Local(g) if g.id.starts_with("heroic-epic-") => {
            Some(crate::heroic::achievement_dir(&g.id["heroic-epic-".len()..]).display().to_string())
        }
        Entry::Local(g) if g.id.starts_with("heroic-gog-") => {
            Some(crate::heroic::gog_achievement_dir(&g.id["heroic-gog-".len()..]).display().to_string())
        }
        Entry::Local(g) => crate::emuach::spec(&g.platform, &g.command, &g.args, &g.name, save),
        _ => None,
    }
}

fn ra_rom(entry: &Entry) -> Option<std::path::PathBuf> {
    match entry {
        Entry::Local(g) if g.id.starts_with(crate::emu::ID_PREFIX) => crate::retroach::rom_of_args(&g.args),
        _ => None,
    }
}

/// The system and the library name of an emulated game, which RetroAchievements is searched by (empty otherwise).
fn ra_names(entry: &Entry) -> (String, String) {
    match entry {
        Entry::Local(g) if g.id.starts_with(crate::emu::ID_PREFIX) => (g.platform.clone(), g.name.clone()),
        _ => Default::default(),
    }
}

/// Keeps the result of a folder scan for a few seconds. The tool windows are drawn every frame, and
/// walking the Steam and game folders that often makes them lag.
fn cached_scan<T: Clone + Send + Sync + 'static>(ctx: &egui::Context, id: egui::Id, scan: impl FnOnce() -> T) -> T {
    let hit: Option<(std::time::Instant, T)> = ctx.data(|d| d.get_temp(id));
    if let Some((at, value)) = hit
        && at.elapsed() < std::time::Duration::from_secs(3)
    {
        return value;
    }
    let value = scan();
    ctx.data_mut(|d| d.insert_temp(id, (std::time::Instant::now(), value.clone())));
    value
}

fn entry_dir(entry: &Entry) -> Option<std::path::PathBuf> {
    match entry {
        Entry::Steam(g) => Some(g.install_dir.clone()),
        Entry::Local(g) if !g.workdir.trim().is_empty() => Some(library::expand_tilde(g.workdir.trim())),
        Entry::Local(_) => None,
    }
}

/// One row of the hotkeys section: a text box, a pick list of common keys and a reset.
/// Returns true when the value changed.
fn key_row(ui: &mut egui::Ui, label: &str, hint: &str, value: &mut String, allow_none: bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(format!("{label}:"));
        if ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(120.0)).changed() {
            changed = true;
        }
        egui::ComboBox::from_id_salt(format!("key_{label}")).selected_text("pick").width(70.0).show_ui(ui, |ui| {
            for name in crate::keys::COMMON {
                if ui.selectable_label(false, *name).clicked() {
                    *value = (*name).to_string();
                    changed = true;
                }
            }
        });
        if allow_none && ui.button("None").on_hover_text("No key: switches this hotkey off").clicked() {
            *value = crate::keys::NONE.to_string();
            changed = true;
        }
        if ui.button("Reset").clicked() && !value.is_empty() {
            value.clear();
            changed = true;
        }
        if !value.trim().is_empty() && !(allow_none && crate::keys::is_none(value)) && crate::keys::parse(value).is_none() {
            ui.colored_label(Color32::from_rgb(230, 120, 100), "unknown key");
        }
    });
    changed
}


/// The limiter method buttons: Early / Late / Hybrid. Clicking the chosen one again goes back to Early.
fn method_row(ui: &mut egui::Ui, m: &mut FpsMethod) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Limiter:");
        for opt in FpsMethod::PICKABLE {
            let tip = match opt {
                FpsMethod::Live => "Early (as in MangoHud): waits before the frame is shown, smoothest frametimes",
                FpsMethod::LiveHybrid => "Hybrid: Early's pacing, and it also holds the next frame back so input is read later (lower latency)",
                FpsMethod::LiveLate => "Late (as in MangoHud): waits after the frame is shown, lowest latency",
            };
            if ui.selectable_label(*m == opt, opt.pick_label()).on_hover_text(tip).clicked() {
                *m = m.after_click(opt);
                changed = true;
            }
        }
        ui.label(RichText::new("Switches in a running game").small().weak());
    });
    changed
}

impl App {
    /// Saves a change made in the FPS limiter window and carries it out: MangoHud gets the cap in its config files.
    fn fps_commit(&mut self, entry: &Entry, key: &str, prev: &settings::GameToggles, t: settings::GameToggles) {
        let mut msg = format!("{} · FPS {} · MangoHud", entry.name(), settings::fps_label(t.fps));
        self.settings.set_toggles(key, t.clone());
        if let Err(e) = self.settings.save() {
            self.say(format!("Could not save settings: {e}"));
            return;
        }
        let changed = t.fps != prev.fps || t.fps_method != prev.fps_method || (t.vsync != prev.vsync || t.graph != prev.graph);
        if changed {
            if let Some(p) = crate::goverlay::live_mangohud_conf(&t) {
                if let Err(e) = crate::goverlay::write_profile_fps(&p, t.fps, t.fps_method, t.vsync, t.graph) {
                    msg.push_str(&format!(" · GOverlay MangoHud.conf: {e}"));
                }
            }
            match settings::write_mangohud_for(key, &t) {
                Ok(_) => msg.push_str(" · saved (MangoHud reloads it live in a running game)"),
                Err(e) => msg.push_str(&format!(" · write failed: {e}")),
            }
        }
        self.say(msg);
        self.steam_sync_at = Some(Instant::now());
    }

    /// Right-click menu of a game (library list). Same tools as the top-bar buttons.
    /// Full launch line = global options (e.g. --steamless 2) + this game's toggles.
    fn launch_preview(&self, entry: &Entry, key: &str) -> String {
        self.launch_preview_with(entry, key, self.settings.toggles_for(key))
    }

    fn launch_preview_with(&self, entry: &Entry, key: &str, mut t: settings::GameToggles) -> String {
        let global = self.options.resolved();
        vulkan::resolve_reshade(key, entry_dir(entry).as_deref(), &mut t, vulkan::Mode::Preview, &mut Vec::new());
        let bg = crate::goverlay::wants_wrapper(&t).then(crate::goverlay::launch_wrapper).flatten();
        settings::launch_line(&global, &t, bg.as_deref(), t.fps.map(|_| settings::mangohud_file(key)).as_deref())
    }

    fn game_menu(&self, ui: &mut egui::Ui, entry: &Entry, key: &str, state: RunState, actions: &mut Vec<Action>) {
        let t = self.settings.toggles_for(key);
        let dot = |on: bool| if on { "✔  " } else { "" };
        if state == RunState::Idle {
            if ui.button(RichText::new("▶  Play").strong()).clicked() {
                actions.push(Action::Launch(key.to_string()));
                ui.close();
            }
        } else {
            if ui.button(RichText::new("■  Stop game").strong()).clicked() {
                actions.push(Action::Stop(key.to_string(), entry.name().to_string()));
                ui.close();
            }
            let suspended = state == RunState::Suspended;
            if ui.button(if suspended { "Resume" } else { "Suspend" }).clicked() {
                actions.push(Action::Suspend(key.to_string(), entry.name().to_string(), !suspended));
                ui.close();
            }
        }
        let pinned = crate::favs::pinned::is(key);
        if ui.button(if pinned { "Unpin" } else { "Pin to top" }).clicked() {
            crate::favs::pinned::set(key, !pinned);
            ui.close();
        }
        ui.separator();
        if let Some(dir) = entry_dir(entry) {
            if ui.button("Open installation location").clicked() {
                actions.push(Action::OpenFolder(dir));
                ui.close();
            }
        }
        if ui.button("Achievements").clicked() {
            actions.push(Action::OpenAchievements(key.to_string()));
            ui.close();
        }
        if ui.button("Edit…").clicked() {
            actions.push(Action::Edit(key.to_string()));
            ui.close();
        }
        if matches!(entry, Entry::Local(_)) {
            if ui.button("Command and cover…").clicked() {
                actions.push(Action::EditCommand(key.to_string()));
                ui.close();
            }
            if ui.button("Refresh artwork / info").clicked() {
                actions.push(Action::RefreshMeta(key.to_string()));
                ui.close();
            }
        }
        if let Entry::Steam(g) = entry {
            if self.settings.instant_for(key) && self.settings.data.instant_exe.contains_key(key) && ui.button("Automatic program (Instant Play)").clicked() {
                actions.push(Action::AutoProgram(key.to_string()));
                ui.close();
            }
        }
        if ui.button("Edit launch options").clicked() {
            actions.push(Action::EditLaunch(key.to_string()));
            ui.close();
        }
        if ui.button(if crate::favs::hidden::is(key) { "Unhide game" } else { "Hide game" }).clicked() {
            crate::favs::hidden::toggle(key);
            ui.close();
        }
        if ui.button("Uninstall…").clicked() {
            actions.push(Action::Uninstall(key.to_string()));
            ui.close();
        }
        ui.menu_button("🗑  Remove from Morpheus", |ui| {
            if ui.button("Yes, remove it").on_hover_text("Files stay on disk").clicked() {
                actions.push(Action::Remove(key.to_string()));
                ui.close();
            }
        });
        ui.separator();
        ui.menu_button(format!("{}FPS limiter · {}", dot(t.fps.is_some()), settings::fps_label(t.fps)), |ui| {
            if ui.selectable_label(t.fps.is_none(), "Off").clicked() {
                actions.push(Action::SetFps(key.to_string(), None));
                ui.close();
            }
            if ui.selectable_label(t.fps == Some(0.0), "Unlimited").clicked() {
                actions.push(Action::SetFps(key.to_string(), Some(0.0)));
                ui.close();
            }
            for n in self.settings.shown_presets() {
                let on = t.fps.map(|v| (v - n).abs() < 1e-6).unwrap_or(false);
                if ui.selectable_label(on, settings::format_fps(n)).clicked() {
                    actions.push(Action::SetFps(key.to_string(), Some(n)));
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Open FPS limiter…").on_hover_text("Cap and MangoHud options").clicked() {
                actions.push(Action::OpenFps(key.to_string()));
                ui.close();
            }
        });
        for (tool, on, label) in [
            (Tool::Fx, t.reshade, "Effects (ReShade / vkBasalt)"),
            (Tool::Up, t.upscaler != Upscaler::Off, "Upscaler"),
            (Tool::Avx, t.avx2_compat, "AVX2 compatibility"),
            (Tool::Tweaks, !t.tweaks.is_empty() || !t.proton.is_empty(), "Tweaks"),
        ] {
            if tool == Tool::Avx && !avx_tool_shown() {
                continue;
            }
            if ui.button(format!("{}{}…", dot(on), label)).clicked() {
                actions.push(Action::OpenTool(key.to_string(), tool));
                ui.close();
            }
        }
        if matches!(entry, Entry::Steam(_)) {
            let on = self.settings.instant_for(key);
            if ui.button(format!("{}⚡ Instant Play", dot(on))).on_hover_text("Start the game's program directly, skipping Steam's launch step and the cloud sync before it. Steam must be running.").clicked() {
                actions.push(Action::SetInstant(key.to_string(), !on));
                ui.close();
            }
        }
    }

    /// Per-game tool windows opened from the top bar: FX (effects), UP (upscaler), AVX (AVX2 compatibility)
    /// and TW (tweaks). They replaced the collapsible sections of the details panel.
    fn tool_window(&mut self, ctx: &egui::Context) {
        let Some((key, tool)) = self.tool_open.clone() else { return };
        let Some(entry) = self.entries.iter().find(|e| e.key() == key).cloned() else {
            self.tool_open = None;
            return;
        };
        let running = self.run_state(&entry) != RunState::Idle;
        let mut t = self.settings.toggles_for(&key);
        let protons = cached_scan(ctx, egui::Id::new("tool_protons"), crate::compat::installed_protons);
        let default_proton_name = if self.settings.data.compat_proton.is_empty() { "automatic".to_string() } else { proton_label(&self.settings.data.compat_proton) };
        let proton_note: Option<&str> = match &entry {
            Entry::Steam(_) if !self.settings.data.compat_tool && !self.settings.instant_for(&key) => {
                Some("Steam starts this game, so this needs Settings > Proton (or Instant Play) to be on.")
            }
            _ => None,
        };
        let mut changed = false;
        let mut rc_msg: Option<String> = None;
        let mut rs_off = false;
        let mut rm_up = false;
        let mut fx_download = false;
        let mut open = true;
        let mut close = false;
        let mut goto_settings: Option<SetPage> = None;

        let max_h = (ctx.content_rect().height() - 80.0).max(240.0);
        egui::Window::new(format!("{} · {}", tool.title(), entry.name()))
            .collapsible(!self.pad_active)
            .open(&mut open)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(if tool == Tool::Tweaks { 640.0 } else { 520.0 })
            .resizable(tool != Tool::Tweaks)
            .max_height(max_h)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(max_h - 60.0).auto_shrink([false, true]).show(ui, |ui| {
                    if tool == Tool::Fx {
                ui.horizontal_wrapped(|ui| {
                    ui.label("ReShade:");
                    if ui.selectable_label(!t.reshade, "Off").clicked() {
                        // takes the files out of the game folder at once (also for a start from Steam)
                        rs_off = true;
                        changed |= t.reshade;
                        t.reshade = false;
                    }
                    for m in ReshadeMethod::ALL {
                        if ui
                            .selectable_label(t.reshade && t.reshade_method == m, m.label())
                            .on_hover_text("Picking a method turns ReShade on and sets it up at the next launch (API hook, shaders, preset, upscaler loading). Auto: native Linux ReShade for Vulkan games (vkBasalt if it is not installed), the ReShade DLL for Direct3D / OpenGL. Native Linux ReShade: forces the real ReShade as a Vulkan layer (install it in Settings → ReShade).")
                            .clicked()
                        {
                            t.reshade = true;
                            t.reshade_method = m;
                            changed = true;
                            fx_download = true;
                        }
                    }
                });
                let mut shown_hook = self.reshade.get(&key).hook;
                let mut shown_vulkan = false;
                if t.reshade {
                    let mut shown = t.clone();
                    vulkan::resolve_reshade(&key, entry_dir(&entry).as_deref(), &mut shown, vulkan::Mode::Preview, &mut Vec::new());
                    let api = vulkan::peek_api(entry_dir(&entry).as_deref(), &key);
                    shown_hook = shown.rs_plan.hook;
                    shown_vulkan = shown.rs_plan.vulkan;
                    ui.label(RichText::new(vulkan::describe(&shown, api)).small().weak());
                    if !shown.rs_plan.vulkan || shown.rs_plan.native {
                        // ReShade (DLL or native): presets from the ReShade library. vkBasalt has its own configs, below.
                        let mut c = self.reshade.get(&key);
                        let global = self.reshade_lib.global_preset();
                        let follow = match &global {
                            Some(g) => format!("Global ({})", g.trim_end_matches(".ini")),
                            None => "Global (none set)".to_string(),
                        };
                        let shown_name = match c.preset.as_str() {
                            "" => follow.clone(),
                            reshade::OWN_PRESET => "Game's own".to_string(),
                            n => n.trim_end_matches(".ini").to_string(),
                        };
                        let before = c.preset.clone();
                        ui.horizontal(|ui| {
                            ui.label("Preset:");
                            egui::ComboBox::from_id_salt("fx_preset").selected_text(shown_name).width(240.0).show_ui(ui, |ui| {
                                if ui.selectable_label(c.preset.is_empty(), follow).clicked() {
                                    c.preset.clear();
                                }
                                if ui.selectable_label(c.preset == reshade::OWN_PRESET, "Game's own").clicked() {
                                    c.preset = reshade::OWN_PRESET.into();
                                }
                                for p in self.reshade_lib.presets() {
                                    if ui.selectable_label(c.preset == p, p.trim_end_matches(".ini")).clicked() {
                                        c.preset = p;
                                    }
                                }
                            });
                            if ui.button("Import…").on_hover_text("Add a ReShade preset (.ini) to the library; it is picked for this game right away").clicked() {
                                if let Some(path) = pick_path(false, "ReShade preset (.ini)") {
                                    match self.reshade_lib.import_presets(&library::expand_tilde(path.trim())) {
                                        Ok(names) => {
                                            if let Some(n) = names.first() {
                                                c.preset = n.clone();
                                            }
                                            rc_msg = Some(format!("Added preset{}: {}", if names.len() == 1 { "" } else { "s" }, names.join(", ")));
                                        }
                                        Err(e) => rc_msg = Some(format!("Could not import the preset: {e}")),
                                    }
                                }
                            }
                        });
                        if c.preset != before {
                            let _ = self.reshade.set(&key, c);
                        }
                    }
                    if shown.rs_plan.vulkan {
                        if let Some(conf) = shown.rs_plan.vk_conf.clone() {
                            let own = vulkan::conf_is_own(&conf);
                            let mut c = self.reshade.get(&key);
                            let follow = match self.reshade_lib.vk_global_preset() {
                                Some(g) => format!("Global ({g})"),
                                None => "Global (same as ReShade)".to_string(),
                            };
                            let shown_name = if !c.vk_preset.is_empty() {
                                c.vk_preset.clone()
                            } else if !c.preset.is_empty() {
                                format!("ReShade preset ({})", c.preset.trim_end_matches(".ini"))
                            } else {
                                follow.clone()
                            };
                            let mut picked: Option<String> = None;
                            let mut added = false;
                            ui.horizontal(|ui| {
                                ui.label("Preset:");
                                egui::ComboBox::from_id_salt("vk_fx_preset").selected_text(shown_name).width(240.0).show_ui(ui, |ui| {
                                    if ui.selectable_label(c.vk_preset.is_empty() && c.preset.is_empty(), follow).clicked() {
                                        picked = Some(String::new());
                                    }
                                    for p in self.reshade_lib.vk_presets() {
                                        if ui.selectable_label(c.vk_preset == p, &p).clicked() {
                                            picked = Some(p);
                                        }
                                    }
                                });
                                if ui.button("Import…").on_hover_text("Add a vkBasalt preset (.conf or ReShade .ini); it is picked for this game right away").clicked() {
                                    if let Some(path) = pick_path(false, "vkBasalt preset (.ini or .conf)") {
                                        match self.reshade_lib.import_vk_presets(&library::expand_tilde(path.trim())) {
                                            Ok(names) => {
                                                picked = names.into_iter().next();
                                                added = true;
                                            }
                                            Err(e) => rc_msg = Some(format!("Could not import the preset: {e}")),
                                        }
                                    }
                                }
                            });
                            if let Some(p) = picked {
                                if added || p != c.vk_preset || (p.is_empty() && !c.preset.is_empty()) {
                                    // "Global" also drops a ReShade preset picked earlier, so it really is global
                                    if p.is_empty() {
                                        c.preset.clear();
                                    }
                                    c.vk_preset = p;
                                    let _ = self.reshade.set(&key, c);
                                    // a config of the player's own would hide the pick: put it aside
                                    rc_msg = Some(match own.then(|| vulkan::reset_conf(&conf)) {
                                        Some(Err(e)) => format!("Preset saved, but the old config could not be moved: {e}"),
                                        Some(Ok(())) => "Preset saved; your old config was kept as .bak (applies at next launch)".to_string(),
                                        None => "vkBasalt preset saved (applies at next launch)".to_string(),
                                    });
                                }
                            }
                            ui.label(RichText::new(format!("Config: {}", conf.display())).small().weak());
                            ui.label(
                                RichText::new(if own {
                                    "Your own config for this game: Morpheus doesn't rewrite it. Pick a preset above to go back to presets."
                                } else if conf.is_file() {
                                    "Built from the preset at every launch."
                                } else {
                                    "Written at the next launch, from the preset."
                                })
                                .small()
                                .weak(),
                            );
                            ui.horizontal_wrapped(|ui| {
                                if ui.small_button("Open folder").on_hover_text("The folder holding this game's vkBasalt config").clicked() {
                                    if let Some(d) = conf.parent() {
                                        open_in_dolphin(d);
                                    }
                                }
                                if own
                                    && ui
                                        .small_button("Rebuild from preset")
                                        .on_hover_text("Puts your config aside (as .bak) and builds a new one from the preset at the next launch")
                                        .clicked()
                                {
                                    rc_msg = Some(match vulkan::reset_conf(&conf) {
                                        Ok(()) => "Your config was put aside (.bak); a new one is built at the next launch".to_string(),
                                        Err(e) => format!("Could not reset the config: {e}"),
                                    });
                                }
                                if shown.rs_plan.vk_overlay {
                                    ui.menu_button("Use a saved overlay config…", |ui| {
                                        let list = vulkan::overlay_configs();
                                        if list.is_empty() {
                                            ui.label("None saved yet (in the game: End, then save a config).");
                                        }
                                        for (name, path) in list {
                                            if ui.button(&name).clicked() {
                                                rc_msg = Some(match vulkan::use_overlay_config(&path, &name, &conf) {
                                                    Ok(()) => format!("\"{name}\" copied into this game's config; Morpheus won't rewrite it"),
                                                    Err(e) => format!("Could not copy the config: {e}"),
                                                });
                                                ui.close();
                                            }
                                        }
                                    });
                                }
                            });
                        }
                    }
                    ui.label(
                        RichText::new("Auto: native Linux ReShade if installed. Otherwise the ReShade DLL, or vkBasalt for Vulkan games and emulators. No effects? Pick a method by hand.")
                            .small()
                            .weak(),
                    );
                }
                if !shown_vulkan
                    && ui
                    .add(egui::Button::new("ReShade options… (hook, preset, game folder)").min_size(vec2(ui.available_width(), 24.0)))
                    .on_hover_text("Optional: everything is set up automatically at launch. Here you can force an API hook, pick a preset or point at another game folder.")
                    .clicked()
                {
                    self.reshade_open = Some(key.clone());
                }
                let rs = self.reshade.get(&key);
                if !shown_vulkan && (rs.enabled || t.reshade) {
                    ui.label(RichText::new(format!("Hook: {} · library {}", shown_hook.dll(), if self.reshade_lib.is_installed() { "ready" } else { "not downloaded" })).small().weak());
                }

                    }
                    if tool == Tool::Up {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Upscaler:");
                    let cur_up = t.upscaler;
                    for u in Upscaler::ALL.into_iter().filter(move |u| *u == cur_up || crate::goverlay::upscaler_installed(*u)) {
                        if ui.selectable_label(t.upscaler == u, u.label()).clicked() {
                            // Off takes the upscaler's files out of the game folder, even when it was already Off
                            if u == Upscaler::Off {
                                rm_up = true;
                            }
                            t.upscaler = u;
                            changed = true;
                        }
                    }
                });
                if self.settings.data.no_upscaler_libs.contains(&key) {
                    ui.label(RichText::new("No DLSS / FSR / XeSS library in this game's folder, so injected upscalers stay off.").small().weak());
                }
                if t.upscaler.needs_bgmod() {
                    let g_opti = self.settings.data.defaults.opti.clone();
                    changed |= opti_ini_ui(ui, &key, t.upscaler, &mut t.opti, Some(&g_opti));
                }


                    }
                    if tool == Tool::Avx {
                changed |= ui
                    .checkbox(&mut t.avx2_compat, "Run through the AVX2/FMA/BMI translator (RCJIT)")
                    .on_hover_text("For CPUs without AVX2. Copies the injector into the game folder and starts the game through it. Slower than a real AVX2 CPU. Not for online anti-cheat games.")
                    .changed();
                if t.avx2_compat {
                    match entry_dir(&entry) {
                        Some(dir) => {
                            let exes = rcjit::exes(&dir);
                            if t.avx2_exe.is_empty() {
                                if let Some(first) = exes.iter().find(|n| n.to_ascii_lowercase().contains("shipping")).or(exes.first()) {
                                    t.avx2_exe = first.clone();
                                    changed = true;
                                }
                            }
                            if t.avx2_exe.contains('/') {
                                ui.label(RichText::new("Starts the game without its launcher, so anti-cheat doesn't run: offline play only.").small());
                            }
                            egui::ComboBox::from_label("Game exe")
                                .selected_text(if t.avx2_exe.is_empty() { "pick…" } else { t.avx2_exe.as_str() })
                                .show_ui(ui, |ui| {
                                    for n in &exes {
                                        if ui.selectable_label(t.avx2_exe == *n, n).clicked() {
                                            t.avx2_exe = n.clone();
                                            changed = true;
                                        }
                                    }
                                });
                            let src = rcjit::usable_src();
                            ui.label(
                                RichText::new(match (&src, rcjit::is_installed(&dir)) {
                                    (None, _) => "rcjit files not set yet — Settings → AVX2 compatibility".to_string(),
                                    (Some(_), true) => "Injector is in the game folder; refreshed at launch.".to_string(),
                                    (Some(_), false) => "Files are copied into the game folder at launch / sync.".to_string(),
                                })
                                .small()
                                .weak(),
                            );
                            ui.label(RichText::new("The injector takes no extra game arguments, so launch options after %command% are dropped.").small().weak());
                            ui.add_space(4.0);
                            egui::CollapsingHeader::new(RichText::new(format!("RCJIT options  ·  {}", t.rcjit.summary())).strong())
                                .id_salt(("rcjit_opts", &key))
                                .default_open(false)
                                .show(ui, |ui| {
                                    changed |= rcjitcfg::options_ui(ui, &mut t.rcjit);
                                    if dir.join(rcjitcfg::INI_NAME).is_file()
                                        && ui.small_button("Load from the game's rcjit.ini").on_hover_text("Replace these options with what the game's rcjit.ini says now").clicked()
                                    {
                                        if let Some(o) = rcjitcfg::read_options(&dir) {
                                            t.rcjit = o;
                                            changed = true;
                                        }
                                    }
                                });
                        }
                        None => {
                            ui.label(RichText::new("Needs the game's folder (set a working directory for local games).").small().weak());
                        }
                    }
                }
                if let Some(dir) = entry_dir(&entry) {
                    if rcjit::is_installed(&dir) {
                        ui.horizontal(|ui| {
                            if ui.small_button("Remove rcjit from game folder").clicked() {
                                let n = rcjit::uninstall(&key, &dir);
                                t.avx2_compat = false;
                                changed = true;
                                rc_msg = Some(format!("Removed {n} rcjit file(s) (ini files backed up)"));
                            }
                            if ui.small_button("Restore ini backup").clicked() {
                                rc_msg = Some(match rcjit::restore(&key, &dir) {
                                    Ok(n) => format!("Restored {n} ini file(s)"),
                                    Err(e) => e,
                                });
                            }
                        });
                    }
                }


                    }
                    if tool == Tool::Tweaks {
                        let mut load_mods = t.mod_dlls_on;
                        if ui
                            .checkbox(&mut load_mods, "WINEDLLOVERRIDES")
                            .on_hover_text("Wine / Proton ignore a mod's proxy DLL unless WINEDLLOVERRIDES asks for the native one first. When this is on, Morpheus looks next to the game's exes at every launch and adds name=n,b for each such DLL it finds. Off by default; turn it on for games you mod.")
                            .changed()
                        {
                            t.mod_dlls_on = load_mods;
                            changed = true;
                        }
                        let dir = entry_dir(&entry);
                        let found = dir.as_ref().map(|d| cached_scan(ui.ctx(), egui::Id::new(("tool_dlls", &key, load_mods)), || crate::moddll::detect(d, load_mods, &[])).0).unwrap_or_default();
                        changed |= dll_bars(ui, &found, &mut t.mod_dlls_extra, &mut t.mod_dlls_off, dir.as_deref());
                        // everything that will be set, ReShade's and your own launch options included
                        let state = serde_json::to_string(&t).unwrap_or_default();
                        let full = cached_scan(ui.ctx(), egui::Id::new(("dll_line", &key, state)), || settings::overrides_preview(&self.options.resolved(), &key, dir.as_deref(), &t));
                        let line = if full.is_empty() { "WINEDLLOVERRIDES: nothing set".to_string() } else { format!("WINEDLLOVERRIDES=\"{full}\"") };
                        ui.add(egui::Label::new(RichText::new(line).small().monospace()).wrap());
                        if t.upscaler != settings::Upscaler::Off {
                            ui.label(RichText::new("The upscaler may add its own DLL when the game starts.").small().weak());
                        }
                        ui.add_space(4.0);
                        changed |= game_proton_picker(ui, &mut t.proton, &default_proton_name, &protons, proton_note);
                        changed |= tweaks_panel(
                            ui,
                            &mut t.tweaks,
                            "game",
                            "The same tweaks and descriptions as GOverlay's Tweaks tab. They go on the launch line and, when the game starts through GOverlay's bgmod, into its [Env] too.",
                        );
                    }
                    ui.add_space(8.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                        if ui.button("Open global settings").on_hover_text("The global defaults for this tool, in Settings").clicked() {
                            goto_settings = Some(tool.settings_page());
                        }
                    });
                    follow_focus(ui);
                });
            });

                if fx_download && !self.reshade_lib.is_installed() && !crate::goverlay::reshade_via_goverlay() {
                    // ReShade isn't downloaded yet: fetch it (and the shaders) in the background, no separate setup step.
                    reshade::start_download(self.reshade_lib.clone(), self.reshade_progress.clone(), false);
                    rc_msg = Some("Downloading ReShade and the shaders in the background…".to_string());
                }
                if rs_off {
                    let mut c = self.reshade.get(&key);
                    c.enabled = false;
                    let _ = self.reshade.set(&key, c.clone());
                    if let Ok(tg) = reshade::resolve_target(&entry, &c) {
                        let notes = reshade::switch_off(&self.reshade_lib, &tg.dir);
                        if !notes.is_empty() {
                            self.say(format!("ReShade off: {}", notes.join(" · ")));
                        }
                    }
                }
                if rm_up {
                    rc_msg = Some(self.remove_upscaler_files(&entry));
                }
                if let Some(m) = rc_msg {
                    self.say(m);
                }
                if changed {
                    let prev = self.settings.toggles_for(&key);
                    let fps_changed = t.fps != prev.fps || t.fps_method != prev.fps_method || (t.vsync != prev.vsync || t.graph != prev.graph);
                    self.settings.set_toggles(&key, t.clone());
                    if let Err(e) = self.settings.save() {
                        self.say(format!("Could not save settings: {e}"));
                    } else {
                        // Live path: patch MangoHud.conf so running games can reload (Shift+F4).
                        let mut msg = format!(
                            "{} · FPS {} · {} · tweaks {}",
                            entry.name(),
                            settings::fps_label(t.fps),
                            t.upscaler.label(),
                            t.tweaks.active_count(),
                        );
                        if fps_changed {
                            // Games started through bgmod read GOverlay's global MangoHud.conf: keep it in step.
                            if let Some(p) = crate::goverlay::live_mangohud_conf(&t) {
                                if let Err(e) = crate::goverlay::write_profile_fps(&p, t.fps, t.fps_method, t.vsync, t.graph) {
                                    msg.push_str(&format!(" · GOverlay MangoHud.conf: {e}"));
                                }
                            }
                            match settings::write_mangohud_for(&key, &t) {
                                Ok(_) if running && prev.fps.is_none() => {
                                    msg.push_str(" · game started without the limiter — applies from next launch");
                                }
                                Ok(_) if running && t.fps.is_none() => {
                                    msg.push_str(" · limit removed live (set a value before launch to adjust live)");
                                }
                                Ok(_) if running => {
                                    msg.push_str(" · applied live (MangoHud reloads it by itself)");
                                }
                                Ok(_) => {
                                    msg.push_str(" · saved (applies next launch)");
                                }
                                Err(e) => {
                                    msg.push_str(&format!(" · write failed: {e}"));
                                }
                            }
                        }
                        self.say(msg);
                        self.steam_sync_at = Some(Instant::now());
                    }
                }

        if let Some(pg) = goto_settings {
            self.open_global_settings(pg);
        } else if !open || close {
            self.tool_open = None;
        }
    }

    /// Trainer window (top bar TR button): find / import / start the game's FLiNG trainer.
    fn trainer_window(&mut self, ctx: &egui::Context) {
        let Some(key) = self.trainer_open.clone() else { return };
        let Some(entry) = self.entries.iter().find(|e| e.key() == key).cloned() else {
            self.trainer_open = None;
            return;
        };
        let mut open = true;
        let mut close = false;
        let mut acts: Vec<Action> = Vec::new();
        egui::Window::new(format!("Trainer · {}", entry.name()))
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .collapsible(!self.pad_active)
            .open(&mut open)
            .default_width(560.0)
            .max_width((ctx.content_rect().width() - 40.0).max(300.0))
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height((ui.ctx().content_rect().height() - 220.0).max(200.0)).show(ui, |ui| trainer_section(ui, &entry, &launch::cheat_engine_exe(&self.settings.data.cheat_engine), &mut acts));
                ui.add_space(6.0);
                ui.label(RichText::new(format!("If it does not start, see {}", crate::launch::trainer_log_path().display())).small().color(pal().text_dim));
                ui.add_space(8.0);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
                follow_focus(ui);
            });
        for a in acts {
            if let Action::Trainer(k, op) = a {
                self.trainer_op(&k, op);
            }
        }
        if !open || close {
            self.trainer_open = None;
        }
    }

    /// Per-game FPS limiter window (top bar FPS button): the cap and MangoHud's options.
    fn fps_window(&mut self, ctx: &egui::Context) {
        let Some(key) = self.fps_open.clone() else { return };
        let Some(entry) = self.entries.iter().find(|e| e.key() == key).cloned() else {
            self.fps_open = None;
            return;
        };
        let prev = self.settings.toggles_for(&key);
        let mut t = prev.clone();
        let presets = self.settings.shown_presets();
        let mut open = true;
        let mut close = false;
        let mut goto_settings = false;

        egui::Window::new(format!("FPS limiter · {}", entry.name()))
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .collapsible(!self.pad_active)
            .open(&mut open)
            .default_width(520.0)
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label(RichText::new("FPS cap").strong());
                    ui.label(RichText::new(format!("Current: {}", settings::fps_label(t.fps))).small());
                    ui.horizontal_wrapped(|ui| {
                        if ui.selectable_label(t.fps.is_none(), "Don't inject / off").on_hover_text("Morpheus leaves the FPS limit alone for this game").clicked() {
                            t.fps = None;
                        }
                        for n in &presets {
                            let sel = t.fps.map(|v| (v - n).abs() < 1e-6).unwrap_or(false);
                            let label = if *n == 0.0 { "Unlimited".to_string() } else { settings::format_fps(*n) };
                            if ui.selectable_label(sel, label).clicked() {
                                t.fps = Some(*n);
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Custom:");
                        let mut custom = t.fps.filter(|n| *n > 0.0).unwrap_or(60.0);
                        if ui.add(egui::DragValue::new(&mut custom).speed(0.1).range(0.1..=1000.0).suffix(" FPS")).changed() {
                            t.fps = Some(custom);
                        }
                        if ui.small_button("Set").clicked() {
                            t.fps = Some(custom);
                        }
                    });

                    ui.add_space(8.0);
                    ui.separator();
                    ui.label(RichText::new("Limiter method").strong());
                    method_row(ui, &mut t.fps_method);
                    ui.add_space(8.0);
                    ui.separator();
                    ui.label(RichText::new("VSync").strong());
                    ui.horizontal(|ui| {
                        ui.label("VSync:");
                        for v in settings::Vsync::ALL {
                            if ui.selectable_label(t.vsync == v, v.label()).on_hover_text(v.hint()).clicked() {
                                t.vsync = v;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Frametime graph:");
                        for g in settings::HudGraph::ALL {
                            if ui.selectable_label(t.graph == g, g.label()).on_hover_text(g.hint()).clicked() {
                                t.graph = g;
                            }
                        }
                    });
                    ui.label(RichText::new("Pick any value (even Unlimited) before launch to change it live while the game runs.").small().weak());
                    ui.add_space(8.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                        if ui.button("Open global settings").on_hover_text("The global FPS defaults, in Settings").clicked() {
                            goto_settings = true;
                        }
                    });
                    follow_focus(ui);
                });
            });

        if t != prev {
            self.fps_commit(&entry, &key, &prev, t);
        }
        if goto_settings {
            self.open_global_settings(SetPage::FpsLimit);
            return;
        }
        if !open || close {
            self.fps_open = None;
        }
    }
}

#[cfg(test)]
mod pad_nav_tests {
    use super::*;

    #[test]
    fn top_bar_steps_stop_at_the_ends() {
        assert_eq!(top_step_target(0, None, 1), None);
        // The first press enters the bar: RB on the first icon, LB on the last.
        assert_eq!(top_step_target(5, None, 1), Some(0));
        assert_eq!(top_step_target(5, None, -1), Some(4));
        assert_eq!(top_step_target(5, Some(2), 1), Some(3));
        assert_eq!(top_step_target(5, Some(2), -1), Some(1));
        assert_eq!(top_step_target(5, Some(4), 1), Some(4));
        assert_eq!(top_step_target(5, Some(0), -1), Some(0));
    }

    /// Menu, All, Steam, Local ... a wide gap ... FPS, FX, UP.
    fn bar() -> Vec<(f32, f32)> {
        vec![(10.0, 100.0), (110.0, 140.0), (145.0, 190.0), (195.0, 240.0), (700.0, 730.0), (732.0, 762.0), (764.0, 794.0)]
    }

    #[test]
    fn top_bar_jumps_over_the_widest_gap() {
        let b = bar();
        // RT: first icon of the right group, then its last icon.
        assert_eq!(top_jump_target(&b, None, 1), Some(4));
        assert_eq!(top_jump_target(&b, Some(1), 1), Some(4));
        assert_eq!(top_jump_target(&b, Some(4), 1), Some(6));
        assert_eq!(top_jump_target(&b, Some(5), 1), Some(6));
        // LT: last icon of the left group, then its first icon.
        assert_eq!(top_jump_target(&b, None, -1), Some(3));
        assert_eq!(top_jump_target(&b, Some(5), -1), Some(3));
        assert_eq!(top_jump_target(&b, Some(3), -1), Some(0));
        assert_eq!(top_jump_target(&b, Some(0), -1), Some(0));
    }

    #[test]
    fn top_bar_without_a_gap_jumps_to_its_ends() {
        let b = vec![(0.0, 30.0), (32.0, 62.0), (64.0, 94.0)];
        assert_eq!(top_jump_target(&b, Some(1), 1), Some(2));
        assert_eq!(top_jump_target(&b, Some(1), -1), Some(0));
        assert_eq!(top_jump_target(&[], None, 1), None);
    }

    #[test]
    fn sections_step_from_where_the_focus_is() {
        let tops = [100.0, 300.0, 520.0];
        // Nothing in the page yet: RB goes to the first section, LB to the last.
        assert_eq!(section_target(&tops, None, 1), Some(0));
        assert_eq!(section_target(&tops, None, -1), Some(2));
        // A control inside the second section (below its header, above the third).
        assert_eq!(section_target(&tops, Some(380.0), 1), Some(2));
        assert_eq!(section_target(&tops, Some(380.0), -1), Some(0));
        // On a header itself.
        assert_eq!(section_target(&tops, Some(300.0), 1), Some(2));
        assert_eq!(section_target(&tops, Some(300.0), -1), Some(0));
        // The ends stay put.
        assert_eq!(section_target(&tops, Some(600.0), 1), Some(2));
        assert_eq!(section_target(&tops, Some(100.0), -1), Some(0));
        // Above the first header (the page title): RB goes to the first.
        assert_eq!(section_target(&tops, Some(60.0), 1), Some(0));
        assert_eq!(section_target(&[], Some(10.0), 1), None);
    }

    fn run(ctx: &egui::Context, events: Vec<egui::Event>, ui_fn: impl FnMut(&egui::Context)) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))),
            focused: true,
            events,
            ..Default::default()
        };
        let _ = ctx.run(raw, ui_fn);
    }

    /// Start opens the "Morpheus" button's menu from outside: the popup id is the button's id plus "popup".
    #[test]
    fn the_main_menu_opens_from_the_pad() {
        let ctx = egui::Context::default();
        let mut button = None;
        let mut shown = false;
        let mut frame = |ctx: &egui::Context, shown: &mut bool, button: &mut Option<egui::Id>| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let m = ui.menu_button("Morpheus", |ui| {
                    *shown = true;
                    let _ = ui.button("Settings");
                });
                *button = Some(m.response.id);
            });
        };
        run(&ctx, vec![], |c| frame(c, &mut shown, &mut button));
        assert!(!shown);
        egui::Popup::open_id(&ctx, button.unwrap().with("popup"));
        run(&ctx, vec![], |c| frame(c, &mut shown, &mut button));
        assert!(shown, "the menu did not open");
        assert!(egui::Popup::is_any_open(&ctx));
        egui::Popup::close_all(&ctx);
        shown = false;
        run(&ctx, vec![], |c| frame(c, &mut shown, &mut button));
        assert!(!shown && !egui::Popup::is_any_open(&ctx));
    }

    /// B on a game opens the same context menu a right click does, beside the row, and keeps it there.
    #[test]
    fn a_games_menu_opens_from_the_pad() {
        let ctx = egui::Context::default();
        // (key given, command given): what `sidebar` does with a PadMenu.
        let mut state: Option<bool> = None;
        let mut shown = false;
        let mut frame = |ctx: &egui::Context, state: &mut Option<bool>, shown: &mut bool| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let resp = ui.interact(Rect::from_min_size(egui::pos2(20.0, 20.0), vec2(200.0, 40.0)), egui::Id::new("row"), Sense::click());
                let mut popup = egui::Popup::context_menu(&resp);
                if let Some(opened) = *state {
                    popup = popup.at_position(resp.rect.right_center());
                    if !opened {
                        popup = popup.open_memory(egui::SetOpenCommand::Bool(true));
                        *state = Some(true);
                    } else if !egui::Popup::is_id_open(ctx, egui::Popup::default_response_id(&resp)) {
                        *state = None;
                    }
                }
                popup.show(|ui| {
                    *shown = true;
                    let _ = ui.button("Play");
                });
            });
        };
        run(&ctx, vec![], |c| frame(c, &mut state, &mut shown));
        assert!(!shown);
        state = Some(false); // B pressed
        for n in 0..5 {
            shown = false;
            run(&ctx, vec![], |c| frame(c, &mut state, &mut shown));
            assert!(shown, "the menu is gone on frame {n}");
        }
        egui::Popup::close_all(&ctx);
        shown = false;
        run(&ctx, vec![], |c| frame(c, &mut state, &mut shown));
        assert!(!shown && state.is_none(), "closing the menu should end the pad state");
        // Back to a normal context menu: no pinned anchor, nothing forced open.
        run(&ctx, vec![], |c| frame(c, &mut state, &mut shown));
        assert!(!shown);
    }
}
