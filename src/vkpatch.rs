//! Shaders for the vkBasalt *overlay* fork.
//!
//! The ReShade shader packs Morpheus merges (`~/.local/share/morpheus/reshade/merged/Shaders`) are written
//! for Windows ReShade. The compiler inside vkBasalt-overlay is stricter, so a copy is made with a few
//! small changes (this is a port of the `fix-includes.py` script, same rules, same output):
//!
//! * `#include "\\MartysMods\\mmx_global.fxh"` → forward slashes, no leading `./` or `/`
//! * every `#pragma` except `#pragma once` is commented out (vkBasalt turns "unknown pragma ignored"
//!   into a hard failure)
//! * three compatibility patches for things the embedded compiler can't do (each only applied if its
//!   exact text is found): `float3x2` (CShade cColor.fxh), `#define CSHADE_*` redefinitions, and the
//!   array-of-struct blur helper (CShade cBlur.fxh)
//!
//! The originals are only read, never modified. The copy lives in `<library>/vkbasalt-overlay/Shaders`
//! (plus a `Textures` link) and is rebuilt only when the merged folder changes.
//!
//! The overlay finds include files through its own `shader_manager.conf` (not through the per-game
//! config), so [`ensure_registered`] adds that folder there, without touching what is already in the file.

use regex::Regex;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Bump when the rules below change, so existing copies are rebuilt.
pub const PATCH_VERSION: u32 = 2;

// ---------------------------------------------------------------- line rules

fn inc_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r#"^(\s*#\s*include\s*)([<"])([^">]+)([">])(.*)$"#).unwrap())
}

fn pragma_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^(\s*)#\s*pragma\s+(.*)$").unwrap())
}

/// `once` followed by something that isn't part of a word (or by nothing).
fn is_pragma_once(rest: &str) -> bool {
    match rest.strip_prefix("once") {
        Some(tail) => !tail.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_'),
        None => false,
    }
}

/// One line without its line ending. `Some(new)` when the line has to change.
pub fn fix_line(line: &str) -> Option<String> {
    if let Some(m) = pragma_re().captures(line) {
        let rest = m.get(2).unwrap().as_str();
        if is_pragma_once(rest) {
            return None;
        }
        return Some(format!("{}// #pragma {}", &m[1], rest));
    }
    let m = inc_re().captures(line)?;
    let path = &m[3];
    let mut new = path.replace('\\', "/");
    loop {
        if let Some(r) = new.strip_prefix("./") {
            new = r.to_string();
        } else if let Some(r) = new.strip_prefix('/') {
            new = r.to_string();
        } else {
            break;
        }
    }
    if new == path {
        return None;
    }
    Some(format!("{}{}{}{}{}", &m[1], &m[2], new, &m[4], &m[5]))
}

// ---------------------------------------------------------------- compat patches

fn oklab_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?s)static const float3x2 CColor_RGBfromOKLAB_M1 = float3x2\s*\((.*?)\);").unwrap())
}

fn float2_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"float2\(([^)]*)\)").unwrap())
}

/// `float3x2` isn't supported: use a `float3x3` with a zero third column.
fn patch_oklab(text: &str) -> (String, usize) {
    const USE: &str = "mul(CColor_RGBfromOKLAB_M1, OKLab.yz)";
    let Some(m) = oklab_re().captures(text) else { return (text.to_string(), 0) };
    if !text.contains(USE) {
        return (text.to_string(), 0);
    }
    let rows: Vec<&str> = float2_re().captures_iter(m.get(1).unwrap().as_str()).map(|c| c.get(1).unwrap().as_str()).collect();
    if rows.len() != 3 {
        return (text.to_string(), 0);
    }
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let sep = format!(",{nl}");
    let body = rows.iter().map(|r| format!("        float3({}, 0.0)", r.trim())).collect::<Vec<_>>().join(&sep);
    let new = format!("static const float3x3 CColor_RGBfromOKLAB_M1 = float3x3{nl}    ({nl}{body}{nl}    );");
    let out = text.replace(m.get(0).unwrap().as_str(), &new);
    let out = out.replace(USE, "mul(CColor_RGBfromOKLAB_M1, float3(OKLab.yz, 0.0))");
    (out, 1)
}

