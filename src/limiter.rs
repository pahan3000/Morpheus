//! Builds and registers Morpheus's own Vulkan frame limiter (`limiter.c`).
//! MangoHud rebuilds its limiter on every config reload while the game is using it, which can crash it.
use std::path::{Path, PathBuf};

const SRC: &str = include_str!("limiter.c");

/// True when the 64-bit layer is built and registered (checked once per run).
pub fn available() -> bool {
    if cfg!(test) {
        return false;
    }
    static OK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OK.get_or_init(|| install().unwrap_or(false))
}

fn install() -> Option<bool> {
    let data: PathBuf = dirs::data_dir()?;
    let dir = data.join("morpheus/limiter");
    let layers = data.join("vulkan/implicit_layer.d");
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::create_dir_all(&layers).ok()?;
    let src = dir.join("limiter.c");
    let fresh = std::fs::read_to_string(&src).is_ok_and(|s| s == SRC);
    if !fresh {
        std::fs::write(&src, SRC).ok()?;
    }
    let ok64 = build(&src, &dir, &layers, "64", fresh);
    build(&src, &dir, &layers, "32", fresh); // 32-bit games; needs gcc multilib
    Some(ok64)
}

fn build(src: &Path, dir: &Path, layers: &Path, bits: &str, fresh: bool) -> bool {
    let so = dir.join(format!("libmorpheus_limiter{bits}.so"));
    if !(fresh && so.exists()) {
        let tmp = so.with_extension("tmp");
        let built = ["cc", "gcc", "clang"].iter().any(|cc| {
            std::process::Command::new(cc)
                .arg(format!("-m{bits}"))
                .args(["-O2", "-shared", "-fPIC", "-fvisibility=hidden", "-pthread", "-o"])
                .arg(&tmp)
                .arg(src)
                .arg("-ldl")
                .status()
                .is_ok_and(|s| s.success())
        });
        // rename: a running game keeps the old copy mapped
        if !built || std::fs::rename(&tmp, &so).is_err() {
            let _ = std::fs::remove_file(&so);
            return false;
        }
    }
    let json = serde_json::json!({
        "file_format_version": "1.1.2",
        "layer": {
            "name": format!("VK_LAYER_MORPHEUS_limiter_{bits}"),
            "type": "GLOBAL",
            "library_path": so.to_string_lossy(),
            "api_version": "1.3.0",
            "implementation_version": "1",
            "description": "Morpheus frame limiter",
            "enable_environment": { "MORPHEUS_LIMITER": "1" },
            "disable_environment": { "DISABLE_MORPHEUS_LIMITER": "1" }
        }
    });
    std::fs::write(layers.join(format!("morpheus_limiter{bits}.json")), json.to_string()).is_ok()
}

/// LD_PRELOAD with the OpenGL hooks (the same libraries as the Vulkan layer) in front of `current`. Both word sizes
/// are listed; the loader skips the one that doesn't fit. None when nothing is built.
pub fn preload(current: &str) -> Option<String> {
    let dir = dirs::data_dir()?.join("morpheus/limiter");
    let mut all: Vec<String> = ["64", "32"]
        .iter()
        .map(|b| dir.join(format!("libmorpheus_limiter{b}.so")))
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned())
        // LD_PRELOAD splits on spaces and colons
        .filter(|p| !p.contains([' ', ':']))
        .collect();
    if all.is_empty() {
        return None;
    }
    all.extend(current.split([' ', ':']).filter(|s| !s.is_empty() && !s.contains("libmorpheus_limiter")).map(String::from));
    Some(all.join(":"))
}

/// For a Flatpak app: the folder (`.../morpheus/limiter`) holding the 64-bit layer and an explicit-layer manifest for
/// it. A sandbox sees neither the host's implicit layer folder nor its environment, so `flatpak_forward` opens this
/// folder read-only and adds it to the app's layer search path. None when the layer isn't built.
pub fn sandbox_layer_dir() -> Option<PathBuf> {
    if !available() {
        return None;
    }
    let dir = dirs::data_dir()?.join("morpheus/limiter");
    let so = dir.join("libmorpheus_limiter64.so");
    if !so.exists() {
        return None;
    }
    let explicit = dir.join("explicit");
    std::fs::create_dir_all(&explicit).ok()?;
    let json = serde_json::json!({
        "file_format_version": "1.1.2",
        "layer": {
            "name": "VK_LAYER_MORPHEUS_limiter_64",
            "type": "GLOBAL",
            "library_path": so.to_string_lossy(),
            "api_version": "1.3.0",
            "implementation_version": "1",
            "description": "Morpheus frame limiter (Flatpak)"
        }
    });
    let path = explicit.join("morpheus_limiter64.json");
    let text = json.to_string();
    if std::fs::read_to_string(&path).map_or(true, |c| c != text) {
        std::fs::write(&path, text).ok()?;
    }
    Some(dir)
}
