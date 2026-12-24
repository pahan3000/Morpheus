//! Link icons, ported from the ThemeExtras Playnite extension (`LinkExt.GetIconAsync`).
//!
//! For a link's address the host name is tried first, then its parent domains (`store.steampowered.com` →
//! `steampowered.com`), and for each of them, in ThemeExtras' order:
//!   1. the user's own icons: a .ico / .png / .jpg named like the domain anywhere under
//!      ~/.config/morpheus/LinkIcons (ThemeExtras' "user link icon directory"),
//!   2. the Font Awesome brands table (Steam, Discord, YouTube, Reddit, ...),
//!   3. the brands font table (Epic Games, Ubisoft),
//!   4. the bundled icons (Bethesda, GOG, Humble Bundle, Origin).
//! (ThemeExtras' theme resources and the theme manifest's `WebsiteIconsPath` have no counterpart in Morpheus.)
//! When none of that matches, the icon cached for the exact host in ~/.config/morpheus/LinkIconCache is used, and
//! else the site's favicon is downloaded from Google's favicon service (32 px) and kept there as `<host>.ico`.
//! A link without an icon (and a folder link, which has no host) gets the plain link glyph.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fam {
    /// Font Awesome 6 Brands.
    FontAwesome,
    /// ThemeExtras' own brands font.
    Brands,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Icon {
    Font(char, Fam),
    /// An encoded picture (png / jpeg / ico as found).
    Image(Arc<Vec<u8>>),
}

/// Vortex's own icon (the link to Vortex points at a GitHub page, which would otherwise give it GitHub's).
pub const VORTEX_PNG: &[u8] = include_bytes!("assets/linkicons/vortex.png");

const FONT_AWESOME: &[(&str, char)] = &[
    ("steamcommunity.com", '\u{f1b6}'),
    ("steampowered.com", '\u{f1b6}'),
    ("discord.gg", '\u{f392}'),
    ("discord.com", '\u{f392}'),
    ("discordapp.com", '\u{f392}'),
    ("twitch.tv", '\u{f1e8}'),
    ("facebook.com", '\u{f09a}'),
    ("twitter.com", '\u{f099}'),
    ("amazon.com", '\u{f270}'),
    ("apple.com", '\u{f179}'),
    ("battle.net", '\u{f835}'),
    ("github.com", '\u{f09b}'),
    ("xbox.com", '\u{f412}'),
    ("microsoft.com", '\u{f17a}'),
    ("itch.io", '\u{f83a}'),
    ("wikipedia.org", '\u{f266}'),
    ("playstation.com", '\u{f3df}'),
    ("play.google.com", '\u{f3ab}'),
    ("google.com", '\u{f1a0}'),
    ("spotify.com", '\u{f1bc}'),
    ("kickstarter.com", '\u{f3bc}'),
    ("mixer.com", '\u{e056}'),
    ("napster.com", '\u{f3d2}'),
    ("patreon.com", '\u{f3d9}'),
    ("paypal.com", '\u{f1ed}'),
    ("pinterest.com", '\u{f0d2}'),
    ("reddit.com", '\u{f1a1}'),
    ("soundcloud.com", '\u{f1be}'),
    ("teamspeak.com", '\u{f4f9}'),
    ("telegram.org", '\u{f2c6}'),
    ("tiktok.com", '\u{e07b}'),
    ("tumblr.com", '\u{f173}'),
    ("unity.com", '\u{e049}'),
    ("youtube.com", '\u{f167}'),
    ("wordpress.com", '\u{f411}'),
    ("instagram.com", '\u{f16d}'),
    ("www.instagram.com", '\u{f16d}'),
];

const BRANDS_FONT: &[(&str, char)] = &[
    ("epicgames.com", '\u{e9ea}'),
    ("ubisoftconnect.com", '\u{ec44}'),
    ("ubisoft.com", '\u{ec44}'),
    ("uplay.com", '\u{ec44}'),
];

fn bundled(domain: &str) -> Option<&'static [u8]> {
    Some(match domain {
        "bethesda.net" => include_bytes!("assets/linkicons/bethesda.png"),
        "gog.com" => include_bytes!("assets/linkicons/gog.png"),
        "humblebundle.com" => include_bytes!("assets/linkicons/humble.png"),
        "origin.com" => include_bytes!("assets/linkicons/origin.png"),
        _ => return None,
    })
}

/// The host of an http(s) address, `None` for anything else (a folder path has no host, so no icon).
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let auth = rest.split(['/', '?', '#']).next()?;
    let auth = auth.rsplit('@').next()?;
    let host = auth.split(':').next()?.trim();
    (!host.is_empty()).then(|| host.to_string())
}

const EXTS: [&str; 3] = ["ico", "png", "jpg"];

fn has_icon_ext(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// A picture under `dir` (all sub-folders too) whose name without extension is `domain`, case-insensitive.
fn find_in_dir(dir: &Path, domain: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_in_dir(&p, domain) {
                return Some(f);
            }
        } else if has_icon_ext(&p) && p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case(domain)) {
            return Some(p);
        }
    }
    None
}

fn read_image(p: &Path) -> Option<Icon> {
    let bytes = std::fs::read(p).ok()?;
    decodes(&bytes).then(|| Icon::Image(Arc::new(bytes)))
}

fn decodes(bytes: &[u8]) -> bool {
    image::load_from_memory(bytes).is_ok()
}

/// Where the lookup reads and writes.
pub struct Dirs {
    pub user: PathBuf,
    pub cache: PathBuf,
}

