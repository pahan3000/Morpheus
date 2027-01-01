//! A Cheat Engine table's entries, switched from Morpheus. A small script put into Cheat Engine's `autorun` folder
//! turns entries on and off and reports which are on; without it, entries that have a hotkey in the table are
//! switched by pressing that hotkey when the overlay closes.
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub id: u32,
    pub name: String,
    /// A heading without anything of its own to switch.
    pub group: bool,
    pub depth: usize,
    pub hotkey: Option<Vec<u16>>,
}

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// Linux key code of a Windows virtual key.
fn key_code(vk: u32) -> Option<u16> {
    const LETTERS: [u16; 26] = [30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44];
    const PAD: [u16; 16] = [82, 79, 80, 81, 75, 76, 77, 71, 72, 73, 55, 78, 0, 74, 83, 98];
    Some(match vk {
        16 => 42, 17 => 29, 18 => 56,
        0x30 => 11,
        0x31..=0x39 => (vk - 0x31 + 2) as u16,
        0x41..=0x5A => LETTERS[(vk - 0x41) as usize],
        0x60..=0x6F => Some(PAD[(vk - 0x60) as usize]).filter(|c| *c != 0)?,
        0x70..=0x79 => (vk - 0x70 + 59) as u16,
        0x7A => 87, 0x7B => 88,
        33 => 104, 34 => 109, 35 => 107, 36 => 102, 45 => 110, 46 => 111,
        _ => return None,
    })
}

pub fn parse(xml: &str) -> Vec<Item> {
    let Ok(token) = regex::Regex::new(r"<(/?)([A-Za-z0-9_]+)[^>]*?(/?)>|([^<]+)") else { return Vec::new() };
    let mut out: Vec<Item> = Vec::new();
    let (mut open, mut tags): (Vec<usize>, Vec<&str>) = (Vec::new(), Vec::new());
    // the hotkey being read: its action and keys
    let (mut action, mut keys): (String, Vec<Option<u16>>) = (String::new(), Vec::new());
    let mut scripted: HashSet<usize> = HashSet::new();
    for c in token.captures_iter(xml) {
        if let Some(text) = c.get(4) {
            let (Some(&i), Some(&tag)) = (open.last(), tags.last()) else { continue };
            let text = text.as_str().trim();
            match tag {
                "Description" => out[i].name = unescape(text).trim_matches('"').to_string(),
                "ID" if tags.iter().rev().nth(1) == Some(&"CheatEntry") => out[i].id = text.parse().unwrap_or(0),
                "GroupHeader" => out[i].group = text == "1",
                "AssemblerScript" if !text.is_empty() => { scripted.insert(i); }
                "Action" => action = text.to_string(),
                "Key" => keys.push(text.parse().ok().and_then(key_code)),
                _ => {}
            }
            continue;
        }
        let (closing, name, empty) = (&c[1] == "/", c.get(2).map_or("", |m| m.as_str()), &c[3] == "/");
        if closing {
            tags.pop();
            match name {
                "CheatEntry" => { open.pop(); }
                "Hotkey" => {
                    if let Some(&i) = open.last() {
                        let all: Option<Vec<u16>> = keys.iter().copied().collect();
                        if action == "Toggle Activation" && out[i].hotkey.is_none() {
                            out[i].hotkey = all.filter(|k| !k.is_empty());
                        }
                    }
                    action.clear();
                    keys.clear();
                }
                _ => {}
            }
        } else if !empty {
            tags.push(name);
            if name == "CheatEntry" {
                out.push(Item { depth: open.len(), ..Default::default() });
                open.push(out.len() - 1);
            }
        }
    }
    for (i, item) in out.iter_mut().enumerate() {
        item.group &= !scripted.contains(&i);
    }
    out
}

pub fn list(key: &str) -> Vec<Item> {
    std::fs::read_to_string(crate::trainercheats::table_path(key)).map(|t| parse(&t)).unwrap_or_default()
}

fn beside(key: &str, ext: &str) -> PathBuf {
    crate::trainercheats::table_path(key).with_extension(ext)
}

