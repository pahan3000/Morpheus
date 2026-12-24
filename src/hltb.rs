//! HowLongToBeat times for the details panel.
//!
//! HLTB has no official API; this uses the same web endpoint its own site uses, through `curl`
//! (like metadata.rs), in a background thread. Results are cached in ~/.config/morpheus/hltb/.
//!
//! HLTB renames and reshapes that endpoint every few months (`/api/find` -> `/api/bleed` ->
//! `/api/search/site`, and the filter fields went from plain strings to `{mode, values}`).
//! So instead of one hard-coded route this tries the known routes, newest first, remembers the
//! one that answered (also across restarts) and keeps a short trace of what each attempt got,
//! which Settings > HowLongToBeat shows. When none of the known routes answers it reads the
//! current route out of the site's own scripts (`discover`). HLTB answers a path it no longer
//! knows with its normal web page and HTTP 200, so a route whose token request is not JSON is
//! dropped at once instead of being tried with every body shape. If nothing answers the panel
//! just says "unavailable" and nothing else is affected.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::process::Command;
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

use crate::hltb_probe as probe;

// ---------------------------------------------------------------------------------------------
// Settings (Settings > HowLongToBeat)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HltbSettings {
    /// Show the HowLongToBeat block in the details panel (and look the game up).
    pub enabled: bool,
    /// A game HowLongToBeat did not know is asked again after this many days.
    pub retry_days: u32,
    /// Give up on one request after this many seconds.
    pub timeout_s: u32,
}

impl Default for HltbSettings {
    fn default() -> Self {
        Self { enabled: true, retry_days: 7, timeout_s: 12 }
    }
}

impl HltbSettings {
    pub fn clamped(mut self) -> Self {
        self.retry_days = self.retry_days.clamp(1, 90);
        self.timeout_s = self.timeout_s.clamp(4, 40);
        self
    }
}

fn current() -> &'static RwLock<HltbSettings> {
    static C: std::sync::OnceLock<RwLock<HltbSettings>> = std::sync::OnceLock::new();
    C.get_or_init(|| RwLock::new(HltbSettings::default()))
}

/// Makes these the active choices. Cheap when nothing changed.
pub fn apply(s: &HltbSettings) {
    let s = s.clamped();
    if cfg() == s {
        return;
    }
    if let Ok(mut g) = current().write() {
        *g = s;
    }
}

