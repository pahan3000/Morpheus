//! Working out what a shader pack, a folder or an archive holds and where each file belongs, the way
//! the ReShade Injector extension's `PackImporter` does, plus what Linux adds: Wine sees names without
//! case, so `Shaders/SweetFX` and `shaders/sweetfx` must end up as one folder.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Default)]
pub struct Plan {
    /// (file, "Shaders" or "Textures", path below it)
    pub files: Vec<(PathBuf, &'static str, PathBuf)>,
    pub presets: Vec<PathBuf>,
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Every file below `dir`, hidden ones and macOS leftovers skipped.
pub fn walk(dir: &Path) -> Vec<PathBuf> {
    fn go(d: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        for e in fs::read_dir(d).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "__MACOSX" {
                continue;
            }
            let p = e.path();
            if p.is_dir() {
                if depth < 12 {
                    go(&p, depth + 1, out);
                }
            } else {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    go(dir, 0, &mut out);
    out.sort();
    out
}

fn is_preset(p: &Path) -> bool {
    let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    !["reshade.ini", "reshadeapps.ini", "reshadegui.ini"].contains(&name.as_str())
        && fs::read(p).is_ok_and(|b| String::from_utf8_lossy(&b).lines().any(|l| l.trim_start_matches('\u{feff}').trim_start().starts_with("Techniques=")))
}

/// Sorts everything under `root`. Each pack in it is placed on its own: a `Shaders` / `Textures`
/// folder at any depth is used as it is, loose effects keep their layout below their topmost folder.
pub fn plan(root: &Path) -> Plan {
    let all = walk(root);
    let segs = |p: &Path| -> Vec<String> {
        let rel = p.strip_prefix(root).unwrap_or(p);
        rel.parent().into_iter().flat_map(|d| d.components()).map(|c| c.as_os_str().to_string_lossy().into_owned()).collect()
    };
    let at = |s: &[String], name: &str| s.iter().position(|x| x.eq_ignore_ascii_case(name));
    // Folders holding effects outside any `Shaders` folder.
    let loose: HashSet<Vec<String>> =
        all.iter().filter(|p| matches!(ext(p).as_str(), "fx" | "fxh")).map(|p| segs(p)).filter(|s| at(s, "shaders").is_none()).collect();
    let any_shader = all.iter().any(|p| ext(p) == "fx");
    let base = |s: &[String]| (0..=s.len()).find(|&n| loose.contains(&s[..n]));

    let mut out = Plan::default();
    for p in &all {
        let Some(name) = p.file_name() else { continue };
        let s = segs(p);
        let below = |from: usize| s[from..].iter().collect::<PathBuf>().join(name);
        match ext(p).as_str() {
            "fx" | "fxh" | "hlsl" | "hlsli" | "h" | "inc" => {
                if let Some(i) = at(&s, "shaders") {
                    out.files.push((p.clone(), "Shaders", below(i + 1)));
                } else if let Some(n) = base(&s) {
                    out.files.push((p.clone(), "Shaders", below(n)));
                } else if matches!(ext(p).as_str(), "fx" | "fxh") {
                    out.files.push((p.clone(), "Shaders", below(s.len().saturating_sub(1))));
                }
            }
            "png" | "jpg" | "jpeg" | "bmp" | "tga" | "dds" => {
                let named = s.iter().position(|x| {
                    let x = x.to_ascii_lowercase();
                    x.contains("texture") || x == "tex" || x == "luts" || x == "lut"
                });
                if let Some(i) = at(&s, "textures").or(named) {
                    out.files.push((p.clone(), "Textures", below(i + 1)));
                } else if at(&s, "shaders").is_some() || base(&s).is_some() || !any_shader {
                    out.files.push((p.clone(), "Textures", PathBuf::from(name)));
                }
                // anything else (screenshots next to a pack) is not a texture
            }
            "ini" if is_preset(p) => out.presets.push(p.clone()),
            _ => {}
        }
    }
    out
}

/// `base/rel`, reusing the spelling of whatever is already there under another case.
pub fn join_nocase(base: &Path, rel: &Path) -> PathBuf {
    let mut at = base.to_path_buf();
    for part in rel.components() {
        let want = part.as_os_str().to_string_lossy().to_lowercase();
        let found = fs::read_dir(&at).into_iter().flatten().flatten().find(|e| e.file_name().to_string_lossy().to_lowercase() == want);
        at = match found {
            Some(e) => e.path(),
            None => at.join(part.as_os_str()),
        };
    }
    at
}

/// The files named by `#include "..."` lines, commented-out ones aside.
fn includes(text: &str) -> Vec<String> {
    let mut block = false;
    let mut out = Vec::new();
    for line in text.lines() {
        let mut l = line.trim();
        if block {
            let Some(end) = l.find("*/") else { continue };
            l = l[end + 2..].trim();
            block = false;
        }
        if let Some(rest) = l.strip_prefix('#') {
            if let Some(q) = rest.trim_start().strip_prefix("include") {
                if let Some(name) = q.trim_start().strip_prefix('"').and_then(|q| q.split('"').next()) {
                    out.push(name.replace('\\', "/"));
                }
            }
        }
        if let Some(open) = l.find("/*") {
            block = !l[open..].contains("*/");
        }
    }
    out
}

/// Effects that can't compile because a file they include is nowhere in the shader tree:
/// (effect, missing include). An include is looked for beside the file and by its path's end.
pub fn missing_includes(shaders: &Path) -> Vec<(String, String)> {
    let all = walk(shaders);
    let known: Vec<String> = all.iter().filter_map(|p| p.strip_prefix(shaders).ok()).map(|p| format!("/{}", p.to_string_lossy().to_lowercase())).collect();
    let mut out = Vec::new();
    for fx in all.iter().filter(|p| ext(p) == "fx") {
        let mut queue = vec![fx.clone()];
        let mut seen = HashSet::new();
        while let Some(file) = queue.pop() {
            let Ok(bytes) = fs::read(&file) else { continue };
            for inc in includes(&String::from_utf8_lossy(&bytes)) {
                if !seen.insert(inc.to_lowercase()) {
                    continue;
                }
                let tail = format!("/{}", inc.trim_start_matches("./").rsplit("../").next().unwrap_or(&inc).to_lowercase());
                match known.iter().find(|k| k.ends_with(&tail)) {
                    Some(k) => queue.push(join_nocase(shaders, Path::new(&k[1..]))),
                    None => out.push((fx.file_name().unwrap_or_default().to_string_lossy().into_owned(), inc)),
                }
            }
        }
    }
    out
}

/// One line about the effects that are installed and those that can't work.
pub fn report(shaders: &Path) -> String {
    let effects = walk(shaders).iter().filter(|p| ext(p) == "fx").count();
    let missing = missing_includes(shaders);
    if missing.is_empty() {
        return format!("{effects} effects, all included files present");
    }
    let broken: HashSet<&str> = missing.iter().map(|(f, _)| f.as_str()).collect();
    let mut files: Vec<&str> = missing.iter().map(|(_, i)| i.as_str()).collect();
    files.sort_unstable();
    files.dedup();
    let more = if files.len() > 6 { ", …" } else { "" };
    files.truncate(6);
    format!("{effects} effects, {} can't compile. Missing: {}{more}", broken.len(), files.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(p: &Path, t: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, t).unwrap();
    }

    #[test]
    fn every_pack_in_an_archive_is_placed() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        put(&r.join("A/reshade-shaders/Shaders/a.fx"), "");
        put(&r.join("A/reshade-shaders/Textures/a.png"), "");
        put(&r.join("B/b.fx"), "");
        put(&r.join("B/lib/b.fxh"), "");
        put(&r.join("B/preview.png"), "");
        put(&r.join("c.FX"), "");
        put(&r.join("my.ini"), "Techniques=a@a.fx\n");
        put(&r.join("ReShade.ini"), "Techniques=\n");
        let p = plan(r);
        let mut got: Vec<String> = p.files.iter().map(|(_, k, rel)| format!("{k}/{}", rel.display())).collect();
        got.sort();
        // c.FX sits at the top, so the top is the loose base of B
        assert_eq!(got, ["Shaders/B/b.fx", "Shaders/B/lib/b.fxh", "Shaders/a.fx", "Shaders/c.FX", "Textures/a.png", "Textures/preview.png"]);
        assert_eq!(p.presets, [r.join("my.ini")]);
    }

    #[test]
    fn missing_includes_are_found_and_case_does_not_matter() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        put(&r.join("Sub/ReShade.fxh"), "");
        put(&r.join("ok.fx"), "#include \"reshade.fxh\"\n/*\n#include \"old.fxh\"\n*/\n");
        put(&r.join("bad.fx"), "  # include \"Gone.fxh\"\n");
        assert_eq!(missing_includes(r), [("bad.fx".to_string(), "Gone.fxh".to_string())]);
        assert_eq!(join_nocase(r, Path::new("sub/new.fx")), r.join("Sub/new.fx"));
    }
}
