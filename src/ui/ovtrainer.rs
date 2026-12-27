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
pub(super) fn rows(key: &str, title: &str) -> (String, Vec<Row>) {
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

/// Draws the panel; returns the row that was clicked, or `usize::MAX` for Back.
pub(super) fn draw(ctx: &egui::Context, k: f32, p: Panel, status: &str, rows: &[Row], lit: bool, sel_fill: Color32) -> Option<usize> {
    let mut click = None;
    egui::Area::new(egui::Id::new("ov_trainer")).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).order(egui::Order::Foreground).show(ctx, |ui| {
        super::ovwin::card_frame(24.0 * k, k).show(ui, |ui| {
            ui.set_width(520.0 * k);
            ui.label(RichText::new("Trainer").size(28.0 * k).strong().color(Color32::WHITE));
            ui.label(RichText::new(status).size(15.0 * k).color(Color32::LIGHT_GRAY));
            if rows.iter().any(|r| matches!(r, Row::Cheat(..))) {
                ui.label(RichText::new("Cheats are switched when the overlay closes. Type values in the trainer.").size(14.0 * k).color(Color32::GRAY));
            }
            egui::ScrollArea::vertical().max_height(600.0 * k).show(ui, |ui| {
                for (i, row) in rows.iter().enumerate() {
                    let sel = lit && i == p.sel;
                    let text = RichText::new(row.text(p.armed)).size(19.0 * k).color(Color32::WHITE);
                    let mut b = egui::Button::new(text).min_size(egui::vec2(500.0 * k, 40.0 * k));
                    if sel {
                        b = b.fill(sel_fill);
                    }
                    let resp = ui.add(b);
                    if sel && p.scroll {
                        resp.scroll_to_me(None);
                    }
                    if resp.clicked() {
                        click = Some(i);
                    }
                }
            });
            if ui.button(RichText::new("← Back").size(17.0 * k)).clicked() {
                click = Some(usize::MAX);
            }
        });
    });
    click
}

impl App {
    /// A controller press while the panel is open. Returns true when the overlay should close.
    pub(super) fn trainer_pad(&mut self, ev: PadEvent, key: &str, title: &str, actions: &mut Vec<Action>) -> bool {
        let Some(mut p) = self.ov_trainer else { return false };
        let (_, rows) = rows(key, title);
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
        let (_, rows) = rows(key, title);
        let Some(row) = rows.get(i) else { return false };
        let armed = p.armed;
        (p.sel, p.armed) = (i, false);
        let mut leave = false;
        let mut op = |o: TrainerOp| actions.push(Action::Trainer(key.to_string(), o));
        match row {
            // these open a window of their own
            Row::Start => (op(TrainerOp::Start), leave = true).1,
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
