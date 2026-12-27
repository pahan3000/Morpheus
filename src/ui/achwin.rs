//! The achievements window: Playnite's "<game> - Achievements" window, drawn in the overlay's Console
//! preset. The header and toolbar are the Desktop preset's (`achdesk::top`); the 100 px rarity-tinted cards
//! are the overlay's own (`ovwin::paint_console_row`).

use super::achdesk;
use super::ovwin::{build_rows, paint_console_row, OvRow};
use super::*;
use crate::toast::{self, Tier};
use egui::{Pos2, Shape};

const WIN_BG: Color32 = Color32::from_rgb(10, 10, 10);
const TXT: Color32 = Color32::from_rgb(232, 232, 232);
const TXT_SUB: Color32 = Color32::from_rgb(148, 148, 148);

pub(super) const TITLE_H: f32 = 40.0;
/// The Console card slot / gap.
const CARD_H: f32 = 96.0;
const CARD_GAP: f32 = 10.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Sort {
    /// Unlocked ones first, the newest unlock on top; then the locked ones from most common to rarest.
    Latest,
    Rarity,
    Unlocked,
    Name,
    Default,
}

impl Sort {
    pub(super) const ALL: [Sort; 5] = [Sort::Latest, Sort::Rarity, Sort::Unlocked, Sort::Name, Sort::Default];
    pub(super) fn label(self) -> &'static str {
        match self {
            Sort::Latest => "Latest unlocked, then rarity",
            Sort::Rarity => "Rarity",
            Sort::Unlocked => "Unlock time",
            Sort::Name => "Name",
            Sort::Default => "Default order",
        }
    }
}

/// The rarity names, in the order of `Tier` as the Filters menu lists them.
pub(super) const TIERS: [(Tier, &str); 4] = [(Tier::Common, "Common (over 50%)"), (Tier::Uncommon, "Uncommon (10% to 50%)"), (Tier::Rare, "Rare (5% to 10%)"), (Tier::UltraRare, "Ultra rare (5% or less)")];

fn tier_index(t: Tier) -> usize {
    TIERS.iter().position(|(x, _)| *x == t).unwrap_or(0)
}

/// State of the open window (one at a time).
#[derive(Clone)]
struct Draft {
    save: String,
    preserve: Option<bool>,
    on_close: Option<bool>,
    found: Vec<String>,
}

pub struct AchWin {
    /// Frames drawn since opening (counts to 4).
    frames: u8,
    pub key: String,
    /// Opened from Manage Achievements: only that dialog is shown, not the achievements list behind it.
    pub(super) edit_only: bool,
    pub(super) search: String,
    pub(super) show_unlocked: bool,
    pub(super) show_locked: bool,
    pub(super) show_hidden: bool,
    pub(super) sort: Sort,
    /// Arrow down: biggest first.
    pub(super) desc: bool,
    pub(super) tiers: [bool; 4],
    /// Manage Achievements (the Local Overrides page): 0 = closed, anything else = open.
    pub(super) edit: u8,
    draft: Option<Draft>,
    /// Controller: selected row, "scroll to it", and the tab (All / Unlocked / Locked / Pinned).
    pub(super) sel: usize,
    pub(super) scroll: bool,
    pub(super) tab: usize,
    /// The controller is steering the window: only then is the selected row highlighted.
    pub(super) pad: bool,
    /// An achievement clicked on the game page: the window scrolls to it and highlights it once.
    pub(super) focus: Option<String>,
    /// Desktop preset: "Show Global Stats" and "Pin Achievements".
    pub(super) global: bool,
    pub(super) pin_mode: bool,
    /// The switch the controller is on (0 = Global Stats, 1 = Pin Achievements); None while it is in the list.
    pub(super) bar: Option<u8>,
    /// Hidden achievements revealed with a double click (upper-case ids).
    pub(super) revealed: std::collections::BTreeSet<String>,
}

impl AchWin {
    /// Controller on the two switches: Left / Right from the list (or Up from its first row) goes to them,
    /// Left / Right picks one, A flips it, Down goes back. True when the press was used.
    pub(super) fn bar_pad(&mut self, ev: PadEvent, sel: usize) -> bool {
        match (self.bar, ev) {
            (None, PadEvent::Dir(Dir::Left | Dir::Right)) => self.bar = Some(0),
            (None, PadEvent::Dir(Dir::Up)) if sel == 0 => self.bar = Some(0),
            (None, _) => return false,
            (Some(_), PadEvent::Dir(Dir::Left)) => self.bar = Some(0),
            (Some(_), PadEvent::Dir(Dir::Right)) => self.bar = Some(1),
            (Some(_), PadEvent::Dir(Dir::Up) | PadEvent::X) => {}
            (Some(_), PadEvent::Dir(Dir::Down)) => self.bar = None,
            (Some(0), PadEvent::A) => self.global = !self.global,
            (Some(_), PadEvent::A) => self.pin_mode = !self.pin_mode,
            (Some(_), _) => return false,
        }
        true
    }

    pub fn new(key: String) -> Self {
        AchWin { frames: 0, key, edit_only: false, sel: 0, scroll: true, tab: 0, pad: false, draft: None, search: String::new(), show_unlocked: true, show_locked: true, show_hidden: true, sort: Sort::Latest, desc: true, tiers: [true; 4], edit: 0, focus: None, global: true, pin_mode: false, bar: None, revealed: Default::default() }
    }

    /// The window opened from the right-click menu of the game page's Achievements block, with an edit
    /// Manage Achievements window already open (0 = closed).
    pub fn editing(key: String, which: u8) -> Self {
        let mut w = AchWin::new(key);
        w.edit = which.min(1);
        w.edit_only = w.edit != 0;
        w
    }

    /// The window opened from a tile of the game page's Achievements block: it lands on that achievement.
    pub fn focused(key: String, id: String) -> Self {
        let mut w = AchWin::new(key);
        w.focus = Some(id);
        w
    }
}

/// Switch to a tab (0 All, 1 Unlocked, 2 Locked, 3 Pinned): what LB / RB and the Desktop filter do.
pub(super) fn apply_tab(win: &mut AchWin, tab: usize) {
    win.tab = tab % 4;
    win.show_unlocked = win.tab == 0 || win.tab == 1;
    win.show_locked = win.tab != 1;
    win.sel = 0;
    win.scroll = true;
}

// ---------------------------------------------------------------- little vector icons

