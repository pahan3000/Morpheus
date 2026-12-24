//! The Desktop preset of the achievements: Steam's own "achievements" dialog, in Morpheus's neutral grey.
//!
//! Header with the tall cover, the title, "Achievements: 31 / 66 | Playtime: 28.7 hours" and a card with
//! "31/66 achievements unlocked (47%)" over a progress bar; under it the toolbar (Show Global Stats and
//! Pin Achievements switches, the filter and sort drop-downs, the search box); then the list in sections
//! (UNLOCKED / LOCKED / HIDDEN ACHIEVEMENTS), 78 px rows with the icon, name and description on the left and
//! the unlock date and the globe with the share of players on the right; a locked achievement that Steam
//! counts ("5 / 10") also gets its thin progress bar. The hidden ones fold into one row.
//!
//! The Console preset stays in `achwin.rs` / `ovwin.rs`; the window and the overlay both pick between the
//! two with the "Achievement browser" choice of Settings > Overlay. The overlay's Desktop rows are drawn by
//! `paint_row` below, so the two places look the same.

use super::achwin::{ach_tile, apply_tab, paint_arrow, paint_caret, trim_pct, AchWin, Sort, TIERS, TITLE_H};
use super::ovwin::{paint_pin, OvRow};
use super::*;
use egui::{Pos2, Shape};
use std::f32::consts::TAU;

/// Height of a row, in 1920x1080 pixels (Steam's is 79).
pub(super) const ROW_H: f32 = 79.0;

const CARD: Color32 = Color32::from_rgba_premultiplied(0x16, 0x16, 0x16, 0x16); // white at alpha 0x16 (from_white_alpha isn't const)
/// The empty part of a progress bar (it was nearly black).
const TRACK: Color32 = Color32::from_rgb(40, 40, 40);
const FIELD: Color32 = Color32::from_rgb(14, 14, 14);
const FIELD_LINE: Color32 = Color32::from_rgb(44, 44, 44);
const TEXT: Color32 = Color32::from_rgb(232, 232, 232);
const TEXT_SUB: Color32 = Color32::from_rgb(170, 170, 170);
const TEXT_DIM: Color32 = Color32::from_rgb(138, 138, 138);
/// Steam's blue, in the theme's grey: the lit switch and the progress fill.
const ACCENT: Color32 = Color32::from_rgb(226, 226, 226);
const GOLD: Color32 = Color32::from_rgb(0xE0, 0xB4, 0x4F);

/// What the header needs to know about the game.
pub(super) struct Head<'a> {
    pub name: &'a str,
    pub cover: Option<&'a std::path::Path>,
    /// "28.7 hours", empty when nothing is recorded.
    pub playtime: String,
    pub done: usize,
    pub total: usize,
}

/// Steam's "28.7 hours" (minutes while under an hour).
pub(super) fn hours_text(d: Duration) -> String {
    let s = d.as_secs();
    if s == 0 {
        String::new()
    } else if s < 3600 {
        format!("{} minutes", (s / 60).max(1))
    } else {
        format!("{:.1} hours", s as f32 / 3600.0)
    }
}

fn text_w(p: &egui::Painter, s: &str, size: f32) -> f32 {
    p.layout_no_wrap(s.to_string(), FontId::proportional(size), Color32::WHITE).size().x
}

fn paint_toggle(p: &egui::Painter, r: Rect, on: bool) {
    let rad = r.height() / 2.0;
    p.rect_filled(r, rad, if on { ACCENT } else { Color32::from_rgb(38, 38, 38) });
    if !on {
        p.rect_stroke(r, rad, Stroke::new(1.0_f32, Color32::from_gray(0x4A)), StrokeKind::Inside);
    }
    let cx = if on { r.right() - rad } else { r.left() + rad };
    p.circle_filled(egui::pos2(cx, r.center().y), rad - 4.0, if on { Color32::from_gray(0x16) } else { Color32::from_gray(0xC8) });
}

/// The globe in front of the share of players.
fn paint_globe(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let st = Stroke::new(1.4_f32, col);
    p.circle_stroke(c, r, st);
    p.line_segment([c + vec2(-r, 0.0), c + vec2(r, 0.0)], st);
    let ell: Vec<Pos2> = (0..=24)
        .map(|i| {
            let a = i as f32 * TAU / 24.0;
            c + vec2(a.cos() * r * 0.45, a.sin() * r)
        })
        .collect();
    p.add(Shape::line(ell, st));
}