pub fn cfg() -> HltbSettings {
    current().read().map(|g| *g).unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Times {
    pub main: u64,
    pub plus: u64,
    pub full: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Loading,
    Done(Times),
    NotFound,
    Unavailable,
}

static STATES: Mutex<Option<HashMap<String, State>>> = Mutex::new(None);

fn cache_dir() -> std::path::PathBuf {
    dirs::config_dir().unwrap_or_else(|| std::path::PathBuf::from(".")).join("morpheus/hltb")
}

fn cache_file(key: &str) -> std::path::PathBuf {
    let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    cache_dir().join(format!("{safe}.json"))
}

fn read_cache(key: &str) -> Option<State> {
    let p = cache_file(key);
    let text = std::fs::read_to_string(&p).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    if v["found"].as_bool() == Some(true) {
        return Some(State::Done(Times { main: v["main"].as_u64()?, plus: v["plus"].as_u64()?, full: v["full"].as_u64()? }));
    }
    // "not found" is re-checked after a while; ones saved before 0.13.28 are asked again now
    if v["v"].as_u64() != Some(2) {
        return None;
    }
    let age = std::fs::metadata(&p).ok()?.modified().ok().and_then(|m| SystemTime::now().duration_since(m).ok())?;
    (age < Duration::from_secs(cfg().retry_days as u64 * 24 * 3600)).then_some(State::NotFound)
}

fn write_cache(key: &str, t: Option<Times>) {
    let p = cache_file(key);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let v = match t {
        Some(t) => json!({"found": true, "main": t.main, "plus": t.plus, "full": t.full}),
        None => json!({"found": false, "v": 2}),
    };
    let _ = std::fs::write(p, v.to_string());
}

// ---------------------------------------------------------------------------------------------
// Talking to HowLongToBeat
// ---------------------------------------------------------------------------------------------

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0";
const SITE: &str = "https://howlongtobeat.com";

/// Known search routes, newest first. Each has `<route>/init?t=<ms>` for its token. A route read
/// from the site's own scripts (`discover`) is tried before these.
const ROUTES: &[&str] = &["/api/search/site", "/api/bleed", "/api/find", "/api/search"];
/// Body shapes: 0 = current (every filter {mode, values}, `year` instead of `rangeYear`);
/// 1 = platform as {mode, values}; 2 = gameplay as {mode, values} too; 3 = the old plain strings;
/// 4 = nothing but the terms.
const VARIANTS: u8 = 5;

struct Resp {
    status: u16,
    body: String,
}

/// A proxy for HowLongToBeat only (e.g. `socks5://127.0.0.1:1080`), for when the VPN's exit address is
/// blocked: from the `MORPHEUS_HLTB_PROXY` variable or the first line of `~/.local/share/morpheus/hltb_proxy`.
/// Without one, curl still follows the usual `http_proxy` / `https_proxy` / `all_proxy` variables.
fn proxy_setting() -> Option<String> {
    if let Ok(v) = std::env::var("MORPHEUS_HLTB_PROXY") {
        if !v.trim().is_empty() {
            return Some(v.trim().to_string());
        }
    }
    let f = dirs::data_dir()?.join("morpheus/hltb_proxy");
    let t = std::fs::read_to_string(f).ok()?;
    let l = t.lines().next()?.trim().to_string();
    (!l.is_empty()).then_some(l)
}

/// A curl that looks like a browser on the wire (curl-impersonate), when one is installed: through a VPN
/// the site's bot check is stricter, and plain curl's TLS fingerprint is the first thing it dislikes.
fn impersonating_curl() -> Option<std::path::PathBuf> {
    for n in ["curl_chrome131", "curl_chrome124", "curl_chrome120", "curl_chrome116", "curl_chrome110", "curl-impersonate-chrome", "curl_ff117", "curl-impersonate-ff"] {
        if let Some(p) = crate::launch::find_in_path(n) {
            return Some(p);
        }
    }
    None
}

fn http_once(curl: &std::path::Path, extra: &[&str], args: &[String], body: Option<&str>, timeout: u32) -> Result<Resp, String> {
    let mut c = Command::new(curl);
    let connect = (timeout / 2).clamp(4, 10).to_string();
    c.args(["-sS", "--compressed", "--max-time", &timeout.to_string(), "--connect-timeout", &connect, "-A", UA, "-H", "Referer: https://howlongtobeat.com/"]);
    c.args(extra);
    if let Some(p) = proxy_setting() {
        c.args(["-x", &p]);
    }
    // curl sends a header given twice twice, so the default Accept steps aside for a caller's own.
    if !args.iter().any(|a| a.starts_with("Accept:")) {
        c.args(["-H", "Accept: application/json, text/plain, */*"]);
    }
    c.args(["-H", "Accept-Language: en-US,en;q=0.9"]);
    c.args(args);
    if let Some(b) = body {
        // A browser sends Origin on its same-site POST, not on its GETs.
        c.args(["-H", "Origin: https://howlongtobeat.com", "-H", "Content-Type: application/json", "--data-raw", b]);
    }
    c.args(["-w", "\n%{http_code}"]);
    let out = c.output().map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.trim();
        let err = err.trim_start_matches("curl: ");
        return Err(format!("curl: {}", if err.is_empty() { "failed" } else { err }));
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let (b, code) = text.rsplit_once('\n').unwrap_or(("", &text));
    Ok(Resp { status: code.trim().parse().unwrap_or(0), body: b.to_string() })
}

/// One request. Through a VPN the first try often fails in ways that are about the path, not the site:
/// a dead IPv6 route, a tunnel that mangles HTTP/2 or large packets, a bot check on the exit address.
/// So when it fails (no answer, or a bot-check page) it is repeated with IPv4 only, then with
/// HTTP/1.1, then through a browser-like curl if one is installed.
fn http(args: &[String], body: Option<&str>, timeout: u32) -> Result<Resp, String> {
    let curl = crate::launch::find_in_path("curl").ok_or_else(|| "curl is not installed".to_string())?;
    let mut tries: Vec<(std::path::PathBuf, Vec<&str>)> = Vec::new();
    if let Some(imp) = impersonating_curl() {
        tries.push((imp, vec!["-4"]));
    }
    tries.push((curl.clone(), vec![]));
    tries.push((curl.clone(), vec!["-4"]));
    tries.push((curl, vec!["-4", "--http1.1", "--tlsv1.2"]));
    let mut last: Option<Result<Resp, String>> = None;
    for (bin, extra) in &tries {
        match http_once(bin, extra, args, body, timeout) {
            Ok(r) if r.status == 200 || r.status == 404 || r.status == 429 => return Ok(r),
            Ok(r) if r.status == 401 || (r.status == 403 && !probe::looks_blocked(&r.body)) => return Ok(r), // a plain refusal: the caller refreshes its token
            Ok(r) => last = Some(Ok(r)),
            Err(e) => last = Some(Err(e)),
        }
    }
    last.unwrap_or_else(|| Err("no answer".to_string()))
}

#[derive(Clone, Default)]
struct Token {
    token: String,
    hp_key: String,
    hp_val: String,
}

/// Ok(None) = this route has no token endpoint (the trace says what came back instead; HLTB
/// answers a path it no longer knows with its normal web page and HTTP 200).
fn fetch_token(route: &str, timeout: u32, trace: &mut Vec<String>) -> Result<Option<Token>, String> {
    let ms = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let r = http(&[format!("{SITE}{route}/init?t={ms}")], None, timeout)?;
    if r.status != 200 {
        trace.push(format!("GET {route}/init -> HTTP {}", r.status));
        return Ok(None);
    }
    let Ok(Value::Object(o)) = serde_json::from_str::<Value>(&r.body) else {
        trace.push(format!("GET {route}/init -> 200 but not JSON: {}", probe::hint(&r.body)));
        return Ok(None);
    };
    let mut t = Token::default();
    for (k, v) in &o {
        let Some(s) = v.as_str() else { continue };
        let lk = k.to_lowercase();
        if lk.contains("token") {
            t.token = s.to_string();
        } else if lk.contains("key") {
            t.hp_key = s.to_string();
        } else if lk.contains("val") {
            t.hp_val = s.to_string();
        }
    }
    trace.push(format!("GET {route}/init -> 200, token {}", if t.token.is_empty() { "missing" } else { "ok" }));
    Ok(Some(t))
}

fn body_for(variant: u8, terms: &[&str], hp: Option<&Token>) -> Value {
    let inc = || json!({"mode": "include", "values": []});
    let games = match variant {
        0 => json!({
            "userId": 0, "platform": inc(), "sortCategory": "popular", "rangeCategory": "main",
            "rangeTime": {"min": null, "max": null},
            "gameplay": {"perspective": inc(), "flow": inc(), "genre": inc()},
            "year": inc(), "modifier": ""
        }),
        1 => json!({
            "userId": 0, "platform": inc(), "sortCategory": "popular", "rangeCategory": "main",
            "rangeTime": {"min": 0, "max": 0},
            "gameplay": {"perspective": "", "flow": "", "genre": "", "difficulty": ""},
            "rangeYear": {"min": "", "max": ""}, "modifier": ""
        }),
        2 => json!({
            "userId": 0, "platform": inc(), "sortCategory": "popular", "rangeCategory": "main",
            "rangeTime": {"min": 0, "max": 0},
            "gameplay": {"perspective": inc(), "flow": inc(), "genre": inc(), "difficulty": ""},
            "rangeYear": {"min": "", "max": ""}, "modifier": ""
        }),
        3 => json!({
            "userId": 0, "platform": "", "sortCategory": "popular", "rangeCategory": "main",
            "rangeTime": {"min": 0, "max": 0},
            "gameplay": {"perspective": "", "flow": "", "genre": "", "difficulty": ""},
            "rangeYear": {"min": "", "max": ""}, "modifier": ""
        }),
        _ => json!({"platform": inc()}),
    };
    let mut body = json!({
        "searchType": "games",
        "searchTerms": terms,
        "searchPage": 1,
        "size": 20,
        "searchOptions": {
            "games": games,
            "users": {"sortCategory": "postcount"},
            "lists": {"sortCategory": "follows"},
            "filter": "", "sort": 0, "randomizer": 0
        },
        "useCache": true
    });
    if variant == 4 {
        body = json!({"searchType": "games", "searchTerms": terms, "searchPage": 1, "size": 20, "searchOptions": {"games": games}});
    }
    if let Some(t) = hp {
        if !t.hp_key.is_empty() {
            body[t.hp_key.as_str()] = Value::String(t.hp_val.clone());
        }
    }
    body
}

/// Where the working route is remembered between starts ("<route> <body shape>").
fn route_file() -> std::path::PathBuf {
    cache_dir().join("route3.txt")
}

static ROUTE: Mutex<Option<(String, u8)>> = Mutex::new(None);

fn remembered() -> Option<(String, u8)> {
    let mut g = ROUTE.lock().ok()?;
    if g.is_none() {
        if let Ok(t) = std::fs::read_to_string(route_file()) {
            let mut it = t.split_whitespace();
            if let (Some(r), Some(v)) = (it.next(), it.next().and_then(|x| x.parse::<u8>().ok())) {
                if r.starts_with("/api/") && v < VARIANTS {
                    *g = Some((r.to_string(), v));
                }
            }
        }
    }
    (*g).clone()
}

fn remember(route: &str, v: u8) {
    if let Ok(mut g) = ROUTE.lock() {
        if g.as_ref().map(|(r, x)| (r.as_str(), *x)) == Some((route, v)) {
            return;
        }
        *g = Some((route.to_string(), v));
    }
    let _ = std::fs::create_dir_all(cache_dir());
    let _ = std::fs::write(route_file(), format!("{route} {v}"));
}

fn forget_route() {
    if let Ok(mut g) = ROUTE.lock() {
        *g = None;
    }
    let _ = std::fs::remove_file(route_file());
}

// ---- finding the route in the site's own scripts ----

/// A route read from the site's scripts, tried before the built-in list.
static DISCOVERED: Mutex<Option<String>> = Mutex::new(None);
static DISCOVERED_AT: Mutex<Option<Instant>> = Mutex::new(None);
const DISCOVER_EVERY: Duration = Duration::from_secs(600);
/// How many of the page's scripts are read at most.
const MAX_SCRIPTS: usize = 30;

fn discovery_due() -> bool {
    match DISCOVERED_AT.lock() {
        Ok(g) => match *g {
            Some(t) => t.elapsed() > DISCOVER_EVERY,
            None => true,
        },
        Err(_) => false,
    }
}

fn set_discovered(route: &str) {
    if let Ok(mut g) = DISCOVERED.lock() {
        *g = Some(route.to_string());
    }
}

/// The routes to try: the one read from the site first, then the built-in list.
fn routes() -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    if let Ok(g) = DISCOVERED.lock() {
        if let Some(r) = g.as_ref() {
            v.push(r.clone());
        }
    }
    for r in ROUTES {
        if !v.iter().any(|x| x == r) {
            v.push(r.to_string());
        }
    }
    v
}