fn cshade_def_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?m)^([ \t]*)#[ \t]*define[ \t]+(CSHADE_\w+)\b").unwrap())
}

/// Redefining a macro is an error here: `#undef` it first.
fn patch_cshade_redefine(text: &str) -> (String, usize) {
    let re = cshade_def_re();
    let n = re.find_iter(text).count();
    if n == 0 {
        return (text.to_string(), 0);
    }
    let out = re.replace_all(text, |c: &regex::Captures| format!("{}#undef {}\n{}", &c[1], &c[2], &c[0]));
    (out.into_owned(), n)
}

fn karis_sig_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?s)float4 CBlur_GetKarisAverage\(CBlur_KarisSample Group\[4\]\)\s*\{.*?\n    \}").unwrap())
}

fn karis_arr_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"[ \t]*CBlur_KarisSample (\w+)\[4\]\s*=\s*\{\s*(\w+),\s*(\w+),\s*(\w+),\s*(\w+)\s*\};[ \t]*\r?\n").unwrap()
    })
}

/// Arrays of structs can't be indexed by this compiler: pass four plain arguments instead.
fn patch_karis(text: &str) -> (String, usize) {
    let Some(sig) = karis_sig_re().find(text) else { return (text.to_string(), 0) };
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let new_fn = [
        "float4 CBlur_GetKarisAverage(CBlur_KarisSample S0, CBlur_KarisSample S1, CBlur_KarisSample S2, CBlur_KarisSample S3)",
        "    {",
        "        float4 OutputColor = S0.Color + S1.Color + S2.Color + S3.Color;",
        "        float WeightSum = S0.Weight + S1.Weight + S2.Weight + S3.Weight;",
        "        OutputColor.rgb /= WeightSum;",
        "        return OutputColor;",
        "    }",
    ]
    .join(nl);
    let mut out = text.replace(sig.as_str(), &new_fn);
    // The groups are collected from the text as it was, then removed everywhere they occur.
    let found: Vec<(String, String, [String; 4])> = karis_arr_re()
        .captures_iter(&out)
        .map(|c| (c[0].to_string(), c[1].to_string(), [c[2].to_string(), c[3].to_string(), c[4].to_string(), c[5].to_string()]))
        .collect();
    let mut groups: Vec<(String, [String; 4])> = Vec::new();
    for (whole, name, args) in found {
        out = out.replace(&whole, "");
        match groups.iter_mut().find(|(n, _)| *n == name) {
            Some(g) => g.1 = args,
            None => groups.push((name, args)),
        }
    }
    for (g, a) in groups {
        out = out.replace(&format!("CBlur_GetKarisAverage({g})"), &format!("CBlur_GetKarisAverage({})", a.join(", ")));
    }
    (out, 1)
}

fn med3_dup_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?m)^[ \t]*float[ \t]+CMath_Med3_FLT1[ \t]*\([^)]*\)[ \t]*\r?\n[ \t]*\{[^{}]*\}[ \t]*\r?\n(?:[ \t]*\r?\n)?").unwrap()
    })
}

/// CShade's cMath.fxh (some versions) writes `float CMath_Med3_FLT1(...)` by hand right after
/// `CMATH_MAX_MIN_MED(float, 1)` has already generated it: "redefinition of 'CMath_Med3_FLT1'" in every CShade
/// effect, with ReShade's compiler and this one. The hand-written copy goes; the generated one stays.
/// Applied only when the macro call is there, so an unrelated file is never touched.
pub fn patch_med3_dup(text: &str) -> (String, usize) {
    if !text.contains("CMATH_MAX_MIN_MED(float, 1)") {
        return (text.to_string(), 0);
    }
    let re = med3_dup_re();
    let n = re.find_iter(text).count();
    if n == 0 {
        return (text.to_string(), 0);
    }
    (re.replace_all(text, "").into_owned(), n)
}

