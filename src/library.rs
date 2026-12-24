//! The unified game list: Steam games found on disk plus user-added local games.

use crate::steam::SteamGame;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// What was found out about a local game (see `metadata.rs`). Everything is optional.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub developer: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub genres: Vec<String>,
    /// As Steam writes it, e.g. "17 Sep, 2020".
    #[serde(default)]
    pub release: String,
    /// Metacritic score, 0 = none.
    #[serde(default)]
    pub score: u32,
    /// The Steam store page the information came from, 0 = none found.
    #[serde(default)]
    pub steam_appid: u32,
    /// When the lookup last ran (unix seconds), 0 = never. A game that was looked up once and not
    /// found isn't looked up again on every start.
    #[serde(default)]
    pub checked: u64,
    /// The source answered about developer, genres and so on: don't ask again for missing ones.
    #[serde(default)]
    pub facts_done: bool,
}

impl Meta {
    pub fn is_default(&self) -> bool {
        *self == Meta::default()
    }

    /// Something to show (the lookup having run and found nothing doesn't count).
    #[allow(dead_code)]
    pub fn has_info(&self) -> bool {
        !self.description.is_empty() || !self.developer.is_empty() || !self.publisher.is_empty() || !self.genres.is_empty() || !self.release.is_empty() || self.score > 0
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LocalGame {
    pub id: String,
    pub name: String,
    /// Path to an executable, or a full command line such as `wine game.exe`.
    pub command: String,
    #[serde(default)]
    pub args: String,
    #[serde(default)]
    pub workdir: String,
    /// Optional cover image (png/jpg).
    #[serde(default)]
    pub cover: String,
    /// The system the game runs on, e.g. "Sony PlayStation 2". Empty = plain PC game. Emulator
    /// support fills this in for emulated games; the list can be grouped by it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub platform: String,
    /// Description, developer, ... downloaded from Steam's store.
    #[serde(default, skip_serializing_if = "Meta::is_default")]
    pub meta: Meta,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Steam(SteamGame),
    Local(LocalGame),
}

impl Entry {
    pub fn key(&self) -> String {
        match self {
            Entry::Steam(g) => format!("steam:{}", g.appid),
            Entry::Local(g) => format!("local:{}", g.id),
        }
    }

    /// Steam games that are in the account but not on disk are the only entries that are not installed.
    pub fn is_installed(&self) -> bool {
        match self {
            Entry::Steam(g) => g.installed,
            Entry::Local(g) if g.command.starts_with(crate::heroic::LINK) => false,
            Entry::Local(_) => true,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Entry::Steam(g) => &g.name,
            Entry::Local(g) => &g.name,
        }
    }

    pub fn source_label(&self) -> &'static str {
        match self {
            Entry::Steam(_) => "Steam",
            Entry::Local(g) if g.id.starts_with(crate::recomp::ID_PREFIX) => "RecompLauncher",
            Entry::Local(g) => crate::heroic::store_name(&g.id).unwrap_or("Local"),
        }
    }

    /// The folder a local game lives in: its working folder, else RecompLauncher's install path, else the
    /// folder of its program when that is a full path to a file.
    pub fn local_folder(g: &LocalGame, recomp_data: &str) -> Option<PathBuf> {
        if !g.workdir.trim().is_empty() {
            return Some(expand_tilde(g.workdir.trim()));
        }
        if g.id.starts_with(crate::recomp::ID_PREFIX) {
            return crate::recomp::install_dir(recomp_data, &g.id);
        }
        let program = expand_tilde(g.command.trim().trim_matches(['"', '\'']));
        (program.is_absolute() && program.is_file()).then(|| program.parent().map(PathBuf::from)).flatten()
    }

    /// Where the game came from, for the details page.
    pub fn origin_label(&self) -> &'static str {
        match self {
            Entry::Steam(_) => "Steam",
            Entry::Local(g) if g.id.starts_with(crate::recomp::ID_PREFIX) => "RecompLauncher",
            Entry::Local(g) if g.id.starts_with(crate::emu::ID_PREFIX) => "Emulator",
            Entry::Local(g) => crate::heroic::store_name(&g.id).unwrap_or("Local game"),
        }
    }

    /// The platform the game belongs to (see `LocalGame::platform`).
    pub fn platform(&self) -> &str {
        match self {
            Entry::Local(g) if !g.platform.trim().is_empty() => g.platform.trim(),
            _ => crate::grouping::DEFAULT_PLATFORM,
        }
    }

