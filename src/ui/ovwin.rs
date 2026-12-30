//! The in-game overlay (port of Playnite's OverlayWindow): a borderless, transparent, always-on-top window
//! the size of the screen, laid out like the Playnite one: game title and clock on top, the
//! Suspend / Exit Game column and the achievements card on the left, FPS limiter and volume in
//! the middle, the cover with the playtime on the right.
//!
//! Controller: one focus that moves between three zones (menu, FPS limiter, volume), so everything on the
//! overlay can be reached and changed with the D-pad and A. The achievements card opens the achievement
//! browser of the extension (tabs All / Unlocked / Locked / Pinned, pinning) in one of its two presets,
//! chosen in Settings: Console (header with progress and trophies, 96 px cards with a rarity-tinted
//! description pane) or Desktop (Steam's rows, see achdesk.rs).
//!
//! The window is made truly fullscreen by the window manager (`windows::raise_overlay`), so the panel /
//! taskbar is covered too. Over a borderless game a guard keeps the game from minimizing; over an
//! exclusive-fullscreen game the overlay steps the game aside like the Playnite extension does (see `ovfs`).
//! The controller is read straight from the device (pad.rs), so it works without the focus.

use super::*;

// ---- overlay colours: Darker Helium OLED (true black, neutral gray)
const AC_GOLD: Color32 = Color32::from_rgb(0xE0, 0xB4, 0x4F);
/// The extension's default accent: the rarity line and the progress bar of the achievements card.
const AC_ACCENT: Color32 = Color32::from_rgb(0xE6, 0xE6, 0xE6);

pub(super) struct OvPal {
    window: Color32,
    header: Color32,
    item: Color32,
    selected: Color32,
    divider: Color32,
    card_line: Color32,
    dim: Color32,
    aside_base: Color32,
    icon_bg: Color32,
    btn_focus: Color32,
    btn: Color32,
    menu_sel: Color32,
    track: Color32,
    muted_fill: Color32,
    vsep: Color32,
    cover_bg: Color32,
    sub: Color32,
    chip_fill: Color32,
    chip_line: Color32,
    tab_off: Color32,
    pin_idle: Color32,
    hint_fill: (u8, u8, u8, u8),
    key_chip: Color32,
}

const fn ovc(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

const OV_OLED: OvPal = OvPal {
    window: ovc(10, 10, 10),
    header: ovc(14, 14, 14),
    item: ovc(22, 22, 22),
    selected: ovc(44, 44, 44),
    divider: ovc(40, 40, 40),
    card_line: ovc(52, 52, 52),
    dim: ovc(150, 150, 150),
    aside_base: ovc(0, 0, 0),
    icon_bg: ovc(6, 6, 6),
    btn_focus: Color32::from_rgba_premultiplied(42, 42, 42, 42),
    btn: Color32::from_rgba_premultiplied(13, 13, 13, 13),
    menu_sel: ovc(58, 58, 58),
    track: ovc(120, 120, 120),
    muted_fill: ovc(104, 104, 104),
    vsep: ovc(60, 60, 60),
    cover_bg: ovc(4, 4, 4),
    sub: ovc(154, 154, 154),
    chip_fill: ovc(40, 40, 40),
    chip_line: ovc(74, 74, 74),
    tab_off: ovc(20, 20, 20),
    pin_idle: ovc(110, 110, 110),
    hint_fill: (8, 8, 8, 230),
    key_chip: ovc(50, 50, 50),
};

fn opal() -> &'static OvPal {
    &OV_OLED
}

/// The places the controller focus can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OvZone {
    Menu,
    Fps,
    Volume,
    /// The performance / Steam Friends buttons at the bottom left.
    Shortcuts,
}

/// Where the controller focus is. `row` / `col` belong to the FPS card: row 0 = the presets, 1 = "Disable
/// FPS cap", 2 = the limit methods.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OvFocus {
    pub zone: OvZone,
    pub menu: usize,
    pub row: usize,
    pub col: usize,
}

impl Default for OvFocus {
    fn default() -> Self {
        OvFocus { zone: OvZone::Menu, menu: 0, row: 0, col: 0 }
    }
}

/// Moves the focus one step. Returns a volume change when Left / Right are pressed on the volume bar.
/// The extension's LB / RB: one focusable control back or forward through the whole overlay, wrapping.
fn step_item(f: &mut OvFocus, forward: bool, menu_n: usize, presets: usize, methods: usize, has_vol: bool, shorts: usize) {
    let at = |zone, menu, row, col| OvFocus { zone, menu, row, col };
    let mut all: Vec<OvFocus> = (0..menu_n).map(|m| at(OvZone::Menu, m, 0, 0)).collect();
    for (row, n) in [presets.max(1), 1, methods.max(1)].into_iter().enumerate() {
        all.extend((0..n).map(|c| at(OvZone::Fps, f.menu, row, c)));
    }
    if has_vol {
        all.push(at(OvZone::Volume, f.menu, 0, 0));
    }
    all.extend((0..shorts).map(|c| at(OvZone::Shortcuts, f.menu, 0, c)));
    let here = all.iter().position(|x| {
        x.zone == f.zone
            && match f.zone {
                OvZone::Menu => x.menu == f.menu,
                OvZone::Fps => x.row == f.row && x.col == f.col,
                OvZone::Volume => true,
                OvZone::Shortcuts => x.col == f.col,
            }
    });
    let n = all.len();
    let next = here.map_or(0, |i| (i + if forward { 1 } else { n - 1 }) % n);
    *f = all[next];
}

/// The extension's LT / RT: the previous or next panel (main actions, achievement card, FPS, volume).
fn step_panel(f: &mut OvFocus, forward: bool, menu_n: usize, card: bool, has_vol: bool, shorts: usize) {
    let mut panels = vec![(OvZone::Menu, 0)];
    if card {
        panels.push((OvZone::Menu, menu_n - 1));
    }
    panels.push((OvZone::Fps, 0));
    if has_vol {
        panels.push((OvZone::Volume, 0));
    }
    if shorts > 0 {
        panels.push((OvZone::Shortcuts, 0));
    }
    let here = panels.iter().position(|&(z, m)| z == f.zone && (z != OvZone::Menu || (m != 0) == (card && f.menu == menu_n - 1)));
    let n = panels.len();
    let next = here.map_or(0, |i| (i + if forward { 1 } else { n - 1 }) % n);
    let (zone, menu) = panels[next];
    f.zone = zone;
    match zone {
        OvZone::Menu => f.menu = menu,
        OvZone::Fps => (f.row, f.col) = (0, 0),
        OvZone::Volume => {}
        OvZone::Shortcuts => f.col = 0,
    }
}

pub(super) fn nav(f: &mut OvFocus, d: Dir, menu_n: usize, presets: usize, methods: usize, has_vol: bool, shorts: usize) -> Option<f32> {
    let row_len = |r: usize| match r {
        0 => presets.max(1),
        1 => 1,
        _ => methods.max(1),
    };
    let menu_n = menu_n.max(1);
    match f.zone {
        OvZone::Menu => match d {
            // the shortcut buttons sit below the left column
            Dir::Up if f.menu == 0 && shorts > 0 => (f.zone, f.col) = (OvZone::Shortcuts, 0),
            Dir::Down if f.menu + 1 >= menu_n && shorts > 0 => (f.zone, f.col) = (OvZone::Shortcuts, 0),
            Dir::Up => f.menu = (f.menu + menu_n - 1) % menu_n,
            Dir::Down => f.menu = (f.menu + 1) % menu_n,
            Dir::Right => {
                f.zone = OvZone::Fps;
                f.row = 0;
                f.col = 0;
            }
            Dir::Left => {}
        },
        OvZone::Fps => match d {
            Dir::Left => {
                if f.col == 0 {
                    f.zone = OvZone::Menu;
                } else {
                    f.col -= 1;
                }
            }
            Dir::Right => f.col = (f.col + 1).min(row_len(f.row) - 1),
            Dir::Up => {
                if f.row > 0 {
                    f.row -= 1;
                    f.col = f.col.min(row_len(f.row) - 1);
                }
            }
            Dir::Down => {
                if f.row < 2 {
                    f.row += 1;
                    f.col = f.col.min(row_len(f.row) - 1);
                } else if has_vol {
                    f.zone = OvZone::Volume;
                }
            }
        },
        OvZone::Volume => match d {
            Dir::Up => {
                f.zone = OvZone::Fps;
                f.row = 2;
                f.col = 0;
            }
            Dir::Left => return Some(-0.05),
            Dir::Right => return Some(0.05),
            Dir::Down => {}
        },
        OvZone::Shortcuts => match d {
            Dir::Up => (f.zone, f.menu) = (OvZone::Menu, menu_n - 1),
            Dir::Down => (f.zone, f.menu) = (OvZone::Menu, 0),
            Dir::Left => f.col = f.col.saturating_sub(1),
            Dir::Right if f.col + 1 < shorts => f.col += 1,
            Dir::Right => (f.zone, f.row, f.col) = (OvZone::Fps, 2, 0),
        },
    }
    None
}

#[derive(Clone, Copy, PartialEq)]
enum Item {
    Suspend,
    Trainer,
    Exit,
}

#[derive(Clone, Copy, PartialEq)]
enum Short {
    Stats,
    Friends,
    Discord,
    Browser,
    Screenshots,
    Record,
    Replay,
    Stream,
}

impl Short {
    fn look(self) -> (Option<egui::ImageSource<'static>>, &'static str, &'static str) {
        match self {
            Short::Stats => (Some(egui::include_image!("../assets/performance.png")), "", "Show / hide the MangoHud performance overlay"),
            Short::Friends => (Some(egui::include_image!("../assets/friends.png")), "", "Steam Friends"),
            Short::Discord => (None, "Discord", "Open Discord"),
            Short::Browser => (None, "Browser", "Open the web browser"),
            Short::Screenshots => (None, "Shots", "Open the screenshot folder"),
            Short::Record => (None, "Record", "Press your record shortcut"),
            Short::Replay => (None, "Replay", "Press your record-recent shortcut"),
            Short::Stream => (None, "Stream", "Press your streaming shortcut"),
        }
    }
}

/// State of the achievement browser while it is open.
#[derive(Clone, Debug, Default)]
pub(super) struct OvAch {
    /// 0 = All, 1 = Unlocked, 2 = Locked, 3 = Pinned.
    pub filter: usize,
    pub sel: usize,
    /// Bring the selected row into view on the next frame.
    pub scroll: bool,
}

impl OvAch {
    /// A newly opened browser: the first row, with the list at its top.
    fn opened() -> Self {
        OvAch { scroll: true, ..Default::default() }
    }
}

const TABS: [&str; 4] = ["ALL", "UNLOCKED", "LOCKED", "PINNED"];

/// What a hidden achievement says in the Achievements window until it is revealed with a double click.
pub(super) const REVEAL_HINT: &str = "Double-click to reveal";

/// The plain tile of a hidden achievement: a dark blue-grey square with a question mark.
pub(super) fn paint_hidden_tile(p: &egui::Painter, rect: Rect, radius: f32) {
    p.rect_filled(rect, radius, Color32::from_rgb(0x2B, 0x35, 0x42));
    p.text(rect.center(), Align2::CENTER_CENTER, "?", super::bold_font(rect.height() * 0.55), Color32::from_rgb(0x8A, 0x98, 0xA8));
}

/// One achievement as the browser shows it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct OvRow {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) desc: String,
    pub(super) icon: String,
    /// Unlock time (0 when the file has none).
    pub(super) unlocked: Option<u64>,
    pub(super) percent: Option<f32>,
    pub(super) pinned: bool,
    pub(super) hidden: bool,
    /// Steam's counter of a locked achievement (now, goal), "5 / 10".
    pub(super) progress: Option<(u64, u64)>,
}

impl OvRow {
    /// A row for the Achievements window, which draws the same Console cards as the overlay.
    /// `revealed`: a hidden achievement the player double-clicked, shown with its real name and picture.
    pub(super) fn from_def(d: &achievements::Def, unlocked: Option<u64>, pinned: bool, revealed: bool) -> OvRow {
        let hidden = d.hidden && unlocked.is_none() && !revealed;
        let desc = if hidden { REVEAL_HINT.to_string() } else { d.desc.clone() };
        OvRow { id: d.id.clone(), name: d.name.clone(), desc, icon: d.icon.clone(), unlocked, percent: d.percent, pinned: unlocked.is_none() && pinned, hidden, progress: None }
    }
    pub(super) fn is_unlocked(&self) -> bool {
        self.unlocked.is_some()
    }
    pub(super) fn shown_name(&self) -> &str {
        if self.hidden { "Hidden achievement" } else { &self.name }
    }
    pub(super) fn shown_desc(&self) -> &str {
        // Only the window's rows carry the hint; the overlay's hidden rows have no text.
        if self.hidden && self.desc != REVEAL_HINT { "" } else { &self.desc }
    }
    /// "2.1% of players have this achievement" (empty without global data).
    fn rarity_text(&self) -> String {
        match self.percent {
            Some(p) if !self.hidden => format!("{p:.1}% of players have this achievement"),
            _ => String::new(),
        }
    }
    fn status_text(&self) -> String {
        match self.unlocked {
            Some(0) => "Unlocked".into(),
            Some(t) => format!("Unlocked {}", achievements::local_datetime(t)),
            None => "Locked".into(),
        }
    }
}

/// Rows for the browser: pinned first, then unlocked (newest first), then locked (most common first).
pub(super) fn build_rows(view: &achievements::View, pins: &std::collections::BTreeSet<String>) -> Vec<OvRow> {
    let mut rows: Vec<OvRow> = view
        .defs
        .iter()
        .map(|d| {
            let up = d.id.to_ascii_uppercase();
            let unlocked = view.unlocked.get(&up).copied();
            OvRow {
                pinned: unlocked.is_none() && pins.contains(&up),
                id: d.id.clone(),
                name: d.name.clone(),
                desc: d.desc.clone(),
                icon: d.icon.clone(),
                hidden: d.hidden && unlocked.is_none(),
                progress: if unlocked.is_none() { view.progress.get(&up).copied() } else { None },
                unlocked,
                percent: d.percent,
            }
        })
        .collect();
    // Unlocked first, the newest unlock on top; then the locked ones, most common first (an unknown
    // rarity goes last).
    rows.sort_by(|a, b| {
        use std::cmp::Ordering;
        match (a.unlocked, b.unlocked) {
            (Some(x), Some(y)) => y.cmp(&x),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => b.percent.unwrap_or(-1.0).partial_cmp(&a.percent.unwrap_or(-1.0)).unwrap_or(Ordering::Equal),
        }
    });
    rows
}

fn filter_rows(rows: &[OvRow], filter: usize) -> Vec<OvRow> {
    rows.iter()
        .filter(|r| match filter {
            1 => r.is_unlocked(),
            2 => !r.is_unlocked(),
            3 => r.pinned,
            _ => true,
        })
        .cloned()
        .collect()
}

/// The overlay browser shows every achievement by name, like the extension; the Desktop toolbar narrows and sorts.
fn browser_rows(mut rows: Vec<OvRow>, win: Option<&super::achwin::AchWin>) -> Vec<OvRow> {
    use crate::toast;
    use super::achwin::Sort;
    rows.iter_mut().for_each(|r| r.hidden = false);
    let Some(w) = win else { return rows };
    let q = w.search.trim().to_lowercase();
    rows.retain(|r| {
        let tier = match r.percent.map(toast::tier) {
            Some(toast::Tier::Common) => w.tiers[0],
            Some(toast::Tier::Uncommon) => w.tiers[1],
            Some(toast::Tier::Rare) => w.tiers[2],
            Some(toast::Tier::UltraRare) => w.tiers[3],
            None => true,
        };
        tier && (q.is_empty() || r.name.to_lowercase().contains(&q) || r.desc.to_lowercase().contains(&q))
    });
    // the rows arrive as "latest unlocked, then most common", which is the Latest sort pointing down
    match w.sort {
        Sort::Rarity => rows.sort_by(|a, b| a.percent.unwrap_or(-1.0).total_cmp(&b.percent.unwrap_or(-1.0))),
        Sort::Unlocked => rows.sort_by_key(|r| r.unlocked.unwrap_or(0)),
        Sort::Name => rows.sort_by_key(|r| r.name.to_lowercase()),
        Sort::Latest | Sort::Default => {}
    }
    let natural = matches!(w.sort, Sort::Latest | Sort::Default);
    if natural != w.desc {
        rows.reverse();
    }
    // the sections need the unlocked ones first
    rows.sort_by_key(|r| !r.is_unlocked());
    rows
}

