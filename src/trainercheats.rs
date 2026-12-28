//! Cheat switches of a FLiNG trainer (ported from the Playnite Game Overlay extension). The overlay can't read
//! the trainer: it presses the trainer's own hotkeys (through uinput) after it closes, and remembers per game
//! what is on and which values were picked. Values are only a note to type into the trainer.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq)]
pub struct Cheat {
    pub keys: String,
    pub name: String,
    pub default: Option<f64>,
}

#[derive(Default, Clone, Debug)]
pub struct Saved {
    pub on: BTreeSet<String>,
    pub values: BTreeMap<String, f64>,
}

// Cronos: The New Dawn, FLiNG "Plus 27" trainer
const CRONOS: &str = "Num 1|God Mode / Ignore Hits\nNum 2|Infinite Health\nNum 3|Infinite Ammo\nNum 4|No Reload\nNum 5|Super Accuracy\nNum 6|No Recoil\nNum 7|Rapid Fire\nNum 8|Instant Charge Shoot\nNum 9|Infinite Throwables\nNum 0|One Hit Kills\nNum .|Damage Multiplier|2\nNum +|Defense Multiplier|2\nCtrl+Num 1|Edit Energy|9999999\nCtrl+Num 2|Edit Core|99\nCtrl+Num 3|Edit Chemicals|99\nCtrl+Num 4|Edit Metal Scraps|99\nCtrl+Num 5|Energy Pickup Multiplier|2\nCtrl+Num 6|Infinite Consumables\nCtrl+Num 7|No Crafting Requirement\nCtrl+Num 8|Upgrade Without Core\nAlt+Num 1|Increase Resource Cap|100\nAlt+Num 2|Edit Inventory Size|100\nAlt+Num 3|Movement Speed|2\nAlt+Num 4|Player Speed|2\nAlt+Num 5|AI Speed|0.5\nAlt+Num 6|Game Speed|2.5\nAlt+Num 7|FOV|100";

/// Linux key codes of a trainer hotkey, modifiers first.
pub fn key_codes(text: &str) -> Option<Vec<u16>> {
    let mut rest = text.replace(' ', "").to_ascii_lowercase().replace("numpad", "num");
    let mut codes = Vec::new();
    for (p, c) in [("ctrl+", 29), ("alt+", 56), ("shift+", 42)] {
        if let Some(r) = rest.strip_prefix(p) {
            codes.push(c);
            rest = r.to_string();
        }
    }
    let code = match rest.as_str() {
        "num0" => 82, "num1" => 79, "num2" => 80, "num3" => 81, "num4" => 75, "num5" => 76, "num6" => 77,
        "num7" => 71, "num8" => 72, "num9" => 73, "num." => 83, "num+" => 78, "num-" => 74, "num*" => 55, "num/" => 98,
        "home" => 102, "pageup" => 104, "end" => 107, "pagedown" => 109, "insert" => 110, "delete" => 111,
        "f11" => 87, "f12" => 88,
        f => match f.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
            Some(n @ 1..=10) => 58 + n,
            _ => return None,
        },
    };
    codes.push(code);
    Some(codes)
}

fn starting_value(name: &str) -> Option<f64> {
    let n = name.to_ascii_lowercase();
    if n.contains("fov") { Some(90.0) }
    else if n.contains("gravity") { Some(1.0) }
    else if n.contains("multiplier") || n.contains("speed") { Some(2.0) }
    else if n.starts_with("edit ") || n.starts_with("set ") { Some(999.0) }
    else { None }
}

fn from_list(text: &str) -> Vec<Cheat> {
    text.lines()
        .filter_map(|l| {
            let mut p = l.trim().split('|');
            let (keys, name) = (p.next()?.trim(), p.next()?.trim());
            key_codes(keys)?;
            let default = p.next().and_then(|v| v.parse().ok()).or_else(|| starting_value(name));
            Some(Cheat { keys: keys.into(), name: name.into(), default })
        })
        .collect()
}

/// The "Num 1 – God Mode" lines of a FLiNG trainer page, as "hotkey|name" lines.
pub fn parse_options(html: &str) -> Vec<String> {
    let (Ok(br), Ok(tag), Ok(line)) = (
        regex::Regex::new(r"(?i)<(br|/p|/li|/div|/tr|/h\d)\b[^>]*>"),
        regex::Regex::new("<[^>]*>"),
        regex::Regex::new(r"(?i)^[\s•]*((?:(?:Ctrl|Alt|Shift)\s*\+\s*)*(?:Num(?:pad)?\s*[0-9.+\-*/]|F1[0-2]|F[1-9]|Home|End|Insert|Delete|PageUp|PageDown))\s*[–—-]\s*(\S.*?)\s*$"),
    ) else { return Vec::new() };
    let text = br.replace_all(html, "\n");
    let text = tag.replace_all(&text, "").replace("&nbsp;", " ").replace('\u{a0}', " ")
        .replace("&#8211;", "-").replace("&#8217;", "'").replace("&#038;", "&").replace("&amp;", "&");
    let mut used = HashSet::new();
    text.lines()
        .filter_map(|row| {
            let c = line.captures(row)?;
            let (keys, name) = (c[1].to_string(), c[2].replace('|', "/"));
            (name.len() <= 60 && key_codes(&keys).is_some() && used.insert(keys.replace(' ', "").to_ascii_lowercase()))
                .then(|| format!("{keys}|{name}"))
        })
        .collect()
}

fn file_for(key: &str, ext: &str) -> PathBuf {
    let mut p = crate::trainer::dir_for(key).into_os_string();
    p.push(ext);
    p.into()
}