fn paint_magnifier(p: &egui::Painter, c: Pos2, col: Color32) {
    let st = Stroke::new(1.5_f32, col);
    p.circle_stroke(c + vec2(-1.5, -1.5), 5.0, st);
    p.line_segment([c + vec2(2.2, 2.2), c + vec2(6.5, 6.5)], st);
}

/// A drop-down the way Steam draws them: no box, the text and a caret, a faint wash under the pointer.
fn dropdown(ui: &mut egui::Ui, r: Rect, id: egui::Id, label: &str, size: f32) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, 3.0, Color32::from_white_alpha(12));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    p.text(r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(size), TEXT);
    paint_caret(p, r.right_center() - vec2(13.0, 0.0), TEXT_SUB);
    resp
}

/// Everything above the list (cover, title, progress card, toolbar). Returns the rectangle of the list.
pub(super) fn top(ui: &mut egui::Ui, ctx: &egui::Context, win: &mut AchWin, full: Rect, head: &Head) -> Rect {
    let (w, h) = (full.width(), full.height());
    let p = ui.painter().clone();
    let at = |x: f32, y: f32| full.min + vec2(x, y);
    let rc = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(at(x0, y0), at(x1, y1));

    // ---- the cover, tall like Steam's ----
    let ch = if h < 640.0 { 164.0 } else { 219.0 };
    let cw = (ch * 2.0_f32 / 3.0).round();
    let y0 = TITLE_H;
    let cov = rc(16.0, y0, 16.0 + cw, y0 + ch);
    p.rect_filled(cov, 3.0, Color32::from_rgb(20, 20, 20));
    if let Some(path) = head.cover {
        egui::Image::new(format!("file://{}", path.display())).corner_radius(3.0).paint_at(ui, cov);
    }
    p.rect_stroke(cov, 3.0, Stroke::new(1.0_f32, Color32::from_gray(0x30)), StrokeKind::Inside);

    // ---- title and the "Achievements: 31 / 66 | Playtime: 28.7 hours" line ----
    let x0 = 16.0 + cw + 17.0;
    let x1 = w - 16.0;
    let drop = if h < 640.0 { 0.0 } else { 42.0 };
    let mut job = egui::text::LayoutJob::simple(head.name.to_string(), bold_font(26.0), TEXT, (x1 - x0).max(40.0));
    job.wrap.max_rows = 1;
    let title = p.layout_job(job);
    p.galley(at(x0, y0 + drop + 1.0), title, TEXT);
    let meta_y = y0 + drop + 45.0;
    let a = format!("Achievements: {} / {}", head.done, head.total);
    p.text(at(x0, meta_y), Align2::LEFT_CENTER, &a, FontId::proportional(13.5), TEXT_SUB);
    if !head.playtime.is_empty() {
        let sep = x0 + text_w(&p, &a, 13.5) + 11.0;
        p.line_segment([at(sep, meta_y - 8.0), at(sep, meta_y + 8.0)], Stroke::new(1.0_f32, Color32::from_gray(0x44)));
        p.text(at(sep + 11.0, meta_y), Align2::LEFT_CENTER, format!("Playtime: {}", head.playtime), FontId::proportional(13.5), TEXT_SUB);
    }

    // ---- the progress card ----
    let card_h = 67.0;
    let card = rc(x0, y0 + drop + 68.0, x1, y0 + drop + 68.0 + card_h);
    p.rect_filled(card, 3.0, CARD);
    let frac = if head.total == 0 { 0.0 } else { head.done as f32 / head.total as f32 };
    let main = format!("{}/{} achievements unlocked", head.done, head.total);
    p.text(card.left_top() + vec2(16.0, 19.0), Align2::LEFT_CENTER, &main, bold_font(15.0), TEXT);
    p.text(card.left_top() + vec2(16.0 + text_w(&p, &main, 15.0) + 6.0, 19.0), Align2::LEFT_CENTER, format!("({}%)", (frac * 100.0).round() as u32), FontId::proportional(14.0), TEXT_DIM);
    let bar = Rect::from_min_max(egui::pos2(card.left() + 16.0, card.bottom() - 22.0), egui::pos2(card.right() - 16.0, card.bottom() - 12.0));
    p.rect_filled(bar, 2.0, TRACK);
    if head.done > 0 {
        p.rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * frac).max(3.0), bar.height())), 2.0, ACCENT);
    }

    let block_bottom = (y0 + ch).max(y0 + drop + 68.0 + card_h);

    toolbar(ui, ctx, win, full, block_bottom + 32.0)
}

