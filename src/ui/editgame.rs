//! Playnite's "Edit Game Details" window: the General, Links and Installation tabs.

use super::*;
use crate::gameedit::{self, Record, SavedLink};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    General,
    Links,
    Installation,
    Trainer,
}

enum Msg {
    Meta(Result<Option<metadata::Found>, String>),
    Exes(Vec<PathBuf>),
    Size(u64),
}

pub(super) struct Dialog {
    key: String,
    tab: Tab,
    /// What the window shows.
    f: BTreeMap<&'static str, String>,
    /// The values without any edit, to store only what differs.
    auto: BTreeMap<&'static str, String>,
    links: Vec<SavedLink>,
    links_at_open: Vec<SavedLink>,
    links_reset: bool,
    status: String,
    score: String,
    local: bool,
    /// Chosen program; empty = automatic (Steam).
    exe: String,
    exe_at_open: String,
    args: String,
    folder_at_open: String,
    exes: Option<Vec<PathBuf>>,
    override_install: bool,
    installed: bool,
    note: String,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
}

/// (key, label) of the two columns of the General tab, in Playnite's order.
const LEFT: [(&str, &str); 9] = [("name", "Name"), ("sort", "Sorting Name"), ("platform", "Platform"), ("genres", "Genres"), ("developer", "Developers"), ("publisher", "Publishers"), ("categories", "Categories"), ("features", "Features"), ("tags", "Tags")];
const RIGHT: [(&str, &str); 4] = [("release", "Release Date"), ("series", "Series"), ("age", "Age Rating"), ("region", "Region")];

fn dir_size(dir: &std::path::Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

impl Dialog {
    fn find_exes(&mut self, ctx: &egui::Context) {
        self.exes = None;
        let (tx, ctx, dir) = (self.tx.clone(), ctx.clone(), library::expand_tilde(self.f["folder"].trim()));
        let name = self.f["name"].clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Exes(exefind::list(&dir, &name)));
            ctx.request_repaint();
        });
    }

    fn row(&mut self, ui: &mut egui::Ui, key: &'static str, label: &str, width: f32) {
        ui.label(label);
        ui.horizontal(|ui| {
            let list = !matches!(key, "name" | "sort" | "release");
            let v = self.f.entry(key).or_default();
            ui.add(egui::TextEdit::singleline(v).desired_width(if list { width - 34.0 } else { width }));
            if list {
                ui.menu_button("⏷", |ui| {
                    let mut known = gameedit::known(key);
                    if key == "platform" {
                        known.push("PC (Windows)".into());
                    }
                    if key == "age" {
                        known.extend(["PEGI 3", "PEGI 7", "PEGI 12", "PEGI 16", "PEGI 18"].map(String::from));
                    }
                    known.sort();
                    known.dedup();
                    if known.is_empty() {
                        ui.label("Type a value; it is offered here afterwards.");
                    }
                    let many = matches!(key, "genres" | "developer" | "publisher" | "categories" | "features" | "tags");
                    for k in known {
                        if ui.button(&k).clicked() {
                            if many && !v.trim().is_empty() {
                                if !v.split(',').any(|x| x.trim() == k) {
                                    v.push_str(", ");
                                    v.push_str(&k);
                                }
                            } else {
                                *v = k;
                            }
                            ui.close();
                        }
                    }
                });
            }
        });
        ui.end_row();
    }
}