/// HLTB moves its search API every few months. Its own pages always know where it is now: the
/// scripts the front page loads ask `<route>/init` for a token before every search. Reads the
/// front page, then those scripts (shared app chunk first) until one names the route.
fn discover(timeout: u32, trace: &mut Vec<String>) -> Option<String> {
    if let Ok(mut g) = DISCOVERED_AT.lock() {
        *g = Some(Instant::now());
    }
    let page_args = |url: String| vec![url, "-H".to_string(), "Accept: text/html,application/javascript,*/*;q=0.8".to_string()];
    let home = match http(&page_args(format!("{SITE}/")), None, timeout) {
        Ok(r) => r,
        Err(e) => {
            trace.push(format!("GET / -> {e}"));
            return None;
        }
    };
    if home.status != 200 {
        trace.push(format!("GET / -> HTTP {}", home.status));
        return None;
    }
    if probe::looks_blocked(&home.body) {
        trace.push(format!("GET / -> {}", probe::hint(&home.body)));
        return None;
    }
    let scripts = probe::script_paths(&home.body);
    trace.push(format!("GET / -> 200, {} script(s) to read", scripts.len()));
    for p in scripts.iter().take(MAX_SCRIPTS) {
        let r = match http(&page_args(format!("{SITE}{p}")), None, timeout) {
            Ok(r) if r.status == 200 => r,
            _ => continue,
        };
        if let Some(route) = probe::init_route(&r.body) {
            let file = p.rsplit('/').next().unwrap_or(p);
            trace.push(format!("site script {file} names {route}"));
            return Some(route);
        }
    }
    trace.push("no search route in the site's scripts".into());
    None
}