    pub fn cover(&self) -> Option<PathBuf> {
        match self {
            Entry::Steam(g) => g.cover.clone(),
            Entry::Local(g) if !g.cover.trim().is_empty() => {
                let p = expand_tilde(g.cover.trim());
                p.is_file().then_some(p)
            }
            Entry::Local(_) => None,
        }
    }
}

pub fn expand_tilde(p: &str) -> PathBuf {
    if p == "~" {
        return dirs::home_dir().unwrap_or_else(|| PathBuf::from(p));
    }
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(p)
}

pub fn new_id() -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{nanos:x}")
}

/// Merges both sources, sorted by name (case-insensitive).
pub fn merge(steam: &[SteamGame], local: &[LocalGame]) -> Vec<Entry> {
    let mut all: Vec<Entry> = steam
        .iter()
        .cloned()
        .map(Entry::Steam)
        .chain(local.iter().cloned().map(Entry::Local))
        .collect();
    all.sort_by_key(|e| e.name().to_lowercase());
    all
}

pub struct LocalStore {
    path: PathBuf,
    pub games: Vec<LocalGame>,
}

impl LocalStore {
    pub fn default_path() -> PathBuf {
        dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/local_games.json")
    }

    pub fn load() -> Self {
        Self::load_from(Self::default_path())
    }

    pub fn load_from(path: PathBuf) -> Self {
        let mut games: Vec<LocalGame> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        // Names taken from folders before the "-PC" kind of tag was dropped.
        for g in &mut games {
            let tail = g.name.rsplit_once('-').map(|(_, t)| t.to_ascii_lowercase());
            if !g.name.contains(' ') && tail.is_some_and(|t| ["pc", "win", "windows", "linux", "portable"].contains(&t.as_str())) {
                g.name = crate::names::clean(&g.name);
            }
        }
        Self { path, games }
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&self.games)?)?;
        std::fs::rename(tmp, &self.path)
    }

    /// Inserts a new game or replaces the one with the same id.
    pub fn upsert(&mut self, game: LocalGame) {
        match self.games.iter_mut().find(|g| g.id == game.id) {
            Some(slot) => *slot = game,
            None => self.games.push(game),
        }
    }

    pub fn remove(&mut self, id: &str) {
        self.games.retain(|g| g.id != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(id: &str, name: &str) -> LocalGame {
        LocalGame { id: id.into(), name: name.into(), command: "/bin/true".into(), ..Default::default() }
    }

    #[test]
    fn store_round_trips_and_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("nested/dir/games.json");
        let mut s = LocalStore::load_from(path.clone());
        assert!(s.games.is_empty());
        s.upsert(local("a", "Alpha"));
        s.upsert(local("b", "Beta"));
        s.upsert(LocalGame { name: "Alpha 2".into(), ..local("a", "") });
        s.save().unwrap();
        let s2 = LocalStore::load_from(path);
        assert_eq!(s2.games.len(), 2);
        assert_eq!(s2.games[0].name, "Alpha 2");
        let mut s2 = s2;
        s2.remove("a");
        assert_eq!(s2.games.len(), 1);
    }

    #[test]
    fn corrupt_file_loads_empty_and_old_files_lack_optional_fields() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("g.json");
        std::fs::write(&p, "not json").unwrap();
        assert!(LocalStore::load_from(p.clone()).games.is_empty());
        std::fs::write(&p, r#"[{"id":"1","name":"X","command":"x"}]"#).unwrap();
        assert_eq!(LocalStore::load_from(p).games[0].args, "");
    }

    #[test]
    fn merge_sorts_case_insensitively_and_keys_are_distinct() {
        let steam = vec![SteamGame {
            appid: 7,
            name: "beta".into(),
            install_dir: PathBuf::new(),
            size_on_disk: 0,
            last_played: 0,
            cover: None,
            installed: true,
        }];
        let all = merge(&steam, &[local("1", "Alpha"), local("2", "Zeta")]);
        let names: Vec<_> = all.iter().map(|e| e.name()).collect();
        assert_eq!(names, ["Alpha", "beta", "Zeta"]);
        assert_eq!(all[1].key(), "steam:7");
        assert_eq!(all[0].key(), "local:1");
    }

    #[test]
    fn ids_are_unique_and_tilde_expands() {
        assert_ne!(new_id(), {
            std::thread::sleep(std::time::Duration::from_millis(2));
            new_id()
        });
        assert_eq!(expand_tilde("/abs/x"), PathBuf::from("/abs/x"));
        if let Some(h) = dirs::home_dir() {
            assert_eq!(expand_tilde("~/x"), h.join("x"));
        }
    }
}