fn arc(c: Pos2, r: f32, from: f32, to: f32, n: usize) -> Vec<Pos2> {
    (0..=n).map(|i| {
        let a = from + (to - from) * i as f32 / n as f32;
        c + vec2(a.cos(), a.sin()) * r
    }).collect()
}

pub(super) fn paint_arrow(p: &egui::Painter, c: Pos2, col: Color32, down: bool) {
    let s = if down { 1.0 } else { -1.0 };
    let st = Stroke::new(1.7_f32, col);
    p.line_segment([c + vec2(0.0, -6.5 * s), c + vec2(0.0, 6.5 * s)], st);
    p.add(Shape::line(vec![c + vec2(-4.2, 2.4 * s), c + vec2(0.0, 6.6 * s), c + vec2(4.2, 2.4 * s)], st));
}

pub(super) fn paint_caret(p: &egui::Painter, c: Pos2, col: Color32) {
    p.add(Shape::convex_polygon(vec![c + vec2(-4.0, -2.5), c + vec2(4.0, -2.5), c + vec2(0.0, 3.0)], col, Stroke::NONE));
}

fn paint_refresh(p: &egui::Painter, c: Pos2, col: Color32) {
    let st = Stroke::new(1.6_f32, col);
    p.add(Shape::line(arc(c, 6.3, -0.9, -0.9 + 5.2, 22), st));
    let tip = c + vec2((-0.9_f32).cos(), (-0.9_f32).sin()) * 6.3;
    p.add(Shape::convex_polygon(vec![tip + vec2(-1.0, -4.6), tip + vec2(4.6, 0.0), tip + vec2(-2.4, 2.2)], col, Stroke::NONE));
}

/// The medal in front of "ACHIEVEMENTS" on the game's action row.
pub(super) fn paint_medal(p: &egui::Painter, c: Pos2, col: Color32) {
    let k = 1.3;
    let at = |x: f32, y: f32| c + vec2(x, y) * k;
    let st = Stroke::new(2.2_f32, col);
    p.add(Shape::line(vec![at(-4.0, 4.5), at(-6.5, 12.0), at(-2.2, 10.0), at(0.0, 12.5)], st));
    p.add(Shape::line(vec![at(4.0, 4.5), at(6.5, 12.0), at(2.2, 10.0), at(0.0, 12.5)], st));
    p.circle_filled(at(0.0, -2.0), 8.6 * k, col);
    p.circle_filled(at(0.0, -2.0), 6.3 * k, Color32::from_rgb(20, 20, 20));
    p.circle_filled(at(0.0, -2.0), 3.6 * k, col);
}

// ---------------------------------------------------------------- the action row's "ACHIEVEMENTS" stat

/// Medal, title, "done/total" and a thin progress line; clicking opens the window.
pub(super) fn stat(ui: &mut egui::Ui, summary: Option<(usize, usize)>) -> egui::Response {
    let counted = summary.filter(|s| s.1 > 0);
    let value = match counted {
        Some((d, n)) => format!("{d}/{n}"),
        None => "Set up".to_string(),
    };
    header_stat(ui, StatIcon::Medal, "ACHIEVEMENTS", &value, counted, Sense::click()).on_hover_text("Open the achievements. Right-click for its settings")
}

// ---------------------------------------------------------------- the window

