//! Achievements overview page, laid out like the PlayniteAchievements overview.

use super::*;
use super::pages::Page;
use crate::toast::{tier, Tier};
use egui::{pos2, Align2, FontId, Stroke, UiBuilder};
use std::sync::{Arc, Mutex};

struct Game { key: String, name: String, source: &'static str, info: String, cover: Option<std::path::PathBuf>, icon: Option<std::path::PathBuf>, installed: bool, done: usize, total: usize, last: u64, tiers: [usize; 4] }

struct Ach { game: usize, name: String, desc: String, icon: String, percent: Option<f32>, hidden: bool, at: Option<u64>, order: usize }

#[derive(Default)]
struct Scan {
    next: usize,
    games: Vec<Game>,
    achs: Vec<Ach>,
    find_game: String,
    find: String,
    sort: usize,
    up: bool,
    asort: usize,
    aup: bool,
    all_games: bool,
    hide_unstarted: bool,
    hide_done: bool,
    all: bool,
    hide_tier: [bool; 4],
    selected: Option<usize>,
    range: usize,
    fold_games: bool,
    fold_achs: bool,
    /// Timeline grouping: automatic, daily, weekly, monthly.
    group: usize,
    /// Default sort: 0 = Default (newest unlock first), 1 = RetroAchievements (the game's own order), 2 = Custom (the sort controls).
    preset: usize,
    /// Timeline bars stacked by rarity.
    stack: bool,
    /// Custom range, in days back from today.
    from: u64,
    to: u64,
    /// Filtered and sorted achievement rows, rebuilt only when `shown_for` changes.
    shown: Vec<usize>,
    shown_for: String,
}

const NAMES: [&str; 4] = ["Common", "Uncommon", "Rare", "Ultra rare"];
const COLORS: [Color32; 4] = [Color32::from_rgb(184, 115, 72), Color32::from_rgb(160, 168, 180), Color32::from_rgb(201, 162, 39), Color32::from_rgb(98, 176, 255)];
const BG: Color32 = Color32::from_rgb(12, 12, 12);
const CARD: Color32 = Color32::from_rgb(24, 24, 24);
const LINE: Color32 = Color32::from_rgb(40, 40, 40);
const DIM: Color32 = Color32::from_rgb(150, 150, 150);
const DAY: u64 = 86_400;

fn index(t: Tier) -> usize {
    match t { Tier::Common => 0, Tier::Uncommon => 1, Tier::Rare => 2, Tier::UltraRare => 3 }
}

fn trophy(ui: &egui::Ui, c: egui::Pos2, col: Color32) {
    egui::Image::new(egui::include_image!("../assets/trophy.png")).tint(col).paint_at(ui, Rect::from_center_size(c, vec2(15.0, 15.0)));
}

fn text(ui: &egui::Ui, at: egui::Pos2, align: Align2, s: impl ToString, size: f32, col: Color32) {
    ui.painter().text(at, align, s, FontId::proportional(size), col);
}

/// Wrapped text clipped to `rows` lines; returns its height.
fn block(ui: &egui::Ui, at: egui::Pos2, width: f32, rows: usize, s: &str, size: f32, col: Color32) -> f32 {
    let mut job = egui::text::LayoutJob::simple(s.to_owned(), FontId::proportional(size), col, width.max(20.0));
    job.wrap.max_rows = rows;
    let g = ui.painter().layout_job(job);
    let h = g.size().y;
    ui.painter().galley(at, g, col);
    h
}

/// The small square icon Steam keeps next to a game's artwork, as the Playnite extension shows. `None` for
/// games without one (the cover is shown instead).
pub(super) fn game_icon(entry: &Entry, cover: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    let Entry::Steam(g) = entry else { return None };
    let cover = g.cover.as_deref().or(cover)?;
    let base = cover.ancestors().find(|a| a.file_name().is_some_and(|n| n == "librarycache"))?;
    let old = base.join(format!("{}_icon.jpg", g.appid));
    if old.is_file() {
        return Some(old);
    }
    let mut dirs = vec![base.join(g.appid.to_string())];
    while let Some(d) = dirs.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                dirs.push(p);
            } else if p.extension().is_some_and(|x| x == "jpg") {
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                if stem.len() == 40 && stem.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// "Jan 26" style label for a unix time (UTC), or "1 Jan" when the shown span is short.
fn month_label(t: u64, with_year: bool) -> String {
    let z = (t / DAY) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let name = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(month - 1) as usize];
    if with_year { format!("{name} {:02}", year.rem_euclid(100)) } else { format!("{day} {name}") }
}

pub(super) fn picture(ui: &egui::Ui, path: Option<&std::path::Path>, r: Rect) {
    match path {
        Some(p) => egui::Image::new(format!("file://{}", p.display())).paint_at(ui, r),
        None => {
            ui.painter().rect_filled(r, 2.0, Color32::from_gray(45));
        }
    }
}

/// A clipped child area, so a list can never draw over its neighbours.
fn area(ui: &mut egui::Ui, r: Rect, add: impl FnOnce(&mut egui::Ui)) {
    let mut child = ui.new_child(UiBuilder::new().max_rect(r));
    child.set_clip_rect(r.intersect(ui.clip_rect()));
    add(&mut child);
}

fn lock(ui: &egui::Ui, c: egui::Pos2, open: bool) {
    let p = ui.painter();
    p.rect_filled(Rect::from_center_size(c + vec2(0.0, 3.0), vec2(12.0, 9.0)), 2.0, DIM);
    let x = if open { 3.0 } else { 0.0 };
    let pts = [(-3.5, -1.0), (-3.5, -4.0), (-2.0, -6.0), (2.0, -6.0), (3.5, -4.0), (3.5, -1.0)];
    let n = if open { 5 } else { 6 };
    p.add(egui::Shape::line(pts[..n].iter().map(|&(a, b)| c + vec2(a + x, b)).collect(), Stroke::new(1.8, DIM)));
}

/// Card with a ring split into `parts` of `whole`; each part has a trophy (or dot) outside it.
fn donut(ui: &mut egui::Ui, r: Rect, parts: &[(usize, Color32, &str)], whole: usize, cups: bool) {
    ui.painter().rect_filled(r, 3.0, CARD);
    let c = r.center();
    let rad = (r.width().min(r.height()) * 0.32).max(20.0);
    let at_angle = |t: f32, d: f32| {
        let a = (t - 0.25) * std::f32::consts::TAU;
        c + vec2(a.cos(), a.sin()) * d
    };
    let arc = |from: f32, to: f32, col: Color32| {
        let n = ((to - from) * 90.0).ceil().max(1.0) as usize;
        let pts = (0..=n).map(|i| at_angle(from + (to - from) * i as f32 / n as f32, rad)).collect();
        ui.painter().add(egui::Shape::line(pts, Stroke::new(rad * 0.36, col)));
    };
    arc(0.0, 1.0, Color32::from_gray(36));
    let sum: usize = parts.iter().map(|p| p.0).sum();
    let share = sum as f32 / whole.max(1) as f32;
    // Filled arcs are centred on the right hand side, as in the extension.
    let mut at = 0.25 - share / 2.0;
    for (n, col, _) in parts.iter().filter(|p| p.0 > 0) {
        let to = at + *n as f32 / whole.max(1) as f32;
        arc(at, to, *col);
        let mark = at_angle((at + to) / 2.0, rad * 1.42);
        if cups {
            trophy(ui, mark, *col);
        } else {
            let icon = match parts.iter().find(|p| p.1 == *col).map_or("", |p| p.2) {
                "Steam" => Some(('\u{f1b6}', FontId::new(15.0, egui::FontFamily::Name("fa-brands".into())))),
                "Emulator" => Some((ic::GAMEPAD, ico_font(15.0))),
                "RecompLauncher" => Some((ic::WRENCH, ico_font(15.0))),
                "Local game" | "Epic" | "GOG" => Some((ic::MONITOR, ico_font(15.0))),
                _ => None,
            };
            if let Some((glyph, font)) = icon {
                ui.painter().text(mark, Align2::CENTER_CENTER, glyph, font, *col);
            }
        }
        at = to;
    }
    let label = if share > 0.0 && share < 0.1 { format!("{:.1}%", share * 100.0) } else { format!("{:.0}%", share * 100.0) };
    text(ui, c, Align2::CENTER_CENTER, label, 17.0, Color32::WHITE);
    lock(ui, at_angle(0.75, rad * 1.45), false);
    if !cups && parts.len() == 1 {
        lock(ui, at_angle(0.4, rad * 1.45), true);
    }
    let tip = parts.iter().map(|(n, _, name)| format!("{name}: {n}")).chain([format!("Total: {whole}")]).collect::<Vec<_>>().join("\n");
    ui.interact(r, ui.id().with((r.left() as i32, "donut")), Sense::hover()).on_hover_text(tip);
}

impl App {
    pub(super) fn achievements_page(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let id = egui::Id::new("ach_overview");
        let state: Arc<Mutex<Scan>> = ctx.data_mut(|d| d.get_temp_mut_or_insert_with(id, || Arc::new(Mutex::new(Scan { hide_unstarted: true, range: 4, from: 30, ..Default::default() }))).clone());
        let Ok(mut guard) = state.lock() else { return };
        let s = &mut *guard;
        // One game per frame, so the window stays responsive while the library is read.
        if let Some(entry) = self.entries.get(s.next) {
            s.next += 1;
            if let (Some(v), _) = self.ach_view(ctx, entry) {
                if !v.defs.is_empty() {
                    let key = entry.key();
                    let played = crate::playtime::total(&key);
                    let mut info = entry.platform().to_string();
                    if !played.is_zero() {
                        info = format!("{info} • {}", crate::playtime::hours_text(played));
                    }
                    let mut g = Game { name: entry.name().to_string(), source: entry.source_label(), info, cover: self.art(entry).0.clone(), icon: None, installed: entry.is_installed(), done: 0, total: v.defs.len(), last: 0, tiers: [0; 4], key };
                    g.icon = game_icon(entry, g.cover.as_deref());
                    let n = s.games.len();
                    for (order, def) in v.defs.iter().enumerate() {
                        let at = v.unlocked.get(&def.id.to_ascii_uppercase()).copied();
                        if let Some(at) = at {
                            g.done += 1;
                            g.last = g.last.max(at);
                            if let Some(p) = def.percent {
                                g.tiers[index(tier(p))] += 1;
                            }
                        }
                        s.achs.push(Ach { game: n, name: def.name.clone(), desc: def.desc.clone(), icon: def.icon.clone(), percent: def.percent, hidden: def.hidden, at, order });
                    }
                    s.games.push(g);
                }
            }
            ctx.request_repaint();
        }
        let mut again = false;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(12.0)).show(ctx, |ui| {
            let full = ui.max_rect();
            let head = Rect::from_min_size(full.min, vec2(full.width(), 44.0));
            area(ui, head, |ui| {
                ui.horizontal_centered(|ui| {
                    if ui.button("←").on_hover_text("Back to library").clicked() {
                        self.page = Page::Library;
                    }
                    ui.add(egui::Image::new(egui::include_image!("../assets/rail-trophy.png")).tint(COLORS[2]).fit_to_exact_size(vec2(36.0, 36.0)));
                    ui.label(egui::RichText::new("Achievements").size(22.0).strong().color(Color32::WHITE));
                    ui.add_space(14.0);
                    let _ = ui.selectable_label(true, "Overview");
                    ui.add_space(14.0);
                    egui::ComboBox::from_id_salt("ach_scope").selected_text(if s.all_games { "All games" } else { "Installed" }).show_ui(ui, |ui| {
                        ui.selectable_value(&mut s.all_games, false, "Installed");
                        ui.selectable_value(&mut s.all_games, true, "All games");
                    });
                    again = ui.button("⟳").on_hover_text("Refresh").clicked();
                    if s.next < self.entries.len() {
                        ui.weak(format!("Reading {} of {}…", s.next, self.entries.len()));
                    }
                });
            });
            ui.painter().hline(full.x_range(), head.bottom(), Stroke::new(1.0, LINE));
            let cards_h = (full.height() * 0.28).clamp(110.0, 195.0);
            let top = head.bottom() + 6.0;
            let bottom = full.bottom() - cards_h - 16.0;
            let mid = full.center().x;
            let left = Rect::from_min_max(pos2(full.left(), top), pos2(mid - 6.0, bottom));
            let right = Rect::from_min_max(pos2(mid + 6.0, top), pos2(full.right(), bottom));
            ui.painter().vline(mid, top..=bottom, Stroke::new(1.0, LINE));
            ui.painter().hline(full.x_range(), bottom + 8.0, Stroke::new(1.0, LINE));

            // Games
            area(ui, left, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Games").strong().color(Color32::WHITE));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(if s.fold_games { "⏵" } else { "⏷" }).clicked() {
                            s.fold_games = !s.fold_games;
                        }
                    });
                });
                ui.add_space(8.0);
                if !s.fold_games {
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 250.0).max(80.0);
                    ui.add(egui::TextEdit::singleline(&mut s.find_game).hint_text("Search Games").desired_width(w));
                    let sorts = ["Last Unlock", "Progress", "Name"];
                    egui::ComboBox::from_id_salt("ach_gsort").width(95.0).selected_text(sorts[s.sort]).show_ui(ui, |ui| {
                        for (i, n) in sorts.iter().enumerate() {
                            ui.selectable_value(&mut s.sort, i, *n);
                        }
                    });
                    if ui.button(if s.up { "↑" } else { "↓" }).clicked() {
                        s.up = !s.up;
                    }
                    let active = usize::from(s.hide_unstarted) + usize::from(s.hide_done);
                    ui.menu_button(format!("Filters ({active})"), |ui| {
                        ui.checkbox(&mut s.hide_unstarted, "Hide unstarted");
                        ui.checkbox(&mut s.hide_done, "Hide completed");
                    });
                });
                }
                let q = s.find_game.to_lowercase();
                let mut list: Vec<usize> = (0..s.games.len()).filter(|&i| {
                    let g = &s.games[i];
                    (s.all_games || g.installed) && !(s.hide_unstarted && g.done == 0) && !(s.hide_done && g.done == g.total) && g.name.to_lowercase().contains(&q)
                }).collect();
                list.sort_by(|&a, &b| {
                    let (a, b) = (&s.games[a], &s.games[b]);
                    let o = match s.sort {
                        0 => b.last.cmp(&a.last),
                        1 => (b.done * a.total).cmp(&(a.done * b.total)),
                        _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                    };
                    if s.up { o.reverse() } else { o }
                });
                let (h, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                ui.painter().rect_filled(h, 2.0, CARD);
                let total_x = h.right() - 80.0;
                let bar_x = total_x - 160.0;
                for (x, n) in [((h.left() + 110.0 + bar_x) / 2.0, "Game"), (bar_x + 70.0, "Progress"), (total_x + 36.0, "Total")] {
                    text(ui, pos2(x, h.center().y), Align2::CENTER_CENTER, n, 13.0, Color32::WHITE);
                }
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical().id_salt("ach_games").auto_shrink([false, false]).show_rows(ui, 158.0, list.len(), |ui, rows| {
                    for &i in &list[rows] {
                        let g = &s.games[i];
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 158.0), Sense::click());
                        if s.selected == Some(i) || resp.hovered() {
                            ui.painter().rect_filled(r, 0.0, CARD);
                        }
                        picture(ui, g.cover.as_deref(), Rect::from_min_size(r.min + vec2(8.0, 6.0), vec2(98.0, 146.0)));
                        let x = r.left() + 122.0;
                        let w = bar_x - x - 8.0;
                        let y = r.top() + 50.0;
                        let used = block(ui, pos2(x, y), w, 2, &g.name, 14.0, Color32::WHITE);
                        block(ui, pos2(x, y + used + 4.0), w, 3, &g.info, 13.0, DIM);
                        let bar = Rect::from_min_size(pos2(bar_x, r.center().y - 17.0), vec2(135.0, 21.0));
                        let share = g.done as f32 / g.total.max(1) as f32;
                        ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * share, bar.height())), 2.0, Color32::from_gray(140));
                        ui.painter().rect_stroke(bar, 2.0, Stroke::new(1.0, Color32::from_gray(150)), egui::StrokeKind::Inside);
                        text(ui, bar.center(), Align2::CENTER_CENTER, format!("{:.0}%", share * 100.0), 13.0, Color32::WHITE);
                        text(ui, pos2(total_x + 12.0, bar.center().y), Align2::LEFT_CENTER, format!("{}/{}", g.done, g.total), 14.0, Color32::WHITE);
                        let mut tx = bar.center().x - g.tiers.iter().filter(|n| **n > 0).count() as f32 * 22.0 + 12.0;
                        for t in (0..4).rev().filter(|&t| g.tiers[t] > 0) {
                            trophy(ui, pos2(tx, bar.bottom() + 14.0), COLORS[t]);
                            text(ui, pos2(tx + 11.0, bar.bottom() + 14.0), Align2::LEFT_CENTER, g.tiers[t], 13.0, Color32::WHITE);
                            tx += 44.0;
                        }
                        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, LINE));
                        if resp.double_clicked() {
                            actions.push(Action::OpenAchievements(g.key.clone()));
                        } else if resp.clicked() {
                            s.selected = if s.selected == Some(i) { None } else { Some(i) };
                        }
                    }
    follow_focus(ui);
            });
            });

            // Achievements
            area(ui, right, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut s.all, false, "Achievements");
                    ui.selectable_value(&mut s.all, true, "All Achievements");
                    if let Some(g) = s.selected.and_then(|i| s.games.get(i)) {
                        if ui.button(format!("{} ×", g.name)).clicked() {
                            s.selected = None;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(if s.fold_achs { "⏵" } else { "⏷" }).clicked() {
                            s.fold_achs = !s.fold_achs;
                        }
                        let presets = ["Default", "RetroAchievements", "Custom (Manual)"];
                        egui::ComboBox::from_id_salt("ach_preset").width(130.0).selected_text(presets[s.preset]).show_ui(ui, |ui| {
                            for (i, n) in presets.iter().enumerate() {
                                ui.selectable_value(&mut s.preset, i, *n);
                            }
                        });
                    });
                });
                ui.add_space(6.0);
                if !s.fold_achs {
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 235.0).max(80.0);
                    ui.add(egui::TextEdit::singleline(&mut s.find).hint_text("Search Achievements").desired_width(w));
                    let sorts = ["Unlock date", "Rarity", "Name"];
                    egui::ComboBox::from_id_salt("ach_asort").width(95.0).selected_text(sorts[s.asort]).show_ui(ui, |ui| {
                        for (i, n) in sorts.iter().enumerate() {
                            ui.selectable_value(&mut s.asort, i, *n);
                        }
                    });
                    if ui.button(if s.aup { "↑" } else { "↓" }).clicked() {
                        s.aup = !s.aup;
                    }
                    ui.menu_button("Filters", |ui| {
                        for (hide, name) in s.hide_tier.iter_mut().zip(NAMES) {
                            let mut show = !*hide;
                            ui.checkbox(&mut show, name);
                            *hide = !show;
                        }
                    });
                });
                }
                let want = format!("{}|{}|{}|{}|{}|{}|{:?}|{:?}|{}", s.preset, s.find, s.asort, s.aup, s.all, s.all_games, s.selected, s.hide_tier, s.achs.len());
                if want != s.shown_for {
                    let q = s.find.to_lowercase();
                    let mut list: Vec<usize> = (0..s.achs.len()).filter(|&i| {
                        let a = &s.achs[i];
                        let g = &s.games[a.game];
                        (s.all || a.at.is_some()) && s.selected.map_or(s.all_games || g.installed, |n| n == a.game)
                            && !a.percent.is_some_and(|p| s.hide_tier[index(tier(p))])
                            && (a.name.to_lowercase().contains(&q) || g.name.to_lowercase().contains(&q))
                    }).collect();
                    list.sort_by(|&a, &b| {
                        let (a, b) = (&s.achs[a], &s.achs[b]);
                        if s.preset == 0 {
                            return b.at.cmp(&a.at);
                        }
                        if s.preset == 1 {
                            return (a.game, a.order).cmp(&(b.game, b.order));
                        }
                        let o = match s.asort {
                            0 => b.at.cmp(&a.at),
                            1 => a.percent.unwrap_or(101.0).total_cmp(&b.percent.unwrap_or(101.0)),
                            _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                        };
                        if s.aup { o.reverse() } else { o }
                    });
                    s.shown = list;
                    s.shown_for = want;
                }
                let (h, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                ui.painter().rect_filled(h, 2.0, CARD);
                let rare_x = h.right() - 100.0;
                let date_x = rare_x - 100.0;
                let game_x = date_x - 70.0;
                for (x, n) in [((h.left() + 85.0 + game_x) / 2.0, "Achievement"), (game_x + 32.0, "Game"), (date_x + 45.0, "Unlocked"), (rare_x + 50.0, "Rarity")] {
                    text(ui, pos2(x, h.center().y), Align2::CENTER_CENTER, n, 13.0, Color32::WHITE);
                }
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical().id_salt("ach_recent").auto_shrink([false, false]).show_rows(ui, 110.0, s.shown.len(), |ui, rows| {
                    for &i in &s.shown[rows] {
                        let a = &s.achs[i];
                        let g = &s.games[a.game];
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 110.0), Sense::click());
                        let c = ui.ctx().clone();
                        let icon = if a.icon.is_empty() { None } else { achievements::icon_file(&a.icon, move || c.request_repaint()) };
                        let ir = Rect::from_min_size(pos2(r.left() + 8.0, r.center().y - 33.0), vec2(66.0, 66.0));
                        picture(ui, icon.as_deref(), ir);
                        if a.at.is_none() {
                            ui.painter().rect_filled(ir, 2.0, Color32::from_black_alpha(150));
                        }
                        let x = r.left() + 85.0;
                        let w = game_x - x - 8.0;
                        let title = if a.hidden { format!("{} (Hidden Achievement)", a.name) } else { a.name.clone() };
                        let used = block(ui, pos2(x, r.top() + 12.0), w, 3, &title, 14.0, Color32::WHITE);
                        let secret = a.hidden && a.at.is_none();
                        block(ui, pos2(x, r.top() + 16.0 + used), w, 2, if secret { "Hidden until unlocked" } else { &a.desc }, 13.0, DIM);
                        picture(ui, g.icon.as_deref().or(g.cover.as_deref()), Rect::from_center_size(pos2(game_x + 32.0, r.center().y), vec2(56.0, 56.0)));
                        let when = a.at.map_or("Locked".to_string(), achievements::local_datetime);
                        let when = when.replacen(' ', "\n", 1);
                        block(ui, pos2(date_x + 10.0, r.center().y - 16.0), 90.0, 2, &when, 13.0, DIM);
                        if let Some(p) = a.percent {
                            let t = index(tier(p));
                            trophy(ui, pos2(rare_x + 14.0, r.center().y), COLORS[t]);
                            text(ui, pos2(rare_x + 26.0, r.center().y), Align2::LEFT_CENTER, crate::toast::percent_label(p), 13.0, Color32::WHITE);
                        }
                        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, LINE));
                        if resp.on_hover_text(&g.name).clicked() {
                            actions.push(Action::OpenAchievements(g.key.clone()));
                        }
                    }
    follow_focus(ui);
            });
            });

            // Charts
            let games: Vec<&Game> = s.games.iter().filter(|g| s.all_games || g.installed).collect();
            let done: usize = games.iter().map(|g| g.done).sum();
            let total: usize = games.iter().map(|g| g.total).sum();
            let cw = (full.width() * 0.155).min(195.0);
            let cy = full.bottom() - cards_h;
            let card = |i: usize| Rect::from_min_size(pos2(full.left() + i as f32 * (cw + 10.0), cy), vec2(cw, cards_h));
            donut(ui, card(0), &[(done, Color32::from_rgb(92, 38, 128), "Unlocked")], total, false);
            let by_source: Vec<_> = [("Steam", Color32::from_rgb(235, 130, 20)), ("Emulator", Color32::from_rgb(232, 208, 40)), ("RecompLauncher", Color32::from_rgb(110, 190, 60)), ("Local game", Color32::from_rgb(105, 90, 215)), ("Epic", Color32::from_rgb(70, 170, 220)), ("GOG", Color32::from_rgb(200, 80, 170))]
                .map(|(n, c)| (games.iter().filter(|g| g.source == n).map(|g| g.done).sum::<usize>(), c, n)).to_vec();
            donut(ui, card(1), &by_source, total, false);
            let tiers: [usize; 4] = std::array::from_fn(|i| games.iter().map(|g| g.tiers[i]).sum());
            let rarity: Vec<_> = (0..4).rev().map(|i| (tiers[i], COLORS[i], NAMES[i])).collect();
            donut(ui, card(2), &rarity, total, true);
            let platinum = games.iter().filter(|g| g.done == g.total).count();
            donut(ui, card(3), &[(platinum, COLORS[3], "Platinum"), (tiers[2] + tiers[3], COLORS[2], "Gold"), (tiers[1], COLORS[1], "Silver"), (tiers[0], COLORS[0], "Bronze")], total + games.len(), true);

            let line = Rect::from_min_max(pos2(card(4).left(), cy), full.max);
            ui.painter().rect_filled(line, 3.0, CARD);
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let times: Vec<(u64, usize)> = s.achs.iter().filter(|a| s.all_games || s.games[a.game].installed).filter(|a| !a.percent.is_some_and(|p| s.hide_tier[index(tier(p))])).filter_map(|a| a.at.filter(|&t| t > 0).map(|t| (t, a.percent.map_or(0, |p| index(tier(p)))))).collect();
            let ranges = [("7D", 7), ("1M", 30), ("3M", 91), ("6M", 182), ("1Y", 365), ("All", 0), ("Custom", 1)];
            // `end` is the newest moment shown, `span` how far back from it.
            let (end, span) = match s.range {
                5 => (now, now.saturating_sub(times.iter().map(|t| t.0).min().unwrap_or(now)) + DAY),
                6 => (now.saturating_sub(s.to * DAY), (s.from.saturating_sub(s.to) + 1) * DAY),
                i => (now, ranges[i].1 * DAY),
            };
            let size = match s.group {
                1 => DAY,
                2 => 7 * DAY,
                3 => 30 * DAY,
                _ => (span / 30).max(DAY),
            };
            let mut bins = vec![[0usize; 4]; span.div_ceil(size).clamp(1, 400) as usize];
            for (t, tr) in &times {
                if *t <= end && end - *t < span {
                    let n = bins.len();
                    let back = (((end - *t) / size) as usize).min(n - 1);
                    bins[n - 1 - back][*tr] += 1;
                }
            }
            let peak = bins.iter().map(|b| b.iter().sum::<usize>()).max().unwrap_or(0);
            // Round the top of the scale up to a tidy number, with a few evenly spaced grid lines.
            let step = {
                let raw = (peak.max(1) as f32 / 4.0).max(1.0);
                let mag = 10f32.powf(raw.log10().floor());
                let f = raw / mag;
                let nice = if f <= 1.0 { 1.0 } else if f <= 2.0 { 2.0 } else if f <= 5.0 { 5.0 } else { 10.0 };
                (nice * mag) as usize
            };
            let top_v = (peak.max(1)).div_ceil(step) * step;
            let plot = Rect::from_min_max(line.min + vec2(36.0, 46.0), line.max - vec2(10.0, 64.0));
            for v in (0..=top_v).step_by(step) {
                let y = plot.bottom() - plot.height() * v as f32 / top_v as f32;
                ui.painter().hline(plot.x_range(), y, Stroke::new(1.0, if v == 0 { Color32::from_gray(70) } else { LINE }));
                text(ui, pos2(plot.left() - 6.0, y), Align2::RIGHT_CENTER, v, 11.0, DIM);
            }
            let step_w = plot.width() / bins.len() as f32;
            if peak == 0 {
                text(ui, plot.center(), Align2::CENTER_CENTER, "No unlocks in this period", 13.0, DIM);
            } else {
                for (i, b) in bins.iter().enumerate() {
                    let x = plot.left() + i as f32 * step_w;
                    let mut y = plot.bottom();
                    if s.stack {
                        for t in 0..4 {
                            if b[t] == 0 {
                                continue;
                            }
                            let h = plot.height() * b[t] as f32 / top_v as f32;
                            ui.painter().rect_filled(Rect::from_min_max(pos2(x + 1.0, y - h), pos2(x + step_w - 1.0, y)), 0.0, COLORS[t]);
                            y -= h;
                        }
                    } else {
                        let h = plot.height() * b.iter().sum::<usize>() as f32 / top_v as f32;
                        ui.painter().rect_filled(Rect::from_min_max(pos2(x + 1.0, y - h), pos2(x + step_w - 1.0, y)), 1.0, Color32::from_gray(150));
                    }
                }
                // Date labels under the bars, a handful of them evenly spaced.
                let marks = if bins.len() >= 4 { 4 } else { bins.len() };
                for m in 0..marks {
                    let i = (m * bins.len() / marks).min(bins.len() - 1);
                    let at = end.saturating_sub((bins.len() - 1 - i) as u64 * size);
                    let long = span > 200 * DAY;
                    text(ui, pos2(plot.left() + (i as f32 + 0.5) * step_w, plot.bottom() + 12.0), Align2::CENTER_CENTER, month_label(at, long), 11.0, DIM);
                }
            }
            area(ui, Rect::from_center_size(pos2(line.center().x, line.top() + 22.0), vec2(120.0, 28.0)), |ui| {
                ui.menu_button("Filters", |ui| {
                    ui.label(egui::RichText::new("Rarity").strong());
                    for (hide, name) in s.hide_tier.iter_mut().zip(NAMES) {
                        let mut show = !*hide;
                        ui.checkbox(&mut show, name);
                        *hide = !show;
                    }
                    ui.separator();
                    if ui.button("Show all").clicked() {
                        s.hide_tier = [false; 4];
                    }
                });
            });
            if s.range == 6 {
                area(ui, Rect::from_min_size(line.min + vec2(8.0, 8.0), vec2(150.0, 26.0)), |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut s.from).range(s.to..=7300).suffix("d"));
                        ui.label("→");
                        ui.add(egui::DragValue::new(&mut s.to).range(0..=s.from).suffix("d"));
                    });
                });
            }
            area(ui, Rect::from_min_max(pos2(line.left() + 8.0, line.bottom() - 34.0), pos2(line.right() - 8.0, line.bottom() - 6.0)), |ui| {
                ui.horizontal(|ui| {
                    for (i, (n, _)) in ranges.iter().enumerate() {
                        ui.selectable_value(&mut s.range, i, *n);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.selectable_label(s.stack, "☰").on_hover_text("Stack bars by rarity").clicked() {
                            s.stack = !s.stack;
                        }
                        let groups = ["Automatic", "Daily", "Weekly", "Monthly"];
                        egui::ComboBox::from_id_salt("ach_group").width(80.0).selected_text(groups[s.group]).show_ui(ui, |ui| {
                            for (i, n) in groups.iter().enumerate() {
                                ui.selectable_value(&mut s.group, i, *n);
                            }
                        });
                    });
                });
            });
        });
        drop(guard);
        if again {
            ctx.data_mut(|d| d.remove::<Arc<Mutex<Scan>>>(id));
            ctx.request_repaint();
        }
    }
}
