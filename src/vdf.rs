//! Minimal parser for Valve's text KeyValues format
//! (`appmanifest_*.acf`, `libraryfolders.vdf`).

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Map(Vec<(String, Value)>),
}

impl Value {
    /// Case-insensitive lookup of the first matching key in a map.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Map(m) => m.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v),
            Value::Str(_) => None,
        }
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Value::Str(s) => Some(s.as_str()),
            Value::Map(_) => None,
        }
    }

    pub fn entries(&self) -> &[(String, Value)] {
        match self {
            Value::Map(m) => m,
            Value::Str(_) => &[],
        }
    }
}

#[derive(Debug, PartialEq)]
enum Tok {
    Str(String),
    Open,
    Close,
}

fn tokenize(text: &str) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    let mut it = text.chars().peekable();
    while let Some(&c) = it.peek() {
        match c {
            c if c.is_whitespace() || c == '\u{feff}' => {
                it.next();
            }
            '/' => {
                let mut ahead = it.clone();
                ahead.next();
                if ahead.peek() == Some(&'/') {
                    while let Some(&n) = it.peek() {
                        if n == '\n' {
                            break;
                        }
                        it.next();
                    }
                } else {
                    out.push(Tok::Str(read_bare(&mut it)));
                }
            }
            '{' => {
                it.next();
                out.push(Tok::Open);
            }
            '}' => {
                it.next();
                out.push(Tok::Close);
            }
            '"' => {
                it.next();
                let mut s = String::new();
                loop {
                    match it.next() {
                        None => return Err("unterminated string".into()),
                        Some('"') => break,
                        Some('\\') => match it.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some('\\') => s.push('\\'),
                            Some('"') => s.push('"'),
                            Some(o) => {
                                s.push('\\');
                                s.push(o);
                            }
                            None => return Err("unterminated string".into()),
                        },
                        Some(o) => s.push(o),
                    }
                }
                out.push(Tok::Str(s));
            }
            _ => out.push(Tok::Str(read_bare(&mut it))),
        }
    }
    Ok(out)
}

fn read_bare(it: &mut std::iter::Peekable<std::str::Chars>) -> String {
    let mut s = String::new();
    while let Some(&n) = it.peek() {
        if n.is_whitespace() || n == '{' || n == '}' || n == '"' {
            break;
        }
        s.push(n);
        it.next();
    }
    s
}

fn parse_map(toks: &[Tok], pos: &mut usize, top: bool) -> Result<Vec<(String, Value)>, String> {
    let mut out = Vec::new();
    loop {
        match toks.get(*pos) {
            None => {
                return if top { Ok(out) } else { Err("missing '}'".into()) };
            }
            Some(Tok::Close) => {
                if top {
                    return Err("unexpected '}'".into());
                }
                *pos += 1;
                return Ok(out);
            }
            Some(Tok::Open) => return Err("unexpected '{'".into()),
            Some(Tok::Str(k)) => {
                let key = k.clone();
                *pos += 1;
                match toks.get(*pos) {
                    Some(Tok::Open) => {
                        *pos += 1;
                        let m = parse_map(toks, pos, false)?;
                        out.push((key, Value::Map(m)));
                    }
                    Some(Tok::Str(v)) => {
                        out.push((key, Value::Str(v.clone())));
                        *pos += 1;
                    }
                    _ => return Err(format!("missing value for '{key}'")),
                }
            }
        }
    }
}

/// Parses a document into a map of its top-level pairs.
pub fn parse(text: &str) -> Result<Value, String> {
    let toks = tokenize(text)?;
    let mut pos = 0;
    Ok(Value::Map(parse_map(&toks, &mut pos, true)?))
}