// ---- failing fast ----

/// After a lookup found no working route, new lookups wait a little instead of repeating a dozen
/// requests per game (HLTB allows about 60 a minute per address). Retry / Test skip the wait.
static COOLDOWN: Mutex<Option<Instant>> = Mutex::new(None);

fn set_cooldown(secs: u64) {
    if let Ok(mut g) = COOLDOWN.lock() {
        *g = Some(Instant::now() + Duration::from_secs(secs));
    }
}

fn clear_cooldown() {
    if let Ok(mut g) = COOLDOWN.lock() {
        *g = None;
    }
}

fn cooldown_left() -> Option<u64> {
    let g = COOLDOWN.lock().ok()?;
    let until = (*g)?;
    until.checked_duration_since(Instant::now()).map(|d| d.as_secs() + 1)
}

/// What one search request on one route + body shape came to.
enum Attempt {
    /// HLTB answered with a result list.
    List(Vec<Value>),
    /// It answered, but not with a list: another body shape may work.
    Retry,
    /// The route itself is no good (no token endpoint, 404 / 405, refused again after a new
    /// token, a web page instead of JSON): no other body shape is worth trying on it.
    Dead,
}

fn try_route(route: &str, variant: u8, terms: &[&str], tok: &mut Option<Token>, timeout: u32, trace: &mut Vec<String>) -> Result<Attempt, String> {
    for attempt in 0..2 {
        if tok.is_none() {
            match fetch_token(route, timeout, trace)? {
                Some(t) => *tok = Some(t),
                None => return Ok(Attempt::Dead),
            }
        }
        let t = tok.clone();
        let body = body_for(variant, terms, t.as_ref());
        let mut args: Vec<String> = vec![format!("{SITE}{route}")];
        if let Some(t) = &t {
            if !t.token.is_empty() {
                args.push("-H".into());
                args.push(format!("x-auth-token: {}", t.token));
            }
            if !t.hp_key.is_empty() {
                args.push("-H".into());
                args.push(format!("x-hp-key: {}", t.hp_key));
                args.push("-H".into());
                args.push(format!("x-hp-val: {}", t.hp_val));
            }
        }
        let r = http(&args, Some(&body.to_string()), timeout)?;
        if r.status == 200 {
            let json = serde_json::from_str::<Value>(&r.body).ok();
            if let Some(list) = json.as_ref().and_then(|v| v["data"].as_array().cloned()) {
                trace.push(format!("POST {route} [shape {variant}] -> 200, {} result(s)", list.len()));
                return Ok(Attempt::List(list));
            }
            if json.is_none() {
                trace.push(format!("POST {route} [shape {variant}] -> 200 but not JSON: {}", probe::hint(&r.body)));
                return Ok(Attempt::Dead);
            }
            trace.push(format!("POST {route} [shape {variant}] -> 200 but no result list: {}", probe::hint(&r.body)));
            return Ok(Attempt::Retry);
        }
        trace.push(format!("POST {route} [shape {variant}] -> HTTP {}", r.status));
        // Too many requests: trying more shapes only makes it worse.
        if r.status == 429 {
            set_cooldown(60);
            return Err("HowLongToBeat rate limit, wait a minute and press Retry".into());
        }
        if r.status == 401 || r.status == 403 {
            // An expired token: get a fresh one and try this same shape once more.
            if attempt == 0 {
                *tok = None;
                continue;
            }
            return Ok(Attempt::Dead);
        }
        if r.status == 404 || r.status == 405 {
            return Ok(Attempt::Dead);
        }
        return Ok(Attempt::Retry);
    }
    Ok(Attempt::Retry)
}

