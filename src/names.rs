//! Turns names taken from executables and folders into readable game titles, and prepares the
//! search names used for the metadata lookup. Port of the Playnite overlay's `GameNameCleaner`:
//!
//!   "DarksidersGenesis"        -> "Darksiders Genesis"
//!   "Game-Win64-Shipping.exe"  -> "Game"
//!   "my_game_v1.2"             -> "my game"
//!   "Left4Dead"                -> "Left 4 Dead"
//!
//! Rust's `regex` has no look-around, so the patterns that needed it are written as small
//! character scans (checked against the original patterns on a list of sample names).

use regex::Regex;
use std::path::Path;
use std::sync::LazyLock;

static JUNK_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(win(32|64)|windows(32|64)|x64|x86|x86_?64|amd64|64-?bit|32-?bit|shipping|binaries|noeditor|retail|portable|dx\d{1,2})$").unwrap()
});
static BRACKETS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\]]*\]|\([^)]*\)").unwrap());
static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(^|[^A-Za-z])(?:v|ver|version)\s*\d[\w.\-]*").unwrap());
static TRAILING_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(win|windows|pc|application|executable|exe)$").unwrap());
static BOILERPLATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)[\s_\-]+(application|executable|exe)\s*$").unwrap());
static SEARCH_VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:\s+|[-_])v(?:ersion)?\s*\d+(?:[._-][a-z0-9]+)*\s*$").unwrap());
static SEARCH_BUILD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+(?:build|version)\s*[a-z0-9][a-z0-9._-]*\s*$").unwrap());
static FALLBACK_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:\s+|\s*[-:–]\s*)(?:re-?armed|re-?mastered|re-?master|re-?make|re-?loaded|redux|reborn|recompiled|recomp|decomp|hd|hd\s+remaster(?:ed)?|definitive(?:\s+edition)?|complete(?:\s+edition)?|enhanced(?:\s+edition)?|anniversary(?:\s+edition)?|director'?s\s+cut|goty(?:\s+edition)?|game\s+of\s+the\s+year(?:\s+edition)?|deluxe(?:\s+edition)?|special\s+edition|ultimate(?:\s+edition)?|(?:unofficial\s+|fan\s+|native\s+|community\s+)?(?:pc\s+)?(?:port|remake|edition|version|mod)|pc|for\s+pc|windows)\s*$",
    )
    .unwrap()
});
static FALLBACK_BRACKETS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*[\(\[][^\)\]]*[\)\]]").unwrap());

/// Folder / file names that say nothing about the game.
const GENERIC: &[&str] = &[
    "win64", "win32", "windows", "windowsnoeditor", "x64", "x86", "x8664", "amd64", "binaries", "binary", "bin", "bin32", "bin64",
    "release", "retail", "shipping", "game", "games", "app", "client", "launcher", "start", "main", "run", "play", "data",
    "common", "steamapps", "programfiles", "programfilesx86", "apps", "program", "executable", "exe", "pc", "none",
    "application", "linux", "native", "lib", "lib64",
];

/// Letters and digits only, lowercased: the form names are compared in.
pub fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

