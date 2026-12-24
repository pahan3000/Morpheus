//! The icon rail, ported from Playnite's Helium sidebar: the pages, Steam, the installed emulators,
//! RecompLauncher and the user's own shortcuts. Settings and the position are in the right-click menu of the empty space.
//!
//! * Steam: a menu with Steam's own pages (`steam://open/...`); the client is started when it isn't running.
//! * Emulators: a menu with the installed ones (Flatpak, AppImage or on the PATH), each opens its own window.
//! * RecompLauncher: one click opens its window.
//!
//! Which buttons show, and in what order, is set in Settings → Sidebar.

use super::*;
use super::pages::Page;
use std::process::{Command, Stdio};

const RAIL_W: f32 = 48.0;
const BTN_H: f32 = 46.0;
/// The rail laid out along the top or bottom edge, sized like the Playnite top bar.
const FLAT_W: f32 = 45.0;
const FLAT_H: f32 = 42.0;

/// What a rail button looks like.
#[derive(Clone, Copy)]
enum Glyph {
    Ico(char),
    /// A glyph of the Helium icon font (the top bar's font).
    Helium(char),
    Brand(char),
    /// A white-on-transparent picture from assets/, tinted like the glyphs.
    Pic(&'static str, &'static [u8]),
    /// A white letter on a blue rounded square (RecompLauncher's own icon in Playnite).
    Badge(&'static str),
    /// HowLongToBeat's own mark: a white rounded square with a dark H.
    Hltb,
    /// Statistics: a pie with a slice pulled out.
    /// A custom shortcut's own picture, in full colour.
    Image(egui::TextureId),
    /// The first letter of a custom shortcut without a picture.
    Letter(char),
}

/// Starts a program without waiting for it.
fn spawn(program: &str, args: &[&str]) -> bool {
    match Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(mut c) => {
            std::thread::spawn(move || {
                let _ = c.wait();
            });
            true
        }
        Err(_) => false,
    }
}

/// Opens a `steam://` page in the Steam client (and starts the client if it isn't running).
pub(super) fn steam_open(url: &str) -> Result<(), String> {
    let ok = if crate::launch::find_in_path("steam").is_some() {
        spawn("steam", &[url])
    } else {
        spawn("xdg-open", &[url])
    };
    if ok { Ok(()) } else { Err("Steam isn't installed".to_string()) }
}

/// One rail button. `lit` = the page it stands for is the one showing (or its menu is open).
fn rail_button(ui: &mut egui::Ui, glyph: Glyph, tip: &str, lit: bool) -> egui::Response {
    let size = if ui.layout().main_dir().is_horizontal() { vec2(FLAT_W, FLAT_H) } else { vec2(RAIL_W, BTN_H) };
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let hot = resp.hovered() || resp.has_focus();
        if hot {
            ui.painter().rect_filled(rect, 0.0, pal().group_hover);
        }
        let ink = if lit || hot { Color32::WHITE } else { pal().top_item };
        let c = rect.center();
        match glyph {
            Glyph::Ico(ch) => {
                ui.painter().text(c, Align2::CENTER_CENTER, ch.to_string(), ico_font(24.0), ink);
            }
            Glyph::Helium(ch) => {
                ui.painter().text(c, Align2::CENTER_CENTER, ch.to_string(), FontId::new(24.0, egui::FontFamily::Name(HELIUM_ICO.into())), ink);
            }
            Glyph::Brand(ch) => {
                ui.painter().text(c, Align2::CENTER_CENTER, ch.to_string(), FontId::new(23.0, egui::FontFamily::Name("fa-brands".into())), ink);
            }
            Glyph::Pic(name, bytes) => {
                paint_icon(ui, name, bytes, c, 32.0, ink);
            }
            Glyph::Image(id) => {
                let b = Rect::from_center_size(c, vec2(26.0, 26.0));
                ui.painter().image(id, b, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            }
            Glyph::Letter(ch) => {
                let b = Rect::from_center_size(c, vec2(22.0, 22.0));
                ui.painter().rect_filled(b, 4.0, Color32::from_rgb(0x44, 0x44, 0x4C));
                ui.painter().text(b.center(), Align2::CENTER_CENTER, ch.to_string(), bold_font(14.0), Color32::WHITE);
            }
            Glyph::Hltb => {
                let b = Rect::from_center_size(c, vec2(22.0, 22.0));
                ui.painter().rect_filled(b, 3.0, Color32::from_rgb(245, 245, 245));
                let ink = Color32::from_rgb(24, 28, 40);
                let (w, h) = (3.2, 13.0);
                ui.painter().rect_filled(Rect::from_center_size(c + vec2(-3.6, 0.0), vec2(w, h)), 0.5, ink);
                ui.painter().rect_filled(Rect::from_center_size(c + vec2(3.6, 0.0), vec2(w, h)), 0.5, ink);
                ui.painter().rect_filled(Rect::from_center_size(c, vec2(7.0, 2.2)), 0.0, Color32::from_rgb(45, 115, 214));
            }
            Glyph::Badge(t) => {
                let b = Rect::from_center_size(c, vec2(21.0, 21.0));
                let fill = if lit || hot { Color32::from_rgb(0x2D, 0x73, 0xD6) } else { Color32::from_rgb(0x25, 0x5F, 0xB4) };
                ui.painter().rect_filled(b, 4.0, fill);
                ui.painter().text(b.center() + vec2(0.0, -0.5), Align2::CENTER_CENTER, t, bold_font(15.0), Color32::WHITE);
            }
        }
        if resp.has_focus() {
            focus_rim(ui.painter(), rect.shrink(2.0), 3.0);
        }
    }
    resp.on_hover_text(tip)
}

