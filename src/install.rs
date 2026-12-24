//! Uninstalling. A Steam game is handed to Steam (`steam://uninstall`, which asks before doing anything).
//! A local game's files are moved to the Trash, never deleted outright.

use crate::library::{expand_tilde, Entry, LocalGame};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Opens Steam's own uninstall dialog (it asks before doing anything).
pub fn steam(action: &str, appid: u32) -> Result<(), String> {
    let program = if crate::launch::find_in_path("steam").is_some() { "steam" } else { "xdg-open" };
    let mut child = Command::new(program)
        .arg(format!("steam://{action}/{appid}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("could not reach Steam: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

// ---- Local games -------------------------------------------------------------------------------

/// What uninstalling a local game would move to the Trash, or why Morpheus won't.
pub fn local_target(g: &LocalGame, others: &[LocalGame], recomp_data: &str, home: &Path) -> Result<PathBuf, String> {
    let path = if g.id.starts_with(crate::emu::ID_PREFIX) {
        // An emulated game is its ROM: the folder holds other games and the program is the emulator.
        let rom = shlex::split(&g.args).and_then(|a| a.last().cloned()).map(PathBuf::from);
        rom.filter(|p| p.is_absolute() && p.is_file()).ok_or("its ROM file was not found")?
    } else {
        Entry::local_folder(g, recomp_data).filter(|p| p.is_dir()).ok_or("Morpheus can't tell which folder is this game's. Set its working folder first")?
    };
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (path, home) = (real(&path), real(home));
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let shared = ["games", "game", "downloads", "desktop", "documents", "applications", "roms", "common", "bin", "programs", "drive_c", "program files", "program files (x86)"];
    let system = ["/usr", "/bin", "/sbin", "/lib", "/etc", "/var", "/boot"].iter().any(|s| path.starts_with(s));
    if path.is_dir()
        && (system || home.starts_with(&path) || path.parent() == Some(home.as_path()) || path.components().count() < 4 || shared.contains(&name.as_str()) || path.join("steamapps").exists())
    {
        return Err(format!("{} looks like a shared or system folder, so Morpheus won't move it", path.display()));
    }
    let used = others.iter().filter(|o| o.id != g.id).any(|o| {
        let mut words = vec![o.workdir.clone(), o.command.clone()];
        words.extend(shlex::split(&o.command).unwrap_or_default());
        words.extend(shlex::split(&o.args).unwrap_or_default());
        words.iter().any(|w| !w.is_empty() && real(&expand_tilde(w)).starts_with(&path))
    });
    if used {
        return Err(format!("another game in Morpheus also uses {}", path.display()));
    }
    Ok(path)
}

pub fn trash(path: &Path) -> Result<(), String> {
    let p = path.to_string_lossy().into_owned();
    let tries: [(&str, Vec<&str>); 3] = [("gio", vec!["trash", "--", &p]), ("kioclient", vec!["move", &p, "trash:/"]), ("kioclient5", vec!["move", &p, "trash:/"])];
    for (program, args) in tries {
        if crate::launch::find_in_path(program).is_some() && Command::new(program).args(&args).status().is_ok_and(|s| s.success()) && !path.exists() {
            return Ok(());
        }
    }
    Err("could not move it to the Trash (need gio or kioclient, and a drive that has a Trash)".into())
}

// ---- Window ------------------------------------------------------------------------------------

#[derive(Default)]
pub struct Panel {
    /// A local game waiting for "Move to Trash": (id, name, what moves).
    pub confirm: Option<(String, String, PathBuf)>,
}

impl Panel {
    pub fn is_open(&self) -> bool {
        self.confirm.is_some()
    }

    pub fn close(&mut self) {
        self.confirm = None;
    }

    /// Draws what is open. Returns a status message, and the id of a local game that was trashed.
    pub fn show(&mut self, ctx: &egui::Context) -> (Option<String>, Option<String>) {
        let (mut say, mut removed) = (None, None);
        if let Some((id, name, path)) = self.confirm.clone() {
            egui::Window::new(format!("Uninstall {name}?")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.label("This moves to the Trash:");
                ui.monospace(path.display().to_string());
                ui.label("Saves kept inside it go with it.");
                ui.horizontal(|ui| {
                    if ui.button("Move to Trash").clicked() {
                        match trash(&path) {
                            Ok(()) => {
                                say = Some(format!("{name} uninstalled (it is in the Trash)"));
                                removed = Some(id.clone());
                            }
                            Err(e) => say = Some(format!("{name}: {e}")),
                        }
                        self.confirm = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm = None;
                    }
                });
            });
        }
        (say, removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_games_own_folder_can_be_trashed() {
        let home = tempfile::tempdir().unwrap();
        let games = home.path().join("Games");
        let own = games.join("Hades");
        std::fs::create_dir_all(&own).unwrap();
        let game = |id: &str, dir: &Path| LocalGame { id: id.into(), workdir: dir.to_string_lossy().into_owned(), ..Default::default() };
        let a = game("a", &own);
        assert!(local_target(&a, &[], "", home.path()).is_ok());
        assert!(local_target(&game("b", &games), &[], "", home.path()).is_err());
        assert!(local_target(&game("c", home.path()), &[], "", home.path()).is_err());
        assert!(local_target(&a, &[game("d", &own)], "", home.path()).is_err());
    }
}