impl App {
    /// The path variables of the save folder override, filled in for `entry`.
    pub(super) fn ach_vars(&self, entry: &Entry, appid: Option<u32>) -> Vec<(&'static str, String)> {
        let text = |p: Option<std::path::PathBuf>| p.map(|p| p.display().to_string()).unwrap_or_default();
        let dir = self.ach_dir(entry);
        let (exe, rom, id) = match entry {
            Entry::Steam(g) => (self.settings.data.instant_exe.get(&entry.key()).map(|p| g.install_dir.join(library::expand_tilde(p))), None, g.appid.to_string()),
            Entry::Local(g) => (Some(library::expand_tilde(g.command.trim())).filter(|p| p.is_file()), super::ra_rom(entry), g.id.clone()),
        };
        let parent = |p: &std::path::PathBuf| p.parent().map(std::path::Path::to_path_buf);
        let emulator = exe.as_ref().filter(|_| rom.is_some()).and_then(parent);
        vec![
            ("{InstallDir}", text(dir.clone())),
            ("{GameDirName}", dir.as_ref().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            ("{MorpheusDir}", text(dirs::config_dir().map(|d| d.join("morpheus")))),
            ("{EmulatorDir}", text(emulator)),
            ("{SteamAppId}", appid.map(|a| a.to_string()).unwrap_or_default()),
            ("{GameName}", entry.name().to_string()),
            ("{ExecutableDir}", text(exe.as_ref().and_then(parent))),
            ("{RomDir}", text(rom.as_ref().and_then(parent))),
            ("{GameId}", id),
        ]
    }

    /// The folders an automatic search finds unlock data in.
    fn ach_found(&self, entry: &Entry, appid: Option<u32>) -> Vec<String> {
        let prefix = match entry {
            Entry::Steam(g) => achievements::steam_prefix(&g.install_dir, g.appid),
            Entry::Local(g) => runner::prefix_dir(&g.id),
        };
        let files = achievements::discover(&prefix, self.ach_dir(entry).as_deref(), &self.ach_store.over(&entry.key()).folder, appid);
        // An emulator's save (RUNE, CODEX, ...) is listed even before its first unlock; Steam's cached
        // schema is then only the list of names, not where the progress lives.
        let emu = files.iter().any(|f| achievements::is_emulator_save(f));
        let mut out: Vec<String> = files
            .iter()
            .filter(|f| achievements::is_emulator_save(f) || !achievements::read_files(std::slice::from_ref(f)).0.is_empty() || (!emu && achievements::is_steam_stats(f)))
            // Steam's stats folder holds every game's files: name the file there, the folder elsewhere
            .filter_map(|f| if achievements::is_steam_stats(f) { Some(f.display().to_string()) } else { f.parent().map(|p| p.display().to_string()) })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// The achievement list for `entry`, refreshed when it is older than three seconds (or a rescan
    /// was asked for), plus the Steam app id it is looked up under.
    pub(super) fn ach_view(&self, ctx: &egui::Context, entry: &Entry) -> (Option<achievements::View>, Option<u32>) {
        let key = entry.key();
        let over = self.ach_store.over(&key);
        let game_dir = self.ach_dir(entry);
        let auto_id = match entry {
            Entry::Steam(g) => Some(g.appid),
            Entry::Local(g) => achievements::local_appid(g, over.appid, game_dir.as_deref()),
        };
        let prefix = match entry {
            Entry::Steam(g) => achievements::steam_prefix(&g.install_dir, g.appid),
            Entry::Local(g) => runner::prefix_dir(&g.id),
        };
        let rescan = self.ach_rescan.replace(false);
        let rom = super::ra_rom(entry);
        let c0 = ctx.clone();
        let ra = if matches!(entry, Entry::Local(_)) { { let (platform, title) = super::ra_names(entry); crate::retroach::game_for(over.ra_game, &crate::retroach::Who { rom: rom.as_deref(), platform: &platform, title: &title }, move || c0.request_repaint()) } } else { None };
        let stale = self.ach_views.borrow().get(&key).is_none_or(|v| v.reloaded.elapsed().as_secs() >= 3 || v.appid != auto_id || v.ra != ra);
        if stale || rescan {
            let extra = super::emu_spec(entry, &over.save).unwrap_or_else(|| over.source(&self.ach_vars(entry, auto_id)));
            let w = achievements::Where { appid: auto_id, ra, prefix: &prefix, game_dir: game_dir.as_deref(), extra: &extra, api_key: &self.ach_store.steam_api_key };
            let c = ctx.clone();
            let prev = self.ach_views.borrow().get(&key).cloned();
            // a Heroic game's list comes from the account: ask now, and look for the files again every time
            let key_s = entry.key();
            let heroic = key_s.strip_prefix("local:").filter(|id| id.starts_with(crate::heroic::ID_PREFIX));
            if let Some(id) = heroic {
                crate::heroic::refresh_achievements(id, std::time::Duration::from_secs(if rescan { 0 } else { 60 }));
            }
            let mut v = achievements::load_view(prev.as_ref(), &w, rescan || heroic.is_some(), move || c.request_repaint());
        achievements::protect(&key, &mut v.unlocked, over.preserve.unwrap_or(!self.ach_store.no_preserve));
            self.ach_views.borrow_mut().insert(key.clone(), v);
        }
        (self.ach_views.borrow().get(&key).cloned(), auto_id)
    }

    /// Steam's way of showing the dialog: the game page behind it is softly blurred and darkened, the library list
    /// and the top bar stay as they are, and nothing behind reacts. The picture is the main window itself: a screenshot taken just before
    /// the veil appears (nothing is drawn until it has arrived), shrunk and blurred once.
    pub(super) fn achievements_veil(&mut self, ctx: &egui::Context) {
        if self.ach_win.is_none() {
            self.ach_veil_asked = false;
            self.ach_veil_tex = None;
            return;
        }
        if self.ach_veil_tex.is_none() {
            if !self.ach_veil_asked {
                self.ach_veil_asked = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            let shot = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot { viewport_id, image, .. } if *viewport_id == egui::ViewportId::ROOT => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(img) = shot {
                self.ach_veil_tex = blur_screenshot(ctx, &img, self.rect_details.get());
            }
            ctx.request_repaint();
        }
        let screen = ctx.content_rect();
        let tex = self.ach_veil_tex.clone();
        let page = self.rect_details.get().intersect(screen);
        let clicked = egui::Area::new(egui::Id::new("ach_veil"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .interactable(true)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                if let Some(t) = tex
                    && page.is_positive()
                {
                    ui.painter().image(t.id(), page, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                    ui.painter().rect_filled(page, 0.0, Color32::from_black_alpha(0x59));
                }
                resp.clicked()
            })
            .inner;
        // A click on the empty space around the dialog closes it, like in Steam.
        if clicked {
            self.ach_win = None;
        }
    }

    pub(super) fn achievements_window(&mut self, ctx: &egui::Context) {
        let Some(mut win) = self.ach_win.take() else { return };
        let Some(entry) = self.entries.iter().find(|e| e.key() == win.key).cloned() else { return };
        let (view, auto_id) = self.ach_view(ctx, &entry);
        // The list opens from what is already loaded; the disk is searched again once the window is on screen.
        if win.frames < 4 {
            win.frames += 1;
            if win.frames == 4 {
                self.ach_rescan.set(true);
            }
            ctx.request_repaint();
        }
        // The cover and banner the game page shows (picked art, SteamGridDB and Steam's cache), not just the
        // cover file of the entry: a local game gets its art from there.
        let (cover, hero) = self.art(&entry);
        let banner = hero.or_else(|| cover.clone());
        let name = entry.name().to_string();
        let is_local = matches!(entry, Entry::Local(_));
        let mut over = self.ach_store.over(&win.key);
        let vars = self.ach_vars(&entry, auto_id);
        let (mut no_preserve, mut close_global) = (self.ach_store.no_preserve, self.ach_store.refresh_on_close);
        if win.edit == 0 {
            win.draft = None;
        } else if win.draft.is_none() {
            win.draft = Some(Draft { save: over.save.clone(), preserve: over.preserve, on_close: over.on_close, found: self.ach_found(&entry, auto_id) });
        }
        let (mut store_changed, mut rescan, mut close) = (false, false, false);

        let events = std::mem::take(&mut self.ach_events);
        let mut pins = achievements::pins(&win.key);
        let mut focused = false;
        let desktop = self.settings.data.overlay.achievement_style == crate::ovfs::AchStyle::Desktop;
        let playtime = achdesk::hours_text(crate::playtime::total(&win.key) + crate::playtime::session(&win.key).unwrap_or_default());

        // Steam's place for it: centred over the game page, beside the library list.
        let dialog = {
            let screen = ctx.content_rect();
            let page = self.rect_details.get().intersect(screen);
            let page = if page.width() < 500.0 { screen } else { page };
            let size = vec2((page.width() - 48.0).min(1198.0), (page.height() - 40.0).min(860.0));
            Rect::from_center_size(page.center(), size)
        };
        let edit_only = win.edit_only;
        let mut frame = |ctx: &egui::Context| {
            // (Escape that closes an open drop-down leaves the dialog up.)
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !egui::Popup::is_any_open(ctx) {
                close = true;
            }
            focused = ctx.input(|i| i.viewport().focused).unwrap_or(false);
            // The selected row is a controller thing: show it only while the pad is used, not for the mouse.
            if !events.is_empty() {
                win.pad = true;
            } else if ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_click()) {
                win.pad = false;
                win.bar = None;
            }
            // A pins the selected row, unless the press was meant for the switches.
            let mut row_press = false;
            for ev in &events {
                // (the switches are on screen in both styles)
                if win.bar_pad(*ev, win.sel) {
                    continue;
                }
                row_press |= matches!(ev, PadEvent::A | PadEvent::X);
                match ev {
                    PadEvent::Dir(Dir::Up) => {
                        win.sel = win.sel.saturating_sub(1);
                        win.scroll = true;
                    }
                    PadEvent::Dir(Dir::Down) => {
                        win.sel += 1; // clamped once the rows are known
                        win.scroll = true;
                    }
                    PadEvent::LB | PadEvent::RB => {
                        let t = win.tab + if *ev == PadEvent::RB { 1 } else { 3 };
                        apply_tab(&mut win, t);
                    }
                    PadEvent::B | PadEvent::Y | PadEvent::Start => close = true,
                    _ => {}
                }
            }
            ctx.request_repaint_after(Duration::from_secs(3));
            let mut paint = |ui: &mut egui::Ui| {
                // Opened from Manage Achievements: only the dialog, nothing of the list behind it.
                if win.edit_only {
                    return;
                }
                // Behind the Manage Achievements dialog everything is dimmed.
                if win.edit != 0 {
                    ui.set_opacity(0.3);
                }
                let full = ui.max_rect();
                let w = full.width();
                let at = |x: f32, y: f32| full.min + vec2(x, y);
                let id = ui.id();
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                achdesk::backdrop(ui, full, banner.as_deref());

                // ---- corner buttons ----
                let c = at(w - 62.0, 22.0);
                let r = ui.interact(Rect::from_center_size(c, vec2(32.0, 30.0)), id.with("refresh"), Sense::click());
                if r.hovered() {
                    ui.painter().rect_filled(r.rect, 2.0, Color32::from_gray(34));
                }
                paint_refresh(ui.painter(), c, TXT);
                if r.clicked() {
                    rescan = true;
                }
                r.on_hover_text("Scan for achievements again");

                // ---- header and toolbar: the Desktop preset's, in both styles ----
                let all_rows: Vec<OvRow> = view.as_ref().map(|v| build_rows(v, &pins)).unwrap_or_default();
                let done = all_rows.iter().filter(|r| r.is_unlocked()).count();
                let head = achdesk::Head { name: &name, cover: cover.as_deref(), playtime: playtime.clone(), done, total: all_rows.len() };
                let list = achdesk::top(ui, ctx, &mut win, full, &head);
                if achdesk::close_circle(ui, full) {
                    close = true;
                }

                // ---- the list ----
                let mut rows: Vec<(&achievements::Def, Option<u64>)> = Vec::new();
                if let Some(v) = &view {
                    let q = win.search.trim().to_lowercase();
                    rows = v.defs.iter().map(|d| (d, v.unlocked.get(&d.id.to_ascii_uppercase()).copied())).collect();
                    rows.retain(|(d, t)| {
                        let hidden = d.hidden && t.is_none() && !win.revealed.contains(&d.id.to_ascii_uppercase());
                        let state_ok = if t.is_some() { win.show_unlocked } else { win.show_locked };
                        let tier_ok = d.percent.is_none_or(|p| win.tiers[tier_index(toast::tier(p))]);
                        let search_ok = q.is_empty() || (!hidden && (d.name.to_lowercase().contains(&q) || d.desc.to_lowercase().contains(&q)));
                        let pin_ok = win.tab != 3 || (t.is_none() && pins.contains(&d.id.to_ascii_uppercase()));
                        state_ok && pin_ok && (win.show_hidden || !hidden) && tier_ok && search_ok
                    });
                    rows.sort_by(|a, b| {
                        use std::cmp::Ordering;
                        let o = match win.sort {
                            Sort::Latest => {
                                // Unlocked first: newest unlock on top. Then the locked ones, most common first.
                                let o = match (a.1, b.1) {
                                    (Some(x), Some(y)) => x.cmp(&y),
                                    _ => a.0.percent.unwrap_or(-1.0).partial_cmp(&b.0.percent.unwrap_or(-1.0)).unwrap_or(Ordering::Equal),
                                };
                                let o = if win.desc { o.reverse() } else { o };
                                return a.1.is_none().cmp(&b.1.is_none()).then(o);
                            }
                            Sort::Rarity => a.0.percent.unwrap_or(-1.0).partial_cmp(&b.0.percent.unwrap_or(-1.0)).unwrap_or(Ordering::Equal),
                            Sort::Unlocked => a.1.unwrap_or(0).cmp(&b.1.unwrap_or(0)),
                            Sort::Name => a.0.name.to_lowercase().cmp(&b.0.name.to_lowercase()),
                            Sort::Default => Ordering::Equal,
                        };
                        let o = if win.desc { o.reverse() } else { o };
                        // Sorting by rarity keeps the unlocked ones on top, whichever way the arrow points.
                        if win.sort == Sort::Rarity { a.1.is_none().cmp(&b.1.is_none()).then(o) } else { o }
                    });
                    // "Default order" keeps the schema order; the arrow flips it.
                    if win.sort == Sort::Default && !win.desc {
                        rows.reverse();
                    }
                }
                // Desktop: the unlocked ones first, then the locked ones, then the hidden locked ones (sections).
                if desktop {
                    rows.sort_by_key(|(d, t)| (t.is_none(), d.hidden && t.is_none()));
                }
                let nothing = rows.is_empty();
                let mut ui_list = ui.new_child(egui::UiBuilder::new().max_rect(list).layout(Layout::top_down(Align::Min)));
                let ui = &mut ui_list;
                ui.set_clip_rect(list.intersect(ui.clip_rect()));
                let ra_match = {
                    let (platform, title) = super::ra_names(&entry);
                    let rom = super::ra_rom(&entry);
                    crate::retroach::match_state(over.ra_game, &crate::retroach::Who { rom: rom.as_deref(), platform: &platform, title: &title })
                };
                let note = match &view {
                    None => None,
                    Some(v) if v.ra.is_some() => {
                        let g = v.ra.unwrap_or(0);
                        let acc = crate::retroach::current_account();
                        if !acc.ready() {
                            Some("Add your RetroAchievements user name and Web API key in Settings > Achievements.".to_string())
                        } else if crate::retroach::fetching(g) && v.defs.is_empty() {
                            Some("Fetching the achievement list from RetroAchievements\u{2026}".to_string())
                        } else if v.defs.is_empty() {
                            Some(crate::retroach::fetch_error(g).unwrap_or_else(|| "RetroAchievements has no achievements for this game.".to_string()))
                        } else if nothing {
                            Some("Nothing matches the search and filters.".to_string())
                        } else {
                            None
                        }
                    }
                    Some(v) if v.appid.is_none() && ra_match != crate::retroach::Match::Nothing => Some(match ra_match {
                        crate::retroach::Match::NeedAccount => "Add your RetroAchievements user name and Web API key in Settings > Achievements: Morpheus finds the game on its own.".to_string(),
                        crate::retroach::Match::Looking => "Looking for this game on RetroAchievements\u{2026}".to_string(),
                        _ => format!("RetroAchievements doesn't have \"{name}\" under that name. Right-click the Achievements block on the game's page > Manage Achievements to type its RetroAchievements game id."),
                    }),
                    Some(v) if v.defs.is_empty() && entry.key().starts_with("local:heroic-") => Some(crate::heroic::achievement_note(&entry.key()["local:".len()..])),
                    Some(v) if entry.key().starts_with("local:heroic-") && v.appid.is_none() => nothing.then(|| "Nothing matches the search and filters.".to_string()),
                    Some(v) => match v.appid {
                        None => Some("No Steam app id. Right-click the Achievements block on the game's page > Manage Achievements to set one (or ship a steam_appid.txt in the game folder) so Morpheus knows where the save lives.".to_string()),
                        Some(id) if achievements::fetching(id) => Some("Fetching the achievement list\u{2026}".to_string()),
                        Some(id) if v.defs.is_empty() => Some(achievements::fetch_error(id).unwrap_or_else(|| "No achievements found for this game yet.".to_string())),
                        Some(_) if nothing => Some("Nothing matches the search and filters.".to_string()),
                        Some(_) => None,
                    },
                };
                if let Some(n) = note {
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.add(egui::Label::new(RichText::new(n).color(TXT_SUB)).wrap());
                    });
                    if view.as_ref().is_some_and(|v| v.files.is_empty() && v.defs.is_empty()) {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                        });
                    }
                }
                if let Some(f) = win.focus.take() {
                    if let Some(i) = rows.iter().position(|(d, _)| d.id.eq_ignore_ascii_case(&f)) {
                        win.sel = i;
                        win.scroll = true;
                        win.pad = true;
                    }
                }
                win.sel = win.sel.min(rows.len().saturating_sub(1));
                if win.pin_mode && row_press {
                    if let Some((d, None)) = rows.get(win.sel).copied() {
                        achievements::toggle_pin(&win.key, &d.id);
                        pins = achievements::pins(&win.key);
                        ctx.request_repaint();
                    }
                }
                if desktop {
                    if !nothing {
                        if let Some(i) = achdesk::list(ui, ctx, &mut win, &rows, &pins, view.as_ref().map(|v| &v.progress)) {
                            achievements::toggle_pin(&win.key, &rows[i].0.id);
                            pins = achievements::pins(&win.key);
                            ctx.request_repaint();
                        }
                    }
                } else if !rows.is_empty() {
                    // The overlay's Console cards: a 118 px slot with 10 px between them.
                    ui.spacing_mut().item_spacing.y = CARD_GAP;
                    let mut area = egui::ScrollArea::vertical().id_salt("ach_win_list").auto_shrink([false, false]);
                    if std::mem::take(&mut win.scroll) {
                        let middle = win.sel as f32 * (CARD_H + CARD_GAP) - (list.height() - CARD_H) / 2.0;
                        // (the first row is the very top: a new window does not keep the last one's place)
                        area = area.vertical_scroll_offset(middle.max(0.0));
                    }
                    let mut pin_click: Option<usize> = None;
                    let shown = area.show_rows(ui, CARD_H, rows.len(), |ui, range| {
                        ui.spacing_mut().item_spacing.y = CARD_GAP;
                        for i in range {
                            let (d, t) = rows[i];
                            let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, CARD_H), Sense::click());
                            if !ui.is_rect_visible(rr) {
                                continue;
                            }
                            let up = d.id.to_ascii_uppercase();
                            let mut row = OvRow::from_def(d, t, pins.contains(&up), win.revealed.contains(&up));
                            if !win.global {
                                row.percent = None;
                            }
                            if paint_console_row(ui, ctx, rr, 1.0, i, &row, win.pad && win.bar.is_none() && i == win.sel, resp.hovered(), win.pin_mode.then_some(true)) {
                                pin_click = Some(i);
                            }
                            if d.hidden && t.is_none() && resp.double_clicked() {
                                // reveal it, or put the question mark back
                                if !win.revealed.remove(&up) {
                                    win.revealed.insert(up);
                                }
                            } else if resp.clicked() && pin_click.is_none() {
                                if win.pin_mode && t.is_none() {
                                    pin_click = Some(i);
                                }
                                win.sel = i;
                                win.pad = false;
                            }
                        }
                    });
                    achdesk::top_fade(ui.painter(), shown.inner_rect, shown.state.offset.y);
                    if let Some(i) = pin_click {
                        achievements::toggle_pin(&win.key, &rows[i].0.id);
                        pins = achievements::pins(&win.key);
                        ctx.request_repaint();
                    }
                }
            };
            if !edit_only {
                egui::Area::new(egui::Id::new("ach_dialog")).order(egui::Order::Foreground).fixed_pos(dialog.min).constrain(false).show(ctx, |ui| {
                    ui.allocate_rect(dialog, Sense::click()); // swallows clicks, so the veil doesn't close it
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(dialog).layout(Layout::top_down(Align::Min)));
                    child.set_clip_rect(dialog.expand(30.0));
                    child.painter().rect_filled(dialog, 4.0, WIN_BG);
                    paint(&mut child);
                });
            }

            // ---- the two edit windows ----
            if win.edit != 0 {
                let mut open = true;
                let title = format!("Manage Achievements - {name}");
                egui::Window::new(title).id(egui::Id::new("ach_manage")).open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).order(egui::Order::Foreground).show(ctx, |ui| {
                    ui.set_width(580.0);
                    if let Some(d) = win.draft.as_mut() {
                        let tall = (ui.ctx().content_rect().height() - 120.0).max(240.0);
                        egui::ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).show(ui, |ui| {
                            if is_local {
                                ui.horizontal(|ui| {
                                    ui.label("Steam app id:");
                                    let mut txt = over.appid.map(|a| a.to_string()).unwrap_or_default();
                                    let hint = auto_id.map(|a| format!("auto: {a}")).unwrap_or_else(|| "needed".into());
                                    if ui.add(egui::TextEdit::singleline(&mut txt).hint_text(hint).desired_width(120.0)).changed() {
                                        over.appid = txt.trim().parse().ok();
                                        store_changed = true;
                                    }
                                });
                                ra_game_row(ui, &mut over, view.as_ref().and_then(|v| v.ra), &mut store_changed);
                            }
                            section(ui, "Cached unlock protection", |ui| {
                                tri_box(ui, &mut d.preserve, "Preserve cached unlocks on refresh");
                                ui.horizontal(|ui| {
                                    if ui.button("Apply").clicked() {
                                        over.preserve = d.preserve;
                                        store_changed = true;
                                        note("Cached unlock protection applied");
                                    }
                                    if ui.button("Use global setting").clicked() {
                                        d.preserve = None;
                                        over.preserve = None;
                                        note("Using the global setting");
                                        store_changed = true;
                                    }
                                });
                                let mut g = !no_preserve;
                                if ui.checkbox(&mut g, "Global setting: preserve cached unlocks").changed() {
                                    no_preserve = !g;
                                    store_changed = true;
                                }
                            });
                            section(ui, "Local save folder override", |ui| {
                                let status = if !over.save.is_empty() {
                                    format!("Using your choice: {}", achievements::expand_vars(&over.save, &vars))
                                } else {
                                    match d.found.len() {
                                        0 => "No save data found yet.".to_string(),
                                        1 => format!("Auto-detected folder: {}", d.found[0]),
                                        _ => format!("Multiple local folders found. Using all of: {}", d.found.join(" | ")),
                                    }
                                };
                                ui.add(egui::Label::new(RichText::new(status).small()).wrap());
                                if ui.button("Refresh").clicked() {
                                    d.found = self.ach_found(&entry, auto_id);
                                    rescan = true;
                                    note("Looked for save folders again");
                                }
                                if d.found.len() > 1 {
                                    ui.label(RichText::new("Select the correct folder or file:").small().weak());
                                    egui::ComboBox::from_id_salt("ach_found").width(540.0).truncate().selected_text(d.save.clone()).show_ui(ui, |ui| {
                                        for f in &d.found {
                                            ui.selectable_value(&mut d.save, f.clone(), f);
                                        }
                                    });
                                }
                                let edit_id = egui::Id::new("ach_save_path");
                                ui.horizontal(|ui| {
                                    ui.add(egui::TextEdit::singleline(&mut d.save).id(edit_id).desired_width(220.0));
                                    if ui.button("Browse").clicked() {
                                        if let Some(p) = pick_path(true, "Save folder") {
                                            d.save = p.trim().into();
                                        }
                                    }
                                    if ui.button("Browse File").clicked() {
                                        if let Some(p) = pick_path(false, "Save file") {
                                            d.save = p.trim().into();
                                        }
                                    }
                                    let apply = ui.button("Apply").clicked();
                                    let clear = ui.add_enabled(!over.save.is_empty(), egui::Button::new("Clear")).clicked();
                                    if clear {
                                        d.save.clear();
                                    }
                                    if apply || clear {
                                        note(if clear { "Save folder override cleared" } else { "Save folder override applied" });
                                        over.save = d.save.trim().into();
                                        achievements::forget_kept(&win.key);
                                        store_changed = true;
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    for (k, v) in &vars {
                                        if ui.button(*k).on_hover_text(if v.is_empty() { "(empty for this game)" } else { v.as_str() }).clicked() {
                                            let at = egui::TextEdit::load_state(ui.ctx(), edit_id).and_then(|s| s.cursor.char_range()).map_or(usize::MAX, |r| r.primary.index);
                                            let byte = d.save.char_indices().nth(at).map_or(d.save.len(), |(i, _)| i);
                                            d.save.insert_str(byte, k);
                                        }
                                    }
                                });
                                if !over.folder.is_empty() {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(format!("Extra folder also watched: {}", over.folder)).small().weak());
                                        if ui.small_button("Remove").clicked() {
                                            over.folder.clear();
                                            store_changed = true;
                                        }
                                    });
                                }
                            });
                            section(ui, "Refresh when game closes", |ui| {
                                ui.label(RichText::new(format!("Global setting: {}", if close_global { "True" } else { "False" })).small().weak());
                                tri_box(ui, &mut d.on_close, "Refresh this game when it closes");
                                ui.horizontal(|ui| {
                                    if ui.button("Apply").clicked() {
                                        over.on_close = d.on_close;
                                        store_changed = true;
                                        note("Refresh-on-close applied");
                                    }
                                    if ui.add_enabled(over.on_close.is_some(), egui::Button::new("Clear")).clicked() {
                                        d.on_close = None;
                                        over.on_close = None;
                                        store_changed = true;
                                    }
                                });
                                if ui.checkbox(&mut close_global, "Global setting: refresh when any game closes").changed() {
                                    store_changed = true;
                                }
                            });
                        });
                    }
                });
                if !open {
                    win.edit = 0;
                    if win.edit_only {
                        close = true;
                    }
                }
            }
        };
        frame(ctx);

        if store_changed || rescan {
            if store_changed {
                self.ach_store.no_preserve = no_preserve;
                self.ach_store.refresh_on_close = close_global;
                self.ach_store.games.insert(win.key.clone(), over);
                if let Err(e) = self.ach_store.save() {
                    self.say(format!("Could not save achievement settings: {e}"));
                }
                self.ach_sync();
            }
            self.ach_rescan.set(true);
            ctx.request_repaint();
        }
        if !close {
            self.ach_win = Some(win);
        }
    }
}