/// Parses Valve's *binary* KeyValues (`UserGameStats_*.bin`, `UserGameStatsSchema_*.bin` in Steam's
/// `appcache/stats`). Numbers become decimal strings, so the result reads like the text format.
pub fn parse_binary(data: &[u8]) -> Option<Value> {
    fn cstr(d: &[u8], pos: &mut usize) -> Option<String> {
        let rest = d.get(*pos..)?;
        let n = rest.iter().position(|&b| b == 0)?;
        let s = String::from_utf8_lossy(&rest[..n]).into_owned();
        *pos += n + 1;
        Some(s)
    }
    fn take<const N: usize>(d: &[u8], pos: &mut usize) -> Option<[u8; N]> {
        let a: [u8; N] = d.get(*pos..*pos + N)?.try_into().ok()?;
        *pos += N;
        Some(a)
    }
    fn map(d: &[u8], pos: &mut usize, depth: u32) -> Option<Vec<(String, Value)>> {
        if depth > 32 {
            return None;
        }
        let mut out = Vec::new();
        loop {
            let Some(&t) = d.get(*pos) else { return Some(out) }; // a truncated file keeps what was read
            *pos += 1;
            if t == 8 || t == 11 {
                return Some(out);
            }
            let key = cstr(d, pos)?;
            let v = match t {
                0 => Value::Map(map(d, pos, depth + 1)?),
                1 => Value::Str(cstr(d, pos)?),
                2 => Value::Str(i32::from_le_bytes(take(d, pos)?).to_string()),
                3 => Value::Str(f32::from_le_bytes(take(d, pos)?).to_string()),
                4 | 6 => Value::Str(u32::from_le_bytes(take(d, pos)?).to_string()),
                5 => {
                    let mut units = Vec::new();
                    loop {
                        let u = u16::from_le_bytes(take(d, pos)?);
                        if u == 0 {
                            break;
                        }
                        units.push(u);
                    }
                    Value::Str(String::from_utf16_lossy(&units))
                }
                7 => Value::Str(u64::from_le_bytes(take(d, pos)?).to_string()),
                10 => Value::Str(i64::from_le_bytes(take(d, pos)?).to_string()),
                _ => return None,
            };
            out.push((key, v));
        }
    }
    let mut pos = 0;
    let top = map(data, &mut pos, 0)?;
    (!top.is_empty()).then_some(Value::Map(top))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_maps_and_strings() {
        let v = parse("\"A\"\n{\n\t\"x\"\t\t\"1\"\n\t\"B\" { \"y\" \"two words\" }\n}\n").unwrap();
        let a = v.get("a").unwrap(); // case-insensitive
        assert_eq!(a.str("x"), Some("1"));
        assert_eq!(a.get("B").unwrap().str("y"), Some("two words"));
    }

    #[test]
    fn handles_escapes_comments_and_braces_in_strings() {
        let v = parse("// header\n\"k\" \"a\\\\b \\\"q\\\" {not a brace}\" // trailing\n\"n\" \"1\"").unwrap();
        assert_eq!(v.str("k"), Some("a\\b \"q\" {not a brace}"));
        assert_eq!(v.str("n"), Some("1"));
    }

    #[test]
    fn accepts_bare_tokens_and_bom() {
        let v = parse("\u{feff}key value\nother /path/x").unwrap();
        assert_eq!(v.str("key"), Some("value"));
        assert_eq!(v.str("other"), Some("/path/x"));
    }

    #[test]
    fn reports_errors() {
        assert!(parse("\"a\" {").is_err());
        assert!(parse("\"a\" \"b").is_err());
        assert!(parse("}").is_err());
        assert!(parse("\"lonely\"").is_err());
    }

    #[test]
    fn entries_of_a_string_is_empty() {
        assert!(Value::Str("x".into()).entries().is_empty());
    }

    #[test]
    fn binary_keyvalues() {
        let mut b = Vec::new();
        b.extend([0u8]); b.extend(b"cache\0");
        b.extend([2u8]); b.extend(b"crc\0"); b.extend(7i32.to_le_bytes());
        b.extend([0u8]); b.extend(b"1\0");
        b.extend([2u8]); b.extend(b"data\0"); b.extend(5i32.to_le_bytes());
        b.extend([0u8]); b.extend(b"AchievementTimes\0");
        b.extend([2u8]); b.extend(b"0\0"); b.extend(1_700_000_000i32.to_le_bytes());
        b.extend([8u8, 8, 8]);
        b.extend([1u8]); b.extend(b"name\0"); b.extend(b"hi\0");
        b.extend([8u8]);
        let v = parse_binary(&b).unwrap();
        assert_eq!(v.get("cache").unwrap().str("crc"), Some("7"));
        let t = v.get("cache").unwrap().get("1").unwrap();
        assert_eq!(t.str("data"), Some("5"));
        assert_eq!(t.get("AchievementTimes").unwrap().str("0"), Some("1700000000"));
        assert!(parse_binary(b"").is_none());
        assert!(parse_binary(&[9, b'x', 0]).is_none());
    }
}