/// The switches, filter, sort and search, `ty` below the top of `full`. Returns the rectangle of the list.
pub(super) fn toolbar(ui: &mut egui::Ui, ctx: &egui::Context, win: &mut AchWin, full: Rect, ty: f32) -> Rect {
    let (w, h) = (full.width(), full.height());
    let id = ui.id();
    let p = ui.painter().clone();
    let at = |x: f32, y: f32| full.min + vec2(x, y);
    let rc = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(at(x0, y0), at(x1, y1));
    // ---- toolbar: switches on the left, filter / sort / search on the right ----
    let two_rows = w < 960.0;
    let row_h = 36.0;
    let mut x = 16.0;
    for (label, which) in [("Show Global Stats", 0_u8), ("Pin Achievements", 1_u8)] {
        let on = if which == 0 { win.global } else { win.pin_mode };
        let lw = text_w(&p, label, 14.0);
        let sw = rc(x + lw + 8.0, ty + 7.0, x + lw + 46.0, ty + 29.0);
        let hit = rc(x, ty, x + lw + 46.0, ty + row_h);
        let resp = ui.interact(hit, id.with(("desktoggle", which)), Sense::click());
        paint_toggle(&p, sw, on);
        if win.bar == Some(which) {
            p.rect_stroke(sw.expand(3.0), sw.height() / 2.0 + 3.0, Stroke::new(2.0_f32, Color32::WHITE), StrokeKind::Outside);
        }
        p.text(at(x, ty + 18.0), Align2::LEFT_CENTER, label, FontId::proportional(14.0), Color32::from_gray(0xDC));
        if resp.clicked() {
            if which == 0 {
                win.global = !win.global;
            } else {
                win.pin_mode = !win.pin_mode;
            }
        }
        if resp.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.on_hover_text(if which == 0 { "The share of players that have each achievement" } else { "Show a pin on the locked achievements, to keep them in the overlay's card" });
        x += lw + 46.0 + 16.0;
    }

    let ry = if two_rows { ty + row_h + 8.0 } else { ty };
    let search_w = if w < 760.0 { 170.0 } else { 202.0 };
    let search = rc(w - 16.0 - search_w, ry, w - 16.0, ry + row_h);
    p.rect_filled(search, 3.0, FIELD);
    p.rect_stroke(search, 3.0, Stroke::new(1.0_f32, FIELD_LINE), StrokeKind::Inside);
    ui.put(
        Rect::from_min_max(search.min, egui::pos2(search.right() - 30.0, search.bottom())),
        egui::TextEdit::singleline(&mut win.search)
            .frame(false)
            .hint_text(RichText::new("Search...").color(Color32::from_gray(0x78)))
            .font(FontId::proportional(14.0))
            .text_color(TEXT)
            .margin(egui::Margin::symmetric(10, 8))
            .vertical_align(Align::Center)
            .desired_width(search.width() - 30.0)
            .min_size(vec2(search.width() - 30.0, row_h)),
    );
    paint_magnifier(&p, egui::pos2(search.right() - 17.0, search.center().y), TEXT_SUB);

    // sort: the direction arrow, then the name with a caret
    let sort_label = win.sort.label();
    let sort_w = 34.0 + text_w(&p, sort_label, 14.0) + 38.0;
    let sort_r = Rect::from_min_max(egui::pos2(search.left() - 12.0 - sort_w, ry), egui::pos2(search.left() - 12.0, ry + row_h));
    let dir_r = Rect::from_min_max(sort_r.min, egui::pos2(sort_r.left() + 32.0, sort_r.bottom()));
    let name_r = Rect::from_min_max(egui::pos2(sort_r.left() + 32.0, sort_r.top()), sort_r.max);
    let d = ui.interact(dir_r, id.with("deskdir"), Sense::click());
    if d.hovered() {
        p.rect_filled(dir_r, 3.0, Color32::from_white_alpha(12));
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    paint_arrow(&p, dir_r.center(), TEXT, win.desc);
    if d.clicked() {
        win.desc = !win.desc;
    }
    d.on_hover_text(if win.desc { "Biggest first" } else { "Smallest first" });
    let m = dropdown(ui, name_r, id.with("desksort"), sort_label, 14.0);
    egui::Popup::menu(&m).show(|ui| {
        ui.set_min_width(140.0);
        for s in Sort::ALL {
            ui.selectable_value(&mut win.sort, s, s.label());
        }
    });

    // filter: All / Unlocked / Locked / Pinned, and the rarity tiers
    let names = ["All Achievements", "Unlocked", "Locked", "Pinned"];
    let fw = names.iter().map(|n| text_w(&p, n, 14.0)).fold(0.0_f32, f32::max) + 38.0;
    let fr = Rect::from_min_max(egui::pos2(sort_r.left() - 6.0 - fw, ry), egui::pos2(sort_r.left() - 6.0, ry + row_h));
    let f = dropdown(ui, fr, id.with("deskfilter"), names[win.tab % 4], 14.0);
    let mut new_tab = None;
    egui::Popup::menu(&f).show(|ui| {
        ui.set_min_width(150.0);
        for (i, n) in names.iter().enumerate() {
            if ui.selectable_label(win.tab == i, *n).clicked() {
                new_tab = Some(i);
            }
        }
        ui.separator();
        ui.label(RichText::new("Rarity").small().weak());
        for (i, (_, label)) in TIERS.iter().enumerate() {
            ui.checkbox(&mut win.tiers[i], *label);
        }
        if ui.small_button("Show all").clicked() {
            win.tiers = [true; 4];
        }
    });
    if let Some(t) = new_tab {
        apply_tab(win, t);
    }

    let list_top = ry + row_h + 18.0;
    rc(16.0, list_top, w - 16.0, h - 10.0)
}

/// Steam's round close button, sitting over the dialog's top right corner. True when clicked.
pub(super) fn close_circle(ui: &mut egui::Ui, full: Rect) -> bool {
    let c = egui::pos2(full.right() - 14.0, full.top() + 14.0);
    let r = ui.interact(Rect::from_center_size(c, vec2(48.0, 48.0)), egui::Id::new("desk_close"), Sense::click());
    let p = ui.painter();
    p.circle_filled(c, 24.0, Color32::from_gray(if r.hovered() { 96 } else { 66 }));
    p.circle_stroke(c, 24.0, Stroke::new(1.0_f32, Color32::from_gray(110)));
    let st = Stroke::new(2.0_f32, Color32::from_gray(225));
    p.line_segment([c + vec2(-9.0, -9.0), c + vec2(9.0, 9.0)], st);
    p.line_segment([c + vec2(-9.0, 9.0), c + vec2(9.0, -9.0)], st);
    r.clicked()
}

/// The dialog's background, as in Steam: the game's banner art, blurred, fading into Morpheus's own panel grey.
pub(super) fn backdrop(ui: &egui::Ui, full: Rect, art: Option<&std::path::Path>) {
    let base = pal().panel;
    let p = ui.painter();
    p.rect_filled(full, 4.0, base);
    let Some(soft) = art.and_then(|a| crate::ovfs::blurred_backdrop(a, 45, false)) else { return };
    let top = Rect::from_min_size(full.min, vec2(full.width(), full.height().min(if full.height() < 640.0 { 290.0 } else { 345.0 })));
    // the cached copy is 16:9: show its middle band, without squashing it
    let part = (top.height() / (full.width() * 9.0 / 16.0)).min(1.0);
    let uv = Rect::from_min_max(egui::pos2(0.0, (1.0 - part) / 2.0), egui::pos2(1.0, (1.0 + part) / 2.0));
    egui::Image::new(format!("file://{}", soft.display())).uv(uv).corner_radius(4.0).paint_at(ui, top);
    // a light dim at the top, solid by the list
    let mut mesh = egui::Mesh::default();
    for (at, alpha) in [(0.0, 60_u8), (0.45, 120), (0.75, 205), (1.0, 255)] {
        let y = top.top() + top.height() * at;
        let c = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), alpha);
        mesh.colored_vertex(egui::pos2(top.left(), y), c);
        mesh.colored_vertex(egui::pos2(top.right(), y), c);
    }
    for i in [0_u32, 2, 4] {
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i + 1, i + 3, i + 2);
    }
    p.add(Shape::mesh(mesh));
}