impl App {
    pub(super) fn open_game_edit(&mut self, ctx: &egui::Context, key: &str) {
        let Some(entry) = self.entries.iter().find(|e| e.key() == key).cloned() else { return };
        let rec = gameedit::get(key);
        let (local, name, platform, folder, exe, args, meta, source, size) = match &entry {
            Entry::Steam(s) => {
                // the library's own name and state, not the edited ones on `entry`
                let g = self.steam.iter().find(|g| g.appid == s.appid).unwrap_or(s);
                let exe = self.settings.data.instant_exe.get(key).cloned().unwrap_or_default();
                (false, g.name.clone(), "PC (Windows)".to_string(), g.install_dir.display().to_string(), exe, String::new(), metadata::steam_meta(g.appid), "Steam", g.size_on_disk)
            }
            Entry::Local(l) => {
                let g = self.local.games.iter().find(|g| g.id == l.id).unwrap_or(l);
                let folder = crate::sizes::folder(g, &self.settings.data.recomp_library_path).map(|p| p.display().to_string()).unwrap_or_default();
                (true, g.name.clone(), g.platform.clone(), folder, g.command.clone(), g.args.clone(), Some(g.meta.clone()), crate::heroic::store_name(&g.id).unwrap_or("Local"), crate::sizes::get(&g.id).unwrap_or(0))
            }
        };
        let m = meta.unwrap_or_default();
        let auto: BTreeMap<&'static str, String> = [
            ("name", name.clone()),
            ("sort", String::new()),
            ("platform", platform),
            ("genres", m.genres.join(", ")),
            ("developer", m.developer),
            ("publisher", m.publisher),
            ("categories", String::new()),
            ("features", String::new()),
            ("tags", String::new()),
            ("description", m.description),
            ("release", m.release),
            ("series", String::new()),
            ("age", String::new()),
            ("region", String::new()),
            ("source", source.to_string()),
            ("critic", if m.score > 0 { m.score.to_string() } else { String::new() }),
            ("community", String::new()),
            ("folder", folder),
            ("size", if size > 0 { size.to_string() } else { String::new() }),
        ]
        .into_iter()
        .collect();
        let mut f = auto.clone();
        for (k, v) in f.iter_mut() {
            // a local game's own folder and platform are stored on the game itself
            if let Some(x) = rec.get(k).filter(|_| !(local && matches!(*k, "folder" | "platform"))) {
                *v = x.to_string();
            }
        }
        let appid = match &entry {
            Entry::Steam(g) => Some(g.appid),
            Entry::Local(g) => Some(g.meta.steam_appid).filter(|&a| a > 0),
        };
        let mut found = self.game_links(ctx, &entry, appid);
        if found.is_empty() {
            // opened from the list before the game page worked them out
            let user = match &entry {
                Entry::Steam(g) => Some(achievements::steam_prefix(&g.install_dir, g.appid).join("pfx/drive_c/users/steamuser")),
                Entry::Local(_) => None,
            };
            found = crate::links::for_game(entry.name(), appid, user.as_deref()).into_iter().filter(|l| self.settings.data.links.is_on(l.kind)).collect();
        }
        let links: Vec<SavedLink> = rec.links.clone().unwrap_or_else(|| found.iter().map(|l| SavedLink { kind: l.kind.id().into(), name: l.label().into(), url: l.target.clone() }).collect());
        let ex = crate::extras::get(key);
        let (tx, rx) = mpsc::channel();
        let mut d = Dialog {
            key: key.to_string(),
            tab: Tab::General,
            f,
            auto,
            links_at_open: links.clone(),
            links,
            links_reset: false,
            status: ex.status_or_default().to_string(),
            score: ex.score.map(|s| s.to_string()).unwrap_or_default(),
            local,
            exe_at_open: exe.clone(),
            exe,
            args,
            folder_at_open: String::new(),
            exes: None,
            override_install: rec.get("installed").is_some(),
            installed: rec.get("installed").map_or_else(|| entry.is_installed(), |v| v == "1"),
            note: String::new(),
            tx,
            rx,
        };
        d.folder_at_open = d.f["folder"].clone();
        d.find_exes(ctx);
        self.game_edit = Some(d);
    }

    pub(super) fn game_edit_window(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.game_edit.take() else { return };
        while let Ok(msg) = d.rx.try_recv() {
            match msg {
                Msg::Exes(v) => d.exes = Some(v),
                Msg::Size(n) => {
                    d.f.insert("size", n.to_string());
                    d.note.clear();
                }
                Msg::Meta(Err(e)) => d.note = format!("Could not reach the store: {e}"),
                Msg::Meta(Ok(None)) => d.note = "Steam's store has no game by this name".into(),
                Msg::Meta(Ok(Some(found))) => {
                    let m = found.meta;
                    let critic = if m.score > 0 { m.score.to_string() } else { String::new() };
                    for (k, v) in [("description", m.description), ("developer", m.developer), ("publisher", m.publisher), ("release", m.release), ("genres", m.genres.join(", ")), ("critic", critic)] {
                        if !v.is_empty() {
                            d.f.insert(k, v);
                        }
                    }
                    d.note = format!("Filled in from \"{}\". Save to keep it.", found.name);
                }
            }
        }
        let (mut open, mut save, mut cancel) = (true, false, false);
        let entry = self.entries.iter().find(|e| e.key() == d.key).cloned();
        let trainer_on = self.settings.data.overlay.trainer_button;
        let mut acts: Vec<Action> = Vec::new();
        let screen = ctx.content_rect().size();
        let (w, h) = ((screen.x - 80.0).clamp(520.0, 820.0), (screen.y - 140.0).clamp(300.0, 580.0));
        egui::Window::new("Edit Game Details").id(egui::Id::new("edit_game_details")).open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(w);
            ui.horizontal(|ui| {
                for (t, label) in [(Tab::General, "General"), (Tab::Links, "Links"), (Tab::Installation, "Installation"), (Tab::Trainer, "Trainer")] {
                    if t == Tab::Trainer && (entry.is_none() || !trainer_on) {
                        continue;
                    }
                    if ui.selectable_label(d.tab == t, RichText::new(label).size(15.0)).clicked() {
                        d.tab = t;
                    }
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().id_salt("edit_game_body").max_height(h).min_scrolled_height(h).auto_shrink([false, false]).show(ui, |ui| { match d.tab {
                Tab::General => general_tab(ui, &mut d, w),
                Tab::Links => links_tab(ui, &mut d, w),
                Tab::Installation => install_tab(ui, ctx, &mut d, w),
                Tab::Trainer => {
                    if let Some(entry) = &entry {
                        super::trainer_section(ui, entry, &crate::launch::cheat_engine_exe(&self.settings.data.cheat_engine), &mut acts);
                    }
                }
            };
                follow_focus(ui);
            });
            ui.separator();
            if !d.note.is_empty() {
                ui.label(RichText::new(&d.note).small().weak());
            }
            ui.horizontal(|ui| {
                if ui.button("Download Metadata…").on_hover_text("Looks the name up in Steam's store and fills in the General tab").clicked() {
                    d.note = "Looking the game up…".into();
                    let (tx, ctx, name) = (d.tx.clone(), ctx.clone(), d.f["name"].clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(Msg::Meta(metadata::lookup(&metadata::Curl, &name, metadata::now())));
                        ctx.request_repaint();
                    });
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    cancel = ui.button("Cancel").clicked();
                    save = ui.button("Save").clicked();
                });
            });
        });
        for a in acts {
            if let Action::Trainer(k, op) = a {
                self.trainer_op(&k, op);
            }
        }
        if !open || cancel {
            return;
        }
        if save {
            match self.save_game_edit(&d) {
                Ok(()) => return,
                Err(e) => d.note = e,
            }
        }
        self.game_edit = Some(d);
    }

    fn save_game_edit(&mut self, d: &Dialog) -> Result<(), String> {
        let name = d.f["name"].trim();
        if name.is_empty() {
            return Err("Give the game a name.".into());
        }
        let score = match d.score.trim() {
            "" => None,
            s => Some(s.parse::<u8>().ok().filter(|n| *n <= 100).ok_or("User Score is a number from 0 to 100.")?),
        };
        if d.local && d.exe.trim().is_empty() {
            return Err("Pick the program to start.".into());
        }
        let mut rec = Record { fields: BTreeMap::new(), links: gameedit::get(&d.key).links };
        for (k, v) in &d.f {
            let own = d.local && matches!(*k, "folder" | "platform");
            // a calculated size is kept; an empty name never replaces the library's
            if !own && v != &d.auto[k] {
                rec.fields.insert((*k).to_string(), v.trim().to_string());
            }
        }
        if d.override_install && !d.local {
            rec.fields.insert("installed".into(), if d.installed { "1" } else { "0" }.into());
        }
        if d.links_reset {
            rec.links = None;
        }
        if d.links != d.links_at_open {
            rec.links = Some(d.links.iter().filter(|l| !l.url.trim().is_empty()).cloned().collect());
        }
        gameedit::set(&d.key, rec)?;
        if d.status != crate::extras::get(&d.key).status_or_default() {
            crate::extras::set_status(&d.key, &d.status);
        }
        crate::extras::set_score(&d.key, score);
        if let Some(id) = d.key.strip_prefix("local:") {
            if let Some(mut game) = self.local.games.iter().find(|g| g.id == id).cloned() {
                if d.exe != d.exe_at_open {
                    // a path with spaces is taken whole by the launcher
                    game.command = d.exe.trim().into();
                }
                if d.f["folder"] != d.folder_at_open {
                    game.workdir = d.f["folder"].trim().into();
                }
                game.args = d.args.trim().into();
                game.platform = d.f["platform"].trim().into();
                self.local.upsert(game);
                self.local.save().map_err(|e| format!("Could not save: {e}"))?;
            }
        } else if d.exe != d.exe_at_open {
            if d.exe.trim().is_empty() {
                self.settings.data.instant_exe.remove(&d.key);
            } else {
                self.settings.data.instant_exe.insert(d.key.clone(), d.exe.trim().into());
            }
            self.settings.save().map_err(|e| format!("Could not save: {e}"))?;
        }
        self.rebuild();
        self.selected = Some(d.key.clone());
        self.say(format!("Saved {name}"));
        Ok(())
    }
}

