//! Settings → Sidebar: whether and where it shows, which buttons it has and in what order, and the user's own
//! programs and shortcuts.

use super::*;
use crate::railitems::{self, Custom};

impl App {
    /// The whole tab. True when something changed.
    pub(super) fn sidebar_settings(&mut self, ui: &mut egui::Ui) -> bool {
        let s = &mut self.settings.data;
        let mut changed = toggle_row(ui, &mut s.show_rail, "Show the sidebar").changed();
        ui.horizontal(|ui| {
            ui.label("Position");
            for (i, name) in ["Left", "Top", "Right", "Bottom"].iter().enumerate() {
                changed |= ui.radio_value(&mut s.rail_pos, i as u8, *name).changed();
            }
        });

        ui.add_space(8.0);
        ui.label(RichText::new("Buttons").strong());
        let flat = s.rail_pos == 1 || s.rail_pos == 3;
        let mut order = railitems::order(&s.rail_order, &s.rail_custom, flat);
        let mut moved: Option<(usize, usize)> = None;
        let mut remove: Option<String> = None;
        let last = order.len().saturating_sub(1);
        for (i, key) in order.iter().enumerate() {
            ui.push_id(key, |ui| {
                ui.horizontal(|ui| {
                    if ui.add_enabled(i > 0, egui::Button::new("⬆")).on_hover_text("Move up").clicked() {
                        moved = Some((i, i - 1));
                    }
                    if ui.add_enabled(i < last, egui::Button::new("⬇")).on_hover_text("Move down").clicked() {
                        moved = Some((i, i + 1));
                    }
                    let mut shown = !s.rail_hidden.contains(key);
                    let name = match railitems::BUILTIN.iter().find(|b| b.0 == key) {
                        Some(b) => b.1.to_string(),
                        None => s.rail_custom.iter().find(|c| c.id == *key).map(|c| c.name.clone()).unwrap_or_default(),
                    };
                    // Library stays: it is the way back from the other pages.
                    if ui.add_enabled(key != "library", egui::Checkbox::new(&mut shown, name)).changed() {
                        if shown {
                            s.rail_hidden.retain(|k| k != key);
                        } else {
                            s.rail_hidden.push(key.clone());
                        }
                        changed = true;
                    }
                });
            });
        }
        if let Some((a, b)) = moved {
            order.swap(a, b);
            s.rail_order = order;
            changed = true;
        }

        ui.add_space(10.0);
        ui.separator();
        ui.label(RichText::new("Your programs and shortcuts").strong());
        let mut add: Option<(String, String)> = None;
        ui.horizontal_wrapped(|ui| {
            let apps_id = egui::Id::new("rail-installed-apps");
            let open = ui.data(|d| d.get_temp::<std::sync::Arc<Vec<(String, std::path::PathBuf)>>>(apps_id)).is_some();
            if ui.button(if open { "Hide installed apps" } else { "Add installed app…" }).clicked() {
                ui.data_mut(|d| {
                    if open {
                        d.remove::<std::sync::Arc<Vec<(String, std::path::PathBuf)>>>(apps_id);
                    } else {
                        d.insert_temp(apps_id, std::sync::Arc::new(railitems::installed_apps()));
                    }
                });
            }
            for (label, folder) in [("Add program or file…", false), ("Add folder…", true)] {
                if ui.button(label).clicked()
                    && let Some(p) = pick_path(folder, "Add to the sidebar")
                {
                    let path = std::path::Path::new(&p);
                    let name = crate::shortcut::resolve(path)
                        .filter(|_| crate::shortcut::is_shortcut(path))
                        .map(|g| g.name)
                        .or_else(|| path.file_stem().map(|n| n.to_string_lossy().into_owned()))
                        .unwrap_or_else(|| p.clone());
                    add = Some((name, p));
                }
            }
            if ui.button("Add link or command").on_hover_text("Type a web address, steam:// link or command yourself").clicked() {
                add = Some(("New shortcut".into(), String::new()));
            }
        });
        if let Some(apps) = ui.data(|d| d.get_temp::<std::sync::Arc<Vec<(String, std::path::PathBuf)>>>(egui::Id::new("rail-installed-apps"))) {
            let filter_id = egui::Id::new("rail-app-filter");
            let mut filter = ui.data(|d| d.get_temp::<String>(filter_id)).unwrap_or_default();
            ui.add(egui::TextEdit::singleline(&mut filter).hint_text("Search installed apps").desired_width(280.0));
            let want = filter.to_lowercase();
            ui.data_mut(|d| d.insert_temp(filter_id, filter));
            egui::ScrollArea::vertical().id_salt("rail-app-list").max_height(220.0).show(ui, |ui| {
                if apps.is_empty() {
                    ui.label(RichText::new("No applications found").weak());
                }
                for (name, path) in apps.iter().filter(|a| a.0.to_lowercase().contains(&want)) {
                    let p = path.to_string_lossy();
                    let have = s.rail_custom.iter().any(|c| c.target == p);
                    if ui.add_enabled(!have, egui::Button::new(name)).clicked() {
                        add = Some((name.clone(), p.into_owned()));
                    }
                }
            });
        }

        for c in &mut s.rail_custom {
            ui.add_space(8.0);
            ui.push_id(c.id.clone(), |ui| {
                egui::Grid::new("rail-custom").num_columns(2).show(ui, |ui| {
                    let width = (ui.available_width() - 200.0).clamp(140.0, 420.0);
                    ui.label("Name");
                    ui.horizontal(|ui| {
                        changed |= ui.add(egui::TextEdit::singleline(&mut c.name).desired_width(width)).changed();
                        if ui.button("Remove").clicked() {
                            remove = Some(c.id.clone());
                        }
                        if ui.button("Test").on_hover_text("Open it now").clicked()
                            && let Err(e) = railitems::open(c)
                        {
                            self.toast = Some((e, Instant::now()));
                        }
                    });
                    ui.end_row();
                    for (label, value, hint) in [
                        ("Opens", &mut c.target, "Program, file, folder, link or command"),
                        ("Arguments", &mut c.args, "Optional"),
                        ("Icon", &mut c.icon, "Optional png / jpg"),
                    ] {
                        ui.label(label);
                        ui.horizontal(|ui| {
                            changed |= ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(width)).changed();
                            if label != "Arguments"
                                && ui.button("Browse…").clicked()
                                && let Some(p) = pick_path(false, label)
                            {
                                *value = p;
                                changed = true;
                            }
                        });
                        ui.end_row();
                    }
                });
            });
        }

        if let Some((name, target)) = add {
            let id = railitems::next_id(&s.rail_custom);
            s.rail_custom.push(Custom { id, name, target, ..Default::default() });
            changed = true;
        }
        // Ids can be given out again, so a removed one leaves the order and the hidden list too.
        if let Some(id) = remove {
            s.rail_custom.retain(|c| c.id != id);
            s.rail_order.retain(|k| *k != id);
            s.rail_hidden.retain(|k| *k != id);
            changed = true;
        }

        ui.add_space(10.0);
        if ui.button("Reset buttons to default").on_hover_text("Shows every button in the original order. Your shortcuts are kept.").clicked() {
            s.rail_order.clear();
            s.rail_hidden.clear();
            changed = true;
        }
        changed
    }
}