const COMPAT: [(&str, fn(&str) -> (String, usize)); 4] = [
    ("float3x2 -> float3x3", patch_oklab),
    ("CSHADE_* #undef", patch_cshade_redefine),
    ("Karis struct array", patch_karis),
    ("CMath_Med3_FLT1 duplicate", patch_med3_dup),
];

/// The patched text of one shader file, and how many spots changed.
pub fn patch_text(text: &str) -> (String, usize, Vec<(&'static str, usize)>) {
    let mut out = String::with_capacity(text.len() + 64);
    let mut n = 0usize;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let eol = &line[body.len()..];
        match fix_line(body) {
            Some(new) => {
                out.push_str(&new);
                n += 1;
            }
            None => out.push_str(body),
        }
        out.push_str(eol);
    }
    let mut compat = Vec::new();
    for (label, f) in COMPAT {
        let (t, k) = f(&out);
        if k > 0 {
            out = t;
            n += k;
            compat.push((label, k));
        }
    }
    (out, n, compat)
}

/// Bytes in, bytes out. Valid UTF-8 is handled as text; anything else byte-for-byte as Latin-1, which
/// round-trips exactly (the rules only touch ASCII).
fn patch_bytes(data: &[u8]) -> (Vec<u8>, usize, Vec<(&'static str, usize)>) {
    match std::str::from_utf8(data) {
        Ok(s) => {
            let (t, n, c) = patch_text(s);
            (t.into_bytes(), n, c)
        }
        Err(_) => {
            let s: String = data.iter().map(|&b| b as char).collect();
            let (t, n, c) = patch_text(&s);
            (t.chars().map(|ch| ch as u32 as u8).collect(), n, c)
        }
    }
}

// ---------------------------------------------------------------- copying a whole tree

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Stats {
    pub files: usize,
    pub changed_files: usize,
    pub changed_spots: usize,
    pub compat: Vec<(String, usize)>,
}

fn walk(src: &Path, dst: &Path, depth: u32, st: &mut Stats) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    let rd = match fs::read_dir(src) {
        Ok(r) => r,
        Err(_) => return Ok(()), // unreadable folder: skipped, like the script does
    };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(meta) = fs::metadata(&p) else { continue }; // follows links; a broken link is skipped
        let target = dst.join(e.file_name());
        if meta.is_dir() {
            if depth < 40 {
                walk(&p, &target, depth + 1, st)?;
            }
        } else if meta.is_file() {
            st.files += 1;
            let lower = e.file_name().to_string_lossy().to_ascii_lowercase();
            if lower.ends_with(".fx") || lower.ends_with(".fxh") {
                let Ok(data) = fs::read(&p) else { continue };
                let (out, n, compat) = patch_bytes(&data);
                fs::write(&target, out).map_err(|e| format!("{}: {e}", target.display()))?;
                if n > 0 {
                    st.changed_files += 1;
                    st.changed_spots += n;
                    for (label, k) in compat {
                        match st.compat.iter_mut().find(|(l, _)| l == label) {
                            Some(x) => x.1 += k,
                            None => st.compat.push((label.to_string(), k)),
                        }
                    }
                }
            } else {
                let _ = fs::copy(&p, &target);
            }
        }
    }
    Ok(())
}

/// Copies `src` to `dst` (which is replaced) with the rules above.
pub fn patch_tree(src: &Path, dst: &Path) -> Result<Stats, String> {
    if !src.is_dir() {
        return Err(format!("source folder not found: {}", src.display()));
    }
    if dst.exists() {
        fs::remove_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    }
    let mut st = Stats::default();
    walk(src, dst, 0, &mut st)?;
    Ok(st)
}

// ---------------------------------------------------------------- the managed copy

/// Where the copy lives: `<library>/vkbasalt-overlay` holding `Shaders` and `Textures`.
pub fn tree_root(lib_root: &Path) -> PathBuf {
    lib_root.join("vkbasalt-overlay")
}