/// What was asked for: entry -> (on, when in ms). The time also tells the script that it is a new request.
fn wanted(key: &str) -> BTreeMap<u32, (bool, u64)> {
    std::fs::read_to_string(beside(key, "request"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut p = l.split('|');
            Some((p.next()?.parse().ok()?, (p.next()? == "1", p.next()?.parse().ok()?)))
        })
        .collect()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The entries that are on, as Cheat Engine reports them; `None` when the script isn't running.
fn reported(key: &str) -> Option<HashSet<u32>> {
    let p = beside(key, "status");
    if std::fs::metadata(&p).ok()?.modified().ok()?.elapsed().ok()?.as_secs() > 4 {
        return None;
    }
    Some(std::fs::read_to_string(p).ok()?.lines().filter_map(|l| l.parse().ok()).collect())
}

/// What the switches show: Cheat Engine's own state, except just after a change it hasn't reported yet.
pub fn states(key: &str, items: &[Item]) -> Vec<bool> {
    let (want, real, now) = (wanted(key), reported(key), now_ms());
    items
        .iter()
        .map(|i| {
            let w = want.get(&i.id).copied();
            match &real {
                Some(r) if w.is_none_or(|w| now.saturating_sub(w.1) > 2500) => r.contains(&i.id),
                _ => w.is_some_and(|w| w.0),
            }
        })
        .collect()
}

/// Hotkeys waiting for the game to get the keyboard back.
static QUEUE: Mutex<Vec<Vec<u16>>> = Mutex::new(Vec::new());

pub fn set(key: &str, item: &Item, on: bool) {
    let mut want = wanted(key);
    want.insert(item.id, (on, now_ms()));
    let text: Vec<String> = want.iter().map(|(id, (on, t))| format!("{id}|{}|{t}", u8::from(*on))).collect();
    let _ = std::fs::write(beside(key, "request"), text.join("\n"));
    if reported(key).is_none() {
        if let Some(k) = &item.hotkey {
            let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            // switched back before the overlay closed: nothing to press
            match q.iter().position(|x| x == k) {
                Some(i) => { q.remove(i); }
                None => q.push(k.clone()),
            }
        }
    }
}

/// Presses the queued hotkeys (the overlay has just closed).
pub fn flush() {
    let todo = std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()));
    if todo.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(900));
        for codes in todo {
            if let Err(e) = crate::ovfs::uinput_press(&codes) {
                crate::ui::note(format!("Cheat Engine: couldn't press a hotkey: /dev/uinput: {e}"));
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });
}

pub fn forget(key: &str) {
    for ext in ["request", "status"] {
        let _ = std::fs::remove_file(beside(key, ext));
    }
}

const SCRIPT: &str = r#"-- Written by Morpheus for this start of Cheat Engine; it removes itself once loaded.
os.remove([[@SELF@]])
local request, status, game = [[@REQUEST@]], [[@STATUS@]], [[@GAME@]]
local seen = {}
local timer = createTimer(nil)
timer.Interval = 1000
timer.OnTimer = function()
  if game ~= '' and (getOpenedProcessID() or 0) == 0 and getProcessIDFromProcessName(game) then openProcess(game) end
  local list = getAddressList()
  if (getOpenedProcessID() or 0) ~= 0 then
    local f = io.open(request, 'r')
    if f then
      for line in f:lines() do
        local id, on, t = line:match('^(%d+)|(%d)|(%d+)')
        local rec = id and list.getMemoryRecordByID(tonumber(id))
        if rec and seen[id] ~= t then
          seen[id] = t
          pcall(function() rec.Active = (on == '1') end)
        end
      end
      f:close()
    end
  end
  local out = io.open(status, 'w')
  if out then
    for i = 0, list.Count - 1 do
      local rec = list.getMemoryRecord(i)
      if rec.Active then out:write(rec.ID, '\n') end
    end
    out:close()
  end
end
"#;

/// Puts the script where Cheat Engine runs it at its start. `game` is the process it opens.
pub fn install_helper(key: &str, engine: &Path, game: &str) -> std::io::Result<()> {
    let dir = engine.parent().unwrap_or(Path::new(".")).join("autorun");
    std::fs::create_dir_all(&dir)?;
    let to = dir.join("morpheus.lua");
    // Wine sees the Linux file system as drive Z:
    // (the Linux build takes the paths as they are)
    let windows = engine.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    let z = |p: &Path| format!("{}{}", if windows { "Z:" } else { "" }, p.to_string_lossy());
    let _ = std::fs::remove_file(beside(key, "status"));
    let text = SCRIPT.replace("@SELF@", &z(&to)).replace("@REQUEST@", &z(&beside(key, "request"))).replace("@STATUS@", &z(&beside(key, "status"))).replace("@GAME@", &game.replace("]]", ""));
    std::fs::write(to, text)
}

