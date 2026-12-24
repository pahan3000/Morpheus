//! "Choose cover" / "Choose background": a window of SteamGridDB pictures for one game, opened by
//! right-clicking the cover or the banner on the details page (like Playnite's cover chooser).
//!
//! The pictures of the first page are listed in the background, their thumbnails are downloaded a few at a
//! time and drawn as they arrive, "Load more" asks for the next page. Select (or a double click) downloads the
//! full picture and keeps it as the game's cover / banner; it wins over every automatic source.

use super::*;
use crate::sgdb::{self, Choice, Kind};
use std::sync::mpsc;

pub struct Pick {
    pub key: String,
    pub name: String,
    pub appid: u32,
    pub kind: Kind,
    items: Vec<Choice>,
    page: u32,
    more: bool,
    error: Option<String>,
    selected: Option<usize>,
    listing: Option<mpsc::Receiver<Result<Vec<Choice>, String>>>,
    applying: Option<mpsc::Receiver<Result<std::path::PathBuf, String>>>,
}

impl Pick {
    pub fn new(key: String, name: String, appid: u32, kind: Kind) -> Pick {
        Pick { key, name, appid, kind, items: Vec::new(), page: 0, more: true, error: None, selected: None, listing: None, applying: None }
    }

    /// Asks for the next page (nothing while one is on its way).
    fn load_page(&mut self, ctx: &egui::Context, api_key: &str) {
        if self.listing.is_some() || !self.more {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (api, appid, name, kind, page, key) = (api_key.to_string(), self.appid, self.name.clone(), self.kind, self.page, self.key.clone());
        let c = ctx.clone();
        std::thread::spawn(move || {
            let r = sgdb::list(&api, appid, &name, kind, page);
            if let Ok(items) = &r {
                let c2 = c.clone();
                sgdb::spawn_thumbs(&key, kind, items.clone(), move || c2.request_repaint());
            }
            let _ = tx.send(r);
            c.request_repaint();
        });
        self.listing = Some(rx);
    }
}

fn open_uri(p: &std::path::Path) -> String {
    format!("file://{}", p.display())
}

impl App {
    /// Opens the chooser for `entry` (needs the SteamGridDB key from Settings).
    pub(super) fn open_art_pick(&mut self, entry: &Entry, kind: Kind) {
        let appid = match entry {
            Entry::Steam(g) => g.appid,
            Entry::Local(g) => g.meta.steam_appid,
        };
        self.art_pick = Some(Pick::new(entry.key(), entry.name().to_string(), appid, kind));
    }

    /// What the user picked for a game, cached (the disk is looked at again after a pick or a reset).
    pub(super) fn chosen_art(&self, key: &str) -> (Option<std::path::PathBuf>, Option<std::path::PathBuf>) {
        self.art_chosen.borrow_mut().entry(key.to_string()).or_insert_with_key(|k| sgdb::chosen(k)).clone()
    }

    /// The right-click menu of the cover (`Kind::Cover`) or the banner (`Kind::Hero`).
    pub(super) fn art_menu(&mut self, ui: &mut egui::Ui, entry: &Entry, kind: Kind) {
        let has_key = !self.settings.data.sgdb_key.trim().is_empty();
        let label = if kind == Kind::Cover { "Choose cover\u{2026}" } else { "Choose background\u{2026}" };
        if ui.add_enabled(has_key, egui::Button::new(label)).on_disabled_hover_text("Add a SteamGridDB API key in Settings first").clicked() {
            self.open_art_pick(entry, kind);
            ui.close();
        }
        let (c, h) = self.chosen_art(&entry.key());
        if (if kind == Kind::Cover { c } else { h }).is_some() && ui.button("Reset to default").clicked() {
            sgdb::reset_chosen(&entry.key(), kind);
            self.art_chosen.borrow_mut().remove(&entry.key());
            ui.close();
        }
    }