/// A fingerprint of the merged shaders (names, sizes, times), so the copy is rebuilt only when needed.
fn fingerprint(src: &Path) -> String {
    fn collect(dir: &Path, rel: &str, depth: u32, out: &mut Vec<String>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let Ok(meta) = fs::metadata(e.path()) else { continue };
            let name = format!("{rel}/{}", e.file_name().to_string_lossy());
            if meta.is_dir() {
                if depth < 40 {
                    collect(&e.path(), &name, depth + 1, out);
                }
            } else {
                let secs = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
                out.push(format!("{name}:{}:{secs}", meta.len()));
            }
        }
    }
    let mut v = Vec::new();
    collect(src, "", 0, &mut v);
    v.sort();
    // FNV-1a, enough to notice a change.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in format!("v{PATCH_VERSION}").bytes().chain(v.join("\n").bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{PATCH_VERSION}-{}-{h:016x}", v.len())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tree {
    pub root: PathBuf,
    pub shaders: PathBuf,
    pub textures: PathBuf,
    /// The copy was (re)built just now.
    pub rebuilt: bool,
}

/// Makes sure the patched copy of `<lib_root>/merged` is there and current.
pub fn ensure_tree(lib_root: &Path) -> Result<Tree, String> {
    let merged = lib_root.join("merged");
    let src = merged.join("Shaders");
    if !src.is_dir() {
        return Err("no ReShade shaders downloaded yet (Settings → ReShade)".into());
    }
    let root = tree_root(lib_root);
    let shaders = root.join("Shaders");
    let textures = root.join("Textures");
    let stamp_file = root.join(".stamp");
    let stamp = fingerprint(&src);
    fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;

    let mut rebuilt = false;
    if shaders.is_dir() && fs::read_to_string(&stamp_file).ok().as_deref() == Some(stamp.as_str()) {
        // up to date
    } else {
        let fresh = root.join("Shaders.new");
        patch_tree(&src, &fresh)?;
        let _ = fs::remove_dir_all(&shaders);
        fs::rename(&fresh, &shaders).map_err(|e| format!("{}: {e}", shaders.display()))?;
        fs::write(&stamp_file, &stamp).map_err(|e| e.to_string())?;
        rebuilt = true;
    }

    // Textures: a link to the merged ones (an empty folder when there are none).
    let real = merged.join("Textures");
    let is_link = fs::symlink_metadata(&textures).map(|m| m.file_type().is_symlink()).unwrap_or(false);
    if real.is_dir() {
        let ok = is_link && fs::read_link(&textures).ok().as_deref() == Some(real.as_path());
        if !ok {
            if is_link || textures.is_file() {
                let _ = fs::remove_file(&textures);
            } else if textures.is_dir() {
                let _ = fs::remove_dir_all(&textures);
            }
            std::os::unix::fs::symlink(&real, &textures).map_err(|e| format!("{}: {e}", textures.display()))?;
        }
    } else if !textures.exists() {
        fs::create_dir_all(&textures).map_err(|e| format!("{}: {e}", textures.display()))?;
    }
    Ok(Tree { root, shaders, textures, rebuilt })
}

// ---------------------------------------------------------------- shader_manager.conf

/// The overlay's own config folder (`$XDG_CONFIG_HOME/vkBasalt-overlay` or `~/.config/vkBasalt-overlay`).
pub fn overlay_dir() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(x) => PathBuf::from(x).join("vkBasalt-overlay"),
        None => dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".config/vkBasalt-overlay"),
    }
}

/// Folders named `Shaders` / `Textures` (any case) under `dir`, the way the overlay's scan finds them:
/// every level, links to folders count, links are not walked into.
fn scan_named(dir: &Path, shaders: &mut Vec<String>, textures: &mut Vec<String>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if !fs::metadata(&p).map(|m| m.is_dir()).unwrap_or(false) {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        if name == "shaders" {
            shaders.push(p.to_string_lossy().into_owned());
        } else if name == "textures" {
            textures.push(p.to_string_lossy().into_owned());
        }
        let is_link = fs::symlink_metadata(&p).map(|m| m.file_type().is_symlink()).unwrap_or(false);
        if !is_link {
            scan_named(&p, shaders, textures);
        }
    }
}