/// FearLess's search of its table forum for this game, by title.
pub fn search_url(game: &str) -> String {
    let name: String = game.chars().filter(|c| !matches!(c, '™' | '®' | '©')).collect();
    format!("https://fearlessrevolution.com/search.php?keywords={}&fid%5B%5D=4&sf=titleonly", crate::trainer::url_encode(name.trim()))
}

fn is_table(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ct"))
}

/// The first `.ct` in an unpacked download.
fn find_table(dir: &Path) -> Option<PathBuf> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().filter(|e| !e.file_type().is_ok_and(|t| t.is_symlink())).map(|e| e.path()).collect();
    paths.sort();
    paths.iter().find(|p| p.is_file() && is_table(p)).cloned().or_else(|| paths.iter().filter(|p| p.is_dir()).find_map(|p| find_table(p)))
}

/// Makes `file` (a table, or an archive holding one) the game's table. `false`: it has none.
fn take(key: &str, file: &Path) -> bool {
    let to = crate::trainercheats::table_path(key);
    let Some(dir) = to.parent() else { return false };
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let unpacked = beside(key, "unpack");
    let table = if is_table(file) {
        Some(file.to_path_buf())
    } else {
        let ext = file.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let _ = std::fs::create_dir_all(&unpacked);
        crate::trainer::extract(file, &unpacked, &ext).ok().and_then(|()| find_table(&unpacked))
    };
    let ok = table.is_some_and(|t| {
        forget(key);
        std::fs::copy(t, &to).is_ok()
    });
    let _ = std::fs::remove_dir_all(unpacked);
    ok
}

/// Waits ten minutes for a new table (or an archive with one) to land in the Downloads folder.
pub fn watch_downloads(key: &str, game: &str) {
    static LATEST: AtomicU64 = AtomicU64::new(0);
    let mine = LATEST.fetch_add(1, Ordering::SeqCst) + 1;
    let Some(dir) = dirs::download_dir() else { return };
    let (key, game) = (key.to_string(), game.to_string());
    let listing = |dir: &Path| -> Vec<(PathBuf, u64, std::time::SystemTime)> {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                let ext = p.extension()?.to_string_lossy().to_ascii_lowercase();
                let m = e.metadata().ok().filter(|m| m.is_file())?;
                matches!(ext.as_str(), "ct" | "zip" | "rar" | "7z").then(|| (p, m.len(), m.modified().unwrap_or(std::time::UNIX_EPOCH)))
            })
            .collect()
    };
    let mut seen: HashSet<(PathBuf, u64, std::time::SystemTime)> = listing(&dir).into_iter().collect();
    std::thread::spawn(move || {
        let mut last = Vec::new();
        for _ in 0..300 {
            std::thread::sleep(std::time::Duration::from_secs(2));
            // a newer "Find table" takes over
            if LATEST.load(Ordering::SeqCst) != mine {
                return;
            }
            let now = listing(&dir);
            for f in &now {
                // done downloading: not empty, and unchanged since the last look
                if f.1 == 0 || !last.contains(f) || !seen.insert(f.clone()) {
                    continue;
                }
                if take(&key, &f.0) {
                    let name = f.0.file_name().unwrap_or_default().to_string_lossy();
                    crate::ui::note(format!("Cheat table added for {game}: {name}"));
                    return;
                }
            }
            last = now;
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_table_gives_entries_and_hotkeys() {
        let t = r#"<CheatTable><CheatEntries><CheatEntry><ID>1</ID><Description>"Player"</Description><GroupHeader>1</GroupHeader><CheatEntries>
<CheatEntry><ID>7</ID><Description>"God &amp; mode"</Description><Hotkeys><Hotkey><Action>Toggle Activation</Action><Keys><Key>17</Key><Key>97</Key></Keys><ID>0</ID></Hotkey></Hotkeys></CheatEntry>
</CheatEntries></CheatEntry></CheatEntries></CheatTable>"#;
        let got = super::parse(t);
        assert_eq!((got[0].id, got[0].group, got[0].depth), (1, true, 0));
        assert_eq!((got[1].id, got[1].name.as_str(), got[1].depth), (7, "God & mode", 1));
        assert_eq!(got[1].hotkey, Some(vec![29, 79]));
    }
}
