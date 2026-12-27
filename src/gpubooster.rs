//! Settings → Maintenance → GPU booster: remove or restore CachyOS's "GPU Boosters" packages.
//! They give the focused window priority in graphics memory; on some systems that makes a game
//! crawl until it is alt-tabbed.

use eframe::egui::{self, RichText};
use std::process::Command;
use std::sync::Mutex;

const PACKAGES: [&str; 3] = ["dmemcg-booster", "plasma-foreground-booster", "plasma-foreground-booster-dmemcg"];
const DEFAULT_RESTORE: [&str; 2] = ["dmemcg-booster", "plasma-foreground-booster"];

#[derive(Default)]
struct State {
    installed: Option<Vec<String>>,
    busy: bool,
    message: String,
}

static STATE: Mutex<State> = Mutex::new(State { installed: None, busy: false, message: String::new() });

fn installed() -> Vec<String> {
    PACKAGES
        .iter()
        .filter(|p| Command::new("pacman").args(["-Qq", p]).output().is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == **p))
        .map(|p| p.to_string())
        .collect()
}

/// Run pacman through pkexec (password prompt) without freezing the window.
fn run(ctx: &egui::Context, args: Vec<String>) {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let result = Command::new("pkexec").arg("pacman").args(&args).output();
        let message = match result {
            Ok(o) if o.status.success() => "Done. Restart your computer for it to take effect.".to_string(),
            Ok(o) => format!("Nothing changed: {}", String::from_utf8_lossy(&o.stderr).trim()),
            Err(e) => format!("Could not start pkexec: {e}"),
        };
        let now = installed();
        if let Ok(mut s) = STATE.lock() {
            *s = State { installed: Some(now), busy: false, message };
        }
        ctx.request_repaint();
    });
}

pub fn ui(ui: &mut egui::Ui) {
    ui.label(RichText::new("GPU booster").strong());
    ui.label(
        "CachyOS's \"GPU Boosters\" try to keep the game you are looking at in fast graphics memory. \
         On some PCs they do the opposite: the game runs slowly or stutters, and gets fast again for a \
         while after you Alt+Tab out and back.",
    );
    ui.label("If that sounds like your game, remove the booster and restart the computer. You can put it back here at any time.");
    ui.add_space(6.0);

    if crate::launch::find_in_path("pacman").is_none() {
        ui.label(RichText::new("This needs pacman (CachyOS / Arch).").weak());
        return;
    }
    let Ok(mut state) = STATE.lock() else { return };
    let have = state.installed.get_or_insert_with(installed).clone();
    let busy = state.busy;
    ui.label(if have.is_empty() { "Status: not installed".to_string() } else { format!("Status: installed ({})", have.join(", ")) });

    let mut args: Option<Vec<String>> = None;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!busy && !have.is_empty(), egui::Button::new("Remove GPU booster"))
            .on_hover_text("Uninstalls the booster packages. Asks for your password.")
            .clicked()
        {
            args = Some(["-R", "--noconfirm"].iter().map(|s| s.to_string()).chain(have.iter().cloned()).collect());
        }
        if ui
            .add_enabled(!busy && have.is_empty(), egui::Button::new("Put it back"))
            .on_hover_text("Installs the booster packages again. Asks for your password.")
            .clicked()
        {
            args = Some(["-S", "--noconfirm", "--needed"].iter().chain(DEFAULT_RESTORE.iter()).map(|s| s.to_string()).collect());
        }
        if ui.add_enabled(!busy, egui::Button::new("Check again")).clicked() {
            state.installed = None;
        }
        if busy {
            ui.spinner();
        }
    });
    if !state.message.is_empty() {
        ui.label(&state.message);
    }
    if let Some(args) = args {
        state.busy = true;
        state.message.clear();
        drop(state);
        run(ui.ctx(), args);
    }
}
