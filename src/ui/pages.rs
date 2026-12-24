//! Full-width pages opened from the sidebar: HowLongToBeat, Achievements and Game activity.

use super::*;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Page {
    #[default]
    Library,
    Hltb,
    Achievements,
    Activity,
}

fn played_text(secs: u64) -> String {
    match (secs / 3600, secs % 3600 / 60) {
        (0, 0) => "0 minutes".to_string(),
        (0, m) => format!("{m}m"),
        (h, m) => format!("{h}h {m}m"),
    }
}

#[derive(Clone, Default)]
struct HltbView {
    not_played: bool,
    installed: bool,
    platform: String,
    sort: usize,
    desc: bool,
}

struct HltbRow {
    idx: usize,
    name: String,
    source: &'static str,
    played: u64,
    t: crate::hltb::Times,
}

fn hm(secs: u64) -> String {
    format!("{}h {}m", secs / 3600, secs % 3600 / 60)
}

impl App {
    pub(super) fn page_view(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let page = self.page;
        if page == Page::Achievements {
            return self.achievements_page(ctx, actions);
        }
        if page == Page::Hltb {
            return self.hltb_page(ctx);
        }
        if page == Page::Activity {
            return self.stats_page(ctx);
        }
        let mut games: Vec<(String, String, u64)> = self
            .entries
            .iter()
            .map(|e| {
                let k = e.key();
                let played = crate::playtime::total(&k) + crate::playtime::session(&k).unwrap_or(Duration::ZERO);
                (k, e.name().to_string(), played.as_secs())
            })
            .collect();
        if page == Page::Activity {
            games.retain(|g| g.2 > 0);
            games.sort_by(|a, b| b.2.cmp(&a.2));
        } else {
            games.sort_by_key(|g| g.1.to_lowercase());
        }
        let top = games.iter().map(|g| g.2).max().unwrap_or(1).max(1);
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading(match page {
                Page::Hltb => "HowLongToBeat",
                _ => "Game activity",
            });
            if page == Page::Activity {
                ui.label(format!("Total played: {}", hm(games.iter().map(|g| g.2).sum())));
            }
            ui.separator();
            // Only the visible rows are built, so HowLongToBeat is only asked about games on screen.
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 26.0, games.len(), |ui, rows| {
                for (key, name, played) in &games[rows] {
                    ui.horizontal(|ui| {
                        ui.set_height(26.0);
                        ui.add_sized([260.0, 22.0], egui::Label::new(name.as_str()).truncate());
                        ui.add_sized([80.0, 22.0], egui::Label::new(hm(*played)));
                        match page {
                            Page::Hltb => match crate::hltb::get(key, name, ui.ctx()) {
                                crate::hltb::State::Done(t) => {
                                    let left = if t.main > *played { hm(t.main - *played) } else { "-".to_string() };
                                    ui.add_sized([90.0, 22.0], egui::Label::new(format!("{left} left")));
                                    for (secs, col) in [(t.main, Color32::from_rgb(0, 139, 139)), (t.plus, Color32::from_rgb(65, 105, 225)), (t.full, Color32::from_rgb(34, 139, 34))] {
                                        let text = if secs == 0 { "-".to_string() } else { hm(secs) };
                                        let (r, _) = ui.allocate_exact_size(vec2(110.0, 22.0), Sense::hover());
                                        ui.painter().rect_filled(r, 0.0, col);
                                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(13.0), Color32::WHITE);
                                    }
                                }
                                crate::hltb::State::Loading => {
                                    ui.weak("Looking up…");
                                }
                                crate::hltb::State::NotFound => {
                                    ui.weak("Not found");
                                }
                                crate::hltb::State::Unavailable => {
                                    ui.weak("Unavailable");
                                }
                            },
                            _ => {
                                let w = (ui.available_width() - 8.0).max(20.0);
                                let (r, _) = ui.allocate_exact_size(vec2(w, 14.0), Sense::hover());
                                let mut bar = r;
                                bar.set_width(w * *played as f32 / top as f32);
                                ui.painter().rect_filled(bar, 2.0, Color32::from_rgb(78, 121, 167));
                            }
                        }
                    });
                }
    follow_focus(ui);
            });
        });
    }
}

