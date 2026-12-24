//! Monitor detection (xrandr, which also works under XWayland) and the refresh-rate maths of the
//! "Global FPS limits" page ported from FPS Limiter 3000: Hz / Hz÷2 / Hz÷3 … presets, low-lag
//! VSync offset and the VRR-safe cap. Scanline sync and "VRR at lower Hz" are not ported.
//! Presets are worked out live (`live_matched`), never read back from a saved copy.

use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Name of the stand-in display used when no monitor can be detected, so the refresh rate can still be typed.
pub const MANUAL_NAME: &str = "Display (manual)";
/// Detection is repeated after this long, so a changed refresh rate is picked up without a button.
const STALE: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub name: String,
    /// Refresh rates of the current resolution, highest first.
    pub rates: Vec<f64>,
    /// Rate in use right now (0 = unknown).
    pub current: f64,
    /// `vrr_capable` as reported by the display server (None = not reported).
    pub vrr: Option<bool>,
}

static CACHE: Mutex<Option<(Instant, Vec<Monitor>)>> = Mutex::new(None);

/// Detected monitors. The detection result is reused for a short while; `refresh()` runs it again at once.
pub fn cached() -> Vec<Monitor> {
    let mut g = CACHE.lock().unwrap();
    let stale = g.as_ref().is_none_or(|(t, _)| t.elapsed() > STALE);
    if stale {
        *g = Some((Instant::now(), detect()));
    }
    g.as_ref().map(|(_, v)| v.clone()).unwrap_or_default()
}

pub fn refresh() -> Vec<Monitor> {
    let v = detect();
    *CACHE.lock().unwrap() = Some((Instant::now(), v.clone()));
    v
}

/// xrandr, else a stand-in display (no modes) so that a refresh rate typed by hand still builds presets.
pub fn detect() -> Vec<Monitor> {
    let found = match Command::new("xrandr").arg("--props").output() {
        Ok(o) if o.status.success() => parse_xrandr(&String::from_utf8_lossy(&o.stdout)),
        _ => Vec::new(),
    };
    if found.is_empty() {
        return vec![Monitor { name: MANUAL_NAME.to_string(), rates: Vec::new(), current: 0.0, vrr: None }];
    }
    found
}

pub fn parse_xrandr(text: &str) -> Vec<Monitor> {
    let mut out: Vec<Monitor> = Vec::new();
    let mut cur: Option<Monitor> = None;
    for line in text.lines() {
        if !line.starts_with(' ') && !line.starts_with('\t') {
            if let Some(m) = cur.take() {
                out.push(m);
            }
            let mut it = line.split_whitespace();
            if let (Some(name), Some("connected")) = (it.next(), it.next()) {
                cur = Some(Monitor { name: name.to_string(), rates: Vec::new(), current: 0.0, vrr: None });
            }
            continue;
        }
        let Some(m) = cur.as_mut() else { continue };
        let t = line.trim();
        if let Some(v) = t.strip_prefix("vrr_capable:") {
            m.vrr = Some(v.trim() == "1");
            continue;
        }
        // Mode line: "2560x1440  143.97*+ 120.00 59.95"; the one with '*' is the mode in use.
        let mut parts = t.split_whitespace();
        let Some(res) = parts.next() else { continue };
        if !res.contains('x') || !res.chars().next().is_some_and(|c| c.is_ascii_digit()) || !t.contains('*') {
            continue;
        }
        let mut rates = Vec::new();
        for p in parts {
            let star = p.contains('*');
            let num: String = p.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
            if let Ok(v) = num.parse::<f64>() {
                if star {
                    m.current = v;
                }
                rates.push(v);
            }
        }
        m.rates = rates;
    }
    if let Some(m) = cur.take() {
        out.push(m);
    }
    out
}

/// Hz, Hz/2, Hz/3 … down to 28 FPS; `low_lag` puts each 0.01 FPS below the exact step.
pub fn divisor_presets(hz: f64, low_lag: bool) -> Vec<f64> {
    const MIN_FPS: f64 = 28.0;
    let mut out = Vec::new();
    if !hz.is_finite() || hz < MIN_FPS {
        return out;
    }
    for d in 1..=16 {
        let fps = hz / d as f64;
        if fps < MIN_FPS - 0.0001 {
            break;
        }
        out.push(round4(fps - if low_lag { 0.01 } else { 0.0 }));
    }
    out
}

/// Presets for several refresh modes: the union, nearly equal values merged.
pub fn presets_for_rates(rates: &[f64], low_lag: bool) -> Vec<f64> {
    let mut all: Vec<f64> = rates.iter().flat_map(|&hz| divisor_presets(hz, low_lag)).collect();
    all.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut merged: Vec<f64> = Vec::new();
    for v in all {
        if merged.last().is_none_or(|l| v - l > 0.05) {
            merged.push(v);
        }
    }
    merged
}

/// Refresh − Refresh²/3600: the cap that keeps a VRR display inside its range.
pub fn vrr_safe_cap(hz: f64) -> f64 {
    if hz <= 0.0 {
        return 0.0;
    }
    ((hz - hz * hz / 3600.0) * 100.0).round() / 100.0
}

fn round4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