/// Every body shape on one route until one gets a result list. A route that gave nothing is put
/// in `skip`, so the second query of the same lookup does not repeat it.
fn scan_route(route: &str, terms: &[&str], skip: &mut Vec<String>, timeout: u32, trace: &mut Vec<String>) -> Result<Option<Vec<Value>>, String> {
    let mut tok = None;
    for v in 0..VARIANTS {
        match try_route(route, v, terms, &mut tok, timeout, trace)? {
            Attempt::List(l) => {
                remember(route, v);
                return Ok(Some(l));
            }
            Attempt::Retry => {}
            Attempt::Dead => break,
        }
    }
    skip.push(route.to_string());
    Ok(None)
}

fn num(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)).unwrap_or(0)
}

fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Strips trademark signs and the like so "Game™" is looked up as "Game".
fn clean(name: &str) -> String {
    let s: String = name.chars().filter(|c| !matches!(c, '™' | '®' | '©')).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The title without a subtitle or a bracketed note: "Game: Remastered (2020)" -> "Game".
fn base_title(name: &str) -> String {
    let mut s = name.to_string();
    for sep in [" (", " [", ": ", " - ", " – ", " — "] {
        if let Some(i) = s.find(sep) {
            s.truncate(i);
        }
    }
    s.trim().to_string()
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.to_string()).collect()
}

