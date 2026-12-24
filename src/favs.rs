//! Favorite games (the star), kept in ~/.config/morpheus/favorites.json.
use std::collections::BTreeSet;
use std::sync::Mutex;

static FAVS: Mutex<Option<BTreeSet<String>>> = Mutex::new(None);

fn path() -> std::path::PathBuf {
    dirs::config_dir().unwrap_or_else(|| std::path::PathBuf::from(".")).join("morpheus/favorites.json")
}

fn with<R>(f: impl FnOnce(&mut BTreeSet<String>) -> R) -> R {
    let mut g = FAVS.lock().unwrap();
    let set = g.get_or_insert_with(|| {
        std::fs::read_to_string(path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    });
    f(set)
}

pub fn is(key: &str) -> bool {
    with(|s| s.contains(key))
}

pub fn toggle(key: &str) {
    with(|s| {
        if !s.remove(key) {
            s.insert(key.to_string());
        }
        let p = path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(t) = serde_json::to_string(&*s) {
            let _ = std::fs::write(p, t);
        }
    });
}

/// Hidden games, kept in ~/.config/morpheus/hidden.json.
pub mod hidden {
    use std::collections::BTreeSet;
    use std::sync::Mutex;

    static SET: Mutex<Option<BTreeSet<String>>> = Mutex::new(None);

    fn path() -> std::path::PathBuf {
        super::path().with_file_name("hidden.json")
    }

    fn with<R>(f: impl FnOnce(&mut BTreeSet<String>) -> R) -> R {
        let mut g = SET.lock().unwrap_or_else(|e| e.into_inner());
        f(g.get_or_insert_with(|| std::fs::read_to_string(path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()))
    }

    pub fn is(key: &str) -> bool {
        with(|s| s.contains(key))
    }

    pub fn toggle(key: &str) {
        with(|s| {
            if !s.remove(key) {
                s.insert(key.to_string());
            }
            let p = path();
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            if let Ok(t) = serde_json::to_string(&*s) {
                let _ = std::fs::write(p, t);
            }
        });
    }
}

/// Small sets of game keys, each in its own file next to favorites.json.
macro_rules! key_set {
    ($(#[$doc:meta])* $name:ident, $file:literal) => {
        $(#[$doc])*
        pub mod $name {
            use std::collections::BTreeSet;
            use std::sync::Mutex;

            static SET: Mutex<Option<BTreeSet<String>>> = Mutex::new(None);

            fn path() -> std::path::PathBuf {
                super::path().with_file_name($file)
            }

            fn with<R>(f: impl FnOnce(&mut BTreeSet<String>) -> R) -> R {
                let mut g = SET.lock().unwrap_or_else(|e| e.into_inner());
                f(g.get_or_insert_with(|| std::fs::read_to_string(path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()))
            }

            fn save(s: &BTreeSet<String>) {
                let p = path();
                if let Some(d) = p.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                if let Ok(t) = serde_json::to_string(s) {
                    let _ = std::fs::write(p, t);
                }
            }

            pub fn is(key: &str) -> bool {
                with(|s| s.contains(key))
            }

            pub fn set(key: &str, on: bool) {
                with(|s| {
                    if on { s.insert(key.to_string()) } else { s.remove(key) };
                    save(s);
                });
            }

            pub fn count() -> usize {
                with(|s| s.len())
            }

            pub fn clear() {
                with(|s| {
                    s.clear();
                    save(s);
                });
            }
        }
    };
}

key_set!(
    /// Games pinned to the top of the list.
    pinned, "pinned.json");
key_set!(
    /// Games removed from Morpheus (their files stay).
    removed, "removed.json");
