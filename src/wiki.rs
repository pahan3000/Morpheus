//! Descriptions from Wikipedia, for games Steam's store doesn't know (emulated games, old and console titles).
//! No account, no key: only the game's name is sent, to en.wikipedia.org, through curl. A page is only used when
//! its title is the game's name and it says it is about a game, so a film or a band of the same name isn't taken.

use crate::library::Meta;
use crate::metadata::{percent_encode, Fail, Found, Http};
use crate::names;
use serde_json::Value;

fn search_url(name: &str) -> String {
    format!("https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&srlimit=8&format=json&utf8=1", percent_encode(&format!("{name} video game")))
}

fn summary_url(title: &str) -> String {
    format!("https://en.wikipedia.org/api/rest_v1/page/summary/{}", percent_encode(&title.replace(' ', "_")))
}

static PROBLEM: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);

/// Why the last facts request failed, if it did (read once).
pub fn take_problem() -> Option<&'static str> {
    PROBLEM.lock().unwrap_or_else(|e| e.into_inner()).take()
}

fn wikidata_url(ids: &str, props: &str) -> String {
    format!("https://www.wikidata.org/w/api.php?action=wbgetentities&ids={}&props={props}&languages=en%7Cmul&format=json", percent_encode(ids))
}

/// The items a Wikidata property points at (at most four).
fn items(claims: &Value, property: &str) -> Vec<String> {
    let all = claims[property].as_array();
    all.map(|a| a.iter().filter_map(|c| c["mainsnak"]["datavalue"]["value"]["id"].as_str()).take(4).map(str::to_string).collect()).unwrap_or_default()
}

/// The earliest release date (P577), written like Steam writes it ("6 Feb, 2018").
fn release(claims: &Value) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let dates = claims["P577"].as_array().into_iter().flatten().filter_map(|c| {
        let v = &c["mainsnak"]["datavalue"]["value"];
        let mut p = v["time"].as_str()?.strip_prefix('+')?.split(['-', 'T']).map(|n| n.parse::<usize>().unwrap_or(0));
        let (y, m, d) = (p.next()?, p.next()?, p.next()?);
        // precision 11: a day, 10: a month, 9: a year
        let exact = v["precision"].as_u64().unwrap_or(11);
        Some((y, if exact >= 10 { m } else { 0 }, if exact >= 11 { d } else { 0 }))
    });
    // sorted with unknown parts last, so a full date beats a bare year of the same year
    let first = dates.min_by_key(|&(y, m, d)| (y, if m == 0 { 13 } else { m }, if d == 0 { 32 } else { d }));
    match first {
        Some((y, m @ 1..=12, 0)) => format!("{} {y}", MONTHS[m - 1]),
        Some((y, m @ 1..=12, d)) => format!("{d} {}, {y}", MONTHS[m - 1]),
        Some((y, ..)) => y.to_string(),
        None => String::new(),
    }
}

/// Wikidata's "action-adventure game" as the Genre row writes it: "Action-adventure".
fn genre_name(label: &str) -> String {
    let g = label.strip_suffix(" video game").or_else(|| label.strip_suffix(" game")).unwrap_or(label);
    let mut c = g.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Developer, publisher, genres and release date from the page's Wikidata item. Whatever can't be
/// fetched stays empty: the description is worth keeping on its own.
fn facts(http: &dyn Http, id: &str, meta: &mut Meta) -> Result<(), &'static str> {
    let get = |url: String| http.get(&url).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let entity = get(wikidata_url(id, "claims")).ok_or("Wikidata didn't answer")?;
    let claims = &entity["entities"][id]["claims"];
    meta.release = release(claims);
    let (dev, publ, genre) = (items(claims, "P178"), items(claims, "P123"), items(claims, "P136"));
    let mut all: Vec<&str> = dev.iter().chain(&publ).chain(&genre).map(String::as_str).collect();
    all.sort_unstable();
    all.dedup();
    if all.is_empty() {
        meta.facts_done = true;
        return Ok(());
    }
    let labels = get(wikidata_url(&all.join("|"), "labels")).ok_or("Wikidata didn't send the names")?;
    let names = |ids: &[String]| -> Vec<String> {
        ids.iter()
            .filter_map(|i| {
                let l = &labels["entities"][i.as_str()]["labels"];
                l["en"]["value"].as_str().or_else(|| l["mul"]["value"].as_str()).map(str::to_string)
            })
            .collect()
    };
    meta.developer = names(&dev).join(", ");
    meta.publisher = names(&publ).join(", ");
    meta.genres = names(&genre).iter().map(|g| genre_name(g)).collect();
    meta.facts_done = true;
    Ok(())
}

pub fn parse_search(json: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    v.get("query")
        .and_then(|q| q.get("search"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|h| h.get("title").and_then(Value::as_str)).map(str::to_string).collect())
        .unwrap_or_default()
}

fn base_title(t: &str) -> &str {
    t.find(" (").map_or(t, |i| &t[..i])
}

