//! The setup wizard: one screen per topic, shown on a fresh install and from Settings → Maintenance.
//! Every screen can be skipped. Choices are saved as they are made, the same settings the Settings
//! window edits; nothing here is a setting of its own.

use super::*;

const STEPS: [&str; 10] = [
    "Morpheus compatibility tool",
    "Display",
    "Your games",
    "Metadata",
    "Overlay",
    "Achievements",
    "Upscaling",
    "ReShade",
    "Startup",
    "Health check",
];

#[derive(Default)]
pub(super) struct Wizard {
    step: usize,
    /// The health check's rows, worked out when the last screen is first shown.
    health: Option<Vec<Check>>,
}

struct Check {
    ok: bool,
    name: &'static str,
    /// What was found, or how to fix it.
    detail: String,
}

/// Whether Morpheus can read the input devices now, and whether the user is listed in the `input` group.
/// Listed but not readable means a log out is still needed.
fn input_access() -> (bool, bool) {
    let readable = std::fs::read_dir("/dev/input").is_ok_and(|d| {
        d.flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("event"))
            .any(|e| std::fs::File::open(e.path()).is_ok())
    });
    let user = std::env::var("USER").unwrap_or_default();
    let listed = std::fs::read_to_string("/etc/group").is_ok_and(|t| {
        t.lines()
            .filter(|l| l.starts_with("input:"))
            .any(|l| l.rsplit(':').next().is_some_and(|m| m.split(',').any(|u| u == user)))
    });
    (readable, listed)
}

const INPUT_CMD: &str = "sudo usermod -aG input $USER";

fn warn(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.colored_label(Color32::from_rgb(230, 170, 90), text.into());
}

fn good(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.colored_label(Color32::from_rgb(120, 200, 140), text.into());
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).small().weak());
}

impl App {
    pub(super) fn open_wizard(&mut self) {
        self.settings_open = false;
        self.cancel_captures();
        self.wizard = Some(Wizard::default());
    }

    pub(super) fn close_wizard(&mut self) {
        self.wizard = None;
        self.cancel_captures();
        if self.settings.data.setup_pending {
            self.settings.data.setup_pending = false;
            self.wizard_save();
        }
    }

    /// B / Escape: one screen back, closing on the first.
    pub(super) fn wizard_back(&mut self) {
        match self.wizard.as_mut() {
            Some(w) if w.step > 0 => w.step -= 1,
            _ => self.close_wizard(),
        }
    }

    fn wizard_save(&mut self) {
        if let Err(e) = self.settings.save() {
            self.say_popup(format!("Could not save settings: {e}"));
        }
        self.steam_sync_at = Some(Instant::now());
    }

