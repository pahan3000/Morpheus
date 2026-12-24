//! Global launch options: one box that understands everything people paste, in any mix.
//!
//!     MANGOHUD=1 DXVK_ASYNC=1 gamemoderun %command% -novid -windowed
//!
//! is split into environment variables and the command, where `%command%` marks the game. Without `%command%`, leading `KEY=value` words are variables and the rest
//! are arguments. Several lines work too (each `KEY=value` on its own line, `#` comments,
//! `export KEY=value`). Local games get the result applied directly; for Steam games it is
//! written into Steam's own per-game launch options (see `steamopts`).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const PLACEHOLDER: &str = "%command%";

/// What a launch-options text turns into when starting a game.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Resolved {
    pub env: Vec<(String, String)>,
    /// The command part, word by word, with `%command%` marking where the game goes (it can
    /// appear anywhere, any number of times: `gamescope -f -- env gamemoderun %command% -novid`).
    /// Without a `%command%` the words are plain game arguments.
    pub words: Vec<String>,
}

impl Resolved {
    pub fn is_empty(&self) -> bool {
        self.env.is_empty() && self.words.is_empty()
    }

    pub fn has_command(&self) -> bool {
        self.words.iter().any(|w| w == PLACEHOLDER)
    }

    /// The full command for a game: every `%command%` becomes the game's own command line;
    /// without one, the words are added after it.
    pub fn expand(&self, game: &[String]) -> Vec<String> {
        if !self.has_command() {
            let mut out = game.to_vec();
            out.extend(self.words.iter().cloned());
            return out;
        }
        let mut out = Vec::new();
        for w in &self.words {
            if w == PLACEHOLDER {
                out.extend(game.iter().cloned());
            } else {
                out.push(w.clone());
            }
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parsed {
    pub resolved: Resolved,
    /// Things that parse fine but are probably not what was meant.
    pub notes: Vec<String>,
}

pub fn valid_key(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => chars.all(|c| c.is_ascii_alphanumeric() || c == '_'),
        _ => false,
    }
}

/// `KEY=value` where KEY is a valid variable name.
fn as_assignment(word: &str) -> Option<(String, String)> {
    let (k, v) = word.split_once('=')?;
    valid_key(k).then(|| (k.to_string(), v.to_string()))
}

fn looks_like_variable(word: &str) -> bool {
    match as_assignment(word) {
        Some((k, _)) => k.chars().any(|c| c.is_ascii_alphabetic()) && k.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'),
        None => false,
    }
}

pub fn set_env(list: &mut Vec<(String, String)>, key: &str, value: &str) {
    match list.iter_mut().find(|(k, _)| k == key) {
        Some(slot) => slot.1 = value.to_string(),
        None => list.push((key.to_string(), value.to_string())),
    }
}

/// Understands whatever people paste: a Steam line, `KEY=value` lines, plain arguments, a mix.
/// Only an unclosed quote is an error; everything else is accepted, with notes where it looks off.
pub fn parse(text: &str) -> Result<Parsed, String> {
    let mut cleaned = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // `export FOO=1` is how people copy variables out of shell files.
        let line = line.strip_prefix("export ").map(str::trim_start).unwrap_or(line);
        cleaned.push_str(line);
        cleaned.push('\n');
    }
    let words = shlex::split(&cleaned).ok_or("A quote or backslash isn't closed.")?;
    let mut out = Parsed::default();

    let mut i = 0;
    while i < words.len() {
        match as_assignment(&words[i]) {
            Some((k, v)) => set_env(&mut out.resolved.env, &k, &v),
            None => break,
        }
        i += 1;
    }
    out.resolved.words = words[i..].to_vec();
    let r = &out.resolved;
    let commands = r.words.iter().filter(|w| *w == PLACEHOLDER).count();
    if commands > 1 {
        out.notes.push(format!("%command% appears {commands} times and stands for the game each time, so the game would be started {commands} times."));
    }
    if r.has_command() {
        if let Some(first) = r.words.first().filter(|w| w.starts_with('-') && *w != PLACEHOLDER) {
            out.notes.push(format!("{first} comes before %command%, so it would be run as a program. Game arguments go after %command%."));
        }
    } else {
        for w in r.words.iter().filter(|w| looks_like_variable(w)) {
            out.notes.push(format!("{w} comes after the arguments, so it is passed to the game as an argument. Put variables first to set them as environment variables."));
        }
    }
    Ok(out)
}

/// `a b` -> `'a b'`; words that are plain stay unquoted.
pub fn quote(value: &str) -> String {
    let plain = !value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    if plain {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

/// Splits a resolved launch line into what stays in Morpheus's compat profile (env, wrappers and the
/// `%command%` marker) and the plain game arguments after the last `%command%`. Steam games read
/// those arguments from Steam's own Launch Options, so Morpheus writes them there.
pub fn split_game_args(r: &Resolved) -> (Resolved, Vec<String>) {
    let cut = r.words.iter().rposition(|w| w == PLACEHOLDER).map(|i| i + 1).unwrap_or(0);
    let args = r.words[cut..].to_vec();
    (Resolved { env: r.env.clone(), words: r.words[..cut].to_vec() }, args)
}

/// `%command% <args>` as one Steam launch line.
pub fn args_line(args: &[String]) -> String {
    let mut words = vec![PLACEHOLDER.to_string()];
    words.extend(args.iter().cloned());
    to_line(&Resolved { env: Vec::new(), words })
}

/// The one-line form (the Steam launch-options syntax): `VAR=1 gamemoderun %command% -args`.
pub fn to_line(r: &Resolved) -> String {
    let mut parts: Vec<String> = r.env.iter().map(|(k, v)| format!("{k}={}", quote(v))).collect();
    if !r.has_command() {
        parts.push(PLACEHOLDER.to_string());
    }
    parts.extend(r.words.iter().map(|w| quote(w)));
    parts.join(" ")
}

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    #[serde(default)]
    text: String,
}

pub struct OptionsStore {
    path: PathBuf,
    pub text: String,
}

impl OptionsStore {
    pub fn default_path() -> PathBuf {
        dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/launch_options.json")
    }

    pub fn load() -> Self {
        Self::load_from(Self::default_path())
    }

    pub fn load_from(path: PathBuf) -> Self {
        let text = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Saved>(&t).ok()).unwrap_or_default().text;
        Self { path, text }
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&Saved { text: self.text.clone() })?)?;
        std::fs::rename(tmp, &self.path)
    }

    /// The saved text, parsed; a text that doesn't parse counts as empty (the window shows the error).
    pub fn resolved(&self) -> Resolved {
        parse(&self.text).map(|p| p.resolved).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    fn e(k: &str, v: &str) -> (String, String) {
        (k.to_string(), v.to_string())
    }

    #[test]
    fn splits_a_steam_line_into_env_and_command() {
        let p = parse("MANGOHUD=1 DXVK_ASYNC=1 gamemoderun %command% -novid -windowed").unwrap();
        assert_eq!(p.resolved.env, [e("MANGOHUD", "1"), e("DXVK_ASYNC", "1")]);
        assert_eq!(p.resolved.words, s(&["gamemoderun", "%command%", "-novid", "-windowed"]));
        assert!(p.resolved.has_command());
        assert!(p.notes.is_empty());
        assert_eq!(p.resolved.expand(&s(&["wine", "x.exe"])), s(&["gamemoderun", "wine", "x.exe", "-novid", "-windowed"]));
    }

    #[test]
    fn quotes_and_wrapper_arguments_survive() {
        let p = parse(r#"FOO="a b" gamescope -W 1920 -H 1080 -f -- mangohud %command% -name 'Player One'"#).unwrap();
        assert_eq!(p.resolved.env, [e("FOO", "a b")]);
        assert_eq!(
            p.resolved.expand(&s(&["game"])),
            s(&["gamescope", "-W", "1920", "-H", "1080", "-f", "--", "mangohud", "game", "-name", "Player One"])
        );
    }

    #[test]
    fn several_lines_comments_and_export_work() {
        let p = parse("# my stuff\nexport MANGOHUD=1\nPROTON_ENABLE_WAYLAND=1\n\ngamemoderun %command%\n-novid").unwrap();
        assert_eq!(p.resolved.env, [e("MANGOHUD", "1"), e("PROTON_ENABLE_WAYLAND", "1")]);
        assert_eq!(p.resolved.words, s(&["gamemoderun", "%command%", "-novid"]));
    }

    #[test]
    fn without_command_leading_variables_are_env_and_the_rest_are_args() {
        let p = parse("DXVK_ASYNC=1 -novid -windowed").unwrap();
        assert!(!p.resolved.has_command());
        assert_eq!(p.resolved.env, [e("DXVK_ASYNC", "1")]);
        assert_eq!(p.resolved.expand(&s(&["game", "-a"])), s(&["game", "-a", "-novid", "-windowed"]));
        assert_eq!(to_line(&p.resolved), "DXVK_ASYNC=1 %command% -novid -windowed");
        assert_eq!(parse("  \n # nothing \n").unwrap(), Parsed::default());
        assert!(Resolved::default().is_empty());
    }

    #[test]
    fn accepts_a_command_in_several_places_like_steam_does() {
        // pasted from a GOverlay-style line: nothing is rejected, the odd part is just flagged
        let p = parse(r#"%command% --steamless 2"/home/me/bgmod" -- env gamemoderun %command%"#).unwrap();
        assert_eq!(p.resolved.words.iter().filter(|w| *w == "%command%").count(), 2);
        assert_eq!(p.notes.len(), 1);
        assert!(p.notes[0].contains("2 times"));
        assert_eq!(
            p.resolved.expand(&s(&["g"])),
            s(&["g", "--steamless", "2/home/me/bgmod", "--", "env", "gamemoderun", "g"])
        );
        // and it survives being written back out
        assert_eq!(parse(&to_line(&p.resolved)).unwrap().resolved, p.resolved);
    }

    #[test]
    fn notes_for_likely_mistakes() {
        let p = parse("-novid DXVK_ASYNC=1").unwrap();
        assert_eq!(p.notes.len(), 1);
        assert!(p.notes[0].contains("DXVK_ASYNC=1"));
        assert!(parse("-novid +set sv_cheats=1").unwrap().notes.is_empty()); // not a variable
        assert!(parse("%command% FOO=1").unwrap().notes.is_empty());
        let w = parse("-novid %command%").unwrap();
        assert!(w.notes[0].contains("Game arguments go after"));
    }

    #[test]
    fn only_an_unclosed_quote_is_an_error() {
        assert!(parse("FOO='unclosed %command%").unwrap_err().contains("quote"));
    }

    #[test]
    fn line_round_trips_and_quotes_what_needs_it() {
        let src = "A=1 B='x y' gamemoderun %command% -name 'it'\\''s' -novid";
        let p = parse(src).unwrap();
        assert_eq!(parse(&to_line(&p.resolved)).unwrap().resolved, p.resolved);
        assert_eq!(to_line(&Resolved::default()), "%command%");
        assert_eq!(quote("it's"), "'it'\\''s'");
        assert_eq!(quote(""), "''");
        assert_eq!(quote("-W"), "-W");
    }

    #[test]
    fn store_round_trips_and_survives_garbage() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("cfg/launch_options.json");
        let mut st = OptionsStore::load_from(path.clone());
        assert!(st.text.is_empty());
        st.text = "FOO=1 %command% -x".into();
        st.save().unwrap();
        let st2 = OptionsStore::load_from(path.clone());
        assert_eq!(st2.text, "FOO=1 %command% -x");
        assert_eq!(st2.resolved().words, s(&["%command%", "-x"]));
        std::fs::write(&path, "{broken").unwrap();
        assert!(OptionsStore::load_from(path).text.is_empty());
        let mut bad = OptionsStore::load_from(tmp.path().join("none.json"));
        bad.text = "'oops".into();
        assert_eq!(bad.resolved(), Resolved::default());
    }
}

#[cfg(test)]
mod split_tests {
    use super::*;

    #[test]
    fn game_args_leave_the_profile() {
        let r = Resolved { env: vec![("A".into(), "1".into())], words: vec!["wrap".into(), "%command%".into(), "-steamless".into(), "2".into()] };
        let (p, a) = split_game_args(&r);
        assert_eq!(p.words, vec!["wrap", "%command%"]);
        assert_eq!(p.env.len(), 1);
        assert_eq!(a, vec!["-steamless", "2"]);
        assert_eq!(args_line(&a), "%command% -steamless 2");
        let plain = Resolved { env: vec![], words: vec!["-novid".into()] };
        let (p2, a2) = split_game_args(&plain);
        assert!(p2.words.is_empty());
        assert_eq!(a2, vec!["-novid"]);
    }
}