/// The game's Cheat Engine table. Kept apart from the trainer's folder: restarting the trainer ends whatever
/// runs from there.
pub fn table_path(key: &str) -> PathBuf {
    let name = crate::trainer::dir_for(key).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    crate::trainer::root().join("cheat-tables").join(format!("{name}.CT"))
}

/// A hand-written `<game>.options` wins, then the downloaded page's list; Cronos is built in.
pub fn list(key: &str, title: &str) -> Vec<Cheat> {
    let text = [".options", ".fling"].iter().find_map(|e| std::fs::read_to_string(file_for(key, e)).ok());
    match text {
        Some(t) => from_list(&t),
        None if title.to_ascii_lowercase().contains("cronos") => from_list(CRONOS),
        None => Vec::new(),
    }
}

/// Stores (or, when empty, drops) the list of the trainer just downloaded.
pub fn store_list(key: &str, lines: &[String]) {
    if lines.is_empty() {
        let _ = std::fs::remove_file(file_for(key, ".fling"));
    } else {
        let _ = std::fs::write(file_for(key, ".fling"), lines.join("\n"));
    }
}

pub fn load(key: &str) -> Saved {
    let mut s = Saved::default();
    for l in std::fs::read_to_string(file_for(key, ".saved")).unwrap_or_default().lines() {
        match l.split('|').collect::<Vec<_>>()[..] {
            ["on", k] => { s.on.insert(k.into()); }
            ["value", k, v] => { if let Ok(v) = v.parse() { s.values.insert(k.into(), v); } }
            _ => {}
        }
    }
    s
}

pub fn save(key: &str, s: &Saved) {
    let mut out: Vec<String> = s.on.iter().map(|k| format!("on|{k}")).collect();
    out.extend(s.values.iter().map(|(k, v)| format!("value|{k}|{v}")));
    let _ = std::fs::create_dir_all(crate::trainer::root());
    let _ = std::fs::write(file_for(key, ".saved"), out.join("\n"));
}

/// What has been switched on in the trainer that runs now: game -> (trainer pid, hotkeys).
static SENT: Mutex<Option<HashMap<String, (u32, HashSet<String>)>>> = Mutex::new(None);

pub fn forget_sent(key: &str) {
    if let Some(m) = SENT.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.remove(key);
    }
}

/// A trainer that just started has everything off: once it has had time to load and the game has the keyboard,
/// switches on what was saved. Called on every process refresh; does nothing after the first time.
pub fn auto_apply(key: &str, title: &str, game_pids: &[u32]) {
    static SEEN: Mutex<Option<HashMap<String, (u32, std::time::Instant)>>> = Mutex::new(None);
    if load(key).on.is_empty() {
        return;
    }
    let Some(info) = crate::trainer::get(key) else { return };
    let name = info.exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let trainer = crate::procs::trainer_pids(key, &name);
    let Some(pid) = trainer.iter().copied().min() else { return };
    if SENT.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(key)).is_some_and(|s| s.0 == pid) {
        return;
    }
    {
        let mut g = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        let seen = g.get_or_insert_with(HashMap::new).entry(key.into()).or_insert((pid, std::time::Instant::now()));
        if seen.0 != pid {
            *seen = (pid, std::time::Instant::now());
        }
        if seen.1.elapsed().as_secs() < 10 {
            return;
        }
    }
    // the trainer's own window counts too: it listens for its keys there
    let front: Vec<u32> = game_pids.iter().chain(&trainer).copied().collect();
    if crate::windows::game_in_front(&front) != Some(false) {
        apply(key, title);
    }
}

/// After the overlay closed: presses the hotkeys that make the running trainer match what is saved.
pub fn apply(key: &str, title: &str) {
    let cheats = list(key, title);
    let Some(info) = crate::trainer::get(key) else { return };
    let name = info.exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Some(pid) = crate::procs::trainer_pids(key, &name).into_iter().min() else { return };
    let on = load(key).on;
    let todo: Vec<Cheat> = {
        let mut g = SENT.lock().unwrap_or_else(|e| e.into_inner());
        let e = g.get_or_insert_with(HashMap::new).entry(key.into()).or_default();
        if e.0 != pid {
            *e = (pid, HashSet::new()); // a restarted trainer has everything off
        }
        cheats.into_iter().filter(|c| on.contains(&c.keys) != e.1.contains(&c.keys)).collect()
    };
    if todo.is_empty() {
        return;
    }
    let key = key.to_string();
    std::thread::spawn(move || {
        // wait for the game to have the keyboard again
        std::thread::sleep(std::time::Duration::from_millis(900));
        crate::numlock::ensure_on();
        for c in todo {
            let Some(codes) = key_codes(&c.keys) else { continue };
            if let Err(e) = crate::ovfs::uinput_press(&codes) {
                crate::ui::note(format!("Trainer: couldn't press {}: /dev/uinput: {e}", c.keys));
                return;
            }
            if let Some(s) = SENT.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.get_mut(&key)) {
                if !s.1.remove(&c.keys) {
                    s.1.insert(c.keys.clone());
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_lines_become_hotkeys() {
        let got = parse_options("<p>Num 1 – God Mode<br>Ctrl+Num 2 - Edit Money</p><p>Requirements - none</p>");
        assert_eq!(got, ["Num 1|God Mode", "Ctrl+Num 2|Edit Money"]);
        assert_eq!(key_codes("Ctrl+Num 2"), Some(vec![29, 80]));
        assert_eq!(key_codes("F1"), Some(vec![59]));
        assert!(!from_list(CRONOS).is_empty());
    }
}