impl App {
    /// HowLongToBeat page, laid out like the Playnite HowLongToBeat plugin's "Playnite data" view.
    fn hltb_page(&mut self, ctx: &egui::Context) {
        use egui::{pos2, Align2, FontId, Stroke};
        const BG: Color32 = Color32::from_rgb(12, 12, 12);
        const HEAD: Color32 = Color32::from_rgb(24, 24, 24);
        const LINE: Color32 = Color32::from_rgb(40, 40, 40);
        let id = egui::Id::new("hltb_view");
        // "Only installed games" is ticked until the user changes it
        let mut v: HltbView = ctx.data(|d| d.get_temp(id)).unwrap_or(HltbView { installed: true, ..Default::default() });
        // Looking a game up costs a web request, so only a few run at once; the rest wait their turn.
        let mut busy = 0;
        let mut started = 0;
        for e in &self.entries {
            let k = e.key();
            match crate::hltb::peek(&k) {
                Some(crate::hltb::State::Loading) => busy += 1,
                Some(_) => {}
                None => {
                    if busy + started < 6 {
                        crate::hltb::get(&k, e.name(), ctx);
                        started += 1;
                    }
                }
            }
        }
        if busy + started > 0 {
            ctx.request_repaint_after(Duration::from_millis(400));
        }
        let mut rows: Vec<HltbRow> = Vec::new();
        let mut platforms: Vec<String> = Vec::new();
        for (idx, e) in self.entries.iter().enumerate() {
            let k = e.key();
            let Some(crate::hltb::State::Done(t)) = crate::hltb::peek(&k) else { continue };
            let played = (crate::playtime::total(&k) + crate::playtime::session(&k).unwrap_or(Duration::ZERO)).as_secs();
            let plat = e.platform().to_string();
            if !platforms.contains(&plat) {
                platforms.push(plat.clone());
            }
            if (v.not_played && played > 0) || (v.installed && !e.is_installed()) || (!v.platform.is_empty() && v.platform != plat) {
                continue;
            }
            rows.push(HltbRow { idx, name: e.name().to_string(), source: e.source_label(), played, t });
        }
        platforms.sort();
        let left = |r: &HltbRow| r.t.main.saturating_sub(r.played);
        rows.sort_by(|a, b| {
            let o = match v.sort {
                1 => a.source.cmp(b.source),
                2 => (a.played > 0).cmp(&(b.played > 0)),
                3 => a.played.cmp(&b.played),
                4 => a.t.main.cmp(&b.t.main),
                5 => left(a).cmp(&left(b)),
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            };
            if v.desc { o.reverse() } else { o }
        });
        let mut back = false;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin { left: 12, right: 12, top: 8, bottom: 8 })).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("←").on_hover_text("Back to library").clicked() {
                    back = true;
                }
                ui.label(egui::RichText::new("HowLongToBeat").size(20.0).color(Color32::WHITE));
            });
            ui.add_space(6.0);
            let (tab, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
            ui.painter().text(tab.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, "Playnite data", FontId::proportional(14.0), Color32::WHITE);
            ui.painter().hline(tab.x_range(), tab.bottom(), Stroke::new(1.0, LINE));
            ui.painter().hline(tab.left()..=tab.left() + 100.0, tab.bottom(), Stroke::new(2.0, Color32::WHITE));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.checkbox(&mut v.not_played, "Only game not played");
                ui.add_space(10.0);
                ui.checkbox(&mut v.installed, "Only installed games");
                ui.add_space(10.0);
                ui.label("Platform");
                egui::ComboBox::from_id_salt("hltb_platform").width(150.0).selected_text(if v.platform.is_empty() { "—" } else { v.platform.as_str() }).show_ui(ui, |ui| {
                    ui.selectable_value(&mut v.platform, String::new(), "—");
                    for p in &platforms {
                        ui.selectable_value(&mut v.platform, p.clone(), p.as_str());
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(rows.len().to_string()).color(Color32::WHITE));
                    ui.label("Total found");
                });
            });
            ui.add_space(10.0);
            let w = ui.available_width();
            let bar_w = (w * 0.3).max(300.0);
            let (icon_w, src_w, done_w, num_w) = (56.0, 140.0, 120.0, 120.0);
            let name_w = (w - icon_w - src_w - done_w - num_w * 3.0 - bar_w).max(180.0);
            let xs = {
                let mut x = 0.0;
                let mut out = Vec::new();
                for cw in [icon_w, name_w, src_w, done_w, num_w, num_w, num_w, bar_w] {
                    out.push((x, cw));
                    x += cw;
                }
                out
            };
            let (h, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
            ui.painter().rect_filled(h, 0.0, HEAD);
            let heads = ["Icon", "Name", "Source", "Completed", "Time Played", "Time to beat", "Remaining time", "HowLongToBeat"];
            for (i, name) in heads.iter().enumerate() {
                let cell = Rect::from_min_size(h.min + vec2(xs[i].0, 0.0), vec2(xs[i].1, 28.0));
                let sortable = (1..=6).contains(&i);
                let resp = if sortable { ui.interact(cell, ui.id().with(("hltb_head", i)), Sense::click()) } else { ui.interact(cell, ui.id().with(("hltb_head", i)), Sense::hover()) };
                let arrow = if sortable && v.sort == i - 1 { if v.desc { " ↓" } else { " ↑" } } else { "" };
                ui.painter().text(cell.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, format!("{name}{arrow}"), FontId::proportional(13.5), Color32::WHITE);
                if resp.clicked() {
                    if v.sort == i - 1 {
                        v.desc = !v.desc;
                    } else {
                        v.sort = i - 1;
                        v.desc = false;
                    }
                }
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            let row_h = 35.0;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row_h, rows.len(), |ui, range| {
                for r in &rows[range] {
                    let (rect, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
                    let cell = |i: usize| Rect::from_min_size(rect.min + vec2(xs[i].0, 0.0), vec2(xs[i].1, row_h));
                    let entry = &self.entries[r.idx];
                    let icon = super::achpage::game_icon(entry, None).or_else(|| self.art(entry).0);
                    super::achpage::picture(ui, icon.as_deref(), Rect::from_min_size(cell(0).min + vec2(8.0, 1.0), vec2(33.0, 33.0)));
                    let put = |ui: &egui::Ui, i: usize, text: String| {
                        let c = cell(i);
                        let clip = ui.painter().with_clip_rect(c.shrink2(vec2(4.0, 0.0)));
                        clip.text(c.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, text, FontId::proportional(14.0), Color32::WHITE);
                    };
                    put(ui, 1, r.name.clone());
                    put(ui, 2, r.source.to_string());
                    put(ui, 3, if r.played > 0 { "Played" } else { "Not played" }.to_string());
                    put(ui, 4, played_text(r.played));
                    put(ui, 5, hm(r.t.main));
                    put(ui, 6, if r.t.main > r.played { hm(r.t.main - r.played) } else { String::new() });
                    // Stacked bar: the three times as consecutive stretches, filling the column.
                    let main = r.t.main;
                    let plus = r.t.plus.max(main);
                    let full = r.t.full.max(plus);
                    let total = full.max(1) as f32;
                    let bar = Rect::from_min_size(cell(7).min + vec2(4.0, 3.0), vec2(bar_w - 12.0, row_h - 6.0));
                    let mut x = bar.left();
                    for (stretch, shown, col) in [(main, r.t.main, Color32::from_rgb(0, 150, 150)), (plus - main, r.t.plus, Color32::from_rgb(65, 105, 225)), (full - plus, r.t.full, Color32::from_rgb(34, 139, 34))] {
                        if stretch == 0 {
                            continue;
                        }
                        let sw = bar.width() * stretch as f32 / total;
                        let seg = Rect::from_min_size(pos2(x, bar.top()), vec2(sw, bar.height()));
                        ui.painter().rect_filled(seg, 0.0, col);
                        if sw > 50.0 && shown > 0 {
                            ui.painter().text(seg.center(), Align2::CENTER_CENTER, hm(shown), FontId::proportional(13.5), Color32::WHITE);
                        }
                        x += sw;
                    }
                    if r.played > 0 {
                        let px = (bar.left() + bar.width() * (r.played.min(full) as f32 / total) - 9.0).clamp(bar.left(), bar.right() - 18.0);
                        ui.painter().rect_filled(Rect::from_min_size(pos2(px, bar.top() + 2.0), vec2(18.0, bar.height() - 4.0)), 3.0, Color32::from_white_alpha(50));
                    }
                }
    follow_focus(ui);
            });
        });
        if back {
            self.page = Page::Library;
        }
        ctx.data_mut(|d| d.insert_temp(id, v));
    }
}