/// One boxed card of the Local Overrides page.
fn section(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).strong());
        add(ui);
    });
    ui.add_space(8.0);
}

/// Checked / unchecked / dash (= the global setting). A click goes dash -> checked -> unchecked.
fn tri_box(ui: &mut egui::Ui, v: &mut Option<bool>, label: &str) {
    let mut on = *v == Some(true);
    if ui.add(egui::Checkbox::new(&mut on, label).indeterminate(v.is_none())).clicked() {
        *v = match *v {
            None => Some(true),
            Some(true) => Some(false),
            Some(false) => None,
        };
    }
}

/// "RetroAchievements game id" in the edit windows of a local game. Empty = use the one found from the ROM.
fn ra_game_row(ui: &mut egui::Ui, over: &mut achievements::Overrides, detected: Option<u32>, changed: &mut bool) {
    ui.horizontal(|ui| {
        ui.label("RetroAchievements game id:");
        let mut txt = over.ra_game.map(|a| a.to_string()).unwrap_or_default();
        let hint = match (over.ra_game, detected) {
            (None, Some(id)) => format!("auto: {id}"),
            _ => "optional".to_string(),
        };
        if ui.add(egui::TextEdit::singleline(&mut txt).hint_text(hint).desired_width(120.0)).changed() {
            over.ra_game = txt.trim().parse().ok().filter(|id: &u32| *id > 0);
            *changed = true;
        }
        ui.hyperlink_to(RichText::new("find id").small(), "https://retroachievements.org/gameList.php");
    });
}