fn general_tab(ui: &mut egui::Ui, d: &mut Dialog, w: f32) {
    let col = (w - 260.0) / 2.0;
    ui.horizontal_top(|ui| {
        egui::Grid::new("edit_left").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            for (k, label) in LEFT {
                d.row(ui, k, label, col);
            }
        });
        egui::Grid::new("edit_right").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            for (k, label) in RIGHT {
                d.row(ui, k, label, col);
            }
            d.row(ui, "source", "Source", col);
            ui.label("Completion Status");
            egui::ComboBox::from_id_salt("edit_status").selected_text(&d.status).width(col - 8.0).show_ui(ui, |ui| {
                for s in crate::extras::STATUSES {
                    ui.selectable_value(&mut d.status, s.to_string(), s);
                }
            });
            ui.end_row();
            ui.label("User Score");
            ui.add(egui::TextEdit::singleline(&mut d.score).desired_width(46.0));
            ui.end_row();
            for (k, label) in [("critic", "Critic Score"), ("community", "Community Score")] {
                ui.label(label);
                ui.add(egui::TextEdit::singleline(d.f.entry(k).or_default()).desired_width(46.0));
                ui.end_row();
            }
        });
    });
    ui.add_space(8.0);
    ui.label("Description");
    ui.add(egui::TextEdit::multiline(d.f.entry("description").or_default()).desired_width(w - 16.0).desired_rows(9));
}