/// The tab the LB / RB step lands on (the Pinned tab only exists while something is pinned).
fn step_tab(cur: usize, forward: bool, has_pinned: bool) -> usize {
    let tabs: Vec<usize> = (0..4).filter(|t| *t != 3 || has_pinned).collect();
    let i = tabs.iter().position(|t| *t == cur).unwrap_or(0);
    let n = tabs.len();
    tabs[if forward { (i + 1) % n } else { (i + n - 1) % n }]
}

// ---------------------------------------------------------------- small painted widgets

/// A flat button with a controller focus rim. Returns the click.
/// The extension's trainer icon, a lightning bolt drawn from its path (24 x 24 units).
fn paint_bolt(p: &egui::Painter, c: egui::Pos2, size: f32) {
    let at = |x: f32, y: f32| c + vec2(x - 12.0, y - 12.0) * (size / 22.0);
    for t in [[(13.0, 2.0), (4.0, 14.0), (13.0, 9.0)], [(4.0, 14.0), (11.0, 14.0), (13.0, 9.0)], [(13.0, 9.0), (11.0, 14.0), (20.0, 9.0)], [(11.0, 14.0), (10.0, 22.0), (20.0, 9.0)]] {
        p.add(egui::Shape::convex_polygon(t.iter().map(|&(x, y)| at(x, y)).collect(), Color32::WHITE, Stroke::NONE));
    }
}

/// The part of an image of size `image` that fills a frame of size `frame` without stretching (centred).
fn fill_uv(image: egui::Vec2, frame: egui::Vec2) -> Rect {
    let (i, f) = (image.x / image.y.max(1.0), frame.x / frame.y.max(1.0));
    let size = if i > f { vec2(f / i.max(0.001), 1.0) } else { vec2(1.0, i / f.max(0.001)) };
    Rect::from_center_size(egui::pos2(0.5, 0.5), size)
}

/// A small section title, as in the Playnite overlay (semibold, half-transparent grey).
fn ov_heading(ui: &mut egui::Ui, text: &str, k: f32) {
    let grey = Color32::from_rgba_unmultiplied(128, 128, 128, 170);
    ui.label(RichText::new(text).font(super::seg(super::SEG_SEMI, 13.0 * k)).color(grey));
}

/// The solid clock / stopwatch beside the playtimes.
fn paint_time_icon(p: &egui::Painter, c: egui::Pos2, k: f32, stopwatch: bool) {
    let light = Color32::from_gray(214);
    let dark = Color32::from_gray(28);
    let c = if stopwatch { c + vec2(0.0, 1.0) * k } else { c };
    p.circle_filled(c, 9.5 * k, light);
    if stopwatch {
        p.line_segment([c + vec2(0.0, -9.0) * k, c + vec2(0.0, -12.0) * k], Stroke::new(2.0 * k, light));
        p.line_segment([c + vec2(-3.5, -12.0) * k, c + vec2(3.5, -12.0) * k], Stroke::new(2.0 * k, light));
        p.line_segment([c + vec2(6.5, -7.5) * k, c + vec2(8.5, -9.5) * k], Stroke::new(2.0 * k, light));
    }
    let hand = Stroke::new(1.8 * k, dark);
    p.line_segment([c + vec2(0.0, -5.5) * k, c], hand);
    let end = if stopwatch { vec2(-5.0, 0.0) } else { vec2(4.5, 2.5) };
    p.line_segment([c, c + end * k], hand);
}

fn ov_button(ui: &mut egui::Ui, size: egui::Vec2, text: &str, font: f32, selected: bool, focused: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let radius = rect.height() * 0.2;
    // As in the Playnite overlay: the chosen item is a grey pane fading from the top left, and the controller
    // focus / mouse only lifts a button a little.
    let lit = focused || resp.hovered();
    let p = ui.painter();
    if selected {
        let add = if lit { 14.0 } else { 0.0 };
        let px = 1.0 / ui.ctx().pixels_per_point();
        p.add(egui::Shape::mesh(card_mesh(rect, radius, px, |t| Color32::from_gray((108.0 - 40.0 * t.clamp(0.0, 1.0) + add) as u8))));
    } else {
        p.rect_filled(rect, radius, if lit { opal().btn_focus } else { opal().btn });
    }
    p.text(rect.center(), Align2::CENTER_CENTER, text, super::seg(super::SEG_SEMI, font), Color32::WHITE);
    resp
}

// ---- the Console preset of the achievement browser (port of the Playnite extension's Console cards)

/// "2 minutes ago", worded like the extension; a date after 30 days.
fn time_ago(t: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let s = now.saturating_sub(t);
    let (n, unit) = match s {
        0..=59 => return "just now".into(),
        60..=3599 => (s / 60, "minute"),
        3600..=86399 => (s / 3600, "hour"),
        86400..=2591999 => (s / 86400, "day"),
        _ => return achievements::local_datetime(t),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// Playnite's rarity tier name for a global unlock percentage.
fn rarity_tier(p: f32) -> &'static str {
    if p < 5.0 {
        "Extremely rare"
    } else if p < 10.0 {
        "Ultra rare"
    } else if p < 20.0 {
        "Very rare"
    } else if p < 50.0 {
        "Rare"
    } else if p < 80.0 {
        "Uncommon"
    } else {
        "Common"
    }
}

/// Playnite's `{0:0.#}`: one decimal, none when it is zero ("9.6", "10", "0.5").
fn fmt_pct(p: f32) -> String {
    let t = format!("{p:.1}");
    t.strip_suffix(".0").map(str::to_string).unwrap_or(t)
}

/// Tier colour of the triangle on the rarity line.
fn rarity_color(p: Option<f32>) -> Color32 {
    match p {
        Some(p) if p < 5.0 => ovc(0xE4, 0xAE, 0x39),
        Some(p) if p < 10.0 => ovc(0xB0, 0x72, 0xFF),
        Some(p) if p < 20.0 => ovc(0x66, 0xC0, 0xF4),
        Some(p) if p < 50.0 => ovc(0x5B, 0xAE, 0x5B),
        Some(p) if p < 80.0 => ovc(0xA0, 0xB0, 0xC0),
        _ => ovc(0x8F, 0x98, 0xA0),
    }
}

/// Tint of the description pane: colour and its alpha at the start, middle and end of the diagonal.
fn rarity_tint(p: Option<f32>) -> ([u8; 3], [f32; 3]) {
    let a = |x: u8| x as f32 / 255.0;
    match p {
        Some(p) if p < 5.0 => ([0xE4, 0xAE, 0x39], [0.0, a(0x1E), a(0x80)]),
        Some(p) if p < 10.0 => ([0xB0, 0x72, 0xFF], [0.0, a(0x1E), a(0x80)]),
        Some(p) if p < 20.0 => ([0x2F, 0x8F, 0xD8], [0.0, a(0x22), a(0x8C)]),
        Some(p) if p < 50.0 => ([0x5B, 0xAE, 0x5B], [0.0, a(0x1C), a(0x74)]),
        Some(p) if p < 80.0 => ([0xA0, 0xB0, 0xC0], [0.0, a(0x18), a(0x66)]),
        _ => ([0xC2, 0x60, 0x3F], [0.0, a(0x1E), a(0x7A)]),
    }
}

fn cubic(p0: egui::Pos2, p1: egui::Pos2, p2: egui::Pos2, p3: egui::Pos2, n: usize) -> Vec<egui::Pos2> {
    (1..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let f = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
            egui::pos2(f(p0.x, p1.x, p2.x, p3.x), f(p0.y, p1.y, p2.y, p3.y))
        })
        .collect()
}

/// The trophy of the header (the extension's 24 x 24 path, scaled to `size`).
fn paint_trophy(p: &egui::Painter, c: egui::Pos2, size: f32, col: Color32) {
    let s = size / 24.0;
    let o = c - vec2(12.0, 12.0) * s;
    let pt = |x: f32, y: f32| o + vec2(x, y) * s;
    let mut cup = vec![pt(7.0, 3.0), pt(17.0, 3.0), pt(17.0, 8.5)];
    cup.extend(cubic(pt(17.0, 8.5), pt(17.0, 11.5), pt(14.8, 13.4), pt(12.0, 13.4), 8));
    cup.extend(cubic(pt(12.0, 13.4), pt(9.2, 13.4), pt(7.0, 11.5), pt(7.0, 8.5), 8));
    p.add(egui::Shape::convex_polygon(cup, col, Stroke::NONE));
    let st = Stroke::new(1.6_f32 * s, col);
    let mut left = vec![pt(7.0, 5.0), pt(4.0, 5.0), pt(4.0, 7.0)];
    left.extend(cubic(pt(4.0, 7.0), pt(4.0, 9.0), pt(5.6, 10.6), pt(7.6, 10.9), 6));
    p.add(egui::Shape::line(left, st));
    let mut right = vec![pt(17.0, 5.0), pt(20.0, 5.0), pt(20.0, 7.0)];
    right.extend(cubic(pt(20.0, 7.0), pt(20.0, 9.0), pt(18.4, 10.6), pt(16.4, 10.9), 6));
    p.add(egui::Shape::line(right, st));
    p.add(egui::Shape::convex_polygon(vec![pt(10.8, 13.4), pt(13.2, 13.4), pt(13.2, 17.0), pt(10.8, 17.0)], col, Stroke::NONE));
    p.add(egui::Shape::convex_polygon(vec![pt(8.0, 21.0), pt(9.0, 17.0), pt(15.0, 17.0), pt(16.0, 21.0)], col, Stroke::NONE));
}

/// Header of the Console preset: cover, title, progress, earned and the three trophy counts. Returns
/// the centre of the close button.
pub(super) fn console_header(ui: &mut egui::Ui, p: &egui::Painter, head: Rect, k: f32, game: &str, cover: Option<&std::path::Path>, rows: &[OvRow]) -> egui::Pos2 {
    let total = rows.len();
    let unlocked = rows.iter().filter(|r| r.is_unlocked()).count();
    let (mut gold, mut silver, mut bronze) = (0, 0, 0);
    for r in rows.iter().filter(|r| r.is_unlocked()) {
        match r.percent {
            Some(v) if v < 10.0 => gold += 1,
            Some(v) if v < 50.0 => silver += 1,
            _ => bronze += 1,
        }
    }
    let cov = Rect::from_min_size(head.min + vec2(24.0 * k, 18.0 * k), vec2(52.0 * k, 60.0 * k));
    p.rect_filled(cov, 4.0, ovc(0x10, 0x12, 0x16));
    if let Some(path) = cover {
        egui::Image::new(format!("file://{}", path.display())).corner_radius(4.0).paint_at(ui, cov);
    }
    p.rect_stroke(cov, 4.0, Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0x8C, 0x96, 0x9F, 0x33)), StrokeKind::Inside);

    let tx = head.left() + (24.0 + 62.0 + 12.0) * k;
    let mid = head.top() + 48.0 * k;
    let a = p.layout_no_wrap("All achievements: ".to_string(), FontId::proportional(13.0 * k), ovc(0x9A, 0xA2, 0xAA));
    let aw = a.size().x;
    let ay = mid + 1.0 * k;
    p.galley(egui::pos2(tx, ay), a, ovc(0x9A, 0xA2, 0xAA));
    let n = p.layout_no_wrap(total.to_string(), FontId::proportional(13.0 * k), ovc(0xCF, 0xD4, 0xD9));
    p.galley(egui::pos2(tx + aw, ay), n, ovc(0xCF, 0xD4, 0xD9));

    // Right side, laid out from the close button leftwards: progress | earned | gold silver bronze.
    let label = FontId::proportional(11.0 * k);
    let big = FontId::proportional(22.0 * k);
    let label_col = ovc(0x8F, 0x98, 0xA0);
    let num_col = ovc(0xF0, 0xF1, 0xF2);
    let e1 = p.layout_no_wrap(unlocked.to_string(), big.clone(), num_col);
    let e2 = p.layout_no_wrap(" / ".to_string(), FontId::proportional(19.0 * k), ovc(0x72, 0x7A, 0x82));
    let e3 = p.layout_no_wrap(total.to_string(), big.clone(), ovc(0xB6, 0xBC, 0xC2));
    let earned_w = (e1.size().x + e2.size().x + e3.size().x).max(p.layout_no_wrap("EARNED".to_string(), label.clone(), label_col).size().x);
    let prog_w = 96.0 * k;
    let trophies = [(gold, ovc(0xE2, 0xB0, 0x4A)), (silver, ovc(0xB9, 0xC2, 0xCC)), (bronze, ovc(0xC9, 0x78, 0x4F))];
    let counts: Vec<_> = trophies.iter().map(|(c, _)| p.layout_no_wrap(c.to_string(), big.clone(), num_col)).collect();
    let trophy_w: f32 = counts.iter().map(|g| 26.0 * k + 26.0 * k + 8.0 * k + g.size().x).sum();
    let right = head.right() - (24.0 + 46.0) * k;
    let mut x = right - (prog_w + 24.0 * k + earned_w + trophy_w);
    let mut job = egui::text::LayoutJob::simple_singleline(game.to_string(), FontId::proportional(23.0 * k), ovc(0xF1, 0xF2, 0xF3));
    job.wrap = egui::text::TextWrapping::truncate_at_width((x - tx - 16.0 * k).max(40.0));
    let title = p.layout_job(job);
    p.galley(egui::pos2(tx, mid - 5.0 * k - title.size().y), title, ovc(0xF1, 0xF2, 0xF3));
    let (label_y, value_y) = (head.top() + 28.0 * k, head.top() + 53.5 * k);
    let put = |x: f32, cy: f32, g: std::sync::Arc<egui::Galley>, col: Color32| {
        let h = g.size().y;
        p.galley(egui::pos2(x, cy - h / 2.0), g, col);
    };
    put(x, label_y, p.layout_no_wrap("PROGRESS".to_string(), label.clone(), label_col), label_col);
    let frac = if total == 0 { 0.0 } else { unlocked as f32 / total as f32 };
    put(x, value_y, p.layout_no_wrap(format!("{}%", (frac * 100.0).round() as i32), big.clone(), num_col), num_col);
    let bar = Rect::from_min_size(egui::pos2(x, head.top() + 72.0 * k), vec2(prog_w, 2.0 * k));
    p.rect_filled(bar, 0.0, Color32::from_rgba_unmultiplied(255, 255, 255, 0x33));
    p.rect_filled(Rect::from_min_size(bar.min, vec2(prog_w * frac, 2.0 * k)), 0.0, ovc(0xED, 0xEF, 0xF1));
    x += prog_w + 24.0 * k;
    put(x, label_y, p.layout_no_wrap("EARNED".to_string(), label, label_col), label_col);
    let w1 = e1.size().x;
    let w2 = e2.size().x;
    put(x, value_y, e1, num_col);
    put(x + w1, value_y, e2, ovc(0x72, 0x7A, 0x82));
    put(x + w1 + w2, value_y, e3, ovc(0xB6, 0xBC, 0xC2));
    x += earned_w;
    for ((_, col), g) in trophies.iter().zip(counts) {
        x += 26.0 * k;
        paint_trophy(p, egui::pos2(x + 13.0 * k, value_y), 26.0 * k, *col);
        x += 26.0 * k + 8.0 * k;
        let w = g.size().x;
        put(x, value_y, g, num_col);
        x += w;
    }
    egui::pos2(head.right() - (24.0 + 18.0) * k, head.top() + 36.0 * k)
}

