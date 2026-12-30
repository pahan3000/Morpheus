//! The overlay's trainer panel: get / start the game's FLiNG trainer and switch its cheats.
use super::{Action, App, TrainerOp};
use crate::pad::{Dir, PadEvent};
use crate::trainercheats as cheats;
use eframe::egui::{self, Color32, RichText};

#[derive(Clone, Copy, Default)]
pub(super) struct Panel {
    pub sel: usize,
    /// "Remove trainer" was pressed once.
    armed: bool,
    pub scroll: bool,
}

#[derive(Clone)]
pub(super) enum Row {
    Start,
    Auto(bool),
    Download(bool),
    Find,
    Import,
    Remove,
    CheatEngine,
    Table(crate::cheattable::Item, bool),
    AllOff,
    Cheat(cheats::Cheat, bool, Option<f64>),
}

impl Row {
    fn text(&self, armed: bool) -> String {
        match self {
            Row::Start => "Start trainer".into(),
            Row::Auto(on) => format!("Start with game: {}", if *on { "On" } else { "Off" }),
            Row::Download(update) => if *update { "Update from FLiNG" } else { "Download from FLiNG" }.into(),
            Row::Find => "Find on FLiNG".into(),
            Row::Import => "Import a file (in Morpheus)…".into(),
            Row::Remove => if armed { "Press again to remove" } else { "Remove trainer" }.into(),
            Row::CheatEngine => "Start Cheat Engine".into(),
            Row::Table(i, on) => {
                let pad = "    ".repeat(i.depth);
                if i.group { format!("{pad}{}", i.name) } else { format!("{pad}{}  {}", if *on { "●" } else { "○" }, i.name) }
            }
            Row::AllOff => "Trainer shows all off".into(),
            Row::Cheat(c, on, v) => {
                let dot = if *on { "●" } else { "○" };
                match v {
                    Some(v) => format!("{dot}  {}  ‹ {v} ›", c.name),
                    None => format!("{dot}  {}", c.name),
                }
            }
        }
    }
}

/// The status line and the rows, rebuilt each frame so a finished download shows at once.
pub(super) fn rows(key: &str, title: &str, cheat_engine: bool) -> (String, Vec<Row>) {
    let info = crate::trainer::get(key);
    let busy = crate::trainer::downloading(key);
    let status = match &info {
        _ if busy => "Downloading…".into(),
        Some(i) => i.label(),
        None => "No trainer downloaded for this game.".into(),
    };
    let mut r = Vec::new();
    if let Some(i) = &info {
        r.extend([Row::Start, Row::Auto(i.auto)]);
    }
    if !busy {
        r.extend([Row::Download(info.is_some()), Row::Find, Row::Import]);
        if info.is_some() {
            r.push(Row::Remove);
        }
    }
    if cheat_engine {
        r.push(Row::CheatEngine);
    }
    let items = crate::cheattable::list(key);
    let states = crate::cheattable::states(key, &items);
    r.extend(items.into_iter().zip(states).map(|(i, on)| Row::Table(i, on)));
    let list = cheats::list(key, title);
    if !list.is_empty() {
        let saved = cheats::load(key);
        r.push(Row::AllOff);
        for c in list {
            let on = saved.on.contains(&c.keys);
            let v = c.default.map(|d| *saved.values.get(&c.keys).unwrap_or(&d));
            r.push(Row::Cheat(c, on, v));
        }
    }
    (status, r)
}

/// Draws the panel where the main buttons are, as plain text rows (the extension's look). Returns the row
/// that was clicked, or `usize::MAX` for Back.
pub(super) fn draw(ui: &mut egui::Ui, k: f32, p: Panel, status: &str, rows: &[Row], lit: bool, sel_fill: Color32) -> Option<usize> {
    let mut click = None;
    super::ovwin::card_frame(24.0 * k, k).show(ui, |ui| {
        let w = 312.0 * k;
        ui.set_width(w);
        ui.spacing_mut().item_spacing.y = 4.0 * k;
        let line = |ui: &mut egui::Ui, text: String, size: f32, sel: bool| {
            let font = super::bold_font(size * k);
            let galley = ui.painter().layout(text, font, Color32::WHITE, w - 16.0 * k);
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, galley.size().y + 16.0 * k), egui::Sense::click());
            if sel {
                ui.painter().rect_filled(rect, 8.0 * k, sel_fill);
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, 8.0 * k, Color32::from_white_alpha(14));
            }
            ui.painter().galley(egui::pos2(rect.left() + 8.0 * k, rect.center().y - galley.size().y / 2.0), galley, Color32::WHITE);
            resp
        };
        if line(ui, "← Back".into(), 21.0, false).clicked() {
            click = Some(usize::MAX);
        }
        ui.label(RichText::new(status).size(16.0 * k).color(Color32::from_gray(0xD0)));
        ui.add_space(6.0 * k);
        egui::ScrollArea::vertical().max_height(528.0 * k).show(ui, |ui| {
            for (i, row) in rows.iter().enumerate() {
                if matches!(row, Row::AllOff) {
                    ui.label(RichText::new("Cheats are switched when the overlay closes. Type values in the trainer.").size(14.0 * k).color(Color32::GRAY));
                }
                let sel = lit && i == p.sel;
                let resp = line(ui, row.text(p.armed), 19.0, sel);
                if sel && p.scroll {
                    resp.scroll_to_me(None);
                }
                if resp.clicked() {
                    click = Some(i);
                }
            }
        });
    });
    click
}

