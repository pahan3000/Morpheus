//! Playnite-style filter panel and "Sort by" menu for the game list.
//! Inside one field any ticked value matches (OR); different fields must all match (AND).

use crate::grouping::{self, GroupBy};
use crate::library::Entry;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

pub const FIELDS: &[GroupBy] = &[
    GroupBy::Platform,
    GroupBy::Source,
    GroupBy::Genre,
    GroupBy::ReleaseYear,
    GroupBy::Developer,
    GroupBy::Publisher,
    GroupBy::TimePlayed,
    GroupBy::InstallSize,
];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filters {
    pub favorite: bool,
    /// "Match all filters": inside one field a game must have every ticked value, not just one.
    pub match_all: bool,
    pub picked: Vec<(GroupBy, String)>,
}

impl Filters {
    pub fn active(&self) -> bool {
        self.favorite || self.match_all || !self.picked.is_empty()
    }

    pub fn has(&self, by: GroupBy, v: &str) -> bool {
        self.picked.iter().any(|(b, x)| *b == by && x == v)
    }

    pub fn toggle(&mut self, by: GroupBy, v: &str) {
        if self.has(by, v) {
            self.picked.retain(|(b, x)| !(*b == by && x == v));
        } else {
            self.picked.push((by, v.to_string()));
        }
    }

    pub fn matches(&self, e: &Entry, favorite: bool, played: u64) -> bool {
        if self.favorite && !favorite {
            return false;
        }
        FIELDS.iter().all(|&by| {
            let mut wanted = self.picked.iter().filter(|(b, _)| *b == by).peekable();
            if wanted.peek().is_none() {
                return true;
            }
            let have = values(e, by, played);
            if self.match_all { wanted.all(|(_, v)| have.contains(v)) } else { wanted.any(|(_, v)| have.contains(v)) }
        })
    }
}

/// A game's values for a field. A game can have several genres.
pub fn values(e: &Entry, by: GroupBy, played: u64) -> Vec<String> {
    match e {
        Entry::Local(g) if by == GroupBy::Genre && !g.meta.genres.is_empty() => g.meta.genres.clone(),
        _ => vec![grouping::label(e, by, played)],
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortBy {
    CompletionStatus,
    CriticScore,
    Developer,
    Favorite,
    Genre,
    InstallSize,
    LastPlayed,
    #[default]
    Name,
    Platform,
    Publisher,
    ReleaseDate,
    Source,
    TimePlayed,
    UserScore,
}

impl SortBy {
    pub const ALL: [SortBy; 14] = [
        SortBy::CompletionStatus,
        SortBy::CriticScore,
        SortBy::Developer,
        SortBy::Favorite,
        SortBy::Genre,
        SortBy::InstallSize,
        SortBy::LastPlayed,
        SortBy::Name,
        SortBy::Platform,
        SortBy::Publisher,
        SortBy::ReleaseDate,
        SortBy::Source,
        SortBy::TimePlayed,
        SortBy::UserScore,
    ];

    pub fn title(self) -> &'static str {
        match self {
            SortBy::CompletionStatus => "Completion Status",
            SortBy::CriticScore => "Critic Score",
            SortBy::Developer => "Developer",
            SortBy::Favorite => "Favorite",
            SortBy::Genre => "Genre",
            SortBy::InstallSize => "Install Size",
            SortBy::LastPlayed => "Last Played",
            SortBy::Name => "Name",
            SortBy::Platform => "Platform",
            SortBy::Publisher => "Publisher",
            SortBy::ReleaseDate => "Release Date",
            SortBy::Source => "Library",
            SortBy::TimePlayed => "Time Played",
            SortBy::UserScore => "User Score",
        }
    }
}

#[derive(PartialEq, PartialOrd)]
pub enum Key {
    Num(u64),
    Text(String),
}

/// "17 Sep, 2020" or "Sep 17, 2020" as 20200917.
fn date_number(s: &str) -> Option<u64> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let (mut y, mut m, mut d) = (0, 0, 0);
    for w in s.split(|c: char| !c.is_ascii_alphanumeric()) {
        if let Ok(n) = w.parse::<u64>() {
            if n > 1900 { y = n } else { d = n }
        } else if let Some(i) = MONTHS.iter().position(|x| w.to_lowercase().starts_with(x)) {
            m = i as u64 + 1;
        }
    }
    (y > 0).then(|| y * 10_000 + m * 100 + d)
}