    pub(super) fn wizard_window(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.wizard.take() else { return };
        if !self.settings_open {
            self.poll_key_capture(ctx);
        }
        let mut open = true;
        let mut dirty = false;
        let mut close = false;
        let mut step = w.step;
        let screen = ctx.content_rect().size();
        let size = vec2(680.0_f32.min(screen.x - 40.0), 560.0_f32.min(screen.y - 80.0));
        egui::Window::new("Setup")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .fixed_size(size)
            .show(ctx, |ui| {
                ui.set_min_size(size);
                egui::TopBottomPanel::bottom("wizard_footer")
                    .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 8)))
                    .show_inside(ui, |ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let button = |ui: &mut egui::Ui, t: &str| ui.add(egui::Button::new(t).min_size(vec2(84.0, 30.0))).clicked();
                            let last = step + 1 == STEPS.len();
                            if last {
                                close |= button(ui, "Finish");
                            } else if button(ui, "Next") {
                                step += 1;
                            }
                            if step > 0 && button(ui, "Back") {
                                step -= 1;
                            }
                            // Skip sits alone at the left edge, away from Next.
                            if !last {
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    if button(ui, "Skip") {
                                        step += 1;
                                    }
                                });
                            }
                        });
                    });
                egui::CentralPanel::default().frame(egui::Frame::new()).show_inside(ui, |ui| {
                    hint(ui, &format!("Step {} of {}", w.step + 1, STEPS.len()));
                    style_settings_page(ui);
                    page_heading(ui, STEPS[w.step]);
                    egui::ScrollArea::vertical().id_salt(("wizard", w.step)).auto_shrink([false, false]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 9.0;
                        match w.step {
                            0 => self.wizard_compat(ui, &mut dirty),
                            1 => self.wizard_display(ui, &mut dirty),
                            2 => self.wizard_games(ui, &mut dirty),
                            3 => self.wizard_metadata(ui, &mut dirty),
                            4 => self.wizard_overlay(ui, &mut dirty),
                            5 => self.wizard_achievements(ui, &mut dirty),
                            6 => self.wizard_upscaling(ui, &mut dirty),
                            7 => self.wizard_reshade(ui, &mut dirty),
                            8 => self.wizard_startup(ui, &mut dirty),
                            _ => self.wizard_health(ui, &mut w),
                        }
                        follow_focus(ui);
                    });
                });
            });
        if dirty {
            self.wizard_save();
        }
        if step != w.step {
            w.step = step;
            w.health = None; // checked afresh each time the last screen is opened
            self.cancel_captures();
        }
        self.wizard = Some(w);
        if close || !open {
            self.close_wizard();
        }
    }

    fn wizard_games(&mut self, ui: &mut egui::Ui, dirty: &mut bool) {
        if self.steam.is_empty() {
            warn(ui, "No Steam games found yet. Morpheus may still be reading the library; if not, install a game in Steam and scan again.");
        } else {
            good(ui, format!("Found {} Steam games.", self.steam.len()));
        }
        if ui.button("Scan again").clicked() {
            self.start_scan();
        }
        ui.separator();
        ui.label(RichText::new("Import all your Steam games?").strong());
        let now = self.settings.data.show_uninstalled;
        ui.horizontal(|ui| {
            for (yes, text) in [(true, "Yes"), (false, "No")] {
                if ui.selectable_label(now == yes, text).clicked() && now != yes {
                    self.settings.data.show_uninstalled = yes;
                    self.rebuild();
                    self.start_scan();
                    *dirty = true;
                }
            }
        });
        ui.separator();
        ui.label(RichText::new("Import your Epic and GOG games from Heroic?").strong());
        if ui.button("Import from Heroic").clicked() {
            self.settings.data.heroic_import = true;
            *dirty = true;
            self.start_heroic_import(true);
        }
        let imported = self.local.games.iter().filter(|g| crate::heroic::store_name(&g.id).is_some()).count();
        if imported > 0 {
            good(ui, &format!("{imported} Heroic games imported."));
        }
        ui.separator();
        ui.label(RichText::new("Do you want to add non-Steam games?").strong());
        let id = egui::Id::new("wizard_non_steam");
        let mut add = ui.data_mut(|d| d.get_temp::<bool>(id));
        ui.horizontal(|ui| {
            for (yes, text) in [(true, "Yes"), (false, "No")] {
                if ui.selectable_label(add == Some(yes), text).clicked() {
                    add = Some(yes);
                }
            }
        });
        if let Some(a) = add {
            ui.data_mut(|d| d.insert_temp(id, a));
        }
        if add == Some(true) {
            if ui.button("Add games folder\u{2026}").clicked() {
                if let Some(p) = pick_path(true, "Pick your games folder") {
                    self.add_game_folder(&p);
                }
            }
            for f in &self.settings.data.game_folders {
                hint(ui, f);
            }
        }

        ui.separator();
        ui.label(RichText::new("Mods").strong());
        *dirty |= ui
            .checkbox(&mut self.settings.data.defaults.mod_dlls_on, "WINEDLLOVERRIDES")
            .on_hover_text("At every launch, looks next to the game's exes and loads the mod DLLs found there. A game's own Tweaks window still overrides this.")
            .changed();
    }

    fn wizard_metadata(&mut self, ui: &mut egui::Ui, dirty: &mut bool) {
        ui.label(RichText::new("SteamGridDB API key").strong());
        if ui.button("Get a key").clicked() {
            if let Err(e) = std::process::Command::new("xdg-open").arg("https://www.steamgriddb.com/profile/preferences/api").spawn() {
                self.say_popup(format!("Couldn't open the browser: {e}"));
            }
        }
        let key = ui.add(egui::TextEdit::singleline(&mut self.settings.data.sgdb_key).password(true).hint_text("Paste your API key").desired_width(320.0));
        if key.changed() {
            *dirty = true;
        }
        if key.lost_focus() {
            // ask again for anything tried with a half-typed or wrong key
            self.sgdb_cache.borrow_mut().clear();
            self.sgdb_queued.borrow_mut().clear();
            self.sgdb_error_shown = false;
        }
        if self.settings.data.sgdb_key.trim().is_empty() {
            warn(ui, "No key yet.");
        } else {
            good(ui, "Key entered.");
        }
        ui.separator();
        *dirty |= toggle_row(ui, &mut self.settings.data.fetch_metadata, "Download game info and covers for local games").changed();
    }

    fn wizard_display(&mut self, ui: &mut egui::Ui, dirty: &mut bool) {
        let mut mons = crate::monitors::cached();
        let mut changed = false;
        if ui.button("Refresh monitors").clicked() {
            mons = crate::monitors::refresh();
            changed = true;
        }
        if mons.is_empty() {
            warn(ui, "No monitor detected. Install xorg-xrandr, then press Refresh.");
        }
        if mons.len() > 1 {
            ui.label(RichText::new("Monitor your games run on").strong());
            ui.horizontal_wrapped(|ui| {
                let cur = crate::monitors::preferred(&mons, &self.settings.data.preferred_monitor).map(|m| m.name.clone());
                for m in &mons {
                    if ui.selectable_label(cur.as_ref() == Some(&m.name), &m.name).clicked() {
                        self.settings.data.preferred_monitor = m.name.clone();
                        changed = true;
                    }
                }
            });
        }
        for m in &mons {
            let mut cfg = self.settings.data.monitor_cfg.get(&m.name).cloned().unwrap_or_default();
            let before = cfg.clone();
            card(ui, |ui| {
                let hz = crate::monitors::effective_hz(&cfg, m);
                let rate = if hz > 0.0 { format!("{} Hz", settings::format_fps(hz)) } else { "refresh rate not detected".into() };
                ui.label(RichText::new(format!("{} — {rate}", m.name)).strong());
                let mut fixed = crate::monitors::is_fixed(&cfg, m);
                ui.horizontal_wrapped(|ui| {
                    let a = ui.radio_value(&mut fixed, false, "VRR").changed();
                    let b = ui.radio_value(&mut fixed, true, "Fixed refresh").changed();
                    if a || b {
                        cfg.fixed_refresh = Some(fixed);
                    }
                });
                if fixed {
                    toggle_row(ui, &mut cfg.match_presets, "Make FPS limit presets from the refresh rate");
                } else if hz > 0.0 {
                    toggle_row(ui, &mut cfg.vrr_cap_preset, "Add the VRR-safe FPS cap as a preset");
                }
            });
            if cfg != before {
                self.settings.data.monitor_cfg.insert(m.name.clone(), cfg);
                changed = true;
            }
        }
        if changed {
            crate::monitors::rebuild_matched(&mut self.settings.data);
            *dirty = true;
        }
        self.wizard_presets(ui, dirty);
    }

    fn wizard_presets(&mut self, ui: &mut egui::Ui, dirty: &mut bool) {
        ui.separator();
        ui.label(RichText::new("FPS limit presets").strong());
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            for (i, n) in self.settings.data.fps_presets.iter().enumerate() {
                if ui.button(format!("{}  \u{00D7}", settings::format_fps(*n))).clicked() {
                    remove = Some(i);
                }
            }
        });
        if let Some(i) = remove {
            self.settings.data.fps_presets.remove(i);
            *dirty = true;
        }
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.new_preset).hint_text("FPS").desired_width(80.0));
            if ui.button("Add preset").clicked() {
                if let Ok(v) = self.new_preset.trim().parse::<f64>() {
                    let list = &mut self.settings.data.fps_presets;
                    if v.is_finite() && v > 0.0 && !list.iter().any(|x| (x - v).abs() < 1e-6) {
                        list.push(v);
                        list.sort_by(|a, b| a.total_cmp(b));
                        self.new_preset.clear();
                        *dirty = true;
                    }
                }
            }
            if ui.button("Reset list").clicked() {
                self.settings.data.fps_presets = vec![30.0, 60.0, 120.0, 144.0, 165.0, 240.0];
                *dirty = true;
            }
        });
    }

    fn wizard_compat(&mut self, ui: &mut egui::Ui, dirty: &mut bool) {
        ui.label("Run your games through Morpheus, so FPS caps, upscalers, ReShade and tweaks work without having to paste launch options for each game.");
        let mut install = false;
        let done_id = egui::Id::new("wizard_compat_done");
        let done = ui.data_mut(|d| d.get_temp::<bool>(done_id).unwrap_or(false));
        if done && !crate::compatmap::busy() {
            good(ui, "✔ Morpheus is set up for your games");
        } else {
            let label = if crate::compatmap::busy() { "Setting up…" } else { "Set up Morpheus (recommended)" };
            let button = egui::Button::new(RichText::new(label).size(17.0).color(Color32::WHITE)).fill(Color32::from_rgb(50, 150, 75)).min_size(vec2(280.0, 40.0));
            if ui.add_enabled(!crate::compatmap::busy(), button).on_hover_text("Makes Morpheus Steam's default for all Windows games. Restarts Steam if it is open").clicked() {
                self.settings.data.compat_tool = true;
                *dirty = true;
                let _ = self.settings.save();
                self.compat_install();
                let c = ui.ctx().clone();
                self.compat_force_all(&c);
                ui.data_mut(|d| d.insert_temp(done_id, true));
            }
        }
        if crate::compatmap::busy() {
            ui.ctx().request_repaint_after(Duration::from_millis(300));
        }
        ui.separator();

        ui.label(RichText::new("Proton version").strong());
        let chosen = self.settings.data.compat_proton.clone();
        let mut pick: Option<String> = None;
        let name_of = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut list = crate::memo::get("wizard-protons", Duration::from_secs(3), crate::compat::installed_protons);
        let cur = std::path::PathBuf::from(&chosen);
        if !chosen.is_empty() && !list.contains(&cur) {
            list.insert(0, cur);
        }
        ui.horizontal_wrapped(|ui| {
            let text = if chosen.is_empty() { "Automatic".to_string() } else { name_of(std::path::Path::new(&chosen)) };
            egui::ComboBox::from_id_salt("wizard_proton").width(260.0).selected_text(text).show_ui(ui, |ui| {
                if ui.selectable_label(chosen.is_empty(), "Automatic").clicked() {
                    pick = Some(String::new());
                }
                for p in &list {
                    let path = p.to_string_lossy().into_owned();
                    if ui.selectable_label(chosen == path, name_of(p)).clicked() {
                        pick = Some(path);
                    }
                }
            });
            if ui.button("Browse…").clicked() {
                if let Some(path) = pick_path(true, "Proton folder (has `proton` and toolmanifest.vdf)") {
                    let pb = std::path::PathBuf::from(library::expand_tilde(path.trim()));
                    if crate::compat::is_proton(&pb) {
                        pick = Some(pb.to_string_lossy().into_owned());
                    } else {
                        self.say_popup("That folder isn't a Proton: it needs `proton` and `toolmanifest.vdf` inside");
                    }
                }
            }
        });
        if list.is_empty() {
            warn(ui, "No Proton found. Install one in Steam (or GE-Proton / proton-cachyos) first.");
        }
        if let Some(p) = pick {
            self.settings.data.compat_proton = p;
            *dirty = true;
            install = true;
        }
        if install && self.settings.data.compat_tool {
            let _ = self.settings.save();
            self.compat_install();
        }
    }

    fn wizard_overlay(&mut self, ui: &mut egui::Ui, dirty: &mut bool) {
        if toggle_row(ui, &mut self.settings.data.overlay_menu, "Use the in-game overlay").changed() {
            *dirty = true;
        }
        ui.label("Keyboard");
        if self.key_hotkey_row(ui, KeySlot::Window) {
            *dirty = true;
        }
        ui.label("Controller");
        self.pad_hotkey_row(ui, PadSlot::Window);
        *dirty |= self.guide_notes(ui);

        ui.separator();
        ui.label(RichText::new("MangoHud overlay").strong());
        ui.label("Key that shows / hides the performance HUD in a game");
        if self.key_hotkey_row(ui, KeySlot::MangoHud) {
            *dirty = true;
        }
        *dirty |= toggle_row(ui, &mut self.settings.data.overlay.stats_button, "Performance button in the in-game overlay").changed();

        ui.separator();
        ui.label(RichText::new("Suspend").strong());
        ui.label("Keyboard");
        if self.key_hotkey_row(ui, KeySlot::Suspend) {
            *dirty = true;
        }
        ui.label("Controller");
        self.pad_hotkey_row(ui, PadSlot::Suspend);
        *dirty |= toggle_row(ui, &mut self.settings.data.minimize_on_suspend, "Minimize the game while it is suspended").changed();
        if crate::lact::available() {
            *dirty |= toggle_row(ui, &mut self.settings.data.lact_on_suspend, "Switch LACT to a plain profile while suspended").changed();
        }
    }

    fn wizard_achievements(&mut self, ui: &mut egui::Ui, dirty: &mut bool) {
        use crate::notify::{ToastCorner, ToastLook};
        use crate::ovfs::AchStyle;
        ui.label(RichText::new("Achievement list view").strong());
        let style = &mut self.settings.data.overlay.achievement_style;
        ui.horizontal(|ui| {
            for a in AchStyle::ALL {
                if ui.selectable_label(*style == a, a.label()).clicked() {
                    *style = a;
                    *dirty = true;
                }
            }
        });

        ui.separator();
        ui.label(RichText::new("Unlock notification").strong());
        let old = self.settings.data.notifications;
        let mut n = old;
        toggle_row(ui, &mut n.achievements, "Show a pop-up when I unlock an achievement");
        if n.achievements {
            toggle_row(ui, &mut n.achievement_sound, "Play a sound");
            ui.horizontal_wrapped(|ui| {
                ui.label("Look:");
                if ui.selectable_value(&mut n.toast_look, ToastLook::Steamstation5, "Steamstation 5").clicked() {
                    n.achievement_ms = crate::notify::NotifySettings::default().achievement_ms;
                }
                if ui.selectable_value(&mut n.toast_look, ToastLook::Steam, "Steam Style").clicked() {
                    n.achievement_ms = crate::toast::STEAM_MS;
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Position:");
                egui::ComboBox::from_id_salt("wizard_toast_corner").selected_text(n.toast_corner.label()).show_ui(ui, |ui| {
                    for c in ToastCorner::ALL {
                        ui.selectable_value(&mut n.toast_corner, c, c.label());
                    }
                });
            });
            if ui.button("Preview pop-up").clicked() {
                let mut sample = crate::toast::sample();
                sample.look = n.toast_look;
                super::show_preview(sample, n.achievement_sound);
            }
        }
        if n != old {
            self.settings.data.notifications = n;
            *dirty = true;
        }

        ui.separator();
        ui.label(RichText::new("Game page").strong());
        *dirty |= toggle_row(ui, &mut self.settings.data.links.achievements_panel, "Show achievements on each game's page").changed();

        ui.separator();
        let (mut user, mut key) = (self.ach_store.ra_user.clone(), self.ach_store.ra_key.clone());
        ui.add(egui::TextEdit::singleline(&mut user).hint_text("User name").desired_width(320.0));
        ui.add(egui::TextEdit::singleline(&mut key).password(true).hint_text("Web API key").desired_width(320.0));
        ui.hyperlink_to("Get a key", "https://retroachievements.org/controlpanel.php");
        if user.trim() != self.ach_store.ra_user || key.trim() != self.ach_store.ra_key {
            self.ach_store.ra_user = user.trim().to_string();
            self.ach_store.ra_key = key.trim().to_string();
            if let Err(e) = self.ach_store.save() {
                self.say_popup(format!("Could not save the RetroAchievements account: {e}"));
            }
            self.ach_sync();
            self.ach_views.borrow_mut().clear();
            self.ach_rescan.set(true);
        }
    }

    fn wizard_upscaling(&mut self, ui: &mut egui::Ui, dirty: &mut bool) {
        let d = &mut self.settings.data.defaults;
        ui.horizontal_wrapped(|ui| {
            let now = d.upscaler;
            for u in Upscaler::ALL.into_iter().filter(|u| *u == now || *u == Upscaler::HelixSr || crate::goverlay::upscaler_installed(*u)) {
                if ui.selectable_label(d.upscaler == u, u.label()).clicked() {
                    d.upscaler = u;
                    *dirty = true;
                }
            }
        });
        self.wizard_upscaler_installs(ui);
        if self.settings.data.defaults.upscaler == Upscaler::HelixSr {
            self.helixsr_options(ui, dirty, false);
        }
    }

    fn wizard_upscaler_installs(&mut self, ui: &mut egui::Ui) {
        use crate::updates::Kind;
        ui.separator();
        if self.settings.data.defaults.upscaler != Upscaler::Optiscaler {
            // HelixSR has its own row; still look for updates so it can offer one
            if !self.updates_checked && !self.updates_checking {
                self.updates_checking = true;
                crate::updates::start_check();
            }
            return;
        }
        // OptiScaler is installed by Morpheus itself; the list of builds comes from the update check.
        if !self.updates_checked && !self.updates_checking {
            self.updates_checking = true;
            crate::updates::start_check();
        }
        let items: Vec<_> = self.updates.iter().filter(|i| matches!(i.kind, Kind::OptiStable | Kind::OptiEdge)).cloned().collect();
        let working = crate::progress::any();
        for item in &items {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&item.name).strong());
                if item.present && item.outdated() {
                    warn(ui, format!("newer: {}", item.latest));
                    if ui.add_enabled(!working, egui::Button::new("Update")).clicked() {
                        crate::updates::start_install(item.clone());
                    }
                } else if item.present {
                    good(ui, "installed");
                } else if ui.add_enabled(!working, egui::Button::new("Install")).clicked() {
                    crate::updates::start_install(item.clone());
                }
            });
        }
        if self.updates_checking {
            hint(ui, "Looking for OptiScaler downloads\u{2026}");
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        } else if items.is_empty() && ui.button("Look for OptiScaler again").clicked() {
            self.updates_checking = true;
            crate::updates::start_check();
        }
        if working {
            ui.spinner();
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    fn wizard_reshade(&mut self, ui: &mut egui::Ui, dirty: &mut bool) {
        let tab_id = egui::Id::new("wizard_reshade_tab");
        let mut shaders = ui.data_mut(|d| d.get_temp::<bool>(tab_id).unwrap_or(false));
        ui.horizontal(|ui| {
            if ui.selectable_label(!shaders, "ReShade").clicked() {
                shaders = false;
            }
            if ui.selectable_label(shaders, "Shaders").clicked() {
                shaders = true;
            }
        });
        ui.data_mut(|d| d.insert_temp(tab_id, shaders));
        ui.separator();
        let lib = self.reshade_lib.clone();
        let progress = self.reshade_progress.lock().map(|g| g.clone()).unwrap_or_default();
        let standard = lib.has_shader_repo(reshade::SHADER_REPOS[0].0);
        if shaders {
            ui.label("Shader packs");
            for (i, (name, _, _)) in reshade::SHADER_REPOS.iter().enumerate() {
                let kind = if i == 0 { " (standard)" } else { "" };
                if lib.has_shader_repo(name) {
                    good(ui, format!("\u{2714} {name}{kind}"));
                } else {
                    ui.label(format!("\u{25CB} {name}{kind}"));
                }
            }
            let all = reshade::SHADER_REPOS.iter().all(|(n, _, _)| lib.has_shader_repo(n));
            if ui.add_enabled(!progress.running && !(all && lib.is_installed()), egui::Button::new("Download all")).clicked() {
                reshade::start_download(lib.clone(), self.reshade_progress.clone(), false);
            }
            ui.separator();
            ui.label("Your own shaders");
            if let Some(m) = shader_import_ui(ui, &lib, &mut self.import_shader_path) {
                self.say_popup(m);
            }
        } else {
            let d = &mut self.settings.data.defaults;
            let mut changed = toggle_row(ui, &mut d.reshade, "ReShade for all games").changed();
            ui.horizontal_wrapped(|ui| {
                ui.label("Method:");
                for m in ReshadeMethod::ALL {
                    if ui.selectable_label(d.reshade_method == m, m.label()).clicked() {
                        d.reshade_method = m;
                        changed = true;
                    }
                }
            });
            if changed {
                self.settings.reshade_for_all();
                *dirty = true;
            }
            if crate::memo::get("vkbasalt", std::time::Duration::from_secs(3), crate::vulkan::layer_installed) {
                good(ui, "\u{2714} vkBasalt is installed");
            } else {
                warn(ui, "vkBasalt is not installed");
            }
            if lib.is_installed() && standard {
                good(ui, "ReShade and the standard shaders are installed.");
            } else if ui.add_enabled(!progress.running, egui::Button::new("Install ReShade")).on_hover_text("ReShade with the standard shaders").clicked() {
                reshade::start_standard(lib.clone(), self.reshade_progress.clone());
            }
            // Offered whichever method is picked (Auto uses it too), and gone once it is installed.
            if !crate::memo::get("native-reshade", std::time::Duration::from_secs(3), crate::nativers::installed) {
                crate::nativers::ui(ui);
            }
        }
        let missing = reshade::missing_tools();
        if !missing.is_empty() {
            warn(ui, format!("Needed for the download: {}", missing.join(", ")));
        }
        if progress.running {
            ui.spinner();
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }
        if let Some(e) = &progress.error {
            warn(ui, e.clone());
        } else if let Some(line) = progress.lines.last() {
            hint(ui, line);
        }
    }

    fn wizard_startup(&mut self, ui: &mut egui::Ui, dirty: &mut bool) {
        let d = &mut self.settings.data;
        let mut auto_changed = toggle_row(ui, &mut d.autostart, "Open Morpheus automatically when you log in").changed();
        if d.autostart {
            auto_changed |= toggle_row(ui, &mut d.start_minimized, "At login, open minimized to the taskbar").changed();
        }
        *dirty |= toggle_row(ui, &mut d.start_in_tray, "Always open hidden in the system tray").changed();
        *dirty |= toggle_row(ui, &mut d.close_to_tray, "Closing the window keeps Morpheus running in the tray").changed();
        *dirty |= toggle_row(ui, &mut d.check_updates, "Check for updates").changed();
        if auto_changed {
            *dirty = true;
            if let Err(e) = crate::autostart::sync(d.autostart, d.start_minimized) {
                self.say_popup(format!("Autostart failed: {e}"));
            }
        }
    }

    fn wizard_checks(&self) -> Vec<Check> {
        let mut out = Vec::new();
        let mut add = |ok: bool, name: &'static str, yes: String, no: &str| {
            out.push(Check { ok, name, detail: if ok { yes } else { no.to_string() } });
        };
        add(!self.steam.is_empty(), "Steam games", format!("{} found", self.steam.len()), "None found. Start Steam once, install a game, then scan again on the Your games screen.");
        add(!self.settings.data.sgdb_key.trim().is_empty(), "SteamGridDB", "API key entered".into(), "Add your key on the Metadata screen.");
        let protons = crate::compat::installed_protons().len();
        add(protons > 0, "Proton", format!("{protons} installed"), "Install one in Steam, or GE-Proton / proton-cachyos.");
        if self.settings.data.compat_tool {
            add(crate::compat::is_installed(), "Compatibility tool", "Installed".into(), "Turn it off and on again on its screen.");
        } else {
            add(false, "Compatibility tool", String::new(), "Off: Morpheus uses launch options instead. Turn it on on its screen.");
        }
        let (readable, listed) = input_access();
        let fix = if listed { "Log out and in again.".to_string() } else { format!("Run `{INPUT_CMD}`, then log out and in.") };
        add(readable, "Hotkeys and controller", "Input devices readable".into(), &fix);
        let mons = crate::monitors::cached();
        add(mons.iter().any(|m| !m.rates.is_empty()), "Display", "Refresh rate detected".into(), "Install xorg-xrandr, or type the rate in Settings → Performance → Monitors.");
        if self.settings.data.defaults.reshade {
            add(self.reshade_lib.is_installed(), "ReShade", "Library installed".into(), "Download it on the ReShade screen.");
        }
        let up = self.settings.data.defaults.upscaler;
        if up != Upscaler::Off {
            add(crate::goverlay::upscaler_installed(up), "Upscaler", format!("{} found", up.label()), "Not found. Install it with GOverlay, or set it to Off.");
        }
        out
    }

    fn wizard_health(&mut self, ui: &mut egui::Ui, w: &mut Wizard) {
        if ui.button("Check again").clicked() {
            w.health = None;
        }
        let rows = w.health.get_or_insert_with(|| self.wizard_checks());
        for c in rows.iter() {
            ui.horizontal_wrapped(|ui| {
                if c.ok {
                    good(ui, "✔");
                } else {
                    warn(ui, "✖");
                }
                ui.label(RichText::new(c.name).strong());
                ui.label(&c.detail);
            });
        }
        self.wizard_programs(ui);
    }

    fn wizard_programs(&mut self, ui: &mut egui::Ui) {
        let missing = crate::memo::get("wizard-deps", Duration::from_secs(2), || crate::deps::missing());
        let busy = crate::deps::busy();
        ui.horizontal_wrapped(|ui| {
            if missing.is_empty() {
                good(ui, "\u{2714}");
            } else {
                warn(ui, "\u{2716}");
            }
            ui.label(RichText::new("Programs").strong());
            ui.label(if missing.is_empty() { "All installed".to_string() } else { format!("{} missing", missing.len()) });
        });
        for d in &missing {
            let kind = if d.needed { "needed" } else { "optional" };
            hint(ui, &format!("{} ({kind}): {}", d.bin, d.what));
        }
        if !missing.is_empty() && ui.add_enabled(!busy, egui::Button::new("Install the missing programs")).clicked() {
            crate::deps::install_missing(ui.ctx().clone());
        }
        if busy {
            ui.spinner();
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
        let status = crate::deps::status();
        if !status.is_empty() {
            hint(ui, &status);
        }
    }
}