/// A section title: "UNLOCKED ACHIEVEMENTS (31)".
/// Once the list is scrolled, its top edge fades into the panel.
pub(super) fn top_fade(p: &egui::Painter, list: Rect, scrolled: f32) {
    let h = scrolled.min(28.0);
    if h < 1.0 {
        return;
    }
    let base = pal().panel;
    let mut mesh = egui::Mesh::default();
    for (y, color) in [(list.top(), base), (list.top() + h, Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 0))] {
        mesh.colored_vertex(egui::pos2(list.left(), y), color);
        mesh.colored_vertex(egui::pos2(list.right(), y), color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    p.add(Shape::mesh(mesh));
}

pub(super) fn section(ui: &mut egui::Ui, text: &str, k: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0 * k), Sense::hover());
    ui.painter().text(egui::pos2(r.left() + 8.0 * k, r.bottom() - 12.0 * k), Align2::LEFT_BOTTOM, text, FontId::proportional(12.5 * k), TEXT_DIM);
}

/// One Steam row: icon, name and description on the left; the unlock date and the globe with the share of
/// players on the right. `pin_ui` shows a pin on the locked ones (none show with it off). Returns
/// true when the pin was clicked.
pub(super) fn paint_row(ui: &mut egui::Ui, ctx: &egui::Context, rr: Rect, k: f32, row: &OvRow, selected: bool, hovered: bool, global: bool, pin_ui: bool) -> bool {
    let p = ui.painter().clone();
    if selected {
        p.rect_filled(rr, 3.0, Color32::from_white_alpha(20));
        p.rect_stroke(rr.shrink(1.0), 3.0, Stroke::new(1.5_f32, Color32::from_gray(0x9A)), StrokeKind::Inside);
    } else if hovered {
        p.rect_filled(rr, 3.0, Color32::from_white_alpha(9));
    }
    p.line_segment([rr.left_bottom() + vec2(0.0, -0.5), rr.right_bottom() + vec2(0.0, -0.5)], Stroke::new(1.0_f32, Color32::from_white_alpha(14)));

    let unlocked = row.is_unlocked();
    let side = 54.0 * k;
    let icon = Rect::from_min_size(egui::pos2(rr.left() + 16.0 * k, rr.center().y - side / 2.0), vec2(side, side));
    ach_tile(ui, icon, &OvRow { unlocked: Some(row.unlocked.unwrap_or(0)), ..row.clone() }, false);
    p.rect_stroke(icon, 2.0, Stroke::new(1.0_f32, Color32::from_gray(if unlocked { 0x5C } else { 0x34 })), StrokeKind::Inside);

    // right side, from the edge inwards: the share, then the date (or the pin)
    let edge = rr.right() - 16.0 * k;
    let mut limit = edge;
    if global {
        if let Some(v) = row.percent.filter(|_| !row.hidden) {
            let text = format!("{}%", trim_pct(v));
            let g = p.layout_no_wrap(text, bold_font(22.0 * k), TEXT_SUB);
            let tw = g.size().x;
            p.galley(egui::pos2(edge - tw, rr.center().y - g.size().y / 2.0), g, TEXT_SUB);
            paint_globe(&p, egui::pos2(edge - tw - 17.0 * k, rr.center().y), 8.5 * k, Color32::from_gray(0x9A));
        }
        limit = edge - 124.0 * k;
    }
    // Steam's counter of a locked achievement: "5 / 10" over a thin bar
    if let (Some((now, goal)), None) = (row.progress.filter(|(_, g)| *g > 0), row.unlocked) {
        let bar = Rect::from_min_max(egui::pos2(limit - 216.0 * k, rr.center().y + 7.0 * k), egui::pos2(limit - 16.0 * k, rr.center().y + 13.0 * k));
        p.rect_filled(bar, 2.0, TRACK);
        let frac = (now as f32 / goal as f32).clamp(0.0, 1.0);
        if now > 0 {
            p.rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * frac).max(3.0), bar.height())), 2.0, ACCENT);
        }
        p.text(egui::pos2(bar.right(), bar.top() - 7.0 * k), Align2::RIGHT_CENTER, format!("{now} / {goal}"), FontId::proportional(12.5 * k), TEXT_DIM);
        limit -= 232.0 * k;
    }
    let mut pin_hit = false;
    if let Some(ts) = row.unlocked {
        let text = if ts == 0 { "Unlocked".to_string() } else { format!("Unlocked {}", achievements::steam_datetime(ts)) };
        let tw = text_w(&p, &text, 13.0 * k);
        p.text(egui::pos2(limit - 20.0 * k, rr.center().y), Align2::RIGHT_CENTER, text, FontId::proportional(13.0 * k), TEXT_DIM);
        limit -= 20.0 * k + tw;
    } else if pin_ui {
        let pin_r = Rect::from_center_size(egui::pos2(limit - 34.0 * k, rr.center().y), vec2(34.0 * k, 34.0 * k));
        let pr = ui.interact(pin_r, egui::Id::new(("deskpin", row.id.as_str())), Sense::click());
        let col = if row.pinned { GOLD } else if pr.hovered() || selected { Color32::from_rgb(214, 214, 214) } else { Color32::from_gray(0x78) };
        paint_pin(&p, pin_r.center(), row.pinned, col);
        if pr.clicked() {
            pin_hit = true;
        }
        pr.on_hover_text(if row.pinned { "Unpin" } else { "Pin to the overlay" });
        limit -= 44.0 * k;
    }

    // name and description, cut at the right block
    let tx = icon.right() + 8.0 * k;
    let clip = p.with_clip_rect(Rect::from_min_max(egui::pos2(tx, rr.top()), egui::pos2((limit - 16.0 * k).max(tx + 20.0), rr.bottom())));
    clip.text(egui::pos2(tx, rr.center().y - 11.0 * k), Align2::LEFT_CENTER, row.shown_name(), bold_font(15.5 * k), TEXT);
    clip.text(egui::pos2(tx, rr.center().y + 12.0 * k), Align2::LEFT_CENTER, row.shown_desc(), FontId::proportional(13.5 * k), Color32::from_gray(0xB4));
    let _ = ctx;
    pin_hit
}