/// The picture of a custom shortcut, scaled down once and kept.
fn custom_glyph(ctx: &egui::Context, c: &crate::railitems::Custom) -> Glyph {
    let id = egui::Id::new(("rail-custom-icon", &c.target, &c.icon));
    let tex = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)).unwrap_or_else(|| {
        let tex = crate::railitems::icon_file(c).and_then(|p| image::open(p).ok()).map(|img| {
            let img = img.resize(64, 64, image::imageops::FilterType::Lanczos3).to_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            ctx.load_texture("rail-custom", egui::ColorImage::from_rgba_unmultiplied(size, &img), egui::TextureOptions::LINEAR)
        });
        ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
        tex
    });
    match tex {
        Some(t) => Glyph::Image(t.id()),
        None => Glyph::Letter(c.name.chars().find(|c| c.is_alphanumeric()).and_then(|c| c.to_uppercase().next()).unwrap_or('?')),
    }
}

/// Shows a menu to the right of a rail button. Returns true while it is open.
fn rail_menu(resp: &egui::Response, add: impl FnOnce(&mut egui::Ui)) -> bool {
    let popup = egui::Popup::menu(resp).at_position(resp.rect.right_top());
    popup.show(|ui| {
        ui.set_min_width(190.0);
        add(ui);
    });
    egui::Popup::is_id_open(&resp.ctx, egui::Popup::default_response_id(resp))
}