/// How well an HLTB title (or alias) fits the wanted name, 0..=1.
fn score(want: &str, got: &str) -> f32 {
    let (w, g) = (norm(want), norm(got));
    if w.is_empty() || g.is_empty() {
        return 0.0;
    }
    if w == g {
        return 1.0;
    }
    let (wb, gb) = (norm(&base_title(want)), norm(&base_title(got)));
    if !wb.is_empty() && wb == gb {
        return 0.9;
    }
    if w.contains(&g) || g.contains(&w) {
        return 0.8 * (w.len().min(g.len()) as f32 / w.len().max(g.len()) as f32);
    }
    let (a, b) = (words(want), words(got));
    let shared = a.iter().filter(|x| b.contains(x)).count() as f32;
    let all = (a.len() + b.len()) as f32 - shared;
    if all <= 0.0 { 0.0 } else { shared / all }
}

fn pick(data: &[Value], name: &str) -> Option<Times> {
    let mut best: Option<(f32, Times)> = None;
    for g in data {
        let t = Times { main: num(&g["comp_main"]), plus: num(&g["comp_plus"]), full: if g["comp_100"].is_null() { num(&g["comp_all"]) } else { num(&g["comp_100"]) } };
        if t.main == 0 && t.plus == 0 && t.full == 0 {
            continue;
        }
        let mut s = g["game_name"].as_str().map(|n| score(name, n)).unwrap_or(0.0);
        if let Some(a) = g["game_alias"].as_str() {
            for alias in a.split(',') {
                s = s.max(score(name, alias.trim()));
            }
        }
        if best.map(|(b, _)| s > b).unwrap_or(true) {
            best = Some((s, t));
        }
    }
    best.filter(|(s, _)| *s >= 0.5).map(|(_, t)| t)
}

/// Err = HLTB could not be reached / answered nonsense. Ok(None) = reached, game not in its list.
/// `force` (the Test button) ignores the cool-down and always re-reads the site's scripts.
fn search(name: &str, trace: &mut Vec<String>, force: bool) -> Result<Option<Times>, String> {
    if !force {
        if let Some(s) = cooldown_left() {
            return Err(format!("HowLongToBeat did not answer a moment ago, not asking again for {s} s (Retry skips the wait)"));
        }
    }
    let timeout = cfg().timeout_s;
    let full = clean(name);
    let mut queries = vec![full.clone()];
    let base = base_title(&full);
    if !base.is_empty() && base != full {
        queries.push(base);
    }
    let mut reached = false;
    let mut skip: Vec<String> = Vec::new();
    let mut tried_discovery = false;
    for q in &queries {
        let terms: Vec<&str> = q.split_whitespace().collect();
        if terms.is_empty() {
            continue;
        }
        let mut list: Option<Vec<Value>> = None;
        // The route that worked last time first, if there is one.
        if let Some((route, v)) = remembered() {
            if !skip.contains(&route) {
                let mut tok = None;
                match try_route(&route, v, &terms, &mut tok, timeout, trace)? {
                    Attempt::List(l) => list = Some(l),
                    Attempt::Retry => forget_route(),
                    Attempt::Dead => {
                        forget_route();
                        skip.push(route);
                    }
                }
            }
        }
        if list.is_none() {
            for route in routes() {
                if skip.contains(&route) {
                    continue;
                }
                if let Some(l) = scan_route(&route, &terms, &mut skip, timeout, trace)? {
                    list = Some(l);
                    break;
                }
            }
        }
        // Nothing known answers: ask the site itself where its search went.
        if list.is_none() && !tried_discovery && (force || discovery_due()) {
            tried_discovery = true;
            if let Some(route) = discover(timeout, trace) {
                set_discovered(&route);
                if skip.contains(&route) {
                    trace.push(format!("{route} was already tried above"));
                } else {
                    list = scan_route(&route, &terms, &mut skip, timeout, trace)?;
                }
            }
        }
        let Some(list) = list else { continue };
        reached = true;
        if let Some(t) = pick(&list, name) {
            return Ok(Some(t));
        }
    }
    if reached {
        Ok(None)
    } else {
        if !force {
            set_cooldown(20);
        }
        Err("no route answered: a web page instead of data means HowLongToBeat is blocking this connection (a VPN exit address often is: put a proxy URL in ~/.local/share/morpheus/hltb_proxy or install curl-impersonate) or moved its API".into())
    }
}