/// The description pane of a Console card: the rarity tint fading in from the left, with fine diagonal
/// stripes over it, its right corners rounded like the card.
fn paint_rarity_pane(p: &egui::Painter, pane: Rect, radius: f32, k: f32, pct: Option<f32>, alpha: f32) {
    let (rgb, al) = rarity_tint(pct);
    let tint_a = |t: f32| if t <= 0.5 { al[0] + (al[1] - al[0]) * (t / 0.5) } else { al[1] + (al[2] - al[1]) * ((t - 0.5) / 0.5) };
    let mask_h = |u: f32| ((u - 0.45) / 0.55).clamp(0.0, 1.0);
    let mask_d = |t: f32| ((t - 0.4) / 0.6).clamp(0.0, 1.0);
    let (w, h) = (pane.width().max(1.0), pane.height().max(1.0));
    let cut = |x: f32| {
        let dx = x - (pane.right() - radius);
        if dx > 0.0 { radius - (radius * radius - dx * dx).max(0.0).sqrt() } else { 0.0 }
    };
    let mut xs: Vec<f32> = Vec::new();
    let body = (w - radius).max(1.0);
    let n = ((body / 24.0).ceil() as usize).max(4);
    for i in 0..n {
        xs.push(pane.left() + body * i as f32 / n as f32);
    }
    // evenly by angle, so the steep end of the corner stays round
    for j in 0..=12 {
        xs.push(pane.right() - radius + radius * (j as f32 / 12.0 * std::f32::consts::FRAC_PI_2).sin());
    }
    let mut mesh = egui::Mesh::default();
    const ROWS: usize = 4;
    for &x in &xs {
        let dy = cut(x);
        let (top, bottom) = (pane.top() + dy, pane.bottom() - dy);
        let u = (x - pane.left()) / w;
        for r in 0..=ROWS {
            let y = top + (bottom - top) * r as f32 / ROWS as f32;
            let v = (y - pane.top()) / h;
            let a = (tint_a((u + v) / 2.0) * mask_h(u) * alpha * 1.7).clamp(0.0, 1.0);
            mesh.colored_vertex(egui::pos2(x, y), Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], (a * 255.0).round() as u8));
        }
    }
    for c in 0..xs.len() - 1 {
        for r in 0..ROWS {
            let i = (c * (ROWS + 1) + r) as u32;
            let j = ((c + 1) * (ROWS + 1) + r) as u32;
            mesh.add_triangle(i, i + 1, j);
            mesh.add_triangle(i + 1, j + 1, j);
        }
    }
    // A bare mesh is not anti-aliased: fade one pixel outwards along the rounded outline.
    let id = |c: usize, r: usize| c * (ROWS + 1) + r;
    let last = xs.len() - 1;
    let mut edge: Vec<usize> = (0..=last).map(|c| id(c, 0)).collect();
    edge.extend((1..=ROWS).map(|r| id(last, r)));
    edge.extend((0..last).rev().map(|c| id(c, ROWS)));
    let px = 1.0 / p.ctx().pixels_per_point();
    let centre = egui::pos2(pane.right() - radius, pane.center().y);
    let base = mesh.vertices.len() as u32;
    for &i in &edge {
        let at = mesh.vertices[i].pos;
        let inner_y = at.y.clamp(pane.top() + radius, pane.bottom() - radius);
        let out = if at.x > centre.x { at - egui::pos2(centre.x, inner_y) } else { vec2(0.0, if at.y < centre.y { -1.0 } else { 1.0 }) };
        mesh.colored_vertex(at + out.normalized() * px, Color32::TRANSPARENT);
    }
    for k in 0..edge.len() - 1 {
        let (a, b, o) = (edge[k] as u32, edge[k + 1] as u32, base + k as u32);
        mesh.add_triangle(a, o, b);
        mesh.add_triangle(b, o, o + 1);
    }
    p.add(egui::Shape::mesh(mesh));
    // Stripes: lines running up to the right, one per 14 px, strongest towards the bottom right.
    let step = 14.0 * k;
    let (c0, c1) = (pane.left() + pane.top(), pane.right() + pane.bottom());
    let mut c = c0;
    while c < c1 {
        let (xa, xb) = ((c - pane.bottom()).max(pane.left()), (c - pane.top()).min(pane.right()));
        if xb > xa {
            let segs = (((xb - xa) / 18.0).ceil() as usize).max(1);
            for s in 0..segs {
                let (x0, x1) = (xa + (xb - xa) * s as f32 / segs as f32, xa + (xb - xa) * (s + 1) as f32 / segs as f32);
                let (m, my) = ((x0 + x1) / 2.0, c - (x0 + x1) / 2.0);
                let dy = cut(m);
                if my < pane.top() + dy || my > pane.bottom() - dy {
                    continue;
                }
                let (u, v) = ((m - pane.left()) / w, (my - pane.top()) / h);
                let a = (mask_h(u) * mask_d((u + v) / 2.0) * 0.55 * (0x66 as f32 / 255.0) * alpha).clamp(0.0, 1.0);
                if a > 0.004 {
                    p.line_segment([egui::pos2(x0, c - x0), egui::pos2(x1, c - x1)], Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0x8E, 0xA0, 0xB4, (a * 255.0).round() as u8)));
                }
            }
        }
        c += step;
    }
}

/// One Console card (100 px tall inside a 118 px row): icon with the pin, name and unlock date, state,
/// rarity line, and the tinted description pane. True when the pin was clicked.
pub(super) fn paint_console_row(ui: &mut egui::Ui, ctx: &egui::Context, rr: Rect, k: f32, i: usize, row: &OvRow, selected: bool, hovered: bool, pins_shown: Option<bool>) -> bool {
    // The pin sits on top of the card and takes the card's hover with it. Going by the pointer instead
    // keeps the pin there while the pointer is on it, so the click can land.
    let hovered = hovered || ui.rect_contains_pointer(rr);
    let p = ui.painter().clone();
    let alpha = 1.0_f32;
    p.rect_filled(rr, 18.0 * k, if selected || hovered { opal().selected } else { opal().item });
    if selected {
        p.rect_stroke(rr, 18.0 * k, Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0xD6, 0xD9, 0xDE, 0x73)), StrokeKind::Inside);
    }
    let (cx, cy) = (rr.left() + 15.0 * k, rr.top() + 13.0 * k);
    let cw = rr.width() - 30.0 * k;
    let rem = (cw - 84.0 * k - 1.0).max(10.0);
    let col1_x = cx + 84.0 * k;
    let col1_w = rem * 0.6;
    let div_x = col1_x + col1_w;
    let col3_x = div_x + 1.0;
    let col3_w = rem * 0.4;
    let pane = Rect::from_min_max(egui::pos2(col3_x, rr.top() + 1.0), egui::pos2(rr.right() - 1.0, rr.bottom() - 1.0));
    let shown_pct = if row.hidden { None } else { row.percent };
    paint_rarity_pane(&p, pane, 18.0 * k, k, shown_pct, alpha);

    // icon
    let icon_r = Rect::from_min_size(egui::pos2(cx, cy + 3.0 * k), vec2(64.0 * k, 64.0 * k));
    p.rect_filled(icon_r, 4.0, ovc(0x10, 0x12, 0x16));
    if row.hidden {
        paint_hidden_tile(&p, icon_r, 4.0);
    }
    if !row.hidden && !row.icon.is_empty() {
        let c = ctx.clone();
        let icon = achievements::icon_file(&row.icon, move || c.request_repaint());
        if let Some(path) = icon {
            egui::Image::new(format!("file://{}", path.display())).corner_radius(4.0).tint(Color32::WHITE.gamma_multiply(alpha)).paint_at(ui, icon_r);
        }
    }
    p.rect_stroke(icon_r, 4.0, Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0x8C, 0x96, 0x9F, (0x33 as f32 * alpha) as u8)), StrokeKind::Inside);

    // text block, centred as a whole (title row, state row, rarity row)
    let rarity = match (row.hidden, row.percent) {
        (false, Some(v)) => format!("{} | {}% of players earned", rarity_tier(v), fmt_pct(v)),
        _ => String::new(),
    };
    let block_h = (25.0 + 24.0 + if rarity.is_empty() { 0.0 } else { 23.0 }) * k;
    let by = cy + (70.0 * k - block_h) / 2.0;
    let tx = col1_x + 4.0 * k;
    let lay = |text: &str, size: f32, col: Color32, w: f32, rows: usize| {
        let mut job = egui::text::LayoutJob::simple(text.to_string(), FontId::proportional(size), col.gamma_multiply(alpha), w.max(10.0));
        job.wrap.max_rows = rows;
        p.layout_job(job)
    };
    // title and unlock date
    let date = match row.unlocked {
        Some(0) => "Unlocked".to_string(),
        Some(t) => achievements::local_datetime(t),
        None => String::new(),
    };
    let date_g = (!date.is_empty()).then(|| p.layout_no_wrap(date, FontId::proportional(13.0 * k), ovc(0xB4, 0xBA, 0xC0).gamma_multiply(alpha)));
    let date_w = date_g.as_ref().map_or(0.0, |g| g.size().x + 18.0 * k);
    let title_col = ovc(0xF4, 0xF5, 0xF6);
    let title_g = lay(row.shown_name(), 19.0 * k, title_col, col1_w - 4.0 * k - 26.0 * k - date_w, 1);
    let ty = by + 12.5 * k - title_g.size().y / 2.0;
    p.galley(egui::pos2(tx + 0.7, ty), title_g.clone(), title_col.gamma_multiply(alpha)); // second pass: bold
    p.galley(egui::pos2(tx, ty), title_g, title_col.gamma_multiply(alpha));
    if let Some(g) = date_g {
        let h = g.size().y;
        p.galley(egui::pos2(col1_x + col1_w - 26.0 * k - g.size().x, by + 12.5 * k - h / 2.0), g, ovc(0xB4, 0xBA, 0xC0).gamma_multiply(alpha));
    }
    // state
    let sy = by + 25.0 * k + 4.0 * k + 10.0 * k;
    let dot = if row.is_unlocked() { ovc(0xE0, 0xB4, 0x4F) } else { ovc(0x8F, 0x98, 0xA0) };
    p.circle_filled(egui::pos2(tx + 8.0 * k, sy), 2.6 * k, dot.gamma_multiply(alpha));
    let state_g = lay(if row.is_unlocked() { "Unlocked" } else { "Locked" }, 15.0 * k, ovc(0xCF, 0xD4, 0xD9), col1_w - 26.0 * k - 22.0 * k, 1);
    p.galley(egui::pos2(tx + 22.0 * k, sy - state_g.size().y / 2.0), state_g, ovc(0xCF, 0xD4, 0xD9).gamma_multiply(alpha));
    // rarity
    if !rarity.is_empty() {
        let ry = by + 49.0 * k + 3.0 * k + 10.0 * k;
        let (tri_x, tri_c) = (tx, rarity_color(row.percent).gamma_multiply(0.9 * alpha));
        let tri = vec![egui::pos2(tri_x + 7.0 * k, ry - 6.0 * k), egui::pos2(tri_x + 13.0 * k, ry + 6.0 * k), egui::pos2(tri_x + 1.0 * k, ry + 6.0 * k)];
        p.add(egui::Shape::convex_polygon(tri, tri_c, Stroke::NONE));
        let g = lay(&rarity, 15.0 * k, ovc(0xA9, 0xB0, 0xB7), col1_w - 26.0 * k - 22.0 * k, 1);
        p.galley(egui::pos2(tx + 22.0 * k, ry - g.size().y / 2.0), g, ovc(0xA9, 0xB0, 0xB7).gamma_multiply(alpha));
    }
    // divider and description
    p.rect_filled(Rect::from_center_size(egui::pos2(div_x + 0.5, cy + 35.0 * k), vec2(1.0, 84.0 * k)), 0.0, Color32::from_rgba_unmultiplied(0x3A, 0x41, 0x4A, (0x55 as f32 * alpha) as u8));
    let desc = row.shown_desc();
    if !desc.is_empty() {
        let g = lay(desc, 15.0 * k, ovc(0xDD, 0xE0, 0xE4), col3_w - 26.0 * k - 18.0 * k, 2);
        p.galley(egui::pos2(col3_x + 26.0 * k, by + 2.0 * k), g, ovc(0xDD, 0xE0, 0xE4).gamma_multiply(alpha));
    }
    // pin: locked achievements only, shown on the selected / hovered row and when pinned
    let mut clicked = false;
    // `None`: pins are switched off altogether. `Some(true)`: every locked card shows one.
    if let Some(every) = pins_shown.filter(|_| !row.is_unlocked())
        && (every || row.pinned || selected || hovered)
    {
        let pin_r = Rect::from_min_size(icon_r.min + vec2(5.0 * k, 5.0 * k), vec2(26.0 * k, 26.0 * k));
        let pr = ui.interact(pin_r, egui::Id::new(("ov_pin", i)), Sense::click());
        let col = if row.pinned { AC_GOLD } else if pr.hovered() || selected { ovc(0xD6, 0xD9, 0xDE) } else { opal().pin_idle };
        paint_pin(ui.painter(), pin_r.center(), row.pinned, col);
        clicked = pr.clicked();
        pr.on_hover_text(if row.pinned { "Unpin" } else { "Pin to the overlay" });
    }
    clicked
}

/// A little push-pin: filled when pinned, an outline otherwise.
pub(super) fn paint_pin(p: &egui::Painter, c: egui::Pos2, on: bool, col: Color32) {
    let head = c + vec2(2.0, -3.0);
    let tail = c + vec2(-5.0, 6.0);
    p.line_segment([head, tail], Stroke::new(1.6_f32, col));
    if on {
        p.circle_filled(head, 5.0, col);
    } else {
        p.circle_stroke(head, 4.6, Stroke::new(1.5_f32, col));
    }
}

/// The panel colour at `t` (0 = top left corner, 1 = bottom right): the Playnite overlay's default
/// preset fades from a light to an almost black grey (values sampled from its screenshot).
fn card_shade(t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let v = if t < 0.5 { 35.0 - 24.0 * t } else { 23.0 - 12.0 * (t - 0.5) };
    Color32::from_gray(v.round() as u8)
}

/// A rounded rectangle filled with the diagonal fade, with a soft one-pixel edge and no outline.
fn card_mesh(rect: Rect, radius: f32, px: f32, fade: impl Fn(f32) -> Color32) -> egui::Mesh {
    const ARC: usize = 8;
    const SIDE: usize = 16;
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let corners = [
        (egui::pos2(rect.right() - r, rect.top() + r), -90.0_f32),
        (egui::pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (egui::pos2(rect.left() + r, rect.bottom() - r), 90.0),
        (egui::pos2(rect.left() + r, rect.top() + r), 180.0),
    ];
    // The outline, clockwise: each point with its outward direction.
    let mut line = Vec::new();
    for (i, &(c, from)) in corners.iter().enumerate() {
        for s in 0..=ARC {
            let a = (from + 90.0 * s as f32 / ARC as f32).to_radians();
            let n = vec2(a.cos(), a.sin());
            line.push((c + n * r, n));
        }
        // Points along the straight side, so the middle colour lands where it should.
        let (next, next_from) = corners[(i + 1) % 4];
        let a = next_from.to_radians();
        let n = vec2(a.cos(), a.sin());
        let (start, end) = (c + n * r, next + n * r);
        for s in 1..SIDE {
            line.push((start + (end - start) * (s as f32 / SIDE as f32), n));
        }
    }
    let diag = rect.size();
    let shade = |q: egui::Pos2| fade((q - rect.min).dot(diag) / diag.length_sq().max(1.0));
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.center(), shade(rect.center()));
    for &(q, n) in &line {
        mesh.colored_vertex(q, shade(q));
        mesh.colored_vertex(q + n * px, Color32::TRANSPARENT);
    }
    let count = line.len() as u32;
    for i in 0..count {
        let (a, b) = (1 + 2 * i, 1 + 2 * ((i + 1) % count));
        mesh.add_triangle(0, a, b);
        mesh.add_triangle(a, a + 1, b + 1);
        mesh.add_triangle(a, b + 1, b);
    }
    mesh
}