// ---------------------------------------------------------------- the game page block

/// One achievement's icon in a square: the picture (colour when unlocked, grey when locked), a "?" on a
/// plain tile while a locked one has no picture (hidden, or not downloaded yet), and the share of players
/// who have it on a black strip at the bottom left.
pub(super) fn ach_tile(ui: &mut egui::Ui, rect: Rect, r: &OvRow, strip: bool) {
    let unlocked = r.is_unlocked();
    ui.painter().rect_filled(rect, 2.0, Color32::from_rgb(16, 16, 16));
    let mut drawn = false;
    if !r.hidden && !r.icon.is_empty() {
        let c = ui.ctx().clone();
        let icon = if unlocked { achievements::icon_file(&r.icon, move || c.request_repaint()) } else { achievements::icon_gray_file(&r.icon, move || c.request_repaint()) };
        if let Some(path) = icon {
            egui::Image::new(format!("file://{}", path.display())).corner_radius(2.0).paint_at(ui, rect);
            drawn = true;
        }
    }
    if !drawn {
        ui.painter().rect_filled(rect, 2.0, Color32::from_rgb(43, 43, 43));
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, "?", bold_font(rect.height() * 0.55), Color32::from_rgb(138, 138, 138));
    }
    if let Some(v) = r.percent.filter(|_| strip) {
        let text = format!("{}%", trim_pct(v));
        let font = FontId::proportional(10.5);
        let w = (ui.painter().layout_no_wrap(text.clone(), font.clone(), Color32::WHITE).size().x + 6.0).min(rect.width());
        let strip = Rect::from_min_size(rect.left_bottom() - vec2(0.0, 13.0), vec2(w, 13.0));
        ui.painter().rect_filled(strip, 0.0, Color32::from_black_alpha(0xD0));
        ui.painter().text(strip.center(), Align2::CENTER_CENTER, text, font, Color32::WHITE);
    }
}