fn alnum(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// True for names such as "Win64", "Binaries" or "bin": folder / build names, not titles.
pub fn is_generic(name: &str) -> bool {
    let n = norm(name);
    if n.is_empty() || GENERIC.contains(&n.as_str()) {
        return true;
    }
    let parts: Vec<&str> = name
        .trim()
        .split(|c: char| c.is_whitespace() || c == '_' || c == '-' || c == '.')
        .filter(|p| !p.is_empty())
        .collect();
    !parts.is_empty() && parts.iter().all(|p| GENERIC.contains(&norm(p).as_str()) || JUNK_TOKEN.is_match(p))
}

/// "Name-PC", "Name-Linux": a platform tag glued on with a dash.
fn without_platform_tail(s: &str) -> &str {
    match s.rsplit_once('-') {
        Some((head, tail)) if !head.is_empty() && ["pc", "win", "windows", "linux", "portable"].iter().any(|t| tail.eq_ignore_ascii_case(t)) => head,
        _ => s,
    }
}

/// Drops build / platform junk, versions and bracketed notes; keeps the words as written.
pub fn strip_junk(raw: &str) -> String {
    let mut s = without_platform_tail(raw.trim()).to_string();
    if s.len() >= 4 && s.is_char_boundary(s.len() - 4) && s[s.len() - 4..].eq_ignore_ascii_case(".exe") {
        s.truncate(s.len() - 4);
    }
    let s = BRACKETS.replace_all(&s, " ").replace('_', " ");
    let s = VERSION.replace_all(&s, "${1} ").into_owned();
    // Dots become spaces, except inside numbers like 1.2.
    let chars: Vec<char> = s.chars().collect();
    let mut dotless = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        if c == '.' {
            let prev = i > 0 && chars[i - 1].is_ascii_digit();
            let next = i + 1 < chars.len() && chars[i + 1].is_ascii_digit();
            dotless.push(if prev && next { '.' } else { ' ' });
        } else {
            dotless.push(c);
        }
    }
    let mut words: Vec<String> = Vec::new();
    for token in dotless.split_whitespace() {
        if token.contains('-') {
            // "Game-Win64-Shipping": split only when a part is junk, so "Half-Life" stays intact.
            let parts: Vec<&str> = token.split('-').filter(|p| !p.is_empty()).collect();
            if parts.iter().any(|p| JUNK_TOKEN.is_match(p)) {
                for p in parts {
                    if !JUNK_TOKEN.is_match(p) {
                        words.push(p.to_string());
                    }
                }
                continue;
            }
        }
        if JUNK_TOKEN.is_match(token) {
            continue;
        }
        words.push(token.to_string());
    }
    // A trailing bare "Win" / "Windows" is a platform tag, not part of the title.
    while words.len() > 1 && words.last().is_some_and(|w| TRAILING_TAG.is_match(w)) {
        words.pop();
    }
    let joined = words.join(" ");
    let result = joined.trim_matches(|c: char| c == ' ' || c == '-' || c == ':');
    if result.is_empty() {
        raw.trim().to_string()
    } else {
        result.to_string()
    }
}

fn space_where(s: &str, hit: impl Fn(&[char], usize) -> bool) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() + 4);
    for i in 0..c.len() {
        if hit(&c, i) {
            out.push(' ');
        }
        out.push(c[i]);
    }
    out
}

fn split_token(token: &str) -> String {
    // lower|Upper
    let p1 = space_where(token, |c, i| i > 0 && c[i - 1].is_ascii_lowercase() && c[i].is_ascii_uppercase());
    // UPPER|Upper (the last capital of an acronym starts the next word)
    let p2 = space_where(&p1, |c, i| i > 0 && i + 1 < c.len() && c[i - 1].is_ascii_uppercase() && c[i].is_ascii_uppercase() && c[i + 1].is_ascii_lowercase());
    // 3|Upper
    let p3 = space_where(&p2, |c, i| i > 0 && i + 1 < c.len() && c[i - 1].is_ascii_digit() && c[i].is_ascii_uppercase() && c[i + 1].is_ascii_lowercase());
    // abc|3, only for names that start with a capital ("Cyberpunk2077", not "x264")
    if token.chars().next().is_some_and(|c| c.is_uppercase()) {
        space_where(&p3, |c, i| i >= 3 && c[i - 3..i].iter().all(|x| x.is_ascii_lowercase()) && c[i].is_ascii_digit())
    } else {
        p3
    }
}