/// What a game is sorted on. `None` = the game has no value and goes last.
pub fn key(e: &Entry, by: SortBy, favorite: bool, played: u64, last: u64) -> Option<Key> {
    let num = |n: u64| (n > 0).then_some(Key::Num(n));
    let text = |g: GroupBy| {
        let l = grouping::label(e, g, played);
        (l != grouping::UNKNOWN).then(|| Key::Text(l.to_lowercase()))
    };
    match by {
        SortBy::Name => Some(Key::Text(e.name().to_lowercase())),
        SortBy::Developer => text(GroupBy::Developer),
        SortBy::Genre => text(GroupBy::Genre),
        SortBy::Publisher => text(GroupBy::Publisher),
        SortBy::Platform => text(GroupBy::Platform),
        SortBy::Source => text(GroupBy::Source),
        SortBy::Favorite => Some(Key::Num(favorite as u64)),
        SortBy::TimePlayed => Some(Key::Num(played)),
        SortBy::UserScore => crate::extras::score_of(&e.key()).filter(|&s| s > 0).map(|s| Key::Num(s as u64)),
        SortBy::CompletionStatus => {
            let x = crate::extras::get(&e.key());
            crate::extras::STATUSES.iter().position(|s| *s == x.status_or_default()).map(|i| Key::Num(i as u64))
        }
        SortBy::LastPlayed => num(match e {
            Entry::Steam(g) => last.max(g.last_played),
            Entry::Local(_) => last,
        }),
        SortBy::InstallSize => match e {
            Entry::Steam(g) => num(g.size_on_disk),
            Entry::Local(g) => num(crate::sizes::get(&g.id).unwrap_or(0)),
        },
        SortBy::CriticScore => match e {
            Entry::Local(g) => num(g.meta.score as u64),
            Entry::Steam(_) => None,
        },
        SortBy::ReleaseDate => match e {
            Entry::Local(g) => date_number(&g.meta.release).and_then(num),
            Entry::Steam(_) => None,
        },
    }
}

/// Missing values stay last in both directions; ties are by name, A to Z.
pub fn compare(a: &(Option<Key>, String), b: &(Option<Key>, String), descending: bool) -> Ordering {
    let main = match (&a.0, &b.0) {
        (Some(x), Some(y)) => {
            let o = x.partial_cmp(y).unwrap_or(Ordering::Equal);
            if descending { o.reverse() } else { o }
        }
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    };
    main.then_with(|| a.1.cmp(&b.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{LocalGame, Meta};

    fn game(genres: &[&str]) -> Entry {
        Entry::Local(LocalGame {
            name: "A".into(),
            meta: Meta { genres: genres.iter().map(|s| s.to_string()).collect(), ..Default::default() },
            ..Default::default()
        })
    }

    #[test]
    fn any_genre_matches_and_fields_combine() {
        let mut f = Filters::default();
        f.toggle(GroupBy::Genre, "RPG");
        assert!(f.matches(&game(&["Action", "RPG"]), false, 0));
        assert!(!f.matches(&game(&["Action"]), false, 0));
        f.favorite = true;
        assert!(!f.matches(&game(&["RPG"]), false, 0));
    }

    #[test]
    fn dates_and_missing_values() {
        assert_eq!(date_number("17 Sep, 2020"), Some(20200917));
        assert_eq!(date_number("Sep 17, 2020"), Some(20200917));
        assert_eq!(date_number("Coming soon"), None);
        let some = (Some(Key::Num(1)), "b".to_string());
        let none = (None, "a".to_string());
        assert_eq!(compare(&some, &none, false), Ordering::Less);
        assert_eq!(compare(&some, &none, true), Ordering::Less);
    }
}