#[derive(Clone)]
struct StatView {
    hidden: bool,
    fold_global: bool,
    fold_filtered: bool,
    filter: usize,
}

impl Default for StatView {
    fn default() -> Self {
        Self { hidden: false, fold_global: false, fold_filtered: false, filter: 0 }
    }
}

#[derive(Default)]
struct Stats {
    all: usize,
    installed: usize,
    hidden: usize,
    favorite: usize,
    secs: u64,
    size: u64,
    played: usize,
    top: Vec<(String, u64)>,
    sources: Vec<(&'static str, usize)>,
}

fn stat_time(secs: u64) -> String {
    format!("{}h {}m", secs / 3600, secs % 3600 / 60)
}

fn stat_pct(n: usize, of: usize) -> String {
    format!("{:.0}%", if of == 0 { 0.0 } else { n as f32 * 100.0 / of as f32 })
}

impl App {
    fn collect_stats(&self, pick: impl Fn(&Entry, u64) -> bool, include_hidden: bool) -> Stats {
        let mut st = Stats::default();
        for e in &self.entries {
            let key = e.key();
            let secs = (crate::playtime::total(&key) + crate::playtime::session(&key).unwrap_or(Duration::ZERO)).as_secs();
            let hid = crate::favs::hidden::is(&key);
            if hid {
                st.hidden += 1;
                if !include_hidden {
                    continue;
                }
            }
            if !pick(e, secs) {
                continue;
            }
            st.all += 1;
            st.installed += usize::from(e.is_installed());
            st.favorite += usize::from(crate::favs::is(&key));
            st.secs += secs;
            st.played += usize::from(secs > 0);
            st.size += match e {
                Entry::Steam(g) => g.size_on_disk,
                Entry::Local(g) => crate::sizes::get(&g.id).unwrap_or(0),
            };
            st.top.push((e.name().to_string(), secs));
            let label = e.source_label();
            match st.sources.iter_mut().find(|s| s.0 == label) {
                Some(s) => s.1 += 1,
                None => st.sources.push((label, 1)),
            }
        }
        st.top.sort_by(|a, b| b.1.cmp(&a.1));
        st.sources.sort_by(|a, b| b.1.cmp(&a.1));
        st
    }