impl App {
    /// The icon rail. Called before the game list so it sits on the far left.
    pub(super) fn rail(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !self.settings.data.show_rail {
            return;
        }
        let mut say: Option<String> = None;
        let mut open_emulator_settings = false;
        let mut open_sidebar_settings = false;
        let mine = self.settings.data.rail_custom.clone();
        let custom_recomp = self.settings.data.recomp_library_path.clone();
        let pos = self.settings.data.rail_pos;
        let flat = pos == 1 || pos == 3;
        let mut new_pos = pos;
        let mut keys = crate::railitems::order(&self.settings.data.rail_order, &mine, flat);
        keys.retain(|k| k == "library" || !self.settings.data.rail_hidden.contains(k));
        let frame = egui::Frame::NONE.fill(if flat { Color32::BLACK } else { pal().bar });
        let mut body = |ui: &mut egui::Ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                // The empty space: right-click for Settings and the sidebar position; in the top row it also drags the
                // window (double-click maximizes). Registered before the buttons so they stay on top.
                let maximized_now = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
                let area = ui.interact(ui.max_rect(), egui::Id::new("morpheus-rail-area"), Sense::click_and_drag());
                if pos == 1 {
                    if area.drag_started() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if area.double_clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized_now));
                    }
                }
                ui.add_space(6.0);
                if pos == 1 {
                    // Playnite's top panel: the logo (its menu) first, then the sidebar items.
                    let logo = helium_item(ui, ic::GAMEPAD, 26.0, 28.0, HeliumInk::Plain);
                    logo.clone().on_hover_text("Menu (right-click for more)");
                    self.app_menu(&logo, actions);
                    ui.add_space(4.0);
                }
                let mut buttons = |ui: &mut egui::Ui| {
                    for key in &keys {
                        match key.as_str() {
                            "library" => {
                                if rail_button(ui, Glyph::Pic("rail-library", include_bytes!("../assets/rail-library.png")), "Library", self.page == Page::Library).clicked() {
                                    self.page = Page::Library;
                                }
                            }
                            "stats" => {
                                if rail_button(ui, Glyph::Pic("rail-stats", include_bytes!("../assets/rail-stats.png")), "Statistics", self.page == Page::Activity).clicked() {
                                    self.page = Page::Activity;
                                }
                            }
                            "hltb" => {
                                if rail_button(ui, Glyph::Hltb, "HowLongToBeat", self.page == Page::Hltb).clicked() {
                                    self.page = Page::Hltb;
                                }
                            }
                            "achievements" => {
                                if rail_button(ui, Glyph::Pic("rail-trophy", include_bytes!("../assets/rail-trophy.png")), "Achievements", self.page == Page::Achievements).clicked() {
                                    self.page = Page::Achievements;
                                }
                            }
                            "recomp" => {
                                if rail_button(ui, Glyph::Badge("R"), "RecompLauncher", false).clicked()
                                    && let Err(e) = crate::recomp::open_launcher(&custom_recomp)
                                {
                                    say = Some(e);
                                }
                            }
                            "steam" => {
                                let steam = rail_button(ui, Glyph::Brand('\u{f1b6}'), "Steam", false);
                                rail_menu(&steam, |ui| {
                                let pages: [(&str, &str); 6] = [
                                    ("Open Steam", "steam://open/main"),
                                    ("Steam library", "steam://open/games"),
                                    ("Store", "steam://store"),
                                    ("Downloads", "steam://open/downloads"),
                                    ("Friends", "steam://open/friends"),
                                    ("Big Picture", "steam://open/bigpicture"),
                                ];
                                for (label, url) in pages {
                                    if ui.button(label).clicked() {
                                        if let Err(e) = steam_open(url) {
                                            say = Some(e);
                                        }
                                        ui.close();
                                    }
                                }
                                ui.separator();
                                if ui.button("Steam settings").clicked() {
                                    if let Err(e) = steam_open("steam://open/settings") {
                                        say = Some(e);
                                    }
                                    ui.close();
                                }
                                });
                            }
                            "emulators" => {
                                let emu = rail_button(ui, Glyph::Pic("rail-emulators", include_bytes!("../assets/rail-emulators.png")), "Emulators", false);
                                rail_menu(&emu, |ui| {
                                let list = crate::emulators::installed();
                                if list.is_empty() {
                                    ui.label(RichText::new("No emulator installed").weak());
                                }
                                for e in &list {
                                    let r = ui.button(e.name).on_hover_text(e.systems);
                                    if r.clicked() {
                                        if let Err(err) = crate::emulators::open_by_id(e.id) {
                                            say = Some(err);
                                        }
                                        ui.close();
                                    }
                                }
                                ui.separator();
                                if ui.button(if list.is_empty() { "Get emulators…" } else { "Manage emulators…" }).clicked() {
                                    open_emulator_settings = true;
                                    ui.close();
                                }
                                });
                            }
                            id => {
                                if let Some(c) = mine.iter().find(|c| c.id == id) {
                                    let glyph = custom_glyph(ui.ctx(), c);
                                    if rail_button(ui, glyph, &c.name, false).clicked()
                                        && let Err(e) = crate::railitems::open(c)
                                    {
                                        say = Some(e);
                                    }
                                }
                            }
                        }
                    }
                };
                // Scrolls (wheel) when there are more buttons than room; the top row keeps space for the window buttons.
                let area_of_buttons = if flat {
                    let room = ui.available_width() - if pos == 1 { 110.0 } else { 0.0 };
                    egui::ScrollArea::horizontal().max_width(room.max(FLAT_W))
                } else {
                    egui::ScrollArea::vertical()
                };
                area_of_buttons
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| buttons(ui));

                // The window buttons at the far end of the top row.
                if pos == 1 {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        ui.add_space(5.0);
                        for kind in [2u8, 1, 0] {
                            let (rect, _) = ui.allocate_exact_size(vec2(32.0, 28.0), Sense::hover());
                            if win_button(ui, rect, kind, maximized_now).clicked() {
                                match kind {
                                    0 => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                                    1 => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized_now)),
                                    _ => crate::tray::close_from_button(ui.ctx()),
                                }
                            }
                        }
                        ui.add_space(8.0);
                    });
                }
                // Right-click on the empty space: Settings and where the sidebar sits.
                area.context_menu(|ui| {
                    ui.set_min_width(160.0);
                    if ui.button("Settings").clicked() {
                        actions.push(Action::OpenSettings);
                        ui.close();
                    }
                    if ui.button("Sidebar settings…").clicked() {
                        open_sidebar_settings = true;
                        ui.close();
                    }
                    ui.separator();
                    ui.label(RichText::new("Sidebar position").weak());
                    for (i, name) in ["Left", "Top", "Right", "Bottom"].iter().enumerate() {
                        if ui.radio(pos == i as u8, *name).clicked() {
                            new_pos = i as u8;
                            ui.close();
                        }
                    }
                });
        };
        match pos {
            1 => {
                egui::TopBottomPanel::top("rail_top").exact_height(FLAT_H).show_separator_line(false).frame(frame).show(ctx, |ui| ui.horizontal(&mut body));
            }
            3 => {
                egui::TopBottomPanel::bottom("rail_bottom").exact_height(FLAT_H).show_separator_line(false).frame(frame).show(ctx, |ui| ui.horizontal(&mut body));
            }
            2 => {
                egui::SidePanel::right("rail_right").resizable(false).exact_width(RAIL_W).show_separator_line(false).frame(frame).show(ctx, &mut body);
            }
            _ => {
                egui::SidePanel::left("rail").resizable(false).exact_width(RAIL_W).show_separator_line(false).frame(frame).show(ctx, &mut body);
            }
        }
        if new_pos != pos {
            self.settings.data.rail_pos = new_pos;
            if let Err(e) = self.settings.save() {
                say = Some(e.to_string());
            }
        }
        if open_emulator_settings {
            self.open_global_settings(SetPage::Emulators);
        }
        if open_sidebar_settings {
            self.open_global_settings(SetPage::Sidebar);
        }
        if let Some(m) = say {
            self.say(m);
        }
    }
}
