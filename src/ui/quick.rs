//! The search window, like Playnite's: opened by the magnifier in the top bar. It lists EVERY game (the
//! filters, "hidden" and the library's own search box don't apply here), newest played first, and narrows
//! the list as you type.
//!
//! Up / Down move, Enter goes to the game's details, Ctrl+Enter plays it, Esc closes, F1 shows the keys.

use super::*;

const ROW_H: f32 = 56.0;
const LIST_H: f32 = 420.0;

fn quick_id() -> egui::Id {
    egui::Id::new("morpheus-quick-search")
}

/// How well `name` fits the typed words: None = no match, lower = better.
fn rank(name: &str, words: &[&str]) -> Option<u8> {
    let lower = name.to_lowercase();
    if words.is_empty() {
        return Some(0);
    }
    if !words.iter().all(|w| lower.contains(w)) {
        return None;
    }
    let first = words[0];
    Some(if lower.starts_with(first) {
        0
    } else if lower.split(|c: char| !c.is_alphanumeric()).any(|p| p.starts_with(first)) {
        1
    } else {
        2
    })
}

impl App {
    pub(super) fn open_quick_search(&mut self) {
        self.quick_open = true;
        self.quick_text.clear();
        self.quick_sel = 0;
        self.quick_help = false;
        self.quick_focus = true;
    }