    /// Statistics page, laid out like the Playnite Statistics view (replaces the old game activity list).
    fn stats_page(&mut self, ctx: &egui::Context) {
        use egui::{pos2, Align2, FontId, Stroke};
        const BG: Color32 = Color32::from_rgb(10, 10, 10);
        const CARD: Color32 = Color32::from_rgb(20, 20, 20);
        const STRIP: Color32 = Color32::from_rgb(28, 28, 28);
        const LINE: Color32 = Color32::from_rgb(45, 45, 45);
        let id = egui::Id::new("stat_view");
        let mut v: StatView = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
        let mut sources: Vec<&'static str> = self.entries.iter().map(|e| e.source_label()).collect();
        sources.sort();
        sources.dedup();
        let mut opts: Vec<String> = ["None", "Installed", "Not installed", "Favorites", "Played", "Not played"].iter().map(|s| s.to_string()).collect();
        opts.extend(sources.iter().map(|s| format!("Source: {s}")));
        v.filter = v.filter.min(opts.len() - 1);
        let global = self.collect_stats(|_, _| true, v.hidden);
        let f = v.filter;
        let filtered = self.collect_stats(
            |e, secs| match f {
                1 => e.is_installed(),
                2 => !e.is_installed(),
                3 => crate::favs::is(&e.key()),
                4 => secs > 0,
                5 => secs == 0,
                n if n >= 6 => format!("Source: {}", e.source_label()) == opts[n],
                _ => true,
            },
            v.hidden,
        );
        let mut back = false;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin { left: 16, right: 16, top: 10, bottom: 10 })).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("←").on_hover_text("Back to library").clicked() {
                    back = true;
                }
                ui.label(egui::RichText::new("Statistics").size(19.0).color(Color32::WHITE));
                ui.add_space(24.0);
                egui::Frame::new().fill(Color32::from_rgb(24, 24, 24)).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                    ui.checkbox(&mut v.hidden, "Include hidden games");
                });
            });
            ui.add_space(8.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for (title, st, is_global) in [("Global", &global, true), ("Filtered", &filtered, false)] {
                    let fold = if is_global { &mut v.fold_global } else { &mut v.fold_filtered };
                    let (h, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                    {
                        // painted: the font has no triangle glyphs, they showed as empty squares
                        let c = h.left_center() + vec2(11.0, 0.0);
                        let pts = if *fold {
                            vec![c + vec2(-2.5, -4.5), c + vec2(3.0, 0.0), c + vec2(-2.5, 4.5)]
                        } else {
                            vec![c + vec2(-4.5, -2.5), c + vec2(4.5, -2.5), c + vec2(0.0, 3.0)]
                        };
                        ui.painter().add(egui::Shape::convex_polygon(pts, Color32::WHITE, Stroke::NONE));
                    }
                    ui.painter().text(h.left_center() + vec2(26.0, 0.0), Align2::LEFT_CENTER, title, FontId::proportional(14.0), Color32::WHITE);
                    ui.painter().hline(h.x_range(), h.bottom(), Stroke::new(1.0, LINE));
                    if resp.clicked() {
                        *fold = !*fold;
                    }
                    if *fold {
                        continue;
                    }
                    ui.add_space(14.0);
                    let top = ui.cursor().top();
                    let left = ui.min_rect().left() + 4.0;
                    let card_h = 330.0;
                    let widths = [265.0, 295.0, 395.0, if is_global { 295.0 } else { 245.0 }];
                    let mut x = left;
                    for (n, w) in widths.iter().enumerate() {
                        let r = Rect::from_min_size(pos2(x, top), vec2(*w, card_h));
                        x += w + 20.0;
                        ui.painter().rect_filled(r, 0.0, CARD);
                        ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
                        let strip = Rect::from_min_size(r.min, vec2(r.width(), 36.0));
                        ui.painter().rect_filled(strip, 0.0, STRIP);
                        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(3.0, 36.0)), 0.0, Color32::from_gray(140));
                        let name = ["Overview", "Completion Status", "Top play time", if is_global { "Library" } else { "Filter" }][n];
                        ui.painter().text(strip.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(14.0), Color32::WHITE);
                        let mut y = r.top() + 62.0;
                        let step = 22.6;
                        let mut row = |ui: &egui::Ui, y: &mut f32, label: &str, a: String, b: String| {
                            let font = FontId::proportional(14.0);
                            ui.painter().text(pos2(r.left() + 22.0, *y), Align2::LEFT_CENTER, label, font.clone(), Color32::WHITE);
                            if !a.is_empty() {
                                ui.painter().text(pos2(r.left() + 196.0, *y), Align2::RIGHT_CENTER, a, font.clone(), Color32::WHITE);
                            }
                            if !b.is_empty() {
                                ui.painter().text(pos2(r.left() + 242.0, *y), Align2::RIGHT_CENTER, b, font, Color32::WHITE);
                            }
                            *y += step;
                        };
                        match n {
                            0 => {
                                row(ui, &mut y, "All", st.all.to_string(), String::new());
                                row(ui, &mut y, "Installed", st.installed.to_string(), stat_pct(st.installed, st.all));
                                row(ui, &mut y, "Not installed", (st.all - st.installed).to_string(), stat_pct(st.all - st.installed, st.all));
                                row(ui, &mut y, "Hidden", st.hidden.to_string(), stat_pct(st.hidden, st.all + st.hidden));
                                row(ui, &mut y, "Favorite", st.favorite.to_string(), stat_pct(st.favorite, st.all));
                                y += step * 0.6;
                                row(ui, &mut y, "Total play time", stat_time(st.secs), String::new());
                                row(ui, &mut y, "Average play time", stat_time(if st.all == 0 { 0 } else { st.secs / st.all as u64 }), String::new());
                                y += step * 0.6;
                                row(ui, &mut y, "Total install size", format!("{:.3} GB", st.size as f64 / 1e9), String::new());
                            }
                            1 => {
                                row(ui, &mut y, "Played", st.played.to_string(), stat_pct(st.played, st.all));
                                row(ui, &mut y, "Not Played", (st.all - st.played).to_string(), stat_pct(st.all - st.played, st.all));
                            }
                            2 => {
                                for (name, secs) in st.top.iter().take(11) {
                                    let clip = ui.painter().with_clip_rect(Rect::from_min_max(pos2(r.left() + 20.0, y - 11.0), pos2(r.left() + 262.0, y + 11.0)));
                                    clip.text(pos2(r.left() + 22.0, y), Align2::LEFT_CENTER, name, FontId::proportional(14.0), Color32::WHITE);
                                    ui.painter().text(pos2(r.left() + 316.0, y), Align2::RIGHT_CENTER, stat_time(*secs), FontId::proportional(14.0), Color32::WHITE);
                                    ui.painter().text(pos2(r.left() + 356.0, y), Align2::RIGHT_CENTER, if st.secs == 0 { "0%".to_string() } else { format!("{:.0}%", *secs as f32 * 100.0 / st.secs as f32) }, FontId::proportional(14.0), Color32::WHITE);
                                    y += step;
                                }
                            }
                            _ if is_global => {
                                for (label, count) in &st.sources {
                                    row(ui, &mut y, label, count.to_string(), stat_pct(*count, st.all));
                                }
                            }
                            _ => {
                                let box_r = Rect::from_min_size(r.min + vec2(12.0, 50.0), vec2(r.width() - 24.0, 28.0));
                                ui.scope_builder(egui::UiBuilder::new().max_rect(box_r), |ui| {
                                    egui::ComboBox::from_id_salt("stat_filter").width(box_r.width() - 8.0).selected_text(opts[v.filter].as_str()).show_ui(ui, |ui| {
                                        for (i, o) in opts.iter().enumerate() {
                                            ui.selectable_value(&mut v.filter, i, o.as_str());
                                        }
                                    });
                                });
                                ui.painter().rect_filled(Rect::from_min_max(r.min + vec2(12.0, 88.0), r.max - vec2(12.0, 12.0)), 0.0, Color32::from_rgb(14, 14, 14));
                            }
                        }
                    }
                    ui.allocate_space(vec2(1.0, card_h + 16.0));
                }
    follow_focus(ui);
            });
        });
        if back {
            self.page = Page::Library;
        }
        ctx.data_mut(|d| d.insert_temp(id, v));
    }
}