/// One of the overlay's panels, rounded like the Playnite overlay's (10 at 1.2x).
pub(super) struct Card {
    margin: egui::Vec2,
    k: f32,
}

impl Card {
    pub(super) fn show<R>(self, ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
        // The fill is painted under the content, once the content has decided the size.
        let slot = ui.painter().add(egui::Shape::Noop);
        let resp = egui::Frame::NONE.inner_margin(self.margin).show(ui, add);
        let px = 1.0 / ui.ctx().pixels_per_point();
        ui.painter().set(slot, egui::Shape::mesh(card_mesh(resp.response.rect, 12.0 * self.k, px, card_shade)));
        resp
    }
}

fn card_frame_xy(px: f32, py: f32, k: f32) -> Card {
    Card { margin: vec2(px, py), k }
}

pub(super) fn card_frame(pad: f32, k: f32) -> Card {
    card_frame_xy(pad, pad, k)
}

/// How much of the icon font's em box each glyph's ink covers (width, height). Every glyph is centred
/// on its box, so drawing it centred puts the ink exactly at the point; the glyphs just differ a lot
/// in size (the gamepad is 0.88 wide and 0.59 tall, the pause bars 0.81 by 1.02, the cross 0.6 by 0.6).
/// Measured from assets/icofont.ttf (glyph bounds / units per em).
fn ico_ink(c: char) -> (f32, f32) {
    match c {
        super::ic::GAMEPAD => (0.876, 0.591),
        super::ic::PLAY => (0.768, 1.002),
        super::ic::PAUSE => (0.814, 1.016),
        super::ic::CLOSE => (0.600, 0.600),
        super::ic::VOL => (0.899, 0.781),
        super::ic::MUTE => (0.902, 1.006),
        super::ic::CLOCK => (0.878, 0.877),
        super::ic::STOPWATCH => (0.928, 1.000),
        _ => (1.0, 1.0),
    }
}

/// The icon font at the size that makes this glyph's ink `px` along its longer side, so icons
/// of different shapes look equally big.
fn ico_fit(c: char, px: f32) -> FontId {
    let (w, h) = ico_ink(c);
    super::ico_font(px / w.max(h))
}

/// How big a menu row's icon is (its longer side, at 1080p): about the reference's 28x24, 18 and 20 boxes at 1.2x,
/// with the pause / play a little bigger because their bars are thin.
fn menu_icon_px(c: char) -> f32 {
    match c {
        super::ic::GAMEPAD => 34.0,
        _ => 24.0,
    }
}

