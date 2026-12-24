//! Per-game extras, ported from the ThemeExtras Playnite extension's "settable properties": a personal star
//! rating (Playnite's 0-100 user score), a completion status and free-form notes for every game.
//!
//! Playnite keeps these on the game in its database; Morpheus keeps them in ~/.config/morpheus/extras.json, keyed by
//! the entry key (`steam:<appid>` / `local:<id>`) like favorites and hidden games. Games with nothing set take
//! no room in the file.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Playnite's default completion statuses, in its order. The first one is what a game has until one is chosen.
pub const STATUSES: [&str; 8] = ["Not Played", "Played", "Beaten", "Completed", "Playing", "Abandoned", "On Hold", "Plan to Play"];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Extras {
    /// 0..=100 in steps of 10 (half a star = 10). `None` = not rated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<u8>,
    /// One of `STATUSES`; empty = never chosen.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

impl Extras {
    fn is_empty(&self) -> bool {
        self.score.is_none() && self.status.is_empty() && self.notes.is_empty()
    }

    /// The status to show: the stored one, or the default.
    pub fn status_or_default(&self) -> &str {
        if self.status.is_empty() { STATUSES[0] } else { &self.status }
    }
}

/// The file's contents with its reading and writing, so tests can use a temporary file.
#[derive(Debug, Default)]
pub struct Store {
    path: PathBuf,
    map: BTreeMap<String, Extras>,
}

impl Store {
    pub fn load(path: &Path) -> Store {
        let map = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Store { path: path.to_path_buf(), map }
    }

    pub fn get(&self, key: &str) -> Extras {
        self.map.get(key).cloned().unwrap_or_default()
    }

    /// Changes one game's entry and writes the file. An entry that ends up empty is removed.
    pub fn edit(&mut self, key: &str, f: impl FnOnce(&mut Extras)) {
        let mut e = self.map.remove(key).unwrap_or_default();
        f(&mut e);
        if !e.is_empty() {
            self.map.insert(key.to_string(), e);
        }
        self.save();
    }

    fn save(&self) {
        if let Some(d) = self.path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(t) = serde_json::to_string_pretty(&self.map) {
            // written next to the file first so a crash never leaves half a file
            let tmp = self.path.with_extension("json.tmp");
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, &self.path);
            }
        }
    }

    pub fn score_of(&self, key: &str) -> Option<u8> {
        self.map.get(key).and_then(|e| e.score)
    }
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

fn path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/extras.json")
}

fn with<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    let mut g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(|| Store::load(&path())))
}

pub fn get(key: &str) -> Extras {
    with(|s| s.get(key))
}

pub fn score_of(key: &str) -> Option<u8> {
    with(|s| s.score_of(key))
}

pub fn set_score(key: &str, score: Option<u8>) {
    with(|s| s.edit(key, |e| e.score = score.map(|v| v.min(100))));
}

pub fn set_status(key: &str, status: &str) {
    // the default is stored as "nothing chosen" so it takes no room
    let status = if status == STATUSES[0] { "" } else { status };
    with(|s| s.edit(key, |e| e.status = status.to_string()));
}

pub fn set_notes(key: &str, notes: &str) {
    with(|s| s.edit(key, |e| e.notes = notes.to_string()));
}

/// Half-stars (0..=10) for a 0-100 score, rounded to the nearest half star.
pub fn halves(score: Option<u8>) -> u8 {
    ((score.unwrap_or(0) as u16 + 5) / 10).min(10) as u8
}

/// The score for a number of half-stars; 0 half-stars = not rated.
pub fn score_for_halves(h: u8) -> Option<u8> {
    (h > 0).then(|| h.min(10) * 10)
}

/// What a click on the star bar does: clicking the rating that is already set clears it.
pub fn after_click(current: Option<u8>, clicked_halves: u8) -> Option<u8> {
    let new = score_for_halves(clicked_halves);
    if new == current { None } else { new }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_round_to_the_nearest_half_star() {
        assert_eq!(halves(None), 0);
        assert_eq!(halves(Some(0)), 0);
        assert_eq!(halves(Some(100)), 10);
        assert_eq!(halves(Some(70)), 7);
        assert_eq!(halves(Some(74)), 7);
        assert_eq!(halves(Some(75)), 8); // a Playnite score of 75 shows as four stars
        assert_eq!(score_for_halves(0), None);
        assert_eq!(score_for_halves(7), Some(70));
        assert_eq!(score_for_halves(99), Some(100));
    }

    #[test]
    fn clicking_the_current_rating_clears_it() {
        assert_eq!(after_click(None, 6), Some(60));
        assert_eq!(after_click(Some(60), 6), None);
        assert_eq!(after_click(Some(60), 8), Some(80));
    }

    #[test]
    fn store_round_trips_and_drops_empty_entries() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("morpheus/extras.json");
        let mut s = Store::load(&p);
        s.edit("steam:10", |e| {
            e.score = Some(80);
            e.status = "Beaten".into();
            e.notes = "good one".into();
        });
        let s2 = Store::load(&p);
        assert_eq!(s2.get("steam:10"), Extras { score: Some(80), status: "Beaten".into(), notes: "good one".into() });
        assert_eq!(s2.score_of("steam:10"), Some(80));
        assert_eq!(s2.get("steam:11"), Extras::default());

        let mut s3 = Store::load(&p);
        s3.edit("steam:10", |e| *e = Extras::default());
        assert!(!std::fs::read_to_string(&p).unwrap().contains("steam:10"));
    }

    #[test]
    fn default_status_is_shown_but_not_stored() {
        let e = Extras::default();
        assert_eq!(e.status_or_default(), "Not Played");
        let e = Extras { status: "Playing".into(), ..Default::default() };
        assert_eq!(e.status_or_default(), "Playing");
    }

    #[test]
    fn a_broken_file_is_read_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("extras.json");
        std::fs::write(&p, "{not json").unwrap();
        assert_eq!(Store::load(&p).get("local:1"), Extras::default());
    }
}