fn has_line(text: &str, key: &str, value: &str) -> bool {
    text.lines().any(|l| {
        let l = l.trim();
        !l.starts_with('#') && l.split_once('=').is_some_and(|(k, v)| k.trim() == key && v.trim() == value)
    })
}

/// Adds Morpheus's shader folder to the overlay's `shader_manager.conf`. Lines already there stay as
/// they are; a copy of the original is saved once as `shader_manager.conf.morpheus-backup`.
/// Returns true when the file was changed.
pub fn ensure_registered(overlay_dir: &Path, tree: &Path) -> Result<bool, String> {
    let conf = overlay_dir.join("shader_manager.conf");
    let existing = fs::read_to_string(&conf).unwrap_or_default();
    let mut shader_paths = Vec::new();
    let mut texture_paths = Vec::new();
    scan_named(tree, &mut shader_paths, &mut texture_paths);
    let root = tree.to_string_lossy().into_owned();

    let mut add = String::new();
    if !has_line(&existing, "parentDir", &root) {
        add.push_str(&format!("parentDir = {root}\n"));
    }
    for p in &shader_paths {
        if !has_line(&existing, "shaderPath", p) {
            add.push_str(&format!("shaderPath = {p}\n"));
        }
    }
    for p in &texture_paths {
        if !has_line(&existing, "texturePath", p) {
            add.push_str(&format!("texturePath = {p}\n"));
        }
    }
    if add.is_empty() {
        return Ok(false);
    }
    fs::create_dir_all(overlay_dir).map_err(|e| format!("{}: {e}", overlay_dir.display()))?;
    let backup = overlay_dir.join("shader_manager.conf.morpheus-backup");
    if conf.is_file() && !backup.exists() {
        let _ = fs::copy(&conf, &backup);
    }
    let mut text = existing;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str("\n# Added by Morpheus (its patched ReShade shaders)\n");
    text.push_str(&add);
    let tmp = conf.with_extension("conf.tmp");
    fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    fs::rename(&tmp, &conf).map_err(|e| format!("{}: {e}", conf.display()))?;
    Ok(true)
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn includes_lose_backslashes_and_leading_dots() {
        assert_eq!(fix_line(r#"#include "\MartysMods\mmx_global.fxh""#).as_deref(), Some(r#"#include "MartysMods/mmx_global.fxh""#));
        // same as the script: every backslash becomes a slash, only leading ones are dropped
        assert_eq!(fix_line(r#"#include "\\MartysMods\\mmx_global.fxh""#).as_deref(), Some(r#"#include "MartysMods//mmx_global.fxh""#));
        assert_eq!(fix_line(r#"  #  include "./Sub/a.fxh" // x"#).as_deref(), Some(r#"  #  include "Sub/a.fxh" // x"#));
        assert_eq!(fix_line(r#"#include </abs/b.fxh>"#).as_deref(), Some("#include <abs/b.fxh>"));
        assert_eq!(fix_line(r#"#include "ReShade.fxh""#), None);
        assert_eq!(fix_line("float x;"), None);
    }

    #[test]
    fn pragmas_are_commented_out_except_once() {
        assert_eq!(fix_line("#pragma once"), None);
        assert_eq!(fix_line("#pragma  once"), None);
        assert_eq!(fix_line("#pragma onceler").as_deref(), Some("// #pragma onceler"));
        assert_eq!(fix_line("    #pragma warning(disable : 3571)").as_deref(), Some("    // #pragma warning(disable : 3571)"));
        assert_eq!(fix_line("#pragma").as_deref(), None);
    }

    #[test]
    fn line_endings_are_kept() {
        let (out, n, _) = patch_text("#include \"\\a\\b.fxh\"\r\nfloat x;\r\n#pragma foo\nlast");
        assert_eq!(out, "#include \"a/b.fxh\"\r\nfloat x;\r\n// #pragma foo\nlast");
        assert_eq!(n, 2);
    }

    #[test]
    fn oklab_matrix_becomes_square() {
        let src = "static const float3x2 CColor_RGBfromOKLAB_M1 = float3x2\n(\n  float2(1.0, 2.0),\n  float2(3.0, 4.0),\n  float2(5.0, 6.0)\n);\nfloat3 f(float3 OKLab) { return mul(CColor_RGBfromOKLAB_M1, OKLab.yz); }\n";
        let (out, k) = patch_oklab(src);
        assert_eq!(k, 1);
        assert!(out.contains("float3x3 CColor_RGBfromOKLAB_M1 = float3x3\n    (\n        float3(1.0, 2.0, 0.0),\n        float3(3.0, 4.0, 0.0),\n        float3(5.0, 6.0, 0.0)\n    );"));
        assert!(out.contains("mul(CColor_RGBfromOKLAB_M1, float3(OKLab.yz, 0.0))"));
        // not applied when the text isn't there
        assert_eq!(patch_oklab("float x;").1, 0);
    }

    #[test]
    fn med3_duplicate_is_removed() {
        let src = "    CMATH_MAX_MIN_MED(float, 1)\r\n\r\n    float CMath_Med3_FLT1(float x, float y, float z)\r\n    {\r\n        return max(min(x, y), min(max(x, y), z));\r\n    }\r\n\r\n    float4 CMath_Med9_FLT4(\r\n";
        let (out, k) = patch_med3_dup(src);
        assert_eq!(k, 1);
        assert_eq!(out, "    CMATH_MAX_MIN_MED(float, 1)\r\n\r\n    float4 CMath_Med9_FLT4(\r\n");
        assert_eq!(patch_med3_dup("float CMath_Med3_FLT1(float x)\n{\n return x;\n}\n").1, 0); // no macro call: untouched
    }

    #[test]
    fn cshade_defines_get_an_undef() {
        let (out, k) = patch_cshade_redefine("a\n  #define CSHADE_FOO 1\n#define CSHADE_BAR\nb\n#define OTHER 2\n");
        assert_eq!(k, 2);
        assert_eq!(out, "a\n  #undef CSHADE_FOO\n  #define CSHADE_FOO 1\n#undef CSHADE_BAR\n#define CSHADE_BAR\nb\n#define OTHER 2\n");
    }

    #[test]
    fn karis_helper_takes_four_arguments() {
        let src = "float4 CBlur_GetKarisAverage(CBlur_KarisSample Group[4])\n    {\n        float4 c = Group[0].Color;\n        return c;\n    }\n\nvoid g()\n{\n    CBlur_KarisSample G1[4] = { A, B, C, D };\n    float4 r = CBlur_GetKarisAverage(G1);\n}\n";
        let (out, k) = patch_karis(src);
        assert_eq!(k, 1);
        assert!(out.contains("float4 CBlur_GetKarisAverage(CBlur_KarisSample S0, CBlur_KarisSample S1, CBlur_KarisSample S2, CBlur_KarisSample S3)"));
        assert!(out.contains("CBlur_GetKarisAverage(A, B, C, D)"));
        assert!(!out.contains("G1[4]"));
    }

    #[test]
    fn non_utf8_files_survive_unchanged() {
        let data: Vec<u8> = b"// caf\xe9\n#include \"\\x.fxh\"\n".to_vec();
        let (out, n, _) = patch_bytes(&data);
        assert_eq!(n, 1);
        assert_eq!(out, b"// caf\xe9\n#include \"x.fxh\"\n".to_vec());
    }

    #[test]
    fn tree_is_copied_patched_and_only_rebuilt_on_change() {
        let t = tempfile::tempdir().unwrap();
        let lib = t.path();
        let sh = lib.join("merged/Shaders/Pack");
        fs::create_dir_all(&sh).unwrap();
        fs::create_dir_all(lib.join("merged/Textures")).unwrap();
        fs::write(sh.join("A.fx"), "#include \"\\Pack\\h.fxh\"\n").unwrap();
        fs::write(sh.join("h.fxh"), "#pragma once\n#pragma foo\n").unwrap();
        fs::write(sh.join("data.bin"), [1u8, 2, 3]).unwrap();

        let a = ensure_tree(lib).unwrap();
        assert!(a.rebuilt);
        assert_eq!(fs::read_to_string(a.shaders.join("Pack/A.fx")).unwrap(), "#include \"Pack/h.fxh\"\n");
        assert_eq!(fs::read_to_string(a.shaders.join("Pack/h.fxh")).unwrap(), "#pragma once\n// #pragma foo\n");
        assert_eq!(fs::read(a.shaders.join("Pack/data.bin")).unwrap(), vec![1u8, 2, 3]);
        assert_eq!(fs::read_link(&a.textures).unwrap(), lib.join("merged/Textures"));
        // the originals are untouched
        assert_eq!(fs::read_to_string(sh.join("A.fx")).unwrap(), "#include \"\\Pack\\h.fxh\"\n");

        let b = ensure_tree(lib).unwrap();
        assert!(!b.rebuilt);

        fs::write(sh.join("A.fx"), "#include \"\\Pack\\other.fxh\"\n").unwrap();
        let c = ensure_tree(lib).unwrap();
        assert!(c.rebuilt);
        assert_eq!(fs::read_to_string(c.shaders.join("Pack/A.fx")).unwrap(), "#include \"Pack/other.fxh\"\n");
    }

    #[test]
    fn missing_shaders_are_reported() {
        let t = tempfile::tempdir().unwrap();
        assert!(ensure_tree(t.path()).unwrap_err().contains("no ReShade shaders"));
    }

    #[test]
    fn shader_manager_gets_our_folders_and_keeps_the_rest() {
        let t = tempfile::tempdir().unwrap();
        let ov = t.path().join("ov");
        let tree = t.path().join("tree");
        fs::create_dir_all(tree.join("Shaders/Sub/shaders")).unwrap();
        fs::create_dir_all(tree.join("Textures")).unwrap();
        fs::create_dir_all(&ov).unwrap();
        let original = "# mine\nparentDir = /home/me/reshade\nshaderPath = /home/me/reshade/Shaders\n";
        fs::write(ov.join("shader_manager.conf"), original).unwrap();

        assert!(ensure_registered(&ov, &tree).unwrap());
        let text = fs::read_to_string(ov.join("shader_manager.conf")).unwrap();
        assert!(text.starts_with(original));
        assert!(text.contains(&format!("parentDir = {}\n", tree.display())));
        assert!(text.contains(&format!("shaderPath = {}\n", tree.join("Shaders").display())));
        assert!(text.contains(&format!("shaderPath = {}\n", tree.join("Shaders/Sub/shaders").display())));
        assert!(text.contains(&format!("texturePath = {}\n", tree.join("Textures").display())));
        assert_eq!(fs::read_to_string(ov.join("shader_manager.conf.morpheus-backup")).unwrap(), original);

        // a second run changes nothing
        assert!(!ensure_registered(&ov, &tree).unwrap());
        assert_eq!(fs::read_to_string(ov.join("shader_manager.conf")).unwrap(), text);
    }

    #[test]
    fn shader_manager_is_created_when_missing() {
        let t = tempfile::tempdir().unwrap();
        let tree = t.path().join("tree");
        fs::create_dir_all(tree.join("Shaders")).unwrap();
        let ov = t.path().join("fresh");
        assert!(ensure_registered(&ov, &tree).unwrap());
        assert!(fs::read_to_string(ov.join("shader_manager.conf")).unwrap().contains("parentDir = "));
        assert!(!ov.join("shader_manager.conf.morpheus-backup").exists());
    }
}