/// A cap (stored as FPS) shown in the chosen unit: "144" or, for frametime, "6.944".
pub fn fmt_limit(fps: f64, frametime: bool) -> String {
    if frametime && fps > 0.0 {
        crate::settings::format_fps((1000.0 / fps * 1000.0).round() / 1000.0)
    } else {
        crate::settings::format_fps(fps)
    }
}

/// Text typed in the chosen unit back to FPS.
pub fn parse_limit(text: &str, frametime: bool) -> Option<f64> {
    let v: f64 = text.trim().replace(',', ".").parse().ok()?;
    if v <= 0.0 {
        return None;
    }
    let fps = if frametime { 1000.0 / v } else { v };
    (fps <= 1000.0).then_some(fps)
}

/// The monitor whose settings drive the preset buttons: the preferred one, else the first found.
pub fn preferred<'a>(mons: &'a [Monitor], name: &str) -> Option<&'a Monitor> {
    mons.iter().find(|m| m.name == name).or_else(|| mons.first())
}

/// Is this monitor treated as fixed refresh (true) or VRR (false)?
pub fn is_fixed(cfg: &crate::settings::MonitorLimit, m: &Monitor) -> bool {
    cfg.fixed_refresh.unwrap_or(m.vrr != Some(true))
}

/// The refresh rate used for this monitor: typed by hand, else the current mode.
pub fn effective_hz(cfg: &crate::settings::MonitorLimit, m: &Monitor) -> f64 {
    if cfg.hz_override > 0.0 {
        cfg.hz_override
    } else if m.current > 0.0 {
        m.current
    } else {
        m.rates.first().copied().unwrap_or(0.0)
    }
}

/// Refresh rates the presets are built from.
pub fn preset_rates(cfg: &crate::settings::MonitorLimit, m: &Monitor) -> Vec<f64> {
    if cfg.all_modes && cfg.hz_override <= 0.0 && !m.rates.is_empty() {
        m.rates.clone()
    } else {
        let hz = effective_hz(cfg, m);
        if hz > 0.0 { vec![hz] } else { Vec::new() }
    }
}

/// The refresh-rate matched presets of the preferred monitor, worked out now (empty when matching is off,
/// the display is VRR, or the refresh rate is unknown). Nothing is cached: the buttons always follow the
/// monitor's current settings.
pub fn live_matched(data: &crate::settings::SettingsData) -> Vec<f64> {
    let mons = cached();
    let Some(m) = preferred(&mons, &data.preferred_monitor) else { return Vec::new() };
    let cfg = data.monitor_cfg.get(&m.name).cloned().unwrap_or_default();
    if cfg.match_presets && is_fixed(&cfg, m) {
        presets_for_rates(&preset_rates(&cfg, m), cfg.low_lag)
    } else {
        Vec::new()
    }
}

/// The VRR-safe cap of the preferred monitor when it is a VRR display (None for a fixed-refresh display, an
/// unknown refresh rate, or when the user switched the button off). Uses the highest refresh mode: that is
/// the top of the VRR range the cap has to stay under.
pub fn live_vrr_cap(data: &crate::settings::SettingsData) -> Option<f64> {
    let mons = cached();
    let m = preferred(&mons, &data.preferred_monitor)?;
    let cfg = data.monitor_cfg.get(&m.name).cloned().unwrap_or_default();
    if is_fixed(&cfg, m) || !cfg.vrr_cap_preset {
        return None;
    }
    let hz = preset_rates(&cfg, m).into_iter().fold(0.0, f64::max);
    (hz > 0.0).then(|| vrr_safe_cap(hz))
}

/// Keeps the saved copy (`matched_presets`) in step; the buttons themselves use `live_matched`.
pub fn rebuild_matched(data: &mut crate::settings::SettingsData) {
    data.matched_presets = live_matched(data);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divisors_stop_at_28() {
        assert_eq!(divisor_presets(144.0, false), vec![144.0, 72.0, 48.0, 36.0, 28.8]);
        assert_eq!(divisor_presets(60.0, true), vec![59.99, 29.99]);
        assert!(divisor_presets(20.0, false).is_empty());
    }

    #[test]
    fn all_modes_merge() {
        let p = presets_for_rates(&[60.0, 59.97], false);
        assert!(p.contains(&59.97) && !p.contains(&60.0)); // nearly equal values keep the lower one
    }

    #[test]
    fn safe_cap_and_units() {
        assert_eq!(vrr_safe_cap(144.0), 138.24);
        assert_eq!(vrr_safe_cap(240.0), 224.0);
        assert_eq!(vrr_safe_cap(0.0), 0.0);
        assert_eq!(fmt_limit(100.0, true), "10");
        assert_eq!(parse_limit("10", true), Some(100.0));
    }

    #[test]
    fn parses_xrandr() {
        let t = "DP-1 connected primary 2560x1440+0+0 (normal) 600mm x 340mm\n\tvrr_capable: 1\n   2560x1440    143.97*+ 120.00   59.95\n   1920x1080    144.00   60.00\nHDMI-1 disconnected (normal)\n";
        let m = parse_xrandr(t);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].vrr, Some(true));
        assert_eq!(m[0].rates, vec![143.97, 120.0, 59.95]);
        assert_eq!(m[0].current, 143.97);
    }
}