// ---------------------------------------------------------------------------------------------
// Per-game lookup
// ---------------------------------------------------------------------------------------------

static LAST_TRACE: Mutex<String> = Mutex::new(String::new());

fn set_trace(name: &str, outcome: &str, lines: &[String]) {
    let mut s = format!("{name}: {outcome}\n");
    for l in lines.iter().rev().take(10).rev() {
        s.push_str("  ");
        s.push_str(l);
        s.push('\n');
    }
    if let Ok(mut g) = LAST_TRACE.lock() {
        *g = s;
    }
}

/// What the last lookup tried and got (empty before the first one).
pub fn last_trace() -> String {
    LAST_TRACE.lock().map(|g| g.clone()).unwrap_or_default()
}

/// The answer if it is already known (memory or disk cache); never starts a lookup.
pub fn peek(key: &str) -> Option<State> {
    let mut g = STATES.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    if let Some(s) = map.get(key) {
        return Some(*s);
    }
    let s = read_cache(key)?;
    map.insert(key.to_string(), s);
    Some(s)
}

/// The state for one game; starts the lookup in the background the first time it is asked.
pub fn get(key: &str, name: &str, ctx: &eframe::egui::Context) -> State {
    {
        let mut g = STATES.lock().unwrap();
        let map = g.get_or_insert_with(HashMap::new);
        if let Some(s) = map.get(key) {
            return *s;
        }
        if let Some(s) = read_cache(key) {
            map.insert(key.to_string(), s);
            return s;
        }
        map.insert(key.to_string(), State::Loading);
    }
    let (key, name, ctx) = (key.to_string(), name.to_string(), ctx.clone());
    std::thread::spawn(move || {
        let mut trace = Vec::new();
        let state = match search(&name, &mut trace, false) {
            Ok(Some(t)) => {
                set_trace(&name, "found", &trace);
                write_cache(&key, Some(t));
                State::Done(t)
            }
            Ok(None) => {
                set_trace(&name, "not on HowLongToBeat", &trace);
                write_cache(&key, None);
                State::NotFound
            }
            Err(e) => {
                trace.push(e);
                set_trace(&name, "unavailable", &trace);
                State::Unavailable // not cached: tried again next start (or with the Retry button)
            }
        };
        STATES.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, state);
        ctx.request_repaint();
    });
    State::Loading
}

/// Forget one game's answer (memory and disk) so the next `get` asks HowLongToBeat again.
pub fn forget(key: &str) {
    clear_cooldown(); // Retry means "now", not "after the wait"
    if let Ok(mut g) = STATES.lock() {
        if let Some(m) = g.as_mut() {
            m.remove(key);
        }
    }
    let _ = std::fs::remove_file(cache_file(key));
}

/// Settings > HowLongToBeat: empties the cache. `only_missing` keeps the times found and drops
/// the "not found" answers. Returns how many files went.
pub fn clear_cache(only_missing: bool) -> usize {
    let mut n = 0;
    if let Ok(rd) = std::fs::read_dir(cache_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            if only_missing {
                let found = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).map(|v| v["found"].as_bool() == Some(true)).unwrap_or(false);
                if found {
                    continue;
                }
            }
            if std::fs::remove_file(&p).is_ok() {
                n += 1;
            }
        }
    }
    if let Ok(mut g) = STATES.lock() {
        if let Some(m) = g.as_mut() {
            if only_missing {
                m.retain(|_, s| matches!(s, State::Done(_)));
            } else {
                m.clear();
            }
        }
    }
    n
}

