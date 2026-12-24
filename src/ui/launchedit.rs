//! "Edit launch options" of one game: the line it starts with now, and any number of options of its own.

use super::*;

pub(super) struct LaunchEdit {
    pub key: String,
    pub rows: Vec<String>,
}

impl App {
    pub(super) fn edit_launch(&mut self, key: String) {
        let mut rows = self.settings.toggles_for(&key).custom;
        if rows.is_empty() {
            rows.push(String::new());
        }
        self.launch_edit = Some(LaunchEdit { key, rows });
    }

    pub(super) fn launch_edit_window(&mut self, ctx: &egui::Context) {
        let Some(mut ed) = self.launch_edit.take() else { return };
        let Some(entry) = self.entries.iter().find(|e| e.key() == ed.key).cloned() else { return };
        let mut t = self.settings.toggles_for(&ed.key);
        t.custom = ed.rows.iter().map(|r| r.trim().to_string()).filter(|r| !r.is_empty()).collect();
        let error = t.custom.iter().find_map(|r| crate::options::parse(r).err());
        // what the game would start with, the rows as typed now included
        let current = self.launch_preview_with(&entry, &ed.key, t.clone());
        let (mut open, mut save, mut cancel) = (true, false, false);
        egui::Window::new(format!("Edit launch options · {}", entry.name()))
            .id(egui::Id::new("launch_edit_window"))
            .open(&mut open)
            .collapsible(false)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.label(RichText::new("Current launch options").strong());
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let shown = if current.is_empty() { "none" } else { current.as_str() };
                    ui.add(egui::Label::new(RichText::new(shown).monospace()).wrap());
                });
                if ui.add_enabled(!current.is_empty(), egui::Button::new("Copy")).clicked() {
                    ui.ctx().copy_text(current.clone());
                }
                ui.add_space(8.0);
                ui.label(RichText::new("Your options").strong());
                let mut remove = None;
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for (i, row) in ed.rows.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(row).font(egui::TextStyle::Monospace).hint_text("PROTON_LOG=1, gamemoderun or -windowed").desired_width(ui.available_width() - 36.0));
                            if ui.button("×").clicked() {
                                remove = Some(i);
                            }
                        });
                    }
    follow_focus(ui);
            });
                if let Some(i) = remove {
                    ed.rows.remove(i);
                }
                if ui.button("+  Add launch option").clicked() {
                    ed.rows.push(String::new());
                }
                if let Some(e) = &error {
                    ui.colored_label(Color32::from_rgb(230, 110, 100), e.as_str());
                }
                ui.separator();
                ui.horizontal(|ui| {
                    save = ui.add_enabled(error.is_none(), egui::Button::new("Save")).clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        if save {
            self.settings.set_toggles(&ed.key, t);
            match self.settings.save() {
                Ok(()) => {
                    self.sync_steam();
                    self.say("Launch options saved");
                }
                Err(e) => self.say(format!("Could not save settings: {e}")),
            }
        } else if open && !cancel {
            self.launch_edit = Some(ed);
        }
    }
}
