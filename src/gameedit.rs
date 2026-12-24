//! What the player changed in "Edit Game Details" (`~/.config/morpheus/game_edits.json`), keyed by the
//! entry key. Only values that differ from what Morpheus finds out itself are kept, so a later
//! metadata download never overwrites an edit and an untouched field keeps following the download.

use crate::library::Meta;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedLink {
    /// `links::Kind::id` when it started as one of Morpheus's own links (keeps its icon), else empty.
    #[serde(default)]
    pub kind: String,
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    /// `None` = the automatic links.
    #[serde(default)]
    pub links: Option<Vec<SavedLink>>,
}

impl Record {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.fields.get(k).map(String::as_str)
    }

    /// Puts the edited values over downloaded (Steam store) information.
    pub fn apply_meta(&self, m: &mut Meta) {
        for (k, v) in [("description", &mut m.description), ("developer", &mut m.developer), ("publisher", &mut m.publisher), ("release", &mut m.release)] {
            if let Some(x) = self.fields.get(k) {
                *v = x.clone();
            }
        }
        if let Some(g) = self.get("genres") {
            m.genres = g.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
        }
        if let Some(c) = self.get("critic") {
            m.score = c.trim().parse().unwrap_or(0);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.links.is_none()
    }
}

static STORE: Mutex<Option<BTreeMap<String, Record>>> = Mutex::new(None);

fn path() -> std::path::PathBuf {
    dirs::config_dir().unwrap_or_else(|| ".".into()).join("morpheus/game_edits.json")
}

fn with<T>(f: impl FnOnce(&mut BTreeMap<String, Record>) -> T) -> T {
    let mut g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(|| std::fs::read_to_string(path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()))
}

pub fn get(key: &str) -> Record {
    let mut r = with(|m| m.get(key).cloned().unwrap_or_default());
    // the SCSKiller link was removed: drop it from link lists saved before
    if let Some(links) = &mut r.links {
        links.retain(|l| l.kind != "scskiller");
    }
    r
}

/// Every value some game has in `field` (comma lists split), for the drop-down suggestions.
pub fn known(field: &str) -> Vec<String> {
    let mut v: Vec<String> = with(|m| m.values().filter_map(|r| r.get(field)).flat_map(|s| s.split(',')).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect());
    v.sort();
    v.dedup();
    v
}

pub fn set(key: &str, rec: Record) -> Result<(), String> {
    with(|m| {
        if rec.is_empty() {
            m.remove(key);
        } else {
            m.insert(key.to_string(), rec);
        }
        let p = path();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(m).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        std::fs::rename(tmp, p).map_err(|e| e.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_win_over_downloaded_information_and_the_rest_stays() {
        let mut r = Record::default();
        r.fields.insert("genres".into(), "RPG, Strategy".into());
        r.fields.insert("developer".into(), "Me".into());
        let mut m = Meta { developer: "Them".into(), publisher: "Pub".into(), ..Default::default() };
        r.apply_meta(&mut m);
        assert_eq!((m.developer.as_str(), m.publisher.as_str(), m.genres.len()), ("Me", "Pub", 2));
    }
}