/// The whole lookup for one host. `download` fetches the favicon of a host (None = could not).
pub fn resolve(host: &str, dirs: &Dirs, download: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Icon> {
    let mut domain = host.to_string();
    while domain.contains('.') {
        if let Some(i) = find_in_dir(&dirs.user, &domain).and_then(|p| read_image(&p)) {
            return Some(i);
        }
        let lower = domain.to_lowercase();
        if let Some((_, c)) = FONT_AWESOME.iter().find(|(d, _)| *d == lower) {
            return Some(Icon::Font(*c, Fam::FontAwesome));
        }
        if let Some((_, c)) = BRANDS_FONT.iter().find(|(d, _)| *d == lower) {
            return Some(Icon::Font(*c, Fam::Brands));
        }
        if let Some(b) = bundled(&lower) {
            return Some(Icon::Image(Arc::new(b.to_vec())));
        }
        match domain.find('.') {
            Some(i) if i > 0 => domain = domain[i + 1..].to_string(),
            _ => break,
        }
    }
    // the icon cached for this exact host
    for ext in EXTS {
        if let Some(i) = read_image(&dirs.cache.join(format!("{host}.{ext}"))) {
            return Some(i);
        }
    }
    let bytes = download(host)?;
    if !decodes(&bytes) {
        return None;
    }
    let _ = std::fs::create_dir_all(&dirs.cache);
    let _ = std::fs::write(dirs.cache.join(format!("{host}.ico")), &bytes);
    Some(Icon::Image(Arc::new(bytes)))
}

fn favicon(host: &str) -> Option<Vec<u8>> {
    let url = format!("http://www.google.com/s2/favicons?domain={host}&sz=32");
    let out = std::process::Command::new("curl").args(["-fsSL", "--max-time", "10", "-A", "Mozilla/5.0 (Morpheus)", &url]).output().ok()?;
    (out.status.success() && !out.stdout.is_empty()).then_some(out.stdout)
}

fn base() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus")
}

/// ThemeExtras' "user link icon directory": put `<domain>.png` / `.ico` / `.jpg` here to choose an icon.
pub fn user_dir() -> PathBuf {
    base().join("LinkIcons")
}

enum Slot {
    Loading,
    Done(Option<Icon>),
}

static SLOTS: Mutex<Option<HashMap<String, Slot>>> = Mutex::new(None);

/// The icon of a link's address. `None` while it is being looked up (`repaint` is called when it is in) and
/// also for good when there is none: use `pending` to tell the two apart.
pub fn get(url: &str, repaint: impl Fn() + Send + 'static) -> Option<Icon> {
    let host = host_of(url)?;
    let mut g = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    match map.get(&host) {
        Some(Slot::Done(i)) => return i.clone(),
        Some(Slot::Loading) => return None,
        None => {}
    }
    map.insert(host.clone(), Slot::Loading);
    drop(g);
    std::thread::spawn(move || {
        let dirs = Dirs { user: user_dir(), cache: base().join("LinkIconCache") };
        let icon = resolve(&host, &dirs, &favicon);
        SLOTS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(host, Slot::Done(icon));
        repaint();
    });
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs(t: &tempfile::TempDir) -> Dirs {
        Dirs { user: t.path().join("user"), cache: t.path().join("cache") }
    }

    fn png() -> Vec<u8> {
        let mut v = Vec::new();
        image::DynamicImage::new_rgba8(2, 2).write_to(&mut std::io::Cursor::new(&mut v), image::ImageFormat::Png).unwrap();
        v
    }

    #[test]
    fn host_is_taken_from_web_addresses_only() {
        assert_eq!(host_of("https://store.steampowered.com/app/10/").as_deref(), Some("store.steampowered.com"));
        assert_eq!(host_of("http://user@example.com:8080/x?y#z").as_deref(), Some("example.com"));
        assert_eq!(host_of("/home/me/.local/share/Saves"), None);
        assert_eq!(host_of("https://"), None);
    }

    #[test]
    fn subdomains_fall_back_to_the_parent_domain() {
        let t = tempfile::tempdir().unwrap();
        let no = |_: &str| None;
        assert_eq!(resolve("store.steampowered.com", &dirs(&t), &no), Some(Icon::Font('\u{f1b6}', Fam::FontAwesome)));
        assert_eq!(resolve("store.epicgames.com", &dirs(&t), &no), Some(Icon::Font('\u{e9ea}', Fam::Brands)));
        assert!(matches!(resolve("www.gog.com", &dirs(&t), &no), Some(Icon::Image(_))));
    }

    #[test]
    fn user_icons_win_and_are_found_in_sub_folders() {
        let t = tempfile::tempdir().unwrap();
        let d = dirs(&t);
        std::fs::create_dir_all(d.user.join("mine")).unwrap();
        std::fs::write(d.user.join("mine/Steampowered.com.png"), png()).unwrap();
        // the file is named after the parent domain; it is tried before the built-in Steam glyph
        assert!(matches!(resolve("store.steampowered.com", &d, &|_| None), Some(Icon::Image(_))));
    }

    #[test]
    fn favicon_is_downloaded_once_and_then_read_from_the_cache() {
        let t = tempfile::tempdir().unwrap();
        let d = dirs(&t);
        let first = resolve("pcgamingwiki.com", &d, &|h| (h == "pcgamingwiki.com").then(png));
        assert!(matches!(first, Some(Icon::Image(_))));
        assert!(d.cache.join("pcgamingwiki.com.ico").is_file());
        let second = resolve("pcgamingwiki.com", &d, &|_| panic!("must not download again"));
        assert_eq!(first, second);
    }

    #[test]
    fn no_icon_when_nothing_matches_and_the_download_fails_or_is_not_a_picture() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(resolve("example.org", &dirs(&t), &|_| None), None);
        assert_eq!(resolve("example.org", &dirs(&t), &|_| Some(b"<html>".to_vec())), None);
        assert!(!dirs(&t).cache.join("example.org.ico").exists());
    }
}