impl App {
    /// The in-game overlay. See the module docs.
    /// The frames right after a close: the overlay's window with nothing in it.
    fn blank_overlay(&mut self, ctx: &egui::Context) {
        let Some(until) = self.ov_blank_until else { return };
        if std::time::Instant::now() >= until {
            self.ov_blank_until = None;
            crate::advanced::overlay_log("overlay window removed");
            ctx.request_repaint();
            return;
        }
        let screen = ctx.input(|i| i.viewport().monitor_size).filter(|m| m.x > 100.0 && m.y > 100.0).unwrap_or(vec2(1920.0, 1080.0));
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("morpheus_overlay"), overlay_builder(screen, true), |_, _| {});
        ctx.request_repaint_after(std::time::Duration::from_millis(30));
    }

    fn open_outside(&mut self, what: &str) -> bool {
        let ok = std::process::Command::new("xdg-open").arg(what).spawn().is_ok();
        if !ok {
            self.say("xdg-open is not available");
        }
        ok
    }

    pub(super) fn overlay_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if self.overlay_open && crate::hotkey::guide_resumed_within(2000) {
            crate::advanced::overlay_log("guide: overlay blocked right after resuming a suspended game");
            self.overlay_open = false;
        }
        if !self.overlay_open {
            if self.ov_was_open {
                let pids = self.ov_pids.take().unwrap_or_default();
                let away = crate::windows::KEEP_FOCUS.load(std::sync::atomic::Ordering::Relaxed);
                crate::windows::end_overlay(&pids, self.ov_aside, self.settings.data.overlay.restore_game);
                if !away && self.settings.data.overlay.trainer_button {
                    if let Some((key, name, RunState::Running)) = self.running_game() {
                        crate::trainercheats::apply(&key, &name);
                    }
                }
                self.ov_trainer = None;
                if !away {
                    crate::cheattable::flush();
                }
                // The overlay's window is removed at the end of a frame: make sure a few more come.
                // Taking the window away can leave its last picture on screen (the compositor holds on to it
                // until something else happens). Paint it empty and click-through first, then drop it.
                self.ov_blank_until = Some(std::time::Instant::now() + std::time::Duration::from_millis(300));
                self.ov_close_frames = 20;
                ctx.request_repaint();
            }
            self.blank_overlay(ctx);
            self.ov_was_open = false;
            self.ov_aside = false;
            self.ov_backdrop = None;
            self.ov_ach = None;
            return;
        }
        let game = self.running_game();
        if game.is_none() {
            if self.ov_was_open {
                crate::windows::KEEP_FOCUS.store(true, std::sync::atomic::Ordering::Relaxed);
                crate::windows::end_overlay(&[], self.ov_aside, false);
            }
            self.overlay_open = false;
            self.ov_was_open = false;
            self.ov_aside = false;
            self.ov_backdrop = None;
            self.ov_ach = None;
            return;
        }
        self.ov_blank_until = None;
        if !self.ov_was_open {
            self.ov_was_open = true;
            self.ov_had_focus = false;
            self.ov_blur_at = None;
            self.ov_open_at = std::time::Instant::now();
            self.ov_focus = OvFocus::default();
            self.ov_lit = false;
            self.ov_fps_edit = None;
            self.ov_ach = None;
            self.ov_trainer = None;
            let (pids, trainer_pids) = game.as_ref().map(|g| procs::game_pids_split(&g.0)).unwrap_or_default();
            let os = self.settings.data.overlay;
            let game_key = game.as_ref().map(|g| g.0.clone()).unwrap_or_default();
            let aside = crate::ovfs::should_step_aside(&os, &pids, &game_key);
            let list = |v: &[u32]| if v.is_empty() { "none".to_string() } else { v.iter().map(u32::to_string).collect::<Vec<_>>().join(",") };
            crate::advanced::overlay_log(&format!(
                "---- overlay opens: game={game_key} session={} desktop={} step_aside_setting={:?} step_aside={aside}\n game processes={} trainer processes left out={}",
                std::env::var("XDG_SESSION_TYPE").unwrap_or_default(),
                std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
                os.step_aside,
                list(&pids),
                list(&trainer_pids)
            ));
            self.ov_aside = aside;
            self.ov_backdrop = None;
            if aside && os.game_backdrop {
                // The same art the library shows (Steam, local file, SteamGridDB): banner first, then the cover.
                let art = game.as_ref().and_then(|g| self.entries.iter().find(|e| e.key() == g.0)).and_then(|e| {
                    let (cover, hero) = self.art(e);
                    hero.or(cover)
                });
                self.ov_backdrop = art.and_then(|a| crate::ovfs::backdrop(&a, &os));
            }
            crate::windows::raise_overlay(&pids, aside);
            self.ov_pids = Some(pids);
        }
        let screen = ctx.input(|i| i.viewport().monitor_size).filter(|m| m.x > 100.0 && m.y > 100.0).unwrap_or(vec2(1920.0, 1080.0));
        let (fps_key, game_name, game_state) = game.clone().unwrap();
        let entry = self.entries.iter().find(|e| e.key() == fps_key).cloned();
        // The library's art (Steam, local file or SteamGridDB), not only the entry's own cover: that was why it was empty.
        let cover = entry.as_ref().and_then(|e| self.art(e).0);
        let banner = entry.as_ref().and_then(|e| self.art(e).1).or_else(|| cover.clone());
        let battery = overlay::battery().filter(|_| self.settings.data.overlay.battery);
        let fps_now = self.settings.toggles_for(&fps_key);
        let presets: Vec<f64> = self.settings.shown_presets();
        let total_text = crate::playtime::hours_text(crate::playtime::total(&fps_key));
        let session_text = crate::playtime::clock_text(crate::playtime::session(&fps_key).unwrap_or_default());
        let vol = self.settings.data.overlay.sound_panel.then(|| (overlay::game_volume(&fps_key).unwrap_or(1.0), overlay::game_muted(&fps_key)));

        // The achievement list is only worked out while it is needed (browser open, or something pinned).
        let pins = achievements::pins(&fps_key);
        let os = self.settings.data.overlay;
        let aside = self.ov_aside;
        let backdrop = self.ov_backdrop.clone();
        // Read the list the way the game's page does. The background watcher's count alone left a Heroic game
        // without its card: its list comes from the account, and the watcher may not have it yet.
        let view = entry.as_ref().and_then(|e| self.ach_view(ctx, e).0);
        let ach = view.as_ref().map(|v| (v.done(), v.defs.len())).filter(|a| a.1 > 0).or_else(|| achievements::summary(&fps_key).filter(|a| a.1 > 0));
        let all_rows: Vec<OvRow> = match &view {
            Some(v) if self.ov_ach.is_some() || !pins.is_empty() || os.achievement_card => build_rows(v, &pins),
            _ => Vec::new(),
        };
        let has_pinned = all_rows.iter().any(|r| r.pinned);
        let suspended_now = game_state == RunState::Suspended;
        let items: Vec<Item> = [(os.suspend_button || suspended_now).then_some(Item::Suspend), os.trainer_button.then_some(Item::Trainer), Some(Item::Exit)].into_iter().flatten().collect();
        let has_card = ach.is_some() && os.achievement_card;
        let menu_n = items.len() + usize::from(has_card);

        let mut new_fps: Option<Option<f64>> = None;
        let mut new_method: Option<FpsMethod> = None;
        let (mut close, mut exit_game, mut suspend) = (false, false, false);
        let mut short_click: Option<Short> = None;
        let mut open_trainer = false;
        let mut dev_click: Option<u32> = None;
        let mut trainer_click: Option<usize> = None;
        let mut new_vol: Option<f32> = None;
        let mut new_mute: Option<bool> = None;
        let mut pin_sel = false;
        let mut open_browser = false;

        // The buttons at the bottom left, in the order they are drawn.
        let friends_on = os.friends_button && crate::ovfs::steam_installed();
        let keys = |t: &str| crate::hotkey::shortcut_codes(t).is_some();
        let shorts: Vec<Short> = [
            os.stats_button.then_some(Short::Stats),
            friends_on.then_some(Short::Friends),
            os.discord_button.then_some(Short::Discord),
            os.browser_button.then_some(Short::Browser),
            os.screenshots_button.then_some(Short::Screenshots),
            keys(&self.settings.data.record_keys).then_some(Short::Record),
            keys(&self.settings.data.replay_keys).then_some(Short::Replay),
            keys(&self.settings.data.stream_keys).then_some(Short::Stream),
        ]
        .into_iter()
        .flatten()
        .collect();
        // a hidden FPS panel can't take the focus
        let fps_ok = os.fps_panel;

        let outputs = if vol.is_some() { crate::overlay::outputs() } else { Vec::new() };
        // ---- controller
        let step_fps = |cur: Option<f64>, forward: bool| -> Option<f64> {
            let n = presets.len() as i32;
            if n == 0 {
                return None;
            }
            let at = cur.and_then(|f| presets.iter().position(|p| (p - f).abs() < 1e-6));
            let to = match at {
                Some(i) => (i as i32 + if forward { 1 } else { -1 }).rem_euclid(n) as usize,
                None => if forward { 0 } else { n as usize - 1 },
            };
            Some(presets[to])
        };
        for ev in std::mem::take(&mut self.ov_events) {
            if self.ov_trainer.is_some() {
                self.ov_lit = true;
                close |= self.trainer_pad(ev, &fps_key, &game_name, actions);
                continue;
            }
            if let Some(b) = self.ov_ach.as_mut() {
                // The achievement browser has the controller (the Desktop preset's switches first).
                if self.ov_desk.as_mut().is_some_and(|w| w.bar_pad(ev, b.sel)) {
                    continue;
                }
                match ev {
                    PadEvent::Dir(Dir::Up) => {
                        b.sel = b.sel.saturating_sub(1);
                        b.scroll = true;
                    }
                    PadEvent::Dir(Dir::Down) => {
                        b.sel += 1; // clamped once the rows are known
                        b.scroll = true;
                    }
                    PadEvent::LB | PadEvent::RB => {
                        b.filter = step_tab(b.filter, ev == PadEvent::RB, has_pinned);
                        b.sel = 0;
                        b.scroll = true;
                    }
                    PadEvent::A | PadEvent::X => pin_sel = true,
                    PadEvent::B | PadEvent::Y => self.ov_ach = None,
                    PadEvent::Start => close = true,
                    _ => {}
                }
                continue;
            }
            // below the volume bar: up / down walk the output devices, A picks one
            if self.ov_focus.zone != OvZone::Volume {
                self.ov_dev = None;
            } else if self.ov_lit {
                match (ev, self.ov_dev) {
                    (PadEvent::Dir(Dir::Down), d) if !outputs.is_empty() => {
                        self.ov_dev = Some(d.map_or(0, |i| (i + 1).min(outputs.len() - 1)));
                        continue;
                    }
                    (PadEvent::Dir(Dir::Up), Some(i)) => {
                        self.ov_dev = i.checked_sub(1);
                        continue;
                    }
                    (PadEvent::A, Some(i)) => {
                        dev_click = outputs.get(i).map(|o| o.0);
                        continue;
                    }
                    _ => {}
                }
            }
            // Nothing is highlighted when the overlay opens. The first direction / A press only shows the
            // highlight, so A never triggers a button you can't see.
            let extension = os.extension_controls;
            let steps = extension && matches!(ev, PadEvent::LB | PadEvent::RB | PadEvent::LT | PadEvent::RT);
            if !self.ov_lit && (steps || matches!(ev, PadEvent::Dir(_) | PadEvent::A)) {
                self.ov_lit = true;
                continue;
            }
            match ev {
                PadEvent::LB | PadEvent::RB | PadEvent::LT | PadEvent::RT if extension => {
                    // step on until the focus is on something that is shown
                    for _ in 0..40 {
                        if matches!(ev, PadEvent::LB | PadEvent::RB) {
                            step_item(&mut self.ov_focus, ev == PadEvent::RB, menu_n, presets.len(), FpsMethod::PICKABLE.len(), vol.is_some(), shorts.len());
                        } else {
                            step_panel(&mut self.ov_focus, ev == PadEvent::RT, menu_n, has_card, vol.is_some(), shorts.len());
                        }
                        if fps_ok || self.ov_focus.zone != OvZone::Fps {
                            break;
                        }
                    }
                }
                PadEvent::Dir(d) => {
                    let mut f = self.ov_focus;
                    if let Some(dv) = nav(&mut f, d, menu_n, presets.len(), FpsMethod::PICKABLE.len(), vol.is_some(), shorts.len()) {
                        if let Some((v, _)) = vol {
                            new_vol = Some(((new_vol.unwrap_or(v) + dv) * 100.0).round().clamp(0.0, 100.0) / 100.0);
                        }
                    }
                    if !fps_ok && f.zone == OvZone::Fps {
                        if self.ov_focus.zone == OvZone::Menu && vol.is_some() {
                            f.zone = OvZone::Volume;
                        } else if self.ov_focus.zone == OvZone::Volume {
                            (f.zone, f.menu) = (OvZone::Menu, 0);
                        } else {
                            f = self.ov_focus;
                        }
                    }
                    self.ov_focus = f;
                }
                PadEvent::A => match self.ov_focus.zone {
                    OvZone::Menu => match items.get(self.ov_focus.menu) {
                        Some(Item::Suspend) => suspend = true,
                        Some(Item::Trainer) => open_trainer = true,
                        Some(Item::Exit) => exit_game = true,
                        None => open_browser = true,
                    },
                    OvZone::Fps => match self.ov_focus.row {
                        0 => new_fps = presets.get(self.ov_focus.col).map(|p| Some(*p)),
                        1 => new_fps = Some(None),
                        _ => new_method = FpsMethod::PICKABLE.get(self.ov_focus.col).map(|m| fps_now.fps_method.after_click(*m)),
                    },
                    OvZone::Volume => new_mute = vol.map(|(_, m)| !m),
                    OvZone::Shortcuts => short_click = shorts.get(self.ov_focus.col).copied(),
                },
                PadEvent::X => new_mute = vol.map(|(_, m)| !m),
                PadEvent::Y if ach.is_some() => open_browser = true,
                PadEvent::LB if fps_ok => new_fps = step_fps(new_fps.unwrap_or(fps_now.fps), false).map(Some),
                PadEvent::RB if fps_ok => new_fps = step_fps(new_fps.unwrap_or(fps_now.fps), true).map(Some),
                PadEvent::LT | PadEvent::RT => {
                    if let Some((v, _)) = vol {
                        let dv = if ev == PadEvent::LT { -0.05 } else { 0.05 };
                        new_vol = Some(((new_vol.unwrap_or(v) + dv) * 100.0).round().clamp(0.0, 100.0) / 100.0);
                    }
                }
                PadEvent::B | PadEvent::Start => close = true,
                _ => {}
            }
        }
        if open_browser && self.ov_ach.is_none() {
            self.ov_ach = Some(OvAch::opened());
        }

        // ---- browser rows (after the events, so the tab and the selection are final)
        let browser = self.ov_ach.clone();
        let mut rows: Vec<OvRow> = Vec::new();
        if let Some(b) = &browser {
            rows = browser_rows(filter_rows(&all_rows, b.filter), self.ov_desk.as_ref().filter(|_| self.settings.data.overlay.achievement_style == crate::ovfs::AchStyle::Desktop));
            let sel = b.sel.min(rows.len().saturating_sub(1));
            if let Some(m) = self.ov_ach.as_mut() {
                m.sel = sel;
            }
            if pin_sel {
                if let Some(r) = rows.get_mut(sel).filter(|r| !r.is_unlocked()) {
                    r.pinned = achievements::toggle_pin(&fps_key, &r.id);
                }
            }
        }
        let browser = self.ov_ach.clone();
        let focus = self.ov_focus;
        let dev_focus = self.ov_dev;
        let lit = self.ov_lit;
        let trainer = self.ov_trainer;
        let trainer_rows = trainer.map(|_| super::ovtrainer::rows(&fps_key, &game_name, !crate::launch::cheat_engine_exe(&self.settings.data.cheat_engine).is_empty()));
        let ov_has_browser = browser.is_some() || trainer.is_some();
        let (mut tab_click, mut row_click, mut pin_click, mut close_browser, mut scroll_done) = (None::<usize>, None::<usize>, None::<usize>, false, false);
        let sony_prompts = match os.prompt_style {
            crate::ovfs::PromptStyle::Auto => self.pad.sony(),
            crate::ovfs::PromptStyle::Xbox => false,
            crate::ovfs::PromptStyle::PlayStation => true,
        };
        let hint_names: [&str; 4] = if sony_prompts { ["\u{2715}", "\u{25CB}", "\u{25A1}", "\u{25B3}"] } else { ["A", "B", "X", "Y"] };
        let (lb_rb, lt_rt) = if sony_prompts { ("L1 R1", "L2 R2") } else { ("LB RB", "LT RT") };
        let (tab_l, tab_r) = if sony_prompts { ("L1", "R1") } else { ("LB", "RB") };
        // Button prompts (the hint bar, the LB / RB chips beside the achievement tabs) only make sense while a
        // gamepad is connected, and only when the user left them on.
        let show_prompts = os.pad_prompts && self.pad.connected() > 0;
        let toggles_fps = fps_now.fps;
        let mut fps_edit = self.ov_fps_edit.clone();
        let method_now = fps_now.fps_method;

        // `pad_active` is never set while the overlay is open (its presses skip `on_pad` and the main window
        // is unfocused), so the overlay keeps its own flag: set by a pad press, cleared by the mouse.
        let hide_cursor = self.ov_pad && self.settings.data.hide_cursor;
        let mut ov_mouse = false;
        let console = os.achievement_style == crate::ovfs::AchStyle::Console;
        let builder = overlay_builder(screen, false);
        let mut focused_now: Option<bool> = None;
        let mut why: &str = "";
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("morpheus_overlay"), builder, |ctx, _class| {
            focused_now = ctx.input(|i| i.viewport().focused);
            if ctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
                if fps_edit.is_some() {
                    fps_edit = None; // Esc only leaves the FPS box
                } else if ov_has_browser {
                    close_browser = true;
                } else {
                    close = true;
                    why = "Esc or the window manager asked";
                }
            }
            // The clock ticks once a second; anything else repaints on input.
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
            if ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_pressed()) {
                ov_mouse = true;
            }
            if hide_cursor && !ov_mouse {
                ctx.set_cursor_icon(egui::CursorIcon::None); // controller in use: no mouse pointer
            }
            let white = egui::Color32::WHITE;
            let dim = opal().dim;
            let r = ctx.content_rect();
            let k = (r.width() / 1920.0).min(r.height() / 1080.0).max(0.5); // everything scales from 1920x1080
            // Whole pixels for panel origins and sizes: an edge that lands between two pixels is drawn soft.
            let ppp = ctx.pixels_per_point();
            let snap = |v: f32| (v * ppp).round() / ppp;
            let at = |x: f32, y: f32| egui::pos2(snap(r.left() + x * k), snap(r.top() + y * k));

            let base = if aside { opal().aside_base } else { egui::Color32::from_black_alpha(os.dim_alpha()) };
            egui::CentralPanel::default().frame(egui::Frame::NONE.fill(base)).show(ctx, |ui| {
                if aside {
                    if let Some(bd) = &backdrop {
                        let full = ui.max_rect();
                        egui::Image::new(format!("file://{}", bd.blurred.display())).paint_at(ui, full);
                        if matches!(bd.layout, crate::ovfs::BackdropLayout::Banner | crate::ovfs::BackdropLayout::Fit) {
                            let f = os.backdrop_size.clamp(30, 100) as f32 / 100.0;
                            let (mut w, mut h) = if bd.layout == crate::ovfs::BackdropLayout::Banner {
                                (full.width() * f, full.width() * f / bd.aspect.max(0.1))
                            } else {
                                let s = (full.width() * f / bd.aspect.max(0.1)).min(full.height() * f);
                                (s * bd.aspect, s)
                            };
                            if h > full.height() {
                                w *= full.height() / h;
                                h = full.height();
                            }
                            let rect = Rect::from_center_size(full.center(), vec2(w, h));
                            egui::Image::new(format!("file://{}", bd.sharp.display())).paint_at(ui, rect);
                        }
                        ui.painter().rect_filled(full, 0.0, egui::Color32::from_black_alpha(os.dim_alpha().min(235)));
                    }
                }
                if ui.interact(ui.max_rect(), egui::Id::new("ov_backdrop"), Sense::click()).clicked() {
                    if ov_has_browser {
                        close_browser = true;
                    } else {
                        why = "mouse click outside the panels";
                        close = true; // a click outside the panels closes it
                    }
                }
            });

            // Title and clock.
            egui::Area::new(egui::Id::new("ov_title")).fixed_pos(at(46.0, 8.0)).order(egui::Order::Foreground).show(ctx, |ui| {
                ui.label(RichText::new(&game_name).font(super::seg(super::SEG_BOLD, 43.0 * k)).color(white));
            });
            egui::Area::new(egui::Id::new("ov_clock")).anchor(Align2::RIGHT_TOP, vec2(-44.0 * k, 10.0 * k)).order(egui::Order::Foreground).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some((pct, charging)) = battery {
                        ui.label(RichText::new(format!("{pct}%{}", if charging { " ⚡" } else { "" })).size(22.0 * k).color(egui::Color32::from_rgb(0x48, 0xAF, 0x30)));
                        ui.add_space(14.0 * k);
                    }
                    ui.label(RichText::new(overlay::clock()).font(super::seg(super::SEG_BOLD, 29.0 * k)).color(white));
                });
            });

            let menu_focus = |i: usize| lit && focus.zone == OvZone::Menu && focus.menu == i && !ov_has_browser;

            // ---- left column: Suspend / Exit Game, then the achievements card
            egui::Area::new(egui::Id::new("ov_menu")).fixed_pos(at(46.0, 144.0)).order(egui::Order::Foreground).show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = snap(20.0 * k);
                // 24 around, buttons 312 x 84 with 24 between: the reference's 20 / 260 x 70 / 20 at 1.2x
                if let (Some(p), Some((status, rows))) = (trainer, &trainer_rows) {
                    // the trainer takes the main buttons' place
                    trainer_click = super::ovtrainer::draw(ui, k, p, status, rows, lit, opal().menu_sel);
                } else {
                card_frame(snap(24.0 * k), k).show(ui, |ui| {
                    let (btn_w, btn_h) = (snap(312.0 * k), snap(84.0 * k));
                    ui.set_width(btn_w);
                    ui.spacing_mut().item_spacing.y = snap(24.0 * k);
                    let row = |ui: &mut egui::Ui, i: usize, icon: char, text: &str| -> bool {
                        let (rect, resp) = ui.allocate_exact_size(vec2(btn_w, btn_h), Sense::click());
                        let sel = menu_focus(i);
                        if sel {
                            ui.painter().rect_filled(rect, 10.0 * k, opal().menu_sel);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(rect, 10.0 * k, opal().selected);
                        }
                        // icons share one column and are sized by their ink, not by the font size
                        if icon == ' ' {
                            paint_bolt(ui.painter(), rect.left_center() + vec2(38.0 * k, 0.0), 26.0 * k);
                        } else {
                            ui.painter().text(rect.left_center() + vec2(38.0 * k, 0.0), Align2::CENTER_CENTER, icon.to_string(), ico_fit(icon, menu_icon_px(icon) * k), white);
                        }
                        ui.painter().text(rect.left_center() + vec2(67.0 * k, 0.0), Align2::LEFT_CENTER, text, super::seg(super::SEG_SEMI, 24.0 * k), white);
                        resp.clicked()
                    };
                    let suspended = game_state == RunState::Suspended;
                    for (i, item) in items.iter().enumerate() {
                        let (icon, text) = match item {
                            Item::Suspend if suspended => (super::ic::PLAY, "Resume"),
                            Item::Suspend => (super::ic::PAUSE, "Suspend"),
                            Item::Trainer => (' ', "Trainer"),
                            Item::Exit => (super::ic::CLOSE, "Exit Game"),
                        };
                        if row(ui, i, icon, text) {
                            match item {
                                Item::Suspend => suspend = true,
                                Item::Trainer => open_trainer = true,
                                Item::Exit => exit_game = true,
                            }
                        }
                    }
                });
                }

                // Achievements card laid out like the Playnite overlay's (everything there x 1.2): a small icon at
                // the left; beside it the header, the name, the description, the rarity, then the count and a slim bar.
                if let Some((got, total)) = ach.filter(|_| os.achievement_card) {
                    let on = menu_focus(items.len());
                    let recent = all_rows.iter().filter(|r| r.is_unlocked()).max_by_key(|r| r.unlocked.unwrap_or(0)).cloned();
                    let panel = recent.clone().or_else(|| all_rows.iter().find(|r| r.pinned).cloned());
                    // Nothing unlocked and nothing pinned: the Playnite overlay's empty card, a plain grey tile and two lines.
                    let empty = got == 0 && panel.is_none();
                    let tile = panel.is_some() || empty;
                    let head = match (&panel, &recent) {
                        (Some(p), Some(_)) => match p.unlocked {
                            Some(t) if t > 0 => format!("RECENT ACHIEVEMENT  •  {}", time_ago(t)),
                            _ => "RECENT ACHIEVEMENT".to_string(),
                        },
                        (Some(_), None) => "PINNED ACHIEVEMENT".to_string(),
                        _ if empty => "RECENT ACHIEVEMENT  •  recently".to_string(),
                        _ => "ACHIEVEMENTS".to_string(),
                    };
                    let resp = card_frame_xy(snap(24.0 * k), snap(19.0 * k), k)
                        .show(ui, |ui| {
                            let inner_w = snap(402.0 * k); // the card is 450 wide, 24 padding each side
                            let (icon_px, gap) = (snap(38.0 * k), snap(18.0 * k));
                            ui.set_width(inner_w);
                            ui.spacing_mut().item_spacing = vec2(gap, 0.0);
                            ui.horizontal_top(|ui| {
                                if empty {
                                    ui.vertical(|ui| {
                                        ui.add_space(snap(7.0 * k));
                                        let (icon_r, _) = ui.allocate_exact_size(vec2(icon_px, icon_px), Sense::hover());
                                        ui.painter().rect_filled(icon_r, 5.0 * k, Color32::from_gray(0x50));
                                    });
                                }
                                if let Some(p) = &panel {
                                    ui.vertical(|ui| {
                                        ui.add_space(snap(7.0 * k));
                                        let (icon_r, _) = ui.allocate_exact_size(vec2(icon_px, icon_px), Sense::hover());
                                        ui.painter().rect_filled(icon_r, 5.0 * k, opal().icon_bg);
                                        if p.hidden {
                                            paint_hidden_tile(ui.painter(), icon_r, 5.0 * k);
                                        }
                                        if !p.hidden && !p.icon.is_empty() {
                                            let c = ctx.clone();
                                            let f = if p.is_unlocked() { achievements::icon_file(&p.icon, move || c.request_repaint()) } else { achievements::icon_gray_file(&p.icon, move || c.request_repaint()) };
                                            if let Some(path) = f {
                                                egui::Image::new(format!("file://{}", path.display())).corner_radius(5.0 * k).paint_at(ui, icon_r);
                                            }
                                        }
                                    });
                                }
                                ui.vertical(|ui| {
                                    let tw = if tile { inner_w - icon_px - gap } else { inner_w };
                                    ui.set_width(tw);
                                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                                    ui.label(RichText::new(head).size(13.0 * k).color(dim));
                                    if let Some(p) = &panel {
                                        ui.add_space(4.0 * k);
                                        // cut with "…" after `rows` lines, so a long text can't stretch the card
                                        let line = |ui: &mut egui::Ui, text: String, font: FontId, col: Color32, rows: usize| {
                                            let mut job = egui::text::LayoutJob::simple(text, font, col, tw);
                                            job.wrap.max_rows = rows;
                                            ui.add(egui::Label::new(job));
                                        };
                                        line(ui, p.shown_name().to_string(), super::bold_font(19.0 * k), white, 1);
                                        if !p.shown_desc().is_empty() {
                                            line(ui, p.shown_desc().to_string(), FontId::proportional(14.5 * k), Color32::from_rgb(0xD0, 0xD0, 0xD0), 2);
                                        }
                                        if let (Some(pc), false) = (p.percent, p.hidden) {
                                            ui.add_space(5.0 * k);
                                            line(ui, format!("{} · {}%", rarity_tier(pc), fmt_pct(pc)), FontId::proportional(13.0 * k), AC_ACCENT, 1);
                                        }
                                    }
                                    if empty {
                                        ui.add_space(4.0 * k);
                                        ui.label(RichText::new("No Achievements Unlocked").font(super::bold_font(19.0 * k)).color(white));
                                        ui.label(RichText::new("Keep playing to unlock achievements").size(14.5 * k).color(Color32::from_rgb(0xD0, 0xD0, 0xD0)));
                                    }
                                    ui.add_space(14.0 * k);
                                    // the count, then a slim square bar
                                    let frac = (got as f32 / total as f32).clamp(0.0, 1.0);
                                    let (line_r, _) = ui.allocate_exact_size(vec2(tw, 18.0 * k), Sense::hover());
                                    let pp = ui.painter();
                                    pp.text(line_r.left_center(), Align2::LEFT_CENTER, format!("Unlocked {got}/{total} Achievements"), super::bold_font(14.5 * k), white);
                                    ui.add_space(7.0 * k);
                                    let (bar, _) = ui.allocate_exact_size(vec2(tw, snap(7.0 * k).max(4.0)), Sense::hover());
                                    let pp = ui.painter();
                                    pp.rect_filled(bar, 0.0, Color32::from_rgb(34, 34, 34));
                                    pp.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * frac, bar.height())), 0.0, AC_ACCENT);
                                });
                            });
                        })
                        .response;
                    let click = ui.interact(resp.rect, egui::Id::new("ov_ach_card"), Sense::click());
                    if on {
                        ui.painter().rect_filled(resp.rect, 12.0 * k, Color32::from_white_alpha(18));
                    } else if click.hovered() {
                        ui.painter().rect_filled(resp.rect, 12.0 * k, Color32::from_white_alpha(10));
                    }
                    if click.clicked() {
                        open_browser = true;
                    }
                }
            });

            // ---- middle: FPS limiter, then volume
            let in_fps = |row: usize, col: usize| lit && focus.zone == OvZone::Fps && focus.row == row && focus.col == col && !ov_has_browser;
            egui::Area::new(egui::Id::new("ov_mid")).fixed_pos(at(785.0, 77.0)).order(egui::Order::Foreground).show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 16.0 * k;
                if os.fps_panel {
                card_frame(snap(20.0 * k), k).show(ui, |ui| {
                    let w = snap(342.0 * k);
                    ui.set_width(w);
                    ui.spacing_mut().item_spacing = vec2(8.0 * k, 8.0 * k);
                    ov_heading(ui, "FPS LIMITER", k);
                    if let Some(text) = fps_edit.as_mut() {
                        let id = egui::Id::new("ov_fps_edit");
                        let edit = ui.add(egui::TextEdit::singleline(text).id(id).char_limit(8).desired_width(w).font(egui::FontId::proportional(26.0 * k)));
                        // Enter applies; clicking elsewhere cancels.
                        if edit.lost_focus() {
                            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                if let Some(v) = parse_fps(text) {
                                    new_fps = Some(v);
                                }
                            }
                            fps_edit = None;
                        } else if !edit.has_focus() {
                            edit.request_focus();
                        }
                    } else {
                        let shown = ui
                            .add(egui::Label::new(RichText::new(settings::fps_label(toggles_fps)).font(super::seg(super::SEG_BOLD, 22.0 * k)).color(white)).selectable(false).sense(Sense::click()))
                            .on_hover_text("Double-click to type a value");
                        if shown.double_clicked() {
                            fps_edit = Some(toggles_fps.map(settings::format_fps).unwrap_or_default());
                        }
                    }
                    ui.add_space(8.0 * k);
                    ov_heading(ui, "FPS PRESETS", k);
                    let per_row = 4usize;
                    let bw = snap(66.0 * k);
                    for (ri, chunk) in presets.chunks(per_row).enumerate() {
                        ui.horizontal(|ui| {
                            for (ci, &n) in chunk.iter().enumerate() {
                                let idx = ri * per_row + ci;
                                let on = toggles_fps.map(|v| (v - n).abs() < 1e-6).unwrap_or(false);
                                let label = if n == 0.0 { "Unlimited".to_string() } else { settings::format_fps(n) };
                                if ov_button(ui, vec2(bw, snap(35.0 * k)), &label, 14.5 * k, on, in_fps(0, idx)).clicked() {
                                    new_fps = Some(Some(n));
                                }
                            }
                        });
                    }
                    ui.add_space(8.0 * k);
                    if ov_button(ui, vec2(w, snap(37.0 * k)), "Disable FPS cap", 15.0 * k, false, in_fps(1, 0)).clicked() {
                        new_fps = Some(None);
                    }
                    ui.add_space(8.0 * k);
                    ov_heading(ui, "SYNC MODE", k);
                    for (ri, chunk) in FpsMethod::PICKABLE.chunks(3).enumerate() {
                        ui.horizontal(|ui| {
                            let bw = snap(105.0 * k);
                            for (ci, m) in chunk.iter().enumerate() {
                                if ov_button(ui, vec2(bw, snap(34.0 * k)), m.pick_label(), 15.0 * k, method_now == *m, in_fps(2, ri * 3 + ci)).clicked() {
                                    new_method = Some(method_now.after_click(*m));
                                }
                            }
                        });
                    }
                });
                }
                if os.fps_panel {
                    ui.add_space((57.0 - 16.0) * k);
                }
                if let Some((v, muted)) = vol {
                    let on = lit && focus.zone == OvZone::Volume && !ov_has_browser;
                    let resp = card_frame_xy(snap(26.0 * k), snap(18.0 * k), k)
                        .show(ui, |ui| {
                            ui.set_width(snap(330.0 * k));
                            ov_heading(ui, "VOLUME", k);
                            ui.add_space(6.0 * k);
                            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0 * k), Sense::hover());
                            let icon_r = Rect::from_min_size(rect.min, vec2(40.0 * k, rect.height()));
                            let icon = ui.interact(icon_r, egui::Id::new("ov_mute"), Sense::click());
                            let vol_icon = if muted { super::ic::MUTE } else { super::ic::VOL };
                            ui.painter().text(icon_r.center(), Align2::CENTER_CENTER, vol_icon.to_string(), ico_fit(vol_icon, 24.0 * k), if icon.hovered() { white } else { dim });
                            if icon.clicked() {
                                new_mute = Some(!muted);
                            }
                            let bar_r = Rect::from_min_max(egui::pos2(icon_r.right() + 85.0 * k, rect.top()), egui::pos2(rect.right() - 8.0 * k, rect.bottom()));
                            let drag = ui.interact(bar_r, egui::Id::new("ov_vol_bar"), Sense::click_and_drag());
                            let drag_id = egui::Id::new("ov_vol_drag_value");
                            if (drag.dragged() || drag.clicked()) && let Some(pos) = drag.interact_pointer_pos() {
                                let f = ((pos.x - bar_r.left()) / bar_r.width()).clamp(0.0, 1.0);
                                let q = (f * 100.0).round() / 100.0;
                                // The bar shows the pointer's value, not what the system reports back a moment later.
                                ui.data_mut(|d| d.insert_temp(drag_id, q));
                                if (q - v).abs() >= 0.01 {
                                    new_vol = Some(q);
                                }
                            } else if !drag.is_pointer_button_down_on() {
                                ui.data_mut(|d| d.remove_temp::<f32>(drag_id));
                            }
                            let shown = ui.data(|d| d.get_temp::<f32>(drag_id)).unwrap_or(v);
                            let track = Rect::from_center_size(bar_r.center(), vec2(bar_r.width(), 3.0 * k));
                            let frac = shown.clamp(0.0, 1.0);
                            let p = ui.painter();
                            p.rect_filled(track, 2.0, opal().track);
                            let fill = if muted { opal().muted_fill } else { white };
                            p.rect_filled(Rect::from_min_size(track.min, vec2(track.width() * frac, track.height())), 2.0, fill);
                            p.circle_filled(egui::pos2(track.left() + track.width() * frac, track.center().y), 8.0 * k, white);
                            p.text(egui::pos2(icon_r.right() + 3.0 * k, rect.center().y), Align2::LEFT_CENTER, format!("{:.0} %", frac * 100.0), super::seg(super::SEG_BOLD, 22.0 * k), white);
                            if !outputs.is_empty() {
                                ui.add_space(8.0 * k);
                                ov_heading(ui, "OUTPUT DEVICE", k);
                                ui.spacing_mut().item_spacing.y = 2.0 * k;
                                for (i, (id, name, def)) in outputs.iter().enumerate() {
                                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0 * k), Sense::click());
                                    if on && dev_focus == Some(i) {
                                        ui.painter().rect_filled(r, 4.0 * k, Color32::from_gray(98));
                                    } else if *def || resp.hovered() {
                                        ui.painter().rect_filled(r, 4.0 * k, opal().menu_sel);
                                    }
                                    let mut job = egui::text::LayoutJob::simple(name.clone(), FontId::proportional(17.0 * k), white, r.width() - 20.0 * k);
                                    job.wrap.max_rows = 1;
                                    let g = ui.painter().layout_job(job);
                                    ui.painter().galley(egui::pos2(r.left() + 10.0 * k, r.center().y - g.size().y / 2.0), g, white);
                                    if resp.clicked() {
                                        dev_click = Some(*id);
                                    }
                                }
                            }
                        })
                        .response;
                    if on {
                        ui.painter().rect_filled(resp.rect, 12.0 * k, Color32::from_white_alpha(18));
                    }
                }
            });

            // ---- right: cover and playtime
            if let Some(path) = &cover {
                egui::Area::new(egui::Id::new("ov_cover")).fixed_pos(at(1428.0, 144.0)).order(egui::Order::Foreground).show(ctx, |ui| {
                    // As in the Playnite overlay: the cover fills its frame (a little is trimmed off a taller one), so it
                    // is exactly as wide as the playtime bar under it.
                    let size = vec2(snap(448.0 * k), snap(628.0 * k));
                    let image = egui::Image::new(format!("file://{}", path.display())).maintain_aspect_ratio(false).fit_to_exact_size(size).corner_radius(10.0 * k);
                    let uv = image.load_for_size(ui.ctx(), size).ok().and_then(|t| t.size()).map_or(Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), |px| fill_uv(px, size));
                    let img = ui.add(image.uv(uv));
                    ui.painter().rect_stroke(img.rect, 10.0 * k, Stroke::new(1.0_f32, Color32::from_white_alpha(56)), egui::StrokeKind::Inside);
                });
            }
            egui::Area::new(egui::Id::new("ov_playtime")).fixed_pos(at(1428.0, 775.0)).order(egui::Order::Foreground).show(ctx, |ui| {
                card_frame(0.0, k).show(ui, |ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(snap(448.0 * k), snap(65.0 * k)), Sense::hover());
                    let p = ui.painter();
                    let pos = |x: f32, y: f32| rect.min + vec2(x, y) * k;
                    let grey = Color32::from_rgba_unmultiplied(128, 128, 128, 160);
                    for (icon_x, text_x, stopwatch, big, small) in [(30.0, 50.0, false, &total_text, "ALL TIME"), (261.0, 281.0, true, &session_text, "THIS SESSION")] {
                        paint_time_icon(p, pos(icon_x, 26.0), k, stopwatch);
                        p.text(pos(text_x, 26.0), Align2::LEFT_CENTER, big, super::seg(super::SEG_BOLD, 24.0 * k), white);
                        p.text(pos(text_x, 50.0), Align2::LEFT_CENTER, small, super::seg(super::SEG, 11.0 * k), grey);
                    }
                    p.line_segment([pos(222.0, 11.0), pos(222.0, 57.0)], Stroke::new(1.0_f32, grey));
                });
            });

            let mut dwin = (!console && browser.is_some()).then(|| {
                self.ov_desk.take().filter(|w| w.key == fps_key).unwrap_or_else(|| super::achwin::AchWin::new(fps_key.clone()))
            });
            let (global, pin_ui) = dwin.as_ref().map_or((true, true), |w| (w.global, w.pin_mode));

            // ---- the achievement browser (Console or Desktop preset)
            if let Some(b) = &browser {
                // The extension's sizes. Console is drawn 1.2x the rest of the overlay; Desktop is laid out in its
                // own 1238 x 898 units and its whole layer scaled, so the header and toolbar are the window's own.
                let fit = |w: f32, h: f32| ((r.width() - 40.0) / w).min((r.height() - 40.0) / h);
                let zoom = k.min(fit(1198.0, 860.0));
                let k = if console { (k * 1.2).min(fit(1280.0, 760.0)) } else { 1.0 };
                let (bw, bh) = if console { (1280.0 * k, 760.0 * k) } else { (1198.0, 860.0) };
                let (id, order, pos) = if console {
                    (egui::Id::new("ov_browser"), egui::Order::Tooltip, r.center() - vec2(bw, bh) / 2.0)
                } else {
                    // Foreground, not Tooltip: the toolbar's drop-downs have to open above it
                    let id = egui::Id::new("ov_browser_desk");
                    let at = r.center() - vec2(bw, bh) * zoom / 2.0;
                    ctx.set_transform_layer(egui::LayerId::new(egui::Order::Foreground, id), egui::emath::TSTransform::new(at.to_vec2(), zoom));
                    (id, egui::Order::Foreground, egui::Pos2::ZERO)
                };
                egui::Area::new(id).fixed_pos(pos).order(order).constrain(false).show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(bw, bh), Sense::click()); // swallows clicks on the panel
                    ui.set_clip_rect(rect.expand(30.0));
                    let p = ui.painter().clone();
                    p.rect_filled(rect.expand(1.0), 11.0, opal().divider);
                    p.rect_filled(rect, 10.0, opal().window);
                    if !console {
                        super::achdesk::backdrop(ui, rect, banner.as_deref());
                    }
                    let unlocked = all_rows.iter().filter(|r| r.is_unlocked()).count();
                    let mut list_top = rect.top();
                    let close_c = if console {
                        let head = Rect::from_min_size(rect.min, vec2(bw, 96.0 * k));
                        p.rect_filled(head, egui::CornerRadius { nw: 10, ne: 10, sw: 0, se: 0 }, opal().header);
                        p.line_segment([head.left_bottom(), head.right_bottom()], Stroke::new(1.0_f32, opal().divider));
                        list_top = head.bottom();
                        console_header(ui, &p, head, k, &game_name, cover.as_deref(), &all_rows)
                    } else {
                        if let Some(win) = dwin.as_mut() {
                            win.tab = b.filter;
                            let full = rect;
                            let playtime = super::achdesk::hours_text(crate::playtime::total(&fps_key) + crate::playtime::session(&fps_key).unwrap_or_default());
                            let head = super::achdesk::Head { name: &game_name, cover: cover.as_deref(), playtime, done: unlocked, total: all_rows.len() };
                            list_top = super::achdesk::top(ui, ctx, win, full, &head).top();
                            if win.tab != b.filter {
                                tab_click = Some(win.tab);
                            }
                        }
                        egui::pos2(rect.right() - 14.0, rect.top() + 14.0)
                    };
                    let close_r = Rect::from_center_size(close_c, vec2(36.0 * k, 36.0 * k));
                    let cr = ui.interact(close_r, egui::Id::new("ov_browser_close"), Sense::click());
                    p.circle_filled(close_r.center(), 18.0 * k, if cr.hovered() { opal().selected } else { opal().item });
                    let c = close_r.center();
                    let st = Stroke::new(1.8_f32, Color32::from_rgb(0xD6, 0xD9, 0xDE));
                    p.line_segment([c + vec2(-5.0, -5.0) * k, c + vec2(5.0, 5.0) * k], st);
                    p.line_segment([c + vec2(-5.0, 5.0) * k, c + vec2(5.0, -5.0) * k], st);
                    if cr.clicked() {
                        close_browser = true;
                    }
                    // tabs (Desktop filters with its drop-down)
                    if console {
                        let tabs_r = Rect::from_min_size(egui::pos2(rect.left(), list_top), vec2(bw, 50.0 * k));
                        p.rect_filled(tabs_r, 0.0, opal().header);
                        p.line_segment([tabs_r.left_bottom(), tabs_r.right_bottom()], Stroke::new(1.0_f32, opal().divider));
                        list_top = tabs_r.bottom();
                        let counts = [all_rows.len(), unlocked, all_rows.len() - unlocked, all_rows.iter().filter(|r| r.pinned).count()];
                        let pills: Vec<_> = (0..4)
                            .filter(|t| *t != 3 || has_pinned)
                            .map(|t| {
                                let col = if b.filter == t { Color32::WHITE } else { opal().sub };
                                let name = p.layout_no_wrap(TABS[t].to_uppercase(), bold_font(13.5 * k), col);
                                let n = p.layout_no_wrap(counts[t].to_string(), FontId::proportional(13.5 * k), col.gamma_multiply(0.7));
                                let w = name.size().x + n.size().x + 36.0 * k;
                                (t, name, n, w, col)
                            })
                            .collect();
                        let total_w: f32 = pills.iter().map(|x| x.3 + 8.0 * k).sum::<f32>() - 8.0 * k;
                        let mut x = tabs_r.center().x - total_w / 2.0;
                        if show_prompts {
                            for (cx, text) in [(x - 30.0 * k, tab_l), (x + total_w + 30.0 * k, tab_r)] {
                                let c = Rect::from_center_size(egui::pos2(cx, tabs_r.center().y), vec2(28.0 * k, 24.0 * k));
                                p.rect_filled(c, 5.0 * k, Color32::from_rgb(0xF1, 0xF2, 0xF4));
                                p.text(c.center(), Align2::CENTER_CENTER, text, bold_font(12.0 * k), Color32::from_rgb(0x1B, 0x1D, 0x22));
                            }
                        }
                        for (t, name, n, w, col) in pills {
                            let tr = Rect::from_min_size(egui::pos2(x, tabs_r.center().y - 16.0 * k), vec2(w, 32.0 * k));
                            let resp = ui.interact(tr, egui::Id::new(("ov_tab", t)), Sense::click());
                            if b.filter == t || resp.hovered() {
                                p.rect_filled(tr, tr.height() / 2.0, if b.filter == t { opal().chip_fill } else { opal().tab_off });
                            }
                            let nx = tr.left() + 14.0 * k;
                            let (ns, cs) = (name.size(), n.size());
                            p.galley(egui::pos2(nx, tr.center().y - ns.y / 2.0), name, col);
                            p.galley(egui::pos2(nx + ns.x + 8.0 * k, tr.center().y - cs.y / 2.0), n, col);
                            if resp.clicked() {
                                tab_click = Some(t);
                            }
                            x += w + 8.0 * k;
                        }
                    }
                    // list
                    let list_r = Rect::from_min_max(egui::pos2(rect.left() + 8.0 * k, list_top + 8.0 * k), egui::pos2(rect.right() - 8.0 * k, rect.bottom() - 10.0 * k));
                    let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(list_r).layout(Layout::top_down(Align::Min)));
                    lui.set_clip_rect(list_r.intersect(ui.clip_rect()));
                    if rows.is_empty() {
                        let msg = if all_rows.is_empty() { "No achievements found for this game yet." } else { "Nothing in this tab." };
                        lui.add_space(16.0 * k);
                        lui.horizontal(|ui| {
                            ui.add_space(12.0 * k);
                            ui.label(RichText::new(msg).size(15.0 * k).color(opal().sub));
                        });
                    }
                    let row_h = if console { 86.0 * k } else { (super::achdesk::ROW_H - 10.0) * k };
                    let scroll_to = b.scroll;
                    let mut area = egui::ScrollArea::vertical().id_salt("ov_ach_list").auto_shrink([false, false]);
                    if scroll_to && b.sel == 0 && !rows.is_empty() {
                        area = area.vertical_scroll_offset(0.0); // the very top, heading included
                        scroll_done = true;
                    }
                    area.show(&mut lui, |ui| {
                        ui.spacing_mut().item_spacing.y = if console { 12.0 * k } else { 0.0 };
                        let n_unl = rows.iter().filter(|r| r.is_unlocked()).count();
                        for (i, row) in rows.iter().enumerate() {
                            if !console && i == 0 {
                                super::achdesk::section(ui, &format!("UNLOCKED ACHIEVEMENTS ({n_unl})"), k);
                            }
                            if !console && i == n_unl && rows.len() > n_unl {
                                super::achdesk::section(ui, &format!("LOCKED ACHIEVEMENTS ({})", rows.len() - n_unl), k);
                            }
                            let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0 * k, row_h + 10.0 * k), Sense::click());
                            let selected = i == b.sel;
                            if selected && scroll_to && i > 0 {
                                ui.scroll_to_rect(rr, None);
                                scroll_done = true;
                            }
                            if !ui.is_rect_visible(rr) {
                                continue;
                            }
                            if console {
                                if paint_console_row(ui, ctx, rr, k, i, row, selected, resp.hovered(), Some(false)) {
                                    pin_click = Some(i);
                                }
                                if resp.clicked() && pin_click.is_none() {
                                    row_click = Some(i);
                                }
                                continue;
                            }
                            // Desktop preset: Steam's rows (see achdesk.rs)
                            if super::achdesk::paint_row(ui, ctx, rr, k, row, selected, resp.hovered(), global, pin_ui) {
                                pin_click = Some(i);
                            }
                            if resp.clicked() && pin_click.is_none() {
                                row_click = Some(i);
                            }
                        }
                    });
                });
            }

            if dwin.is_some() {
                sharpen_layer_text(ctx, egui::LayerId::new(egui::Order::Foreground, egui::Id::new("ov_browser_desk")));
                self.ov_desk = dwin;
            }

            // ---- bottom left: performance (MangoHud) and Steam Friends, like the Playnite shortcut buttons
            if !shorts.is_empty() && !(ov_has_browser && show_prompts) {
                egui::Area::new(egui::Id::new("ov_shortcuts")).anchor(Align2::LEFT_BOTTOM, vec2(48.0 * k, -25.0 * k)).order(egui::Order::Foreground).show(ctx, |ui| {
                    card_frame(snap(14.0 * k), k).show(ui, |ui| {
                        ui.set_max_width(snap(440.0 * k));
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(snap(16.0 * k), snap(8.0 * k));
                            let side = snap(64.0 * k);
                            for (i, short) in shorts.iter().enumerate() {
                                let (src, label, tip) = short.look();
                                let width = if src.is_some() { side } else { snap(100.0 * k) };
                                let (rect, resp) = ui.allocate_exact_size(vec2(width, side), Sense::click());
                                let on = lit && focus.zone == OvZone::Shortcuts && focus.col == i && !ov_has_browser;
                                if on {
                                    ui.painter().rect_filled(rect, 10.0 * k, opal().menu_sel);
                                } else if resp.hovered() {
                                    ui.painter().rect_filled(rect, 10.0 * k, opal().selected);
                                }
                                let white = Color32::from_white_alpha(if on || resp.hovered() { 255 } else { 200 });
                                match src {
                                    Some(src) => egui::Image::new(src).tint(white).paint_at(ui, Rect::from_center_size(rect.center(), vec2(32.0 * k, 32.0 * k))),
                                    None => {
                                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(18.0 * k), white);
                                    }
                                }
                                if resp.on_hover_text(tip).clicked() {
                                    short_click = Some(*short);
                                }
                            }
                        });
                    });
                });
            }

            // ---- button prompts, as in the extension: a bar at the bottom; the achievement browser instead has
            // PIN in the bottom left corner and BACK in the bottom right one
            if show_prompts && trainer.is_none() {
                let u = k * 1.2; // the extension's unit at this screen size
                let [a, b, x, y] = hint_names;
                if ov_has_browser {
                    for (id, align, off, key, what) in [("ov_hint_pin", Align2::LEFT_BOTTOM, vec2(48.0, -22.0), x, "PIN"), ("ov_hint_back", Align2::RIGHT_BOTTOM, vec2(-48.0, -22.0), b, "BACK")] {
                        egui::Area::new(egui::Id::new(id)).anchor(align, off * u).order(egui::Order::Tooltip).show(ctx, |ui| {
                            ui.horizontal(|ui| prompt_chips(ui, &[(key.to_string(), what)], u));
                        });
                    }
                } else {
                    let dpad = if sony_prompts { "\u{271A}" } else { "D-Pad" };
                    let mut items: Vec<(String, &str)> = if os.extension_controls {
                        vec![(dpad.into(), "MOVE"), (lb_rb.into(), "PREVIOUS / NEXT ITEM"), (lt_rt.into(), "PREVIOUS / NEXT PANEL"), (a.into(), "SELECT"), (b.into(), "BACK / CLOSE")]
                    } else {
                        vec![(dpad.into(), "MOVE"), (lb_rb.into(), "FPS"), (lt_rt.into(), "VOLUME"), (a.into(), "SELECT"), (b.into(), "BACK / CLOSE"), (x.into(), "MUTE")]
                    };
                    if ach.is_some() && !os.extension_controls {
                        items.push((y.into(), "ACHIEVEMENTS"));
                    }
                    egui::Area::new(egui::Id::new("ov_hint")).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -22.0 * u)).order(egui::Order::Foreground).show(ctx, |ui| {
                        card_frame_xy(16.0 * u, 8.0 * u, k).show(ui, |ui| {
                            ui.horizontal(|ui| prompt_chips(ui, &items, u));
                        });
                    });
                }
            }
        });

        if ov_mouse {
            self.ov_pad = false; // the mouse moved or clicked: it takes the pointer back
            if let Some(w) = self.ov_desk.as_mut() {
                w.bar = None;
            }
        }

        // ---- what the window asked for
        if scroll_done {
            if let Some(m) = self.ov_ach.as_mut() {
                m.scroll = false;
            }
        }
        if let Some(t) = tab_click {
            if let Some(m) = self.ov_ach.as_mut() {
                m.filter = t;
                m.sel = 0;
                m.scroll = true;
            }
        }
        if let Some(i) = row_click {
            if let Some(m) = self.ov_ach.as_mut() {
                m.sel = i;
            }
        }
        if let Some(i) = pin_click {
            if let Some(r) = rows.get(i) {
                achievements::toggle_pin(&fps_key, &r.id);
            }
            if let Some(m) = self.ov_ach.as_mut() {
                m.sel = i;
            }
        }
        if close_browser {
            self.ov_trainer = None;
            self.ov_ach = None;
        }
        if open_browser && self.ov_ach.is_none() {
            self.ov_ach = Some(OvAch::opened());
        }
        if let Some(id) = dev_click {
            crate::overlay::set_output(id);
        }
        if open_trainer {
            self.ov_trainer = Some(Default::default());
        }
        if let Some(p) = self.ov_trainer.as_mut() {
            p.scroll = false;
        }
        if let Some(i) = trainer_click {
            close |= self.trainer_row(i, &fps_key, &game_name, actions);
        }
        // whatever opens another window keeps the focus there
        let mut leave = false;
        match short_click {
            Some(Short::Stats) if game_state == RunState::Suspended => self.say("Resume the game first"),
            Some(Short::Stats) => {
                // the overlay closes so the game gets the key
                self.overlay_open = false;
                crate::ovfs::press_hud_key();
            }
            Some(Short::Friends) => {
                crate::ovfs::open_friends();
                leave = true;
            }
            Some(Short::Discord) => leave = self.open_outside("discord://"),
            Some(Short::Browser) => leave = self.open_outside("https://www.google.com"),
            Some(Short::Screenshots) => {
                let dir = dirs::picture_dir().unwrap_or_default().join("Screenshots");
                let _ = std::fs::create_dir_all(&dir);
                leave = self.open_outside(&dir.to_string_lossy());
            }
            Some(s @ (Short::Record | Short::Replay | Short::Stream)) => {
                let d = &self.settings.data;
                let text = match s {
                    Short::Record => &d.record_keys,
                    Short::Replay => &d.replay_keys,
                    _ => &d.stream_keys,
                };
                if let Some(codes) = crate::hotkey::shortcut_codes(text) {
                    self.overlay_open = false;
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(700));
                        if let Err(e) = crate::ovfs::uinput_press(&codes) {
                            crate::ui::note(format!("Couldn't press the shortcut: /dev/uinput: {e}"));
                        }
                    });
                }
            }
            None => {}
        }
        if leave {
            crate::windows::KEEP_FOCUS.store(true, std::sync::atomic::Ordering::Relaxed);
            self.overlay_open = false;
        }
        if suspend {
            actions.push(Action::Suspend(fps_key.clone(), game_name.clone(), game_state != RunState::Suspended));
        }
        self.ov_fps_edit = fps_edit;
        if new_fps.is_some() || new_method.is_some() {
            self.overlay_set_fps(&fps_key, &game_name, new_fps, new_method);
        }
        if let Some(v) = new_vol {
            overlay::set_game_volume(&fps_key, v);
        }
        if let Some(m) = new_mute {
            overlay::set_game_mute(&fps_key, m);
        }
        if exit_game {
            match procs::terminate(&fps_key) {
                Ok(_) => self.say(format!("{game_name}: asked to quit")),
                Err(e) => self.say(e),
            }
            close = true;
        }
        // Alt+Tab (or a click on another window) while the overlay is up: it closes and leaves the focus alone,
        // so you can switch away like with Steam's overlay. Not during the first seconds, while the window
        // manager is still placing and activating the overlay.
        match focused_now {
            Some(true) => {
                self.ov_had_focus = true;
                self.ov_blur_at = None;
            }
            Some(false) if self.ov_had_focus && self.ov_open_at.elapsed() > std::time::Duration::from_millis(2800) => {
                let since = *self.ov_blur_at.get_or_insert_with(std::time::Instant::now);
                if since.elapsed() > std::time::Duration::from_millis(400) && !close {
                    crate::windows::KEEP_FOCUS.store(true, std::sync::atomic::Ordering::Relaxed);
                    why = "lost focus";
                    close = true;
                }
            }
            _ => {}
        }
        if close {
            // Diagnostics: a pad close has no reason set by the window itself.
            crate::advanced::overlay_log(&format!("close reason: {} (window_focused={focused_now:?})", if why.is_empty() { "pad B / Start or a menu item" } else { why }));
            self.overlay_open = false;
            self.ov_ach = None;
        }
    }
}