impl App {
    /// A controller press while the panel is open. Returns true when the overlay should close.
    pub(super) fn trainer_pad(&mut self, ev: PadEvent, key: &str, title: &str, actions: &mut Vec<Action>) -> bool {
        let Some(mut p) = self.ov_trainer else { return false };
        let (_, rows) = rows(key, title, !crate::launch::cheat_engine_exe(&self.settings.data.cheat_engine).is_empty());
        p.sel = p.sel.min(rows.len().saturating_sub(1));
        match ev {
            PadEvent::Dir(Dir::Up) => (p.sel, p.armed, p.scroll) = (p.sel.saturating_sub(1), false, true),
            PadEvent::Dir(Dir::Down) => (p.sel, p.armed, p.scroll) = ((p.sel + 1).min(rows.len().saturating_sub(1)), false, true),
            PadEvent::Dir(d @ (Dir::Left | Dir::Right)) => {
                if let Some(Row::Cheat(c, _, Some(v))) = rows.get(p.sel) {
                    let start = c.default.unwrap_or(1.0);
                    let step = if start <= 10.0 { 0.5 } else if start <= 100.0 { 5.0 } else { (start / 10.0).round() };
                    let mut s = cheats::load(key);
                    let v = v + if d == Dir::Left { -step } else { step };
                    s.values.insert(c.keys.clone(), v.clamp(0.0, 99_999_999.0));
                    cheats::save(key, &s);
                }
            }
            PadEvent::A => {
                self.ov_trainer = Some(p);
                return self.trainer_row(p.sel, key, title, actions);
            }
            PadEvent::B => {
                self.ov_trainer = None;
                return false;
            }
            PadEvent::Start => return true,
            _ => {}
        }
        self.ov_trainer = Some(p);
        false
    }

    /// A row was picked. Returns true when the overlay should close (something else needs the screen).
    pub(super) fn trainer_row(&mut self, i: usize, key: &str, title: &str, actions: &mut Vec<Action>) -> bool {
        if i == usize::MAX {
            self.ov_trainer = None;
            return false;
        }
        let Some(mut p) = self.ov_trainer else { return false };
        let (_, rows) = rows(key, title, !crate::launch::cheat_engine_exe(&self.settings.data.cheat_engine).is_empty());
        let Some(row) = rows.get(i) else { return false };
        let armed = p.armed;
        (p.sel, p.armed) = (i, false);
        let mut leave = false;
        let mut op = |o: TrainerOp| actions.push(Action::Trainer(key.to_string(), o));
        match row {
            // these open a window of their own
            Row::Start => (op(TrainerOp::Start), leave = true).1,
            Row::CheatEngine => (op(TrainerOp::CeStart), leave = true).1,
            Row::Find => (op(TrainerOp::Find), leave = true).1,
            // Morpheus's trainer window: a file picker would open underneath the overlay
            Row::Import => {
                self.trainer_open = Some(key.to_string());
                self.focus_window = true;
                leave = true;
            }
            Row::Download(_) => op(TrainerOp::Download),
            Row::Remove if armed => op(TrainerOp::Remove),
            Row::Remove => p.armed = true,
            Row::Auto(on) => {
                let delay = crate::trainer::get(key).map_or(crate::trainer::DEFAULT_DELAY, |t| t.delay_s);
                crate::trainer::set_auto(key, !on, delay);
            }
            Row::Table(item, on) => {
                if !item.group {
                    crate::cheattable::set(key, item, !on);
                }
            }
            Row::AllOff => cheats::forget_sent(key),
            Row::Cheat(c, on, _) => {
                let mut s = cheats::load(key);
                if *on { s.on.remove(&c.keys) } else { s.on.insert(c.keys.clone()) };
                cheats::save(key, &s);
            }
        }
        self.ov_trainer = Some(p);
        if leave {
            crate::windows::KEEP_FOCUS.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        leave
    }
}