    pub(super) fn quick_search_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !self.quick_open {
            return;
        }
        // Keys first, so the text box doesn't swallow them.
        let (esc, down, up, _, _, f1) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                false,
                false,
                i.consume_key(egui::Modifiers::NONE, egui::Key::F1),
            )
        });
        let ctrl_enter = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        let enter = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        if esc {
            self.quick_open = false;
            return;
        }
        if f1 {
            self.quick_help = !self.quick_help;
        }
        let mut text = std::mem::take(&mut self.quick_text);
        let words_owned = text.trim().to_lowercase();
        let words: Vec<&str> = words_owned.split_whitespace().collect();
        // Every game in the library, whatever the filters say.
        let mut hits: Vec<(u8, std::cmp::Reverse<u64>, String, usize)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| rank(e.name(), &words).map(|r| (r, std::cmp::Reverse(crate::playtime::last_played(&e.key())), e.name().to_lowercase(), i)))
            .collect();
        hits.sort();
        let idx: Vec<usize> = hits.into_iter().map(|h| h.3).collect();
        let n = idx.len();
        let mut sel = self.quick_sel.min(n.saturating_sub(1));
        let mut moved = false;
        if down && sel + 1 < n {
            sel += 1;
            moved = true;
        }
        if up && sel > 0 {
            sel -= 1;
            moved = true;
        }
        let screen = ctx.content_rect();
        let width = (screen.width() - 40.0).clamp(320.0, 720.0);
        let mut go: Option<(String, bool)> = None; // key, play
        let mut close = false;
        let mut open_settings = false;
        let mut typed = false;
        let want_off = moved.then(|| {
            let top = sel as f32 * ROW_H;
            if top < self.quick_scroll {
                top
            } else if top + ROW_H > self.quick_scroll + self.quick_view {
                top + ROW_H - self.quick_view
            } else {
                self.quick_scroll
            }
        });
        let mut scroll_out = (self.quick_scroll, self.quick_view);
        let owned: Vec<Entry> = idx.iter().map(|&i| self.entries[i].clone()).collect();
        let pos = egui::pos2(screen.center().x - width / 2.0, screen.top() + (screen.height() * 0.2).max(70.0));
        let focus = std::mem::take(&mut self.quick_focus);
        let mut help = self.quick_help;
        let area = egui::Area::new(quick_id()).order(egui::Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
            egui::Frame::NONE.fill(Color32::from_rgb(0x0B, 0x0B, 0x0B)).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                ui.set_width(width - 24.0);
                ui.spacing_mut().button_padding = vec2(14.0, 6.0);
                ui.spacing_mut().interact_size.y = 30.0;
                ui.spacing_mut().item_spacing.x = 8.0;
                let cur = owned.get(sel);
                ui.horizontal(|ui| {
                    let right = 340.0;
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut text)
                            .id(quick_id().with("text"))
                            .hint_text("Start typing to search for games... [F1] for help")
                            .desired_width((ui.available_width() - right).max(120.0))
                            .margin(egui::Margin::symmetric(6, 6)),
                    );
                    if focus {
                        r.request_focus();
                    }
                    typed = r.changed();
                    if ui.add_enabled(cur.is_some(), egui::Button::new("Go to details")).clicked() {
                        go = cur.map(|e| (e.key(), false));
                    }
                    if ui.add_enabled(cur.is_some(), egui::Button::new("Play")).clicked() {
                        go = cur.map(|e| (e.key(), true));
                    }
                    let menu = ui.add_enabled(cur.is_some(), egui::Button::new("☰"));
                    if let Some(e) = cur {
                        let key = e.key();
                        let state = self.run_state(e);
                        egui::Popup::menu(&menu).show(|ui| self.game_menu(ui, e, &key, state, actions));
                    }
                    if ui.add(egui::Button::new(RichText::new("i").size(20.0).strong()).frame(false)).on_hover_text("Keys").clicked() {
                        help = !help;
                    }
                    if ui.add(egui::Button::new(RichText::new("⚙").size(20.0)).frame(false)).on_hover_text("Settings").clicked() {
                        open_settings = true;
                    }
                });
                if help {
                    ui.add_space(6.0);
                }
                ui.add_space(10.0);
                if owned.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new("No game matches.").weak());
                    return;
                }
                let mut area = {
                    // the height is set outright: left to itself the list stays as short as it was last frame
                    let h = (owned.len() as f32 * ROW_H).min(LIST_H.min(screen.height() * 0.6)).max(ROW_H);
                    egui::ScrollArea::vertical().auto_shrink([false, true]).min_scrolled_height(h).max_height(h)
                };
                if let Some(o) = want_off {
                    area = area.vertical_scroll_offset(o);
                }
                let out = area.show_rows(ui, ROW_H, owned.len(), |ui, range| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    for i in range {
                        let e = &owned[i];
                        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
                        let resp = ui.interact(rect, quick_id().with(i), Sense::click());
                        if i == sel {
                            ui.painter().rect_filled(rect, 0.0, Color32::from_gray(0x26));
                        } else if resp.hovered() {
                            ui.painter().rect_filled(rect, 0.0, Color32::from_gray(0x17));
                        }
                        if resp.clicked() {
                            sel = i;
                        }
                        if resp.double_clicked() {
                            go = Some((e.key(), false));
                        }
                        let icon = Rect::from_center_size(rect.left_center() + vec2(26.0, 0.0), vec2(36.0, 36.0));
                        let cover = self.art(e).0;
                        self.want_art(e);
                        if !cover.is_some_and(|p| paint_image_fill(ui, icon, &p, vec2(0.5, 0.12))) {
                            ui.painter().rect_filled(icon, 2.0, placeholder_color(e.name()));
                            let initial: String = e.name().chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                            ui.painter().text(icon.center(), Align2::CENTER_CENTER, initial, bold_font(16.0), Color32::WHITE);
                        }
                        let x = rect.left() + 56.0;
                        let total = crate::playtime::total(&e.key());
                        let played = if total.as_secs() < 60 { "Not Played".to_string() } else { format!("Played - {}", crate::playtime::summary_text(total)) };
                        let clip = ui.painter().with_clip_rect(Rect::from_min_max(egui::pos2(x, rect.top()), rect.right_bottom()));
                        clip.text(egui::pos2(x, rect.center().y - 11.0), Align2::LEFT_CENTER, e.name(), bold_font(15.0), Color32::WHITE);
                        clip.text(egui::pos2(x, rect.center().y + 11.0), Align2::LEFT_CENTER, format!("{played}  -  {}", e.platform()), FontId::proportional(13.5), pal().text_dim);
                        if matches!(e, Entry::Steam(_)) {
                            let w = ui.painter().layout_no_wrap(e.name().to_string(), bold_font(15.0), Color32::WHITE).size().x;
                            clip.text(egui::pos2(x + w + 8.0, rect.center().y - 11.0), Align2::LEFT_CENTER, '\u{f1b6}', FontId::new(14.0, egui::FontFamily::Name("fa-brands".into())), pal().text_dim);
                        }
                    }
    follow_focus(ui);
            });
                scroll_out = (out.state.offset.y, out.inner_rect.height());
            });
        });
        if typed {
            sel = 0;
        }
        self.quick_text = text;
        self.quick_help = help;
        self.quick_sel = sel;
        self.quick_scroll = scroll_out.0;
        self.quick_view = scroll_out.1.max(ROW_H);
        if go.is_none() {
            if let Some(e) = owned.get(sel) {
                if ctrl_enter {
                    go = Some((e.key(), true));
                } else if enter {
                    go = Some((e.key(), false));
                }
            }
        }
        // a click outside the window closes it
        let rect = area.response.rect;
        // (only a click on the main window; a menu opened from here lives in a layer above it)
        let outside = ctx.input(|i| i.pointer.any_pressed()).then(|| ctx.input(|i| i.pointer.interact_pos())).flatten().is_some_and(|p| !rect.contains(p) && ctx.layer_id_at(p).is_none_or(|l| l.order < egui::Order::Foreground));
        if outside {
            close = true;
        }
        if open_settings {
            close = true;
            actions.push(Action::OpenSettings);
        }
        if let Some((key, play)) = go {
            close = true;
            self.scroll_to = Some(key.clone());
            actions.push(Action::Select(key.clone()));
            if play {
                actions.push(Action::Launch(key));
            }
        }
        if close {
            self.quick_open = false;
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::rank;

    #[test]
    fn ranks_prefix_before_word_before_inside() {
        assert_eq!(rank("Dynasty Warriors", &["dyn"]), Some(0));
        assert_eq!(rank("The Legend of Zelda", &["leg"]), Some(1));
        assert_eq!(rank("Castlevania", &["vania"]), Some(2));
        assert_eq!(rank("Max Payne", &["zelda"]), None);
        assert_eq!(rank("Max Payne", &[]), Some(0));
        assert_eq!(rank("Dynasty Warriors 3", &["war", "dyn"]), Some(1));
    }
}
