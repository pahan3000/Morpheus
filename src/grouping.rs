//! "Group by" for the game list (ported from Playnite's grouping menu).
//!
//! Every group key is a pure function of an `Entry`, so a new field (an emulator, a region, a
//! library ...) is one more `GroupBy` variant plus one arm in `label()`. A game lands in exactly one
//! group per mode, which keeps every list row's widget id unique.

use crate::library::Entry;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupBy {
    None,
    /// Where the game comes from (Steam / Local / RecompLauncher). What Morpheus always did.
    #[default]
    Source,
    /// The system the game runs on. Steam and plain local games are "PC"; emulated games carry
    /// their own platform (see `LocalGame::platform`).
    Platform,
    Genre,
    Developer,
    Publisher,
    ReleaseYear,
    Name,
    TimePlayed,
    InstallSize,
}

/// The order of Playnite's menu, limited to what Morpheus knows about a game.
pub const MENU: &[GroupBy] = &[
    GroupBy::Genre,
    GroupBy::Developer,
    GroupBy::InstallSize,
    GroupBy::Source,
    GroupBy::Name,
    GroupBy::Platform,
    GroupBy::Publisher,
    GroupBy::ReleaseYear,
    GroupBy::TimePlayed,
];

/// Shown for a game that has no value for the field. Always sorted last.
pub const UNKNOWN: &str = "Not set";

impl GroupBy {
    pub fn title(self) -> &'static str {
        match self {
            GroupBy::None => "Don't group",
            GroupBy::Source => "Library",
            GroupBy::Platform => "Platform",
            GroupBy::Genre => "Genre",
            GroupBy::Developer => "Developer",
            GroupBy::Publisher => "Publisher",
            GroupBy::ReleaseYear => "Release Year",
            GroupBy::Name => "Name",
            GroupBy::TimePlayed => "Time Played",
            GroupBy::InstallSize => "Install Size",
        }
    }
}

pub const DEFAULT_PLATFORM: &str = "PC";

/// The first four-digit year in a date as Steam writes it ("17 Sep, 2020").
fn year_of(release: &str) -> Option<String> {
    let b = release.as_bytes();
    (0..b.len().saturating_sub(3)).find_map(|i| {
        let w = &release[i..i + 4];
        let digits = w.bytes().all(|c| c.is_ascii_digit());
        let edge_l = i == 0 || !b[i - 1].is_ascii_digit();
        let edge_r = i + 4 == b.len() || !b[i + 4].is_ascii_digit();
        (digits && edge_l && edge_r).then(|| w.to_string())
    })
}

fn time_bucket(secs: u64) -> &'static str {
    match secs {
        0 => "Not played",
        1..=3599 => "Less than 1 hour",
        3600..=35_999 => "1 – 10 hours",
        36_000..=179_999 => "10 – 50 hours",
        _ => "50+ hours",
    }
}

const TIME_ORDER: &[&str] = &["Not played", "Less than 1 hour", "1 – 10 hours", "10 – 50 hours", "50+ hours"];

fn size_bucket(bytes: u64) -> &'static str {
    const GB: u64 = 1_000_000_000;
    match bytes {
        0 => UNKNOWN,
        1..=999_999_999 => "Under 1 GB",
        b if b < 10 * GB => "1 – 10 GB",
        b if b < 50 * GB => "10 – 50 GB",
        _ => "50 GB and more",
    }
}

const SIZE_ORDER: &[&str] = &["Under 1 GB", "1 – 10 GB", "10 – 50 GB", "50 GB and more"];

fn clean(s: &str) -> String {
    let s = s.trim();
    if s.is_empty() { UNKNOWN.to_string() } else { s.to_string() }
}

/// The group a game is in. `played_secs` is the game's recorded playtime (looked up by the caller,
/// so this stays free of global state and is testable).
pub fn label(e: &Entry, by: GroupBy, played_secs: u64) -> String {
    match by {
        GroupBy::None => String::new(),
        // An emulated game is in its emulator's library rather than in "Local".
        GroupBy::Source => match e {
            Entry::Local(g) if e.source_label() == "Local" => crate::emulators::name_for(g).unwrap_or("Local").to_string(),
            _ => e.source_label().to_string(),
        },
        GroupBy::Platform => e.platform().to_string(),
        GroupBy::Genre => match e {
            Entry::Local(g) => clean(g.meta.genres.first().map(String::as_str).unwrap_or("")),
            Entry::Steam(_) => UNKNOWN.into(),
        },
        GroupBy::Developer => match e {
            Entry::Local(g) => clean(&g.meta.developer),
            Entry::Steam(_) => UNKNOWN.into(),
        },
        GroupBy::Publisher => match e {
            Entry::Local(g) => clean(&g.meta.publisher),
            Entry::Steam(_) => UNKNOWN.into(),
        },
        GroupBy::ReleaseYear => match e {
            Entry::Local(g) => year_of(&g.meta.release).unwrap_or_else(|| UNKNOWN.into()),
            Entry::Steam(_) => UNKNOWN.into(),
        },
        GroupBy::Name => {
            let c = e.name().trim().chars().next().map(|c| c.to_uppercase().next().unwrap_or(c));
            match c {
                Some(c) if c.is_alphabetic() => c.to_string(),
                Some(_) => "#".into(),
                None => UNKNOWN.into(),
            }
        }
        GroupBy::TimePlayed => time_bucket(played_secs).to_string(),
        GroupBy::InstallSize => match e {
            Entry::Steam(g) => size_bucket(g.size_on_disk).to_string(),
            Entry::Local(g) => size_bucket(crate::sizes::get(&g.id).unwrap_or(0)).to_string(),
        },
    }
}