/// Name, description and rarity of an achievement, for hovering its tile.
fn ach_tip(ui: &mut egui::Ui, r: &OvRow) {
    ui.set_max_width(320.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let (ir, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
        ach_tile(ui, ir, r, true);
        ui.vertical(|ui| {
            let name = if r.hidden { "Hidden Achievement" } else { r.name.as_str() };
            ui.label(RichText::new(name).size(15.0).color(pal().text));
            let desc = if r.hidden { "Keep playing to reveal it." } else { r.desc.as_str() };
            if !desc.is_empty() {
                ui.add(egui::Label::new(RichText::new(desc).size(13.5).color(Color32::from_gray(200))).wrap());
            }
            if let Some(ts) = r.unlocked.filter(|t| *t > 0) {
                ui.label(RichText::new(format!("Unlocked {}", achievements::local_datetime(ts))).size(12.5).color(pal().text_dim));
            }
        });
    });
    if let Some(v) = r.percent {
        ui.add_space(6.0);
        ui.separator();
        ui.label(RichText::new(format!("{}% of players have this achievement", trim_pct(v))).size(13.0).color(pal().text_dim));
    }
}

/// A 1 px frame round a tile; it lightens under the pointer.
fn tile_frame(ui: &egui::Ui, rect: Rect, hot: bool) {
    let col = if hot { Color32::from_gray(0x9A) } else { Color32::from_gray(0x3C) };
    ui.painter().rect_stroke(rect, 2.0, Stroke::new(1.0_f32, col), StrokeKind::Inside);
}

