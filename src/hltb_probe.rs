//! Small text helpers for hltb.rs. Std only, so they are easy to test on their own.
//!
//! HowLongToBeat answers a path it no longer knows with its normal web page (HTTP 200), not with
//! an error, so "200 but not JSON" really means "wrong path, or blocked". These helpers say which
//! of the two it looks like and read the current path out of the site's own scripts.

/// What a non-JSON answer is, in a few words: the page title, or the start of the text.
pub fn hint(body: &str) -> String {
    let t = body.trim();
    if t.is_empty() {
        return "empty answer".into();
    }
    let kind = if looks_blocked(t) { "block / bot-check page" } else { "web page" };
    if let Some(title) = title_of(t) {
        return format!("{kind} \"{}\"", short(&title, 60));
    }
    if looks_blocked(t) {
        return kind.into();
    }
    let flat = strip_tags(t);
    if t.starts_with('{') || t.starts_with('[') {
        return format!("unexpected JSON: {}", short(&flat, 60));
    }
    format!("text: {}", short(&flat, 60))
}

/// True for the usual bot-check / "access denied" pages.
pub fn looks_blocked(body: &str) -> bool {
    let low: String = body.chars().take(50_000).collect::<String>().to_ascii_lowercase();
    [
        "just a moment",
        "attention required",
        "cf-chl",
        "captcha",
        "access denied",
        "enable javascript and cookies",
        "checking your browser",
        "ddos-guard",
        "ddos protection",
    ]
    .iter()
    .any(|m| low.contains(m))
}

fn title_of(html: &str) -> Option<String> {
    let low = html.to_ascii_lowercase(); // same byte offsets as `html`
    let a = low.find("<title")?;
    let a = a + low[a..].find('>')? + 1;
    let b = a + low[a..].find("</title")?;
    let t = html[a..b].split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() { None } else { Some(t) }
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn short(s: &str, n: usize) -> String {
    let mut out: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        out.push('…');
    }
    out
}

/// The .js files a page loads, as site paths ("/_next/static/chunks/x.js"), the ones most likely
/// to hold the search code first (the shared app chunk, then page / layout chunks; the framework
/// and polyfill bundles last because they are big and never hold it).
pub fn script_paths(html: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for attr in ["src=\"", "href=\"", "src='", "href='"] {
        let quote = if attr.ends_with('"') { '"' } else { '\'' };
        let mut rest = html;
        while let Some(i) = rest.find(attr) {
            rest = &rest[i + attr.len()..];
            let Some(j) = rest.find(quote) else { break };
            let value = &rest[..j];
            rest = &rest[j..];
            if let Some(p) = as_site_path(value) {
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    }
    out.sort_by_key(|p| rank(p)); // stable: keeps page order inside a rank
    out
}

fn as_site_path(v: &str) -> Option<String> {
    let v = v.split(['?', '#']).next()?;
    if !v.ends_with(".js") {
        return None;
    }
    if let Some(r) = v.strip_prefix("https://").or_else(|| v.strip_prefix("http://")) {
        let (host, path) = r.split_once('/')?;
        return host.ends_with("howlongtobeat.com").then(|| format!("/{path}"));
    }
    if v.starts_with("//") {
        return None;
    }
    v.starts_with('/').then(|| v.to_string())
}

fn rank(p: &str) -> u8 {
    if p.contains("framework") || p.contains("polyfill") || p.contains("webpack") || p.contains("main-") {
        3
    } else if p.contains("_app") {
        0
    } else if p.contains("/app/") || p.contains("layout") || p.contains("page-") {
        1
    } else {
        2
    }
}

/// Finds the search route in a script: the page asks `<route>/init?t=...` for its token before
/// every search, so `"/api/search/site/init?t="` gives "/api/search/site".
pub fn init_route(js: &str) -> Option<String> {
    let mut rest = js;
    while let Some(i) = rest.find("/api/") {
        let tail = &rest[i..];
        let end = tail.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-'))).unwrap_or(tail.len());
        if let Some(route) = tail[..end].strip_suffix("/init") {
            if route.len() > "/api/".len() {
                return Some(route.to_string());
            }
        }
        rest = &tail["/api/".len()..];
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hint_names_the_page() {
        assert_eq!(hint("<!DOCTYPE html><html><head><TITLE>\n HowLongToBeat -  Game times </title></head>"), "web page \"HowLongToBeat - Game times\"");
        assert_eq!(hint("<title>Just a moment...</title>"), "block / bot-check page \"Just a moment...\"");
        assert_eq!(hint("<html><body>Access denied</body></html>"), "block / bot-check page");
        assert_eq!(hint("   "), "empty answer");
        assert_eq!(hint("{\"error\":\"nope\"}"), "unexpected JSON: {\"error\":\"nope\"}");
        assert!(hint("plain words").starts_with("text: plain"));
    }

    #[test]
    fn hint_is_short_and_char_safe() {
        let long = format!("<title>{}</title>", "ж".repeat(200));
        let h = hint(&long);
        assert!(h.chars().count() < 100 && h.contains('…'), "{h}");
    }

    #[test]
    fn scripts_are_found_and_ordered() {
        let html = r#"<head><link rel="preload" href="/_next/static/css/a.css" as="style"/>
            <script src="/_next/static/chunks/webpack-1.js" defer></script>
            <script src="/_next/static/chunks/framework-2.js" defer></script>
            <script src="/_next/static/chunks/pages/_app-3.js?v=1" defer></script>
            <script src="https://howlongtobeat.com/_next/static/chunks/app/page-4.js"></script>
            <script src="https://cdn.evil.example/x.js"></script>
            <script src="//other.example/y.js"></script>
            <script src='/_next/static/chunks/zzz-5.js'></script>
            <script>inline()</script>"#;
        assert_eq!(
            script_paths(html),
            vec![
                "/_next/static/chunks/pages/_app-3.js",
                "/_next/static/chunks/app/page-4.js",
                "/_next/static/chunks/zzz-5.js",
                "/_next/static/chunks/webpack-1.js",
                "/_next/static/chunks/framework-2.js",
            ]
        );
    }

    #[test]
    fn init_route_is_read_from_minified_code() {
        let js = r#"a.b=async()=>{let e=await fetch("/api/search/site/init?t=".concat(Date.now()));return e.json()}"#;
        assert_eq!(init_route(js).as_deref(), Some("/api/search/site"));
        let js = r#"fetch("/api/locate/abc123/init?t="+Date.now())"#;
        assert_eq!(init_route(js).as_deref(), Some("/api/locate/abc123"));
    }

    #[test]
    fn init_route_skips_other_api_paths() {
        assert_eq!(init_route(r#"fetch("/api/user/login"); x("/api/init")"#), None);
        // the first /api/ is something else, the second one is the search
        assert_eq!(init_route(r#"a("/api/error/log");b("/api/find/init?t=1")"#).as_deref(), Some("/api/find"));
        assert_eq!(init_route(""), None);
    }
}