fn rank(by: GroupBy, label: &str) -> (u8, i64, String) {
    if label == UNKNOWN {
        return (2, 0, String::new());
    }
    let pos = |order: &[&str]| order.iter().position(|o| *o == label).map(|p| p as i64).unwrap_or(i64::MAX);
    match by {
        GroupBy::Source => (0, match label { "Steam" => 0, "Local" => 1, _ => 2 }, label.to_lowercase()),
        GroupBy::TimePlayed => (0, pos(TIME_ORDER), String::new()),
        GroupBy::InstallSize => (0, pos(SIZE_ORDER), String::new()),
        // Newest year first.
        GroupBy::ReleaseYear => (0, -label.parse::<i64>().unwrap_or(0), String::new()),
        // "#" before the letters.
        GroupBy::Name if label == "#" => (0, 0, String::new()),
        GroupBy::Name => (1, 0, label.to_lowercase()),
        _ => (1, 0, label.to_lowercase()),
    }
}

/// Splits `games` (already filtered and in list order) into groups. Groups with no game are not
/// returned; the games keep their order inside a group.
pub fn group<'a>(games: &[&'a Entry], by: GroupBy, played: impl Fn(&str) -> u64) -> Vec<(String, Vec<&'a Entry>)> {
    let mut out: Vec<(String, Vec<&'a Entry>)> = Vec::new();
    if by == GroupBy::None {
        if !games.is_empty() {
            out.push((String::new(), games.to_vec()));
        }
        return out;
    }
    for e in games {
        let l = label(e, by, if by == GroupBy::TimePlayed { played(&e.key()) } else { 0 });
        match out.iter_mut().find(|(k, _)| *k == l) {
            Some((_, v)) => v.push(e),
            None => out.push((l, vec![e])),
        }
    }
    out.sort_by_key(|(l, _)| rank(by, l));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{LocalGame, Meta};

    fn local(name: &str, platform: &str, genre: &str, release: &str) -> Entry {
        Entry::Local(LocalGame {
            id: name.into(),
            name: name.into(),
            platform: platform.into(),
            meta: Meta { genres: if genre.is_empty() { vec![] } else { vec![genre.into()] }, release: release.into(), ..Default::default() },
            ..Default::default()
        })
    }

    #[test]
    fn platform_defaults_to_pc_and_emulated_games_keep_theirs() {
        let a = local("A", "", "", "");
        let b = local("B", "Sony PlayStation 2", "", "");
        assert_eq!(label(&a, GroupBy::Platform, 0), "PC");
        assert_eq!(label(&b, GroupBy::Platform, 0), "Sony PlayStation 2");
    }

    #[test]
    fn groups_are_sorted_and_unknown_is_last() {
        let games = [local("A", "", "RPG", "17 Sep, 2020"), local("B", "", "", ""), local("C", "", "Action", "3 Mar, 2018")];
        let refs: Vec<&Entry> = games.iter().collect();
        let g = group(&refs, GroupBy::Genre, |_| 0);
        let names: Vec<_> = g.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(names, ["Action", "RPG", UNKNOWN]);
        let y = group(&refs, GroupBy::ReleaseYear, |_| 0);
        let years: Vec<_> = y.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(years, ["2020", "2018", UNKNOWN]);
    }

    #[test]
    fn dont_group_gives_one_unnamed_group() {
        let games = [local("A", "", "", ""), local("B", "", "", "")];
        let refs: Vec<&Entry> = games.iter().collect();
        let g = group(&refs, GroupBy::None, |_| 0);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].1.len(), 2);
        assert!(group(&[], GroupBy::Source, |_| 0).is_empty());
    }

    #[test]
    fn time_buckets_in_order() {
        let games = [local("A", "", "", ""), local("B", "", "", "")];
        let refs: Vec<&Entry> = games.iter().collect();
        let g = group(&refs, GroupBy::TimePlayed, |k| if k == "local:A" { 7200 } else { 0 });
        let names: Vec<_> = g.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(names, ["Not played", "1 – 10 hours"]);
    }

    #[test]
    fn year_parsing() {
        assert_eq!(year_of("17 Sep, 2020").as_deref(), Some("2020"));
        assert_eq!(year_of("Coming soon"), None);
        assert_eq!(year_of("12345"), None);
    }

    #[test]
    fn emulated_games_are_grouped_under_their_emulator() {
        let game = |id: &str, command: &str, args: &str, platform: &str| {
            Entry::Local(crate::library::LocalGame { id: id.into(), command: command.into(), args: args.into(), platform: platform.into(), ..Default::default() })
        };
        for (e, want) in [
            (game("emu-1", "/usr/bin/pcsx2-qt", "game.iso", "Sony PlayStation 2"), "PCSX2"),
            (game("emu-2", "flatpak run net.shadps4.shadPS4", "eboot.bin", "Sony PlayStation 4"), "shadPS4"),
            (game("emu-3", "/usr/bin/retroarch", "-L x_libretro.so rom", "Sony PlayStation"), "RetroArch"),
            (game("my-game", "/games/a/a.exe", "", ""), "Local"),
        ] {
            assert_eq!(label(&e, GroupBy::Source, 0), want);
        }
    }
}