/// A typed FPS cap: empty or "off" removes it, 0 = unlimited. `None` = not a usable number.
fn parse_fps(text: &str) -> Option<Option<f64>> {
    let t = text.trim().to_ascii_lowercase();
    if t.is_empty() || t == "off" {
        return Some(None);
    }
    t.replace(',', ".").parse::<f64>().ok().filter(|v| (0.0..=1000.0).contains(v)).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(f: &mut OvFocus, ds: &[Dir]) {
        for d in ds {
            nav(f, *d, 4, 4, 2, true, 0);
        }
    }

    #[test]
    fn extension_controls_step_items_and_panels() {
        let mut f = OvFocus::default();
        step_item(&mut f, false, 3, 2, 3, true, 0); // back from the first item wraps to the last
        assert!(f.zone == OvZone::Volume);
        step_item(&mut f, true, 3, 2, 3, true, 0);
        assert!(f.zone == OvZone::Menu && f.menu == 0);
        let mut seen = Vec::new();
        for _ in 0..4 {
            step_panel(&mut f, true, 3, true, true, 0);
            seen.push((f.zone == OvZone::Menu, f.zone == OvZone::Fps, f.menu));
        }
        assert_eq!(seen, [(true, false, 2), (false, true, 2), (false, false, 2), (true, false, 0)]);
    }

    #[test]
    fn menu_wraps_and_right_enters_the_fps_card() {
        let mut f = OvFocus::default();
        go(&mut f, &[Dir::Up]);
        assert_eq!(f.menu, 3);
        go(&mut f, &[Dir::Down]);
        assert_eq!(f.menu, 0);
        go(&mut f, &[Dir::Right]);
        assert_eq!((f.zone, f.row, f.col), (OvZone::Fps, 0, 0));
    }

    #[test]
    fn fps_card_rows_and_back_to_the_menu() {
        let mut f = OvFocus { zone: OvZone::Fps, ..Default::default() };
        go(&mut f, &[Dir::Right, Dir::Right, Dir::Right, Dir::Right]);
        assert_eq!(f.col, 3, "stops at the last preset");
        go(&mut f, &[Dir::Down]);
        assert_eq!((f.row, f.col), (1, 0), "Disable has one button");
        go(&mut f, &[Dir::Down, Dir::Right, Dir::Right]);
        assert_eq!((f.row, f.col), (2, 1));
        go(&mut f, &[Dir::Down]);
        assert_eq!(f.zone, OvZone::Volume);
        go(&mut f, &[Dir::Up, Dir::Up, Dir::Up]);
        assert_eq!((f.zone, f.row), (OvZone::Fps, 0));
        go(&mut f, &[Dir::Left]);
        assert_eq!(f.zone, OvZone::Menu);
    }

    #[test]
    fn console_rarity_text_follows_playnite() {
        assert_eq!(rarity_tier(4.9), "Extremely rare");
        assert_eq!(rarity_tier(9.6), "Ultra rare");
        assert_eq!(rarity_tier(19.9), "Very rare");
        assert_eq!(rarity_tier(49.0), "Rare");
        assert_eq!(rarity_tier(79.9), "Uncommon");
        assert_eq!(rarity_tier(80.0), "Common");
        assert_eq!(fmt_pct(9.6), "9.6");
        assert_eq!(fmt_pct(10.0), "10");
        assert_eq!(fmt_pct(0.5), "0.5");
        assert_eq!(rarity_color(Some(2.0)), ovc(0xE4, 0xAE, 0x39));
        assert_eq!(rarity_color(None), ovc(0x8F, 0x98, 0xA0));
        assert_eq!(rarity_tint(None).0, [0xC2, 0x60, 0x3F]);
    }

    #[test]
    fn console_cards_paint_without_panicking() {
        let ctx = egui::Context::default();
        super::install_fonts(&ctx); // the "?" of a hidden achievement uses the bold font
        let row = |unlocked: Option<u64>, percent: Option<f32>, hidden: bool, pinned: bool| OvRow {
            id: "A".into(),
            name: "A very long achievement name that has to be cut off somewhere".into(),
            desc: "A long description that wraps onto a second line and a third line and has to end with an ellipsis".into(),
            icon: String::new(),
            unlocked,
            percent,
            pinned,
            hidden,
            progress: None,
        };
        let rows = vec![row(Some(1_700_000_000), Some(2.5), false, false), row(Some(0), Some(30.0), false, false), row(None, Some(95.0), false, true), row(None, None, true, false)];
        let _ = ctx.run(egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1920.0, 1080.0))), ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let p = ui.painter().clone();
                let head = Rect::from_min_size(egui::pos2(100.0, 100.0), vec2(1280.0, 96.0));
                let close = console_header(ui, &p, head, 1.0, "Some Game", None, &rows);
                assert!(close.x < head.right() && close.y > head.top());
                console_header(ui, &p, head, 1.5, "Some Game", None, &[]);
                for (i, r) in rows.iter().enumerate() {
                    let rr = Rect::from_min_size(egui::pos2(100.0, 220.0 + 128.0 * i as f32), vec2(1260.0, 118.0));
                    paint_console_row(ui, ctx, rr, 1.0, i, r, i == 1, i == 2, Some(false));
                    paint_console_row(ui, ctx, rr, 0.6, i, r, false, false, Some(true));
                }
            });
        });
    }

    #[test]
    fn the_pin_on_a_console_card_can_be_clicked() {
        let ctx = egui::Context::default();
        let rows = [OvRow::from_def(&achievements::Def { id: "A".into(), name: "A".into(), ..Default::default() }, None, false, false)];
        let card = Rect::from_min_size(egui::pos2(10.0, 10.0), vec2(900.0, 96.0));
        let pin = egui::pos2(card.left() + 33.0, card.top() + 34.0);
        let button = |pressed| egui::Event::PointerButton { pos: pin, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let mut clicked = false;
        for events in [vec![], vec![egui::Event::PointerMoved(pin)], vec![], vec![button(true)], vec![button(false)], vec![]] {
            let input = egui::RawInput { events, screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 600.0))), ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let resp = ui.interact(card, egui::Id::new("card"), Sense::click());
                    clicked |= paint_console_row(ui, ctx, card, 1.0, 0, &rows[0], false, resp.hovered(), Some(false));
                });
            });
        }
        assert!(clicked);
    }

    #[test]
    fn volume_bar_turns_left_right_into_steps() {
        let mut f = OvFocus { zone: OvZone::Volume, ..Default::default() };
        assert_eq!(nav(&mut f, Dir::Left, 3, 4, 2, true, 0), Some(-0.05));
        assert_eq!(nav(&mut f, Dir::Right, 3, 4, 2, true, 0), Some(0.05));
        assert_eq!(f.zone, OvZone::Volume);
    }

    #[test]
    fn without_volume_the_fps_card_is_the_end() {
        let mut f = OvFocus { zone: OvZone::Fps, row: 2, ..Default::default() };
        nav(&mut f, Dir::Down, 3, 4, 2, false, 0);
        assert_eq!(f.zone, OvZone::Fps);
    }

    #[test]
    fn icons_come_out_the_same_size_whatever_the_glyph() {
        use crate::ui::ic;
        for c in [ic::GAMEPAD, ic::PAUSE, ic::CLOSE, ic::PLAY, ic::VOL, ic::MUTE, ic::CLOCK, ic::STOPWATCH] {
            let (w, h) = ico_ink(c);
            assert_ne!((w, h), (1.0, 1.0), "{c:?} has a measured size");
            // the longer side of the ink is what was asked for
            assert!((w.max(h) * ico_fit(c, 24.0).size - 24.0).abs() < 1e-3);
        }
        // the old look: the same font size made the pause bars 1.7x taller than the cross
        assert!(ico_ink(ic::PAUSE).1 / ico_ink(ic::CLOSE).1 > 1.6);
        assert!(menu_icon_px(ic::GAMEPAD) > menu_icon_px(ic::CLOSE));
    }

    #[test]
    fn tabs_skip_pinned_when_nothing_is_pinned() {
        assert_eq!(step_tab(2, true, false), 0);
        assert_eq!(step_tab(2, true, true), 3);
        assert_eq!(step_tab(0, false, false), 2);
    }

    fn row(id: &str, unlocked: Option<u64>, percent: Option<f32>, pinned: bool) -> OvRow {
        OvRow { id: id.into(), name: id.into(), desc: String::new(), icon: String::new(), unlocked, percent, pinned, hidden: false, progress: None }
    }

    #[test]
    fn rows_are_ordered_pinned_then_newest_then_common() {
        let view = achievements::View {
            appid: None,
            ra: None,
            files: Vec::new(),
            defs: vec![
                achievements::Def { id: "a".into(), percent: Some(5.0), ..Default::default() },
                achievements::Def { id: "b".into(), percent: Some(60.0), ..Default::default() },
                achievements::Def { id: "c".into(), ..Default::default() },
                achievements::Def { id: "d".into(), percent: Some(1.0), ..Default::default() },
            ],
            unlocked: [("C".to_string(), 100u64), ("D".to_string(), 200u64)].into_iter().collect(),
            progress: Default::default(),
            reloaded: std::time::Instant::now(),
        };
        let pins: std::collections::BTreeSet<String> = ["A".to_string()].into_iter().collect();
        let ids: Vec<String> = build_rows(&view, &pins).into_iter().map(|r| r.id).collect();
        assert_eq!(ids, ["d", "c", "b", "a"]);
        let r = vec![row("x", Some(1), None, false), row("y", None, None, true), row("z", None, None, false)];
        assert_eq!(filter_rows(&r, 1).len(), 1);
        assert_eq!(filter_rows(&r, 2).len(), 2);
        assert_eq!(filter_rows(&r, 3).len(), 1);
    }

    #[test]
    fn rarity_and_status_texts() {
        let mut r = row("x", None, Some(2.14), false);
        assert_eq!(r.rarity_text(), "2.1% of players have this achievement");
        assert_eq!(r.status_text(), "Locked");
        r.unlocked = Some(0);
        assert_eq!(r.status_text(), "Unlocked");
        r.hidden = true;
        assert_eq!(r.shown_name(), "Hidden achievement");
        assert!(r.rarity_text().is_empty());
    }

    #[test]
    fn typed_fps_values() {
        assert_eq!(parse_fps(" 72,5 "), Some(Some(72.5)));
        assert_eq!(parse_fps("off"), Some(None));
        assert_eq!(parse_fps("0"), Some(Some(0.0)));
        assert_eq!(parse_fps("-3"), None);
        assert_eq!(parse_fps("NaN"), None);
    }
}