/// The hit whose title is the game's name ("Darksiders Genesis", "Darksiders Genesis (video game)").
pub fn pick(name: &str, titles: &[String]) -> Option<String> {
    let want = names::norm(name);
    if want.is_empty() {
        return None;
    }
    titles.iter().find(|t| names::norm(base_title(t)) == want).cloned()
}

fn shorten(text: &str, max: usize) -> String {
    let t = text.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    let cut: String = t.chars().take(max).collect();
    match cut.rfind(". ") {
        Some(i) if i > max / 3 => cut[..=i].to_string(),
        _ => format!("{}…", cut.trim_end()),
    }
}

/// A page's summary, when the page is about a game.
pub fn parse_summary(json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    if v.get("type").and_then(Value::as_str) == Some("disambiguation") {
        return None;
    }
    let extract = v.get("extract").and_then(Value::as_str)?.trim();
    let short = v.get("description").and_then(Value::as_str).unwrap_or("").to_lowercase();
    let head: String = extract.chars().take(300).collect::<String>().to_lowercase();
    if extract.is_empty() || !(short.contains("game") || head.contains("video game")) {
        return None;
    }
    Some(shorten(extract, 700))
}

/// `Ok(None)`: Wikipedia has no such game. `Err`: it couldn't be reached.
pub fn lookup(http: &dyn Http, game_name: &str, now: u64) -> Result<Option<Found>, String> {
    let mut cands = names::search_candidates(game_name);
    if let Some(i) = game_name.find(':').or_else(|| game_name.find(" - ")) {
        cands.push(game_name[..i].trim().to_string());
    }
    for cand in cands {
        let body = match http.get(&search_url(&cand)) {
            Ok(b) => b,
            Err(Fail::Net(e)) => return Err(e),
            Err(Fail::Status) => continue,
        };
        let Some(title) = pick(&cand, &parse_search(&String::from_utf8_lossy(&body))) else { continue };
        match http.get(&summary_url(&title)) {
            Ok(b) => {
                if let Some(description) = parse_summary(&String::from_utf8_lossy(&b)) {
                    let mut meta = Meta { description, checked: now, ..Meta::default() };
                    if let Some(id) = serde_json::from_slice::<Value>(&b).ok().and_then(|v| v["wikibase_item"].as_str().map(str::to_string)) {
                        if let Err(why) = facts(http, &id, &mut meta) {
                            *PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
                        }
                    }
                    return Ok(Some(Found { name: base_title(&title).to_string(), meta }));
                }
            }
            Err(Fail::Net(e)) => return Err(e),
            Err(Fail::Status) => {}
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_page_named_like_the_game() {
        let json = r#"{"query":{"search":[{"title":"Darksiders"},{"title":"Darksiders Genesis"},{"title":"Darksiders III"}]}}"#;
        let titles = parse_search(json);
        assert_eq!(pick("Darksiders Genesis", &titles).as_deref(), Some("Darksiders Genesis"));
        assert_eq!(pick("Darksiders II", &titles), None);
        assert_eq!(pick("Zelda", &["Zelda (video game)".to_string()]).as_deref(), Some("Zelda (video game)"));
    }

    #[test]
    fn wikidata_facts_are_read() {
        struct Fake;
        impl Http for Fake {
            fn get(&self, url: &str) -> Result<Vec<u8>, Fail> {
                Ok(if url.contains("props=claims") {
                    r#"{"entities":{"Q1":{"claims":{"P178":[{"mainsnak":{"datavalue":{"value":{"id":"Q2"}}}}],"P577":[{"mainsnak":{"datavalue":{"value":{"time":"+2018-02-06T00:00:00Z","precision":11}}}},{"mainsnak":{"datavalue":{"value":{"time":"+2019-00-00T00:00:00Z","precision":9}}}}]}}}}"#
                } else {
                    r#"{"entities":{"Q2":{"labels":{"en":{"value":"Bluepoint Games"}}}}}"#
                }
                .into())
            }
        }
        let mut m = Meta::default();
        facts(&Fake, "Q1", &mut m).unwrap();
        assert!(m.facts_done);
        assert_eq!((m.developer.as_str(), m.release.as_str(), m.publisher.as_str()), ("Bluepoint Games", "6 Feb, 2018", ""));
    }

    #[test]
    fn genre_labels_read_like_steam_genres() {
        assert_eq!(genre_name("action-adventure game"), "Action-adventure");
        assert_eq!(genre_name("platform video game"), "Platform");
        assert_eq!(genre_name("survival horror"), "Survival horror");
    }

    #[test]
    fn only_game_pages_are_used() {
        let game = r#"{"type":"standard","description":"2019 video game","extract":"Darksiders Genesis is a hack and slash game. It was released in 2019."}"#;
        assert!(parse_summary(game).unwrap().starts_with("Darksiders Genesis is"));
        assert!(parse_summary(r#"{"type":"standard","description":"American band","extract":"A band."}"#).is_none());
        assert!(parse_summary(r#"{"type":"disambiguation","description":"game","extract":"x may refer to"}"#).is_none());
        let long = format!(r#"{{"type":"standard","description":"video game","extract":"{}"}}"#, "A sentence here. ".repeat(80));
        assert!(parse_summary(&long).unwrap().chars().count() <= 701);
    }
}