/// A row of small clickable tiles; when they don't all fit the last one reads "+N" and opens the first
/// achievement that didn't fit. `open` gets the id of the one clicked.
fn tile_row(ui: &mut egui::Ui, list: &[&OvRow], open: &mut Option<String>) {
    if list.is_empty() {
        return;
    }
    let (tile, gap) = (46.0_f32, 4.0_f32);
    let fit = (((ui.available_width() + gap) / (tile + gap)).floor() as usize).max(2);
    let shown = if list.len() > fit { fit - 1 } else { list.len() };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for r in &list[..shown] {
            let (rect, resp) = ui.allocate_exact_size(vec2(tile, tile), Sense::click());
            ach_tile(ui, rect, r, false);
            tile_frame(ui, rect, resp.hovered());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_ui(|ui| ach_tip(ui, r));
            if resp.clicked() {
                *open = Some(r.id.clone());
            }
        }
        if shown < list.len() {
            let (rect, resp) = ui.allocate_exact_size(vec2(tile, tile), Sense::click());
            ui.painter().rect_filled(rect, 2.0, Color32::from_white_alpha(if resp.hovered() { 34 } else { 20 }));
            tile_frame(ui, rect, resp.hovered());
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, format!("+{}", list.len() - shown), bold_font(15.0), Color32::WHITE);
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Show in the achievements list");
            if resp.clicked() {
                *open = Some(list[shown].id.clone());
            }
        }
    });
}