/// The list: sections and rows. `rows` are the unlocked ones first, then the locked ones, then the hidden
/// locked ones (question-mark rows; a double click reveals one). Returns the row whose pin was clicked.
pub(super) fn list(ui: &mut egui::Ui, ctx: &egui::Context, win: &mut AchWin, rows: &[(&achievements::Def, Option<u64>)], pins: &std::collections::BTreeSet<String>, progress: Option<&std::collections::BTreeMap<String, (u64, u64)>>) -> Option<usize> {
    let scroll = std::mem::take(&mut win.scroll);
    let (global, pin_ui, sel, pad) = (win.global, win.pin_mode, win.sel, win.pad && win.bar.is_none());
    let n_unl = rows.iter().filter(|r| r.1.is_some()).count();
    let n_hid = rows.iter().filter(|(d, t)| d.hidden && t.is_none()).count();
    let n_plain = rows.len() - n_unl - n_hid;
    let mut revealed = std::mem::take(&mut win.revealed);
    let mut pin_click: Option<usize> = None;
    let mut clicked: Option<usize> = None;
    let mut area = egui::ScrollArea::vertical().id_salt("ach_desk_list").auto_shrink([false, false]);
    if scroll && sel == 0 {
        area = area.vertical_scroll_offset(0.0); // the very top, heading included
    }
    let shown = area.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, (d, t)) in rows.iter().enumerate() {
            if i == 0 {
                section(ui, &format!("UNLOCKED ACHIEVEMENTS ({n_unl})"), 1.0);
            }
            if i == n_unl && n_plain > 0 {
                section(ui, &format!("LOCKED ACHIEVEMENTS ({n_plain})"), 1.0);
            }
            if i == n_unl + n_plain && n_hid > 0 {
                section(ui, &format!("HIDDEN ACHIEVEMENTS ({n_hid})"), 1.0);
            }
            let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, ROW_H), Sense::click());
            if scroll && sel > 0 && i == sel {
                ui.scroll_to_rect(rr, Some(Align::Center));
            }
            if !ui.is_rect_visible(rr) {
                continue;
            }
            let up = d.id.to_ascii_uppercase();
            let mut row = OvRow::from_def(d, *t, pins.contains(&up), revealed.contains(&up));
            if t.is_none() {
                row.progress = progress.and_then(|m| m.get(&d.id.to_ascii_uppercase()).copied());
            }
            if paint_row(ui, ctx, rr, 1.0, &row, pad && i == sel, resp.hovered(), global, pin_ui) {
                pin_click = Some(i);
            }
            let hideable = d.hidden && t.is_none();
            if hideable && resp.double_clicked() {
                // reveal it, or put the question mark back
                if !revealed.remove(&up) {
                    revealed.insert(up.clone());
                }
            } else if resp.clicked() && pin_click.is_none() {
                if pin_ui && t.is_none() && !hideable {
                    pin_click = Some(i); // with Pin Achievements on, a click on a locked row pins it
                } else {
                    clicked = Some(i);
                }
            }
        }
        ui.add_space(16.0);
    });
    top_fade(ui.painter(), shown.inner_rect, shown.state.offset.y);
    win.revealed = revealed;
    if let Some(i) = clicked {
        win.sel = i;
        win.pad = false;
    }
    pin_click
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_read_like_steam() {
        assert_eq!(hours_text(Duration::from_secs(0)), "");
        assert_eq!(hours_text(Duration::from_secs(90)), "1 minutes");
        assert_eq!(hours_text(Duration::from_secs(1_800)), "30 minutes");
        assert_eq!(hours_text(Duration::from_secs(103_320)), "28.7 hours");
    }

    #[test]
    fn desktop_window_paints_without_panicking() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let defs: Vec<achievements::Def> = (0..6)
            .map(|i| achievements::Def { id: format!("A{i}"), name: format!("Achievement number {i} with a rather long name to be cut"), desc: "Defeat the Saw and the Crusher, and then keep going until the text has to be cut off somewhere".into(), hidden: i >= 4, icon: String::new(), percent: if i == 3 { None } else { Some(2.5 + i as f32 * 9.0) } })
            .collect();
        let rows: Vec<(&achievements::Def, Option<u64>)> = vec![(&defs[0], Some(1_700_000_000)), (&defs[1], Some(0)), (&defs[2], None), (&defs[3], None)];
        let pins = std::collections::BTreeSet::from(["A2".to_string()]);
        for size in [vec2(1240.0, 900.0), vec2(640.0, 480.0)] {
            let mut win = AchWin::new("key".into());
            win.pin_mode = true;
            let _ = ctx.run(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let head = Head { name: "Phantom Blade Zero but with a really very long title that cannot fit", cover: None, playtime: "28.7 hours".into(), done: 2, total: 6 };
                    let list_r = top(ui, ctx, &mut win, ui.max_rect(), &head);
                    assert!(list_r.top() > 200.0 && list_r.height() > 0.0 || size.y < 600.0);
                    let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(list_r).layout(Layout::top_down(Align::Min)));
                    win.scroll = true;
                    win.sel = 2;
                    let prog = std::collections::BTreeMap::from([("A2".to_string(), (5u64, 10u64))]);
                    let _ = list(&mut lui, ctx, &mut win, &rows, &pins, Some(&prog));
                });
            });
        }
    }

    #[test]
    fn overlay_rows_paint_without_panicking() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let row = |unlocked: Option<u64>, percent: Option<f32>, hidden: bool, pinned: bool| OvRow { id: "A".into(), name: "A very long achievement name that has to be cut off somewhere".into(), desc: "A long description".into(), icon: String::new(), unlocked, percent, pinned, hidden, progress: None };
        let rows = [row(Some(1_700_000_000), Some(2.5), false, false), row(None, Some(95.0), false, true), row(None, None, true, false)];
        let _ = ctx.run(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0))), ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for (i, r) in rows.iter().enumerate() {
                    let rr = Rect::from_min_size(egui::pos2(100.0, 100.0 + 90.0 * i as f32), vec2(1200.0, ROW_H));
                    paint_row(ui, ctx, rr, 1.0, r, i == 1, i == 0, true, true);
                    paint_row(ui, ctx, rr, 0.6, r, false, false, false, false);
                }
            });
        });
    }
}