pub fn cached_count() -> usize {
    std::fs::read_dir(cache_dir()).map(|rd| rd.flatten().filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json")).count()).unwrap_or(0)
}

pub fn cache_path() -> String {
    cache_dir().display().to_string()
}

// ---- "Test the connection" button ----

pub enum Test {
    Idle,
    Running,
    Done(String),
}

static TEST: Mutex<Option<Result<String, ()>>> = Mutex::new(None);
static TEST_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Looks one name up live (ignoring the cache) and keeps the answer for `test_state`.
pub fn start_test(name: &str, ctx: &eframe::egui::Context) {
    use std::sync::atomic::Ordering;
    if TEST_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Ok(mut g) = TEST.lock() {
        *g = None;
    }
    let (name, ctx) = (name.to_string(), ctx.clone());
    std::thread::spawn(move || {
        let mut trace = Vec::new();
        let head = match search(&name, &mut trace, true) {
            Ok(Some(t)) => format!("OK: {name}: main {}, main + extra {}, completionist {}", fmt_h(t.main), fmt_h(t.plus), fmt_h(t.full)),
            Ok(None) => format!("HowLongToBeat answered, but has no times for \"{name}\""),
            Err(e) => {
                trace.push(e);
                "FAILED: HowLongToBeat did not answer".to_string()
            }
        };
        let mut out = head;
        for l in &trace {
            out.push_str("\n  ");
            out.push_str(l);
        }
        if let Ok(mut g) = TEST.lock() {
            *g = Some(Ok(out));
        }
        TEST_RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
        ctx.request_repaint();
    });
}

pub fn test_state() -> Test {
    if TEST_RUNNING.load(std::sync::atomic::Ordering::SeqCst) {
        return Test::Running;
    }
    match TEST.lock().ok().and_then(|g| g.clone()) {
        Some(Ok(s)) => Test::Done(s),
        _ => Test::Idle,
    }
}

fn fmt_h(secs: u64) -> String {
    if secs == 0 {
        return "--".into();
    }
    let m = (secs + 30) / 60;
    if m >= 60 { format!("{}h {:02}m", m / 60, m % 60) } else { format!("{m}m") }
}

/// The route that answered last time, for the settings page.
pub fn route_label() -> String {
    match remembered() {
        Some((r, v)) => format!("{r} (body shape {v})"),
        None => "not found yet".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_prefers_the_exact_title() {
        let data = vec![
            json!({"game_name": "Hades II", "comp_main": 100, "comp_plus": 200, "comp_100": 300}),
            json!({"game_name": "Hades", "comp_main": 10, "comp_plus": 20, "comp_100": 30}),
        ];
        assert_eq!(pick(&data, "Hades").unwrap().main, 10);
    }

    #[test]
    fn unrelated_results_are_not_taken() {
        let data = vec![json!({"game_name": "Completely Different", "comp_main": 10, "comp_plus": 20, "comp_100": 30})];
        assert!(pick(&data, "Hades").is_none());
    }

    #[test]
    fn subtitles_and_signs_are_dropped_for_the_second_query() {
        assert_eq!(clean("Game™: Remastered"), "Game: Remastered");
        assert_eq!(base_title("Game: Remastered"), "Game");
        assert_eq!(base_title("Game (2020)"), "Game");
    }

    #[test]
    fn new_body_has_platform_as_mode_values() {
        let g = &body_for(0, &["a"], None)["searchOptions"]["games"];
        assert_eq!(g["year"]["mode"], "include");
        assert!(g.get("rangeYear").is_none());
        let b = body_for(0, &["a", "b"], None);
        assert_eq!(b["searchOptions"]["games"]["platform"]["mode"], "include");
        let b = body_for(0, &["a"], Some(&Token { token: "t".into(), hp_key: "k".into(), hp_val: "v".into() }));
        assert_eq!(b["k"], "v");
    }

    #[test]
    fn settings_are_kept_in_range() {
        let s = HltbSettings { enabled: true, retry_days: 0, timeout_s: 999 }.clamped();
        assert_eq!((s.retry_days, s.timeout_s), (1, 40));
    }
}