fn links_tab(ui: &mut egui::Ui, d: &mut Dialog, w: f32) {
    ui.horizontal(|ui| {
        if ui.button("Add Link").clicked() {
            d.links.push(SavedLink::default());
        }
        if ui.button("Automatic links").on_hover_text("Forget the edits to this list; Morpheus works the links out again after Save").clicked() {
            d.links_reset = true;
            d.links.clear();
            d.links_at_open.clear();
            d.note = "The automatic links come back when you press Save.".into();
        }
    });
    ui.add_space(6.0);
    let mut change: Option<(usize, i32)> = None;
    for (i, l) in d.links.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut l.name).hint_text("Name").desired_width(180.0));
            ui.add(egui::TextEdit::singleline(&mut l.url).hint_text("https://… or a folder").desired_width(w - 330.0));
            for (text, step) in [("⏶", -1), ("⏷", 1), ("✖", 0)] {
                if ui.button(text).clicked() {
                    change = Some((i, step));
                }
            }
        });
    }
    if let Some((i, step)) = change {
        if step == 0 {
            d.links.remove(i);
        } else if let Some(j) = i.checked_add_signed(step as isize).filter(|&j| j < d.links.len()) {
            d.links.swap(i, j);
        }
    }
}

fn install_tab(ui: &mut egui::Ui, ctx: &egui::Context, d: &mut Dialog, w: f32) {
    let dir = library::expand_tilde(d.f["folder"].trim());
    egui::Grid::new("edit_install").num_columns(2).spacing([16.0, 12.0]).show(ui, |ui| {
        ui.label("Installation Folder");
        ui.horizontal(|ui| {
            let local = d.local;
            let edit = ui.add_enabled(local, egui::TextEdit::singleline(d.f.entry("folder").or_default()).desired_width(w - 250.0));
            if edit.lost_focus() && edit.changed() {
                d.find_exes(ctx);
            }
            if local && ui.button("Browse…").clicked() {
                if let Some(p) = pick_path(true, "Installation folder") {
                    d.f.insert("folder", p.trim().into());
                    d.find_exes(ctx);
                }
            }
            if ui.button("Open").clicked() {
                open_in_dolphin(&dir);
            }
        });
        ui.end_row();

        ui.label("Executable");
        let shown = |p: &str| -> String {
            let path = library::expand_tilde(p);
            path.strip_prefix(&dir).unwrap_or(&path).display().to_string()
        };
        let selected = if d.exe.is_empty() {
            match d.exes.as_ref().and_then(|v| v.first()) {
                Some(p) => format!("Automatic: {}", shown(&p.to_string_lossy())),
                None => "Automatic".into(),
            }
        } else {
            shown(&d.exe)
        };
        egui::ComboBox::from_id_salt("edit_exe").selected_text(selected).width(w - 170.0).height(260.0).truncate().show_ui(ui, |ui| {
            if !d.local {
                ui.selectable_value(&mut d.exe, String::new(), "Automatic");
            }
            match &d.exes {
                None => {
                    ui.label("Looking through the folder…");
                }
                Some(v) if v.is_empty() => {
                    ui.label("No programs found in the folder");
                }
                Some(v) => {
                    for p in v {
                        let full = p.to_string_lossy().into_owned();
                        let label = shown(&full);
                        ui.selectable_value(&mut d.exe, full, label);
                    }
                }
            }
            ui.separator();
            if ui.button("Browse…").clicked() {
                if let Some(p) = pick_path(false, "The game's program") {
                    d.exe = p.trim().into();
                }
            }
        });
        ui.end_row();

        if d.local {
            ui.label("Arguments");
            ui.add(egui::TextEdit::singleline(&mut d.args).desired_width(w - 170.0));
            ui.end_row();
        } else {
            ui.label("Override installation state");
            ui.checkbox(&mut d.override_install, "");
            ui.end_row();
            ui.label("Installed");
            ui.add_enabled(d.override_install, egui::Checkbox::new(&mut d.installed, ""));
            ui.end_row();
        }

        ui.label("Install Size");
        ui.horizontal(|ui| {
            if ui.button("Calculate").clicked() && dir.is_dir() {
                d.note = "Adding up the folder…".into();
                let (tx, ctx, dir) = (d.tx.clone(), ctx.clone(), dir.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Size(dir_size(&dir)));
                    ctx.request_repaint();
                });
            }
            let size = d.f.entry("size").or_default();
            ui.add(egui::TextEdit::singleline(size).desired_width(130.0));
            if let Ok(n) = size.trim().parse::<u64>() {
                ui.label(human_size(n));
            }
        });
        ui.end_row();
    });
    if !d.local {
        ui.add_space(8.0);
    }
}