/// The Achievements block of the game page, laid out like Steam's: "You've unlocked 31/66 (47%)" over a
/// progress bar, the newest unlocked achievement (icon, name, description), a row of the other unlocked
/// ones, "Locked Achievements" with a row of the locked ones, and "View My Achievements". Every icon and
/// row is clickable: it opens the full list on that achievement. Returns `Some(id)` for it (an empty id
/// when the list is opened without one).
pub(super) fn steam_panel(ui: &mut egui::Ui, rows: &[OvRow]) -> Option<String> {
    let total = rows.len();
    let done = rows.iter().filter(|r| r.is_unlocked()).count();
    let pct = if total == 0 { 0.0 } else { done as f32 * 100.0 / total as f32 };
    let mut open: Option<String> = None;

    // newest unlocked first; locked ones the most common first, the rarest last
    let mut unlocked: Vec<&OvRow> = rows.iter().filter(|r| r.is_unlocked()).collect();
    unlocked.sort_by_key(|r| std::cmp::Reverse(r.unlocked.unwrap_or(0)));
    let mut locked: Vec<&OvRow> = rows.iter().filter(|r| !r.is_unlocked()).collect();
    locked.sort_by(|a, b| b.percent.unwrap_or(-1.0).partial_cmp(&a.percent.unwrap_or(-1.0)).unwrap_or(std::cmp::Ordering::Equal));

    ui.label(RichText::new("ACHIEVEMENTS").size(12.5).color(pal().text_dim));
    ui.add_space(6.0);
    egui::Frame::NONE.fill(Color32::from_white_alpha(9)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        // ---- "You've unlocked 31/66 (47%)" and the bar ----
        egui::Frame::NONE.fill(Color32::from_black_alpha(0x33)).inner_margin(egui::Margin::symmetric(10, 9)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.label(RichText::new(format!("You've unlocked {done}/{total}")).size(14.0).color(pal().text));
                ui.label(RichText::new(format!("({}%)", pct.round() as u32)).size(13.0).color(pal().text_dim));
            });
            ui.add_space(6.0);
            // same look as the header's progress line: a dark track and a grey fill, no border
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
            ui.painter().rect_filled(bar, 2.0, Color32::from_gray(45));
            if done > 0 {
                let fill = Rect::from_min_size(bar.min, vec2((bar.width() * pct / 100.0).max(2.0), bar.height()));
                ui.painter().rect_filled(fill, 2.0, Color32::from_gray(150));
            }
        });
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;

            // ---- the newest unlocked one, in full ----
            if let Some(r) = unlocked.first() {
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(rect, 2.0, Color32::from_white_alpha(12));
                }
                let icon = Rect::from_min_size(rect.left_top() + vec2(0.0, 2.0), vec2(48.0, 48.0));
                ach_tile(ui, icon, r, false);
                tile_frame(ui, icon, resp.hovered());
                let x = icon.right() + 10.0;
                let clip = ui.painter().with_clip_rect(Rect::from_min_max(egui::pos2(x, rect.top()), rect.right_bottom()));
                clip.text(egui::pos2(x, rect.top() + 15.0), Align2::LEFT_CENTER, &r.name, bold_font(15.0), pal().text);
                clip.text(egui::pos2(x, rect.top() + 35.0), Align2::LEFT_CENTER, &r.desc, FontId::proportional(13.5), Color32::from_gray(200));
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_ui(|ui| ach_tip(ui, r));
                if resp.clicked() {
                    open = Some(r.id.clone());
                }
                // ---- the other unlocked ones ----
                if unlocked.len() > 1 {
                    ui.add_space(8.0);
                    tile_row(ui, &unlocked[1..], &mut open);
                }
            }

            // ---- the locked ones ----
            if !locked.is_empty() {
                if !unlocked.is_empty() {
                    ui.add_space(10.0);
                    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                    ui.painter().rect_filled(line, 0.0, Color32::from_white_alpha(28));
                    ui.add_space(8.0);
                }
                ui.label(RichText::new("Locked Achievements").size(13.5).color(pal().text_dim));
                ui.add_space(6.0);
                tile_row(ui, &locked, &mut open);
            }

            // ---- the full list ----
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let resp = ui.add(egui::Label::new(RichText::new("View My Achievements").size(13.5).color(pal().text_dim)).sense(Sense::click()));
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() {
                    ui.painter().line_segment([resp.rect.left_bottom(), resp.rect.right_bottom()], Stroke::new(1.0_f32, pal().text_dim));
                }
                if resp.clicked() {
                    open = Some(String::new());
                }
            });
        });
    });
    open
}

/// A percentage the way Steam writes it: one decimal, no trailing ".0".
pub(super) fn trim_pct(v: f32) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
}

/// The game page's part of the screenshot at a quarter of its size, lightly blurred: like Steam, shapes stay
/// recognisable. The small size also makes it quick.
fn blur_screenshot(ctx: &egui::Context, shot: &egui::ColorImage, page: Rect) -> Option<egui::TextureHandle> {
    if !page.is_positive() {
        return None;
    }
    let crop = shot.region(&page, Some(ctx.pixels_per_point()));
    let [w, h] = crop.size;
    if w == 0 || h == 0 {
        return None;
    }
    let full = image::RgbaImage::from_raw(w as u32, h as u32, crop.as_raw().to_vec())?;
    let (sw, sh) = ((w as u32 / 4).max(1), (h as u32 / 4).max(1));
    let small = image::imageops::thumbnail(&full, sw, sh);
    let soft = image::imageops::blur(&small, 2.0);
    let ci = egui::ColorImage::from_rgba_unmultiplied([sw as usize, sh as usize], soft.as_raw());
    Some(ctx.load_texture("achievements-veil", ci, egui::TextureOptions::LINEAR))
}

#[cfg(test)]
mod bar_tests {
    use super::*;

    #[test]
    fn the_controller_reaches_and_flips_both_switches() {
        let mut w = AchWin::new("k".into());
        assert!(!w.bar_pad(PadEvent::A, 0)); // in the list, A belongs to the row
        assert!(!w.bar_pad(PadEvent::Dir(Dir::Up), 3));
        assert!(w.bar_pad(PadEvent::Dir(Dir::Up), 0));
        assert!(w.bar_pad(PadEvent::A, 0));
        assert!(!w.global);
        assert!(w.bar_pad(PadEvent::Dir(Dir::Right), 0));
        assert!(w.bar_pad(PadEvent::A, 0));
        assert!(w.pin_mode);
        assert!(!w.bar_pad(PadEvent::B, 0)); // B still closes
        assert!(w.bar_pad(PadEvent::Dir(Dir::Down), 0));
        assert_eq!(w.bar, None);
    }
}