    pub(super) fn art_pick_window(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.art_pick.take() else { return };
        let api_key = self.settings.data.sgdb_key.trim().to_string();
        if api_key.is_empty() {
            return;
        }
        if p.page == 0 && p.listing.is_none() && p.items.is_empty() && p.error.is_none() {
            p.load_page(ctx, &api_key);
        }
        // A finished listing.
        if let Some(rx) = &p.listing {
            if let Ok(r) = rx.try_recv() {
                p.listing = None;
                match r {
                    Ok(items) => {
                        p.more = items.len() >= 50;
                        p.page += 1;
                        let known: std::collections::HashSet<u64> = p.items.iter().map(|c| c.id).collect();
                        p.items.extend(items.into_iter().filter(|c| !known.contains(&c.id)));
                    }
                    Err(e) => p.error = Some(e),
                }
            }
        }
        // A finished download of the chosen picture.
        let mut done = false;
        if let Some(rx) = &p.applying {
            if let Ok(r) = rx.try_recv() {
                p.applying = None;
                match r {
                    Ok(_) => {
                        self.art_chosen.borrow_mut().remove(&p.key);
                        done = true;
                    }
                    Err(e) => p.error = Some(e),
                }
            }
        }
        if done {
            ctx.request_repaint();
            return;
        }

        let covers = p.kind == Kind::Cover;
        let (cols, cell) = if covers { (3, vec2(240.0, 190.0)) } else { (2, vec2(330.0, 110.0)) };
        let thumb = if covers { vec2(120.0, 180.0) } else { vec2(318.0, 100.0) };
        let title = if covers { "Choose cover" } else { "Choose background" };
        let mut open = true;
        let (mut select, mut cancel, mut more) = (false, false, false);
        let busy = p.applying.is_some();
        egui::Window::new(title).open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(cell.x * cols as f32 + 30.0);
            if let Some(e) = &p.error {
                ui.colored_label(Color32::from_rgb(230, 120, 110), e);
            }
            egui::ScrollArea::vertical().max_height(520.0).auto_shrink([false, false]).show(ui, |ui| {
                if p.items.is_empty() {
                    ui.add_space(20.0);
                    if p.listing.is_some() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Asking SteamGridDB\u{2026}");
                        });
                    } else if p.error.is_none() {
                        ui.label("SteamGridDB has nothing for this game.");
                    }
                }
                let mut clicked: Option<usize> = None;
                let mut double: Option<usize> = None;
                egui::Grid::new("art_pick_grid").spacing([6.0, 6.0]).show(ui, |ui| {
                    for (i, c) in p.items.iter().enumerate() {
                        let (rect, resp) = ui.allocate_exact_size(cell, Sense::click());
                        ui.painter().rect_filled(rect, 2.0, Color32::from_gray(26));
                        let tp = sgdb::thumb_path(&p.key, p.kind, c);
                        let inner = Rect::from_center_size(rect.center(), thumb);
                        if tp.is_file() {
                            egui::Image::new(open_uri(&tp)).fit_to_exact_size(thumb).paint_at(ui, inner);
                        } else {
                            ui.put(Rect::from_center_size(rect.center(), vec2(20.0, 20.0)), egui::Spinner::new());
                        }
                        if p.selected == Some(i) {
                            ui.painter().rect_stroke(rect.shrink(1.0), 2.0, egui::Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Inside);
                        } else if resp.hovered() {
                            ui.painter().rect_stroke(rect.shrink(1.0), 2.0, egui::Stroke::new(1.0, Color32::from_gray(120)), egui::StrokeKind::Inside);
                        }
                        let tip = if c.author.is_empty() { format!("{}\u{d7}{}", c.width, c.height) } else { format!("{}\u{d7}{} by {}", c.width, c.height, c.author) };
                        let resp = resp.on_hover_text(tip);
                        if resp.clicked() {
                            clicked = Some(i);
                        }
                        if resp.double_clicked() {
                            double = Some(i);
                        }
                        if (i + 1) % cols == 0 {
                            ui.end_row();
                        }
                    }
                });
                if let Some(i) = clicked {
                    p.selected = Some(i);
                }
                if let Some(i) = double {
                    p.selected = Some(i);
                    select = true;
                }
                ui.add_space(6.0);
                if p.more && !p.items.is_empty() {
                    ui.horizontal(|ui| {
                        if ui.add_enabled(p.listing.is_none(), egui::Button::new("Load more")).clicked() {
                            more = true;
                        }
                        if p.listing.is_some() {
                            ui.spinner();
                        }
                    });
                }
    follow_focus(ui);
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                    if ui.add_enabled(p.selected.is_some() && !busy, egui::Button::new("Select")).clicked() {
                        select = true;
                    }
                    if busy {
                        ui.spinner();
                    }
                });
            });
        });
        if more {
            p.load_page(ctx, &api_key);
        }
        if select && !busy {
            if let Some(c) = p.selected.and_then(|i| p.items.get(i)).cloned() {
                let (tx, rx) = mpsc::channel();
                let (key, kind, c2) = (p.key.clone(), p.kind, ctx.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(sgdb::choose(&key, kind, &c));
                    c2.request_repaint();
                });
                p.applying = Some(rx);
                p.error = None;
            }
        }
        if open && !cancel {
            if p.listing.is_some() || p.applying.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
            self.art_pick = Some(p);
        }
    }
}