/// Splits run-together words: "DarksidersGenesis" -> "Darksiders Genesis", "Left4Dead" -> "Left 4 Dead".
pub fn split_words(name: &str) -> String {
    let s = name.trim();
    if s.is_empty() {
        return String::new();
    }
    let single = !s.chars().any(char::is_whitespace);
    let mut words: Vec<String> = Vec::new();
    for token in s.split_whitespace() {
        // Short tokens ("DiRT", "iPad", "McCoy") are left alone unless they are the whole name.
        if (!single && token.chars().count() < 7) || token.contains('-') || token.contains(':') {
            words.push(token.to_string());
        } else {
            let split = split_token(token);
            // "ShadowOfTheColossus" reads "Shadow of the Colossus".
            for (i, w) in split.split(' ').enumerate() {
                let small = i > 0 && ["Of", "The", "And", "For", "To", "In", "On", "At"].contains(&w);
                words.push(if small { w.to_ascii_lowercase() } else { w.to_string() });
            }
        }
    }
    words.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Junk removed and words split: the title shown for a game found on disk.
pub fn clean(raw: &str) -> String {
    split_words(&strip_junk(raw))
}

/// "MaxPayne Application" style names: a file description Windows exes carry.
pub fn has_boilerplate(name: &str) -> bool {
    !name.trim().is_empty() && BOILERPLATE.is_match(name.trim())
}

/// True for names that look generated from a file / folder name rather than typed by a person.
pub fn looks_auto(name: &str) -> bool {
    let n = name.trim();
    if n.is_empty() {
        return false;
    }
    if has_boilerplate(n) || n.to_ascii_lowercase().ends_with(".exe") || n.contains('_') {
        return true;
    }
    if !n.chars().any(char::is_whitespace) {
        return true; // a single run-together word
    }
    n.split(|c: char| c.is_whitespace() || c == '-').any(|t| JUNK_TOKEN.is_match(t))
}

/// File name without its extension; also drops a trailing `.x86_64` / `.x86` (Unity / Godot builds).
pub fn exe_stem(path: &Path) -> String {
    let mut stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // "Game.x86_64" has the extension "x86_64" and the stem "Game": nothing to do. "Game.x86_64.sh" is
    // the one case where the first suffix is left in the stem.
    for tail in [".x86_64", ".x86", ".amd64"] {
        if stem.len() > tail.len() && stem.to_ascii_lowercase().ends_with(tail) {
            stem.truncate(stem.len() - tail.len());
        }
    }
    stem
}

/// Best title when only the executable is known: its own name unless that is generic, else the
/// nearest folder above it that isn't. `None` when nothing usable is found.
pub fn from_path(exe: &Path) -> Option<String> {
    let stem = exe_stem(exe);
    let cleaned = strip_junk(&stem);
    if !is_generic(&stem) && !is_generic(&cleaned) {
        return Some(cleaned);
    }
    let mut dir = exe.parent().map(Path::to_path_buf);
    for _ in 0..12 {
        let Some(d) = dir else { break };
        let Some(name) = d.file_name().map(|n| n.to_string_lossy().into_owned()) else { break };
        let cleaned = strip_junk(&name);
        if !is_generic(&name) && !is_generic(&cleaned) {
            return Some(cleaned);
        }
        dir = d.parent().map(Path::to_path_buf);
    }
    None
}

/// The name sent to the metadata lookup: a trailing version / build number is removed.
pub fn search_name(name: &str) -> String {
    let mut s = name.trim().to_string();
    s = SEARCH_VERSION.replace(&s, "").into_owned();
    s = SEARCH_BUILD.replace(&s, "").into_owned();
    s.trim_matches(|c: char| c == ' ' || c == '-' || c == '_' || c == '.' || c == ':').to_string()
}

/// Simpler names to try when the exact title is unknown: "(Fan Port)" and trailing edition / port
/// words stripped one at a time ("God Hand Rearmed" -> "God Hand").
pub fn fallback_names(name: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut cur = name.trim().to_string();
    if cur.is_empty() {
        return result;
    }
    let no_brackets = FALLBACK_BRACKETS.replace_all(&cur, "").trim().to_string();
    if !no_brackets.is_empty() && no_brackets != cur {
        result.push(no_brackets.clone());
        cur = no_brackets;
    }
    for _ in 0..6 {
        let stripped = FALLBACK_SUFFIX.replace(&cur, "").into_owned();
        let next = stripped.trim_matches(|c: char| c == ' ' || c == '-' || c == '_' || c == '.' || c == ':' || c == '–').to_string();
        if next.chars().count() < 2 || next == cur {
            break;
        }
        result.push(next.clone());
        cur = next;
    }
    result
}

/// Every name worth searching for, best first, without duplicates: the cleaned title, the same
/// without word splitting ("BioShock"), then the simpler fallbacks.
pub fn search_candidates(game_name: &str) -> Vec<String> {
    let auto = looks_auto(game_name);
    let junk_free = if auto { strip_junk(game_name) } else { game_name.trim().to_string() };
    let split = if auto { split_words(&junk_free) } else { junk_free.clone() };
    let mut list: Vec<String> = Vec::new();
    let mut push = |s: String| {
        if !s.is_empty() && !list.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
            list.push(s);
        }
    };
    let main = search_name(&split);
    push(main.clone());
    push(search_name(&junk_free));
    for f in fallback_names(&main) {
        push(f);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_names_taken_from_files_and_folders() {
        assert_eq!(clean("DarksidersGenesis"), "Darksiders Genesis");
        assert_eq!(clean("ShadowOfTheColossus-PC"), "Shadow of the Colossus");
        assert_eq!(clean("Game-Win64-Shipping.exe"), "Game");
        assert_eq!(clean("my_game_v1.2"), "my game");
        assert_eq!(clean("Left4Dead"), "Left 4 Dead");
        assert_eq!(clean("Cyberpunk2077"), "Cyberpunk 2077");
        assert_eq!(clean("TheWitcher3"), "The Witcher 3");
        assert_eq!(clean("The_Witcher_3_Wild_Hunt [GOG]"), "The Witcher 3 Wild Hunt");
        assert_eq!(clean("Hollow Knight v1.5.78.11833"), "Hollow Knight");
        assert_eq!(clean("Elden Ring (Fan Port)"), "Elden Ring");
        assert_eq!(clean("HellDivers2 x64"), "Hell Divers 2");
    }

    #[test]
    fn real_titles_are_left_alone() {
        for t in ["Half-Life", "Half-Life 2", "DiRT Rally 2.0", "Stardew Valley", "ULTRAKILL", "Doom V", "Dead Cells 1.0", "Hades II"] {
            assert_eq!(clean(t), t, "{t}");
        }
    }

    #[test]
    fn boilerplate_and_generic_names() {
        assert!(has_boilerplate("MaxPayne Application"));
        assert_eq!(clean("MaxPayne Application"), "Max Payne");
        assert!(is_generic("Win64") && is_generic("Binaries") && is_generic("Win64-Shipping") && is_generic("bin"));
        assert!(!is_generic("Hades") && !is_generic("Left4Dead"));
    }

    #[test]
    fn auto_generated_names_are_recognised() {
        for n in ["DarksidersGenesis", "my_game", "Game-Win64-Shipping", "Hades.exe"] {
            assert!(looks_auto(n), "{n}");
        }
        assert!(!looks_auto("Stardew Valley"));
        assert!(!looks_auto(""));
    }

    #[test]
    fn title_from_a_path_skips_generic_folders() {
        assert_eq!(from_path(Path::new("/g/Hades/Hades.exe")).as_deref(), Some("Hades"));
        assert_eq!(from_path(Path::new("/g/Darksiders Genesis/Binaries/Win64/Game-Win64-Shipping.exe")).as_deref(), Some("Darksiders Genesis"));
        assert_eq!(from_path(Path::new("/g/Celeste/Celeste.x86_64")).as_deref(), Some("Celeste"));
        assert_eq!(exe_stem(Path::new("/g/x/Game.x86_64.sh")), "Game");
        assert_eq!(from_path(Path::new("/bin/win64")), None);
    }

    #[test]
    fn search_names_drop_versions_and_editions() {
        assert_eq!(search_name("Hades v1.2"), "Hades");
        assert_eq!(search_name("Hades Build 4421"), "Hades");
        assert_eq!(search_name("Doom V"), "Doom V"); // a real title that ends in a V
        assert_eq!(fallback_names("God Hand Rearmed"), ["God Hand"]);
        assert_eq!(fallback_names("Max Payne (Fan Port)"), ["Max Payne"]);
        assert_eq!(fallback_names("Skyrim Special Edition"), ["Skyrim"]);
        assert!(fallback_names("Hades").is_empty());
    }

    #[test]
    fn candidates_keep_both_spellings_without_duplicates() {
        // The split spelling first, the run-together one second ("BioShock" is written that way on purpose).
        assert_eq!(search_candidates("BioShock"), ["Bio Shock", "BioShock"]);
        assert_eq!(search_candidates("Stardew Valley"), ["Stardew Valley"]);
        // A name somebody typed is not rewritten.
        assert_eq!(search_candidates("Hades v1.0"), ["Hades"]);
    }
}
