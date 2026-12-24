//! The notification list behind the bell in the top bar (like Playnite's): short lines that stay until
//! dismissed, kept in `~/.config/morpheus/notices.json` so a restart doesn't lose them.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub id: u64,
    pub text: String,
    /// For "update available" lines: the id of the component (see `updates::Item::id`), so the card can
    /// offer "Update now". Missing in notices saved by older versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<String>,
}

const MAX: usize = 40;

fn path() -> std::path::PathBuf {
    dirs::config_dir().unwrap_or_else(|| std::path::PathBuf::from(".")).join("morpheus/notices.json")
}

pub fn load() -> Vec<Notice> {
    std::fs::read_to_string(path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save(list: &[Notice]) {
    let p = path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(t) = serde_json::to_string_pretty(list) {
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, t).is_ok() {
            let _ = std::fs::rename(tmp, p);
        }
    }
}

/// Puts a line at the top. The same text twice is kept once; only the newest `MAX` stay.
/// Returns false when nothing was added.
pub fn add(list: &mut Vec<Notice>, text: &str) -> bool {
    add_for(list, text, None)
}

/// Like `add`, for a line about a component update (`update` = the component's id).
pub fn add_for(list: &mut Vec<Notice>, text: &str, update: Option<&str>) -> bool {
    let text = text.trim();
    if text.is_empty() || list.iter().any(|n| n.text == text) {
        return false;
    }
    let id = list.iter().map(|n| n.id).max().unwrap_or(0) + 1;
    list.insert(0, Notice { id, text: text.to_string(), update: update.map(str::to_string) });
    list.truncate(MAX);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_new_first_unique_and_capped() {
        let mut l = Vec::new();
        assert!(add(&mut l, "one"));
        assert!(add(&mut l, "two"));
        assert!(!add(&mut l, "one"));
        assert!(!add(&mut l, "  "));
        assert_eq!(l.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["two", "one"]);
        assert_ne!(l[0].id, l[1].id);
        assert!(add_for(&mut l, "up", Some("opti-edge")));
        assert_eq!(l[0].update.as_deref(), Some("opti-edge"));
        let old: Notice = serde_json::from_str(r#"{"id":1,"text":"x"}"#).unwrap();
        assert_eq!(old.update, None);
        for i in 0..60 {
            add(&mut l, &format!("n{i}"));
        }
        assert_eq!(l.len(), MAX);
        assert_eq!(l[0].text, "n59");
    }
}
