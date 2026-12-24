//! The details page's "Your rating / Status / Notes" strip, ported from the ThemeExtras Playnite extension's
//! settable-property controls (`ThemeExtras_UserRating`, `ThemeExtras_SettableCompletionStatus`, notes) and its
//! source banner (`ThemeExtras_Banner`, here a chip with where the game comes from and its platform).
//!
//! Everything is kept by `crate::extras`; this file only draws it and passes the changes on.

use super::*;
use crate::extras;

const STAR: f32 = 24.0;
const GOLD: Color32 = Color32::from_rgb(0xF5, 0xC5, 0x18);

/// Draws one star at `rect`: `fill` is 0.0 (empty), 0.5 (left half) or 1.0 (full).
fn paint_star(ui: &egui::Ui, rect: Rect, fill: f32, preview: bool) {
    let dim = Color32::from_white_alpha(55);
    let lit = if preview { GOLD.gamma_multiply(0.7) } else { GOLD };
    let font = FontId::proportional(STAR - 2.0);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, "★", font.clone(), dim);
    if fill > 0.0 {
        let clip = if fill >= 1.0 { rect } else { Rect::from_min_max(rect.min, egui::pos2(rect.center().x, rect.max.y)) };
        ui.painter().with_clip_rect(clip).text(rect.center(), Align2::CENTER_CENTER, "★", font, lit);
    }
}

/// The five-star bar. Left half of a star = half a star. Returns the new score when it was changed.
fn star_bar(ui: &mut egui::Ui, current: Option<u8>) -> Option<Option<u8>> {
    let (rect, resp) = ui.allocate_exact_size(vec2(STAR * 5.0, STAR), Sense::click());
    let hover_halves = resp.hover_pos().map(|p| (((p.x - rect.left()) / (STAR / 2.0)).ceil() as i32).clamp(1, 10) as u8);
    let shown = hover_halves.unwrap_or_else(|| extras::halves(current));
    for i in 0..5u8 {
        let r = Rect::from_min_size(rect.min + vec2(i as f32 * STAR, 0.0), vec2(STAR, STAR));
        let fill = match shown.saturating_sub(i * 2) {
            0 => 0.0,
            1 => 0.5,
            _ => 1.0,
        };
        paint_star(ui, r, fill, hover_halves.is_some());
    }
    if resp.has_focus() {
        focus_rim(ui.painter(), rect, 3.0);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Click to rate (left half = half a star), click the same rating again to clear it");
    if resp.clicked() {
        let h = hover_halves.unwrap_or(0);
        return Some(extras::after_click(current, h));
    }
    None
}

/// The strip. `source` / `platform` fill the banner chip.
pub fn show(ui: &mut egui::Ui, key: &str, source: &str, platform: &str) {
    let mut cur = extras::get(key);
    egui::Frame::NONE.fill(Color32::from_white_alpha(9)).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            ui.label(RichText::new("YOUR RATING").size(12.5).color(pal().text_dim));
            if let Some(new) = star_bar(ui, cur.score) {
                extras::set_score(key, new);
                cur.score = new;
            }
            let txt = match cur.score {
                Some(s) => format!("{}", s),
                None => "—".to_string(),
            };
            ui.label(RichText::new(txt).size(14.0).color(pal().text));

            ui.add_space(26.0);
            ui.label(RichText::new("STATUS").size(12.5).color(pal().text_dim));
            let mut pick: Option<&str> = None;
            egui::ComboBox::from_id_salt(("extras_status", key)).selected_text(cur.status_or_default().to_string()).show_ui(ui, |ui| {
                for s in extras::STATUSES {
                    if ui.selectable_label(cur.status_or_default() == s, s).clicked() {
                        pick = Some(s);
                    }
                }
            });
            if let Some(s) = pick {
                extras::set_status(key, s);
            }

            // the banner: where the game comes from, and for emulated games the system it runs on
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if platform.is_empty() || platform == crate::grouping::DEFAULT_PLATFORM { source.to_string() } else { format!("{source} · {platform}") };
                egui::Frame::NONE.fill(Color32::from_black_alpha(0x55)).corner_radius(3.0).inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
                    ui.label(RichText::new(label).size(13.0).color(pal().text));
                });
            });
        });
        ui.add_space(8.0);
        ui.label(RichText::new("NOTES").size(12.5).color(pal().text_dim));
        ui.add_space(4.0);
        let mut notes = cur.notes.clone();
        let resp = ui.add(
            egui::TextEdit::multiline(&mut notes)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("Your notes about this game"),
        );
        if resp.changed() {
            extras::set_notes(key, &notes);
        }
    });
}