/// Button prompts, ported from the Playnite Game Overlay extension (its PadChip, PadSonyIcon and PadHintLabel
/// styles): white keycaps with dark lettering, round face buttons, drawn PlayStation symbols. `k` = one of its units.
pub(super) fn prompt_chips(ui: &mut egui::Ui, items: &[(String, &str)], k: f32) {
    ui.spacing_mut().item_spacing = vec2(0.0, 6.0 * k);
    let ink = Color32::from_rgb(0x1B, 0x1D, 0x22);
    let label = Color32::from_rgb(0xD5, 0xD8, 0xDD);
    let last = items.len().saturating_sub(1);
    for (n, (keys, what)) in items.iter().enumerate() {
        for key in keys.split(' ') {
            let symbol = matches!(key, "\u{2715}" | "\u{25CB}" | "\u{25A1}" | "\u{25B3}" | "\u{271A}");
            if symbol {
                let (r, _) = ui.allocate_exact_size(vec2(22.0 * k, 24.0 * k), Sense::hover());
                let p = ui.painter();
                let o = egui::pos2(r.left(), r.center().y - 11.0 * k);
                let at = |x: f32, y: f32| o + vec2(x, y) * k;
                p.circle_filled(at(11.0, 11.0), 11.0 * k, Color32::from_rgb(0xE4, 0xE7, 0xF2));
                let st = Stroke::new(1.9 * k, ink);
                match key {
                    "\u{2715}" => {
                        p.line_segment([at(6.6, 6.6), at(15.4, 15.4)], st);
                        p.line_segment([at(15.4, 6.6), at(6.6, 15.4)], st);
                    }
                    "\u{25CB}" => {
                        p.circle_stroke(at(11.0, 11.0), 5.7 * k, st);
                    }
                    "\u{25A1}" => {
                        p.rect_stroke(Rect::from_min_max(at(5.6, 5.6), at(16.4, 16.4)), 0.0, st, StrokeKind::Middle);
                    }
                    "\u{25B3}" => {
                        p.add(egui::Shape::closed_line(vec![at(11.0, 4.8), at(17.0, 15.4), at(5.0, 15.4)], st));
                    }
                    _ => {
                        let cross = [(8.6, 4.6), (13.4, 4.6), (13.4, 8.6), (17.4, 8.6), (17.4, 13.4), (13.4, 13.4), (13.4, 17.4), (8.6, 17.4), (8.6, 13.4), (4.6, 13.4), (4.6, 8.6), (8.6, 8.6)];
                        p.add(egui::Shape::closed_line(cross.iter().map(|&(x, y)| at(x, y)).collect(), Stroke::new(1.4 * k, ink)));
                    }
                }
            } else {
                let round = matches!(key, "A" | "B" | "X" | "Y");
                let text = ui.painter().layout_no_wrap(key.to_string(), bold_font(12.0 * k), ink);
                let w = if round { 24.0 * k } else { (text.size().x + 14.0 * k).max(28.0 * k) };
                let (r, _) = ui.allocate_exact_size(vec2(w, 24.0 * k), Sense::hover());
                ui.painter().rect_filled(r, if round { 12.0 } else { 5.0 } * k, Color32::from_rgb(0xF1, 0xF2, 0xF4));
                ui.painter().galley(r.center() - text.size() / 2.0, text, ink);
            }
            ui.add_space(4.0 * k);
        }
        let text = ui.painter().layout_no_wrap((*what).to_string(), bold_font(12.0 * k), label);
        let (r, _) = ui.allocate_exact_size(vec2(text.size().x, 24.0 * k), Sense::hover());
        ui.painter().galley(egui::pos2(r.left(), r.center().y - text.size().y / 2.0), text, label);
        if n != last {
            ui.add_space(24.0 * k);
        }
    }

    #[test]
    fn the_controller_reaches_the_shortcut_buttons() {
        let mut f = OvFocus { menu: 2, ..Default::default() };
        nav(&mut f, Dir::Down, 3, 4, 2, true, 2);
        assert_eq!((f.zone, f.col), (OvZone::Shortcuts, 0));
        nav(&mut f, Dir::Right, 3, 4, 2, true, 2);
        assert_eq!((f.zone, f.col), (OvZone::Shortcuts, 1));
        nav(&mut f, Dir::Up, 3, 4, 2, true, 2);
        assert_eq!((f.zone, f.menu), (OvZone::Menu, 2));
    }
}

/// A layer transform scales glyphs that were already rasterized, which blurs all of its text. This lays every
/// text of the layer out again at its on-screen size and pre-shrinks it, so the transform brings it back to
/// one texel per pixel. Call it after the layer has been painted.
fn sharpen_layer_text(ctx: &egui::Context, layer: egui::LayerId) {
    use egui::epaint::{Shape, TextShape};
    use egui::layers::ShapeIdx;
    let Some(t) = ctx.layer_transform_to_global(layer) else { return };
    let zoom = t.scaling;
    if (zoom - 1.0).abs() < 0.001 {
        return;
    }
    let ppp = ctx.pixels_per_point();
    let texts: Vec<(usize, TextShape)> = ctx.graphics(|g| {
        let Some(list) = g.get(layer) else { return Vec::new() };
        list.all_entries()
            .enumerate()
            .filter_map(|(i, c)| match &c.shape {
                Shape::Text(s) => Some((i, s.clone())),
                _ => None,
            })
            .collect()
    });
    let sharp: Vec<(usize, TextShape)> = texts
        .into_iter()
        .map(|(i, mut s)| {
            let mut job = (*s.galley.job).clone();
            for sec in &mut job.sections {
                sec.leading_space *= zoom;
                sec.format.font_id.size *= zoom;
                sec.format.extra_letter_spacing *= zoom;
                sec.format.line_height = sec.format.line_height.map(|h| h * zoom);
            }
            // one point of slack: hinting must not wrap or cut a text that fitted before
            job.wrap.max_width = job.wrap.max_width * zoom + 1.0;
            job.first_row_min_height *= zoom;
            let global = t * s.pos;
            let snapped = egui::pos2((global.x * ppp).round() / ppp, (global.y * ppp).round() / ppp);
            s.galley = ctx.fonts_mut(|f| f.layout_job(job));
            s.pos = egui::Pos2::ZERO;
            s.underline.width *= zoom;
            s.transform(egui::emath::TSTransform::from_scaling(1.0 / zoom));
            s.pos = t.inverse() * snapped;
            (i, s)
        })
        .collect();
    ctx.graphics_mut(|g| {
        if let Some(list) = g.get_mut(layer) {
            for (i, s) in sharp {
                list.mutate_shape(ShapeIdx(i), |c| c.shape = Shape::Text(s));
            }
        }
    });
}

/// The overlay's window. `closing` lets clicks through it while it is on its way out.
fn overlay_builder(screen: egui::Vec2, closing: bool) -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title("Morpheus overlay")
        .with_app_id("morpheus-overlay")
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        // Truly fullscreen (set by the window manager, not just a screen-sized window): panels and the
        // taskbar are covered on every desktop, the same as Steam's overlay.
        .with_fullscreen(true)
        .with_active(false) // focus goes back to the game on close
        .with_mouse_passthrough(closing)
        .with_position(egui::pos2(0.0, 0.0))
        .with_inner_size(screen)
}
