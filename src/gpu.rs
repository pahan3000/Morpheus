//! Which graphics card / CPU this machine has, read straight from sysfs and CPUID (no extra tools).
//! Used to show hardware-specific Tweaks presets only where they make sense.

use std::sync::OnceLock;

const AMD: u16 = 0x1002;

/// PCI device ids of AMD Polaris (GCN 4): Polaris 10 / 20 / 30 (RX 470 / 480 / 570 / 580 / 590, Pro WX 5100 / 7100),
/// Polaris 11 / 21 (RX 460 / 560, WX 4100 / 4150 / 4170) and Polaris 12 (RX 540 / 550 and the mobile parts),
/// plus the RX 580 2048SP.
pub fn is_polaris_id(vendor: u16, device: u16) -> bool {
    vendor == AMD && matches!(device, 0x67C0..=0x67FF | 0x6980..=0x699F | 0x6FDF)
}

fn parse_hex(s: &str) -> Option<u16> {
    let s = s.trim();
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    u16::from_str_radix(s, 16).ok()
}

/// (vendor, device) of every graphics card the kernel knows (`/sys/class/drm/cardN`, not the connector entries).
fn pci_ids() -> Vec<(u16, u16)> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir("/sys/class/drm") else {
        return out;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(num) = name.strip_prefix("card") else { continue };
        if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let dev = e.path().join("device");
        let v = std::fs::read_to_string(dev.join("vendor")).ok().and_then(|s| parse_hex(&s));
        let d = std::fs::read_to_string(dev.join("device")).ok().and_then(|s| parse_hex(&s));
        if let (Some(v), Some(d)) = (v, d) {
            out.push((v, d));
        }
    }
    out
}

/// True when any graphics card in this machine is an AMD Polaris one. Looked up once.
pub fn has_polaris() -> bool {
    static CACHE: OnceLock<bool> = OnceLock::new();
    *CACHE.get_or_init(|| pci_ids().into_iter().any(|(v, d)| is_polaris_id(v, d)))
}

/// False on a CPU without AVX2 (Sandy / Ivy Bridge, early Xeon E5 v1 / v2, ...). Looked up once.
pub fn cpu_has_avx2() -> bool {
    static CACHE: OnceLock<bool> = OnceLock::new();
    *CACHE.get_or_init(|| {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            std::is_x86_feature_detected!("avx2")
        }
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        {
            true
        }
    })
}

// ---------------------------------------------------------------- older CPUs (no AVX2)

/// What is worth knowing about an older CPU for gaming. Read once, when the Tweaks panel first shows it.
pub struct CpuInfo {
    /// "Intel(R) Xeon(R) CPU E5-1660 0 @ 3.30GHz"
    pub model: String,
    /// The kernel's NTSYNC device exists (Wine / Proton use it for much cheaper synchronisation).
    pub ntsync: bool,
    /// The kernel applies CPU-vulnerability fixes (Spectre, Meltdown, ...), which cost speed on older CPUs.
    pub mitigations: bool,
    /// Installed Proton builds made for newer CPUs (x86-64-v3 / v4): they crash with "illegal instruction" without AVX2.
    pub newer_cpu_protons: Vec<String>,
}

/// The `model name` line of /proc/cpuinfo, with the runs of spaces squeezed.
pub fn model_from_cpuinfo(text: &str) -> String {
    text.lines()
        .find(|l| l.starts_with("model name"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

/// True for a Proton build name that says it needs x86-64-v3 or v4 (e.g. `proton-cachyos-10.0-slr-x86_64_v3`).
pub fn is_newer_cpu_build(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["x86_64_v3", "x86_64-v3", "x86-64-v3", "x86_64_v4", "x86_64-v4", "x86-64-v4"].iter().any(|t| n.contains(t))
}

/// True when any of the /sys/devices/system/cpu/vulnerabilities/* texts says a mitigation is in use.
pub fn mitigations_active(texts: &[String]) -> bool {
    texts.iter().any(|t| t.trim_start().starts_with("Mitigation"))
}

pub fn cpu_info() -> &'static CpuInfo {
    static CACHE: OnceLock<CpuInfo> = OnceLock::new();
    CACHE.get_or_init(|| {
        let model = std::fs::read_to_string("/proc/cpuinfo").map(|t| model_from_cpuinfo(&t)).unwrap_or_default();
        let vulns: Vec<String> = std::fs::read_dir("/sys/devices/system/cpu/vulnerabilities")
            .map(|rd| rd.flatten().filter_map(|e| std::fs::read_to_string(e.path()).ok()).collect())
            .unwrap_or_default();
        let newer_cpu_protons = crate::compat::find_protons()
            .iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .filter(|n| is_newer_cpu_build(n))
            .collect();
        CpuInfo { model, ntsync: std::path::Path::new("/dev/ntsync").exists(), mitigations: mitigations_active(&vulns), newer_cpu_protons }
    })
}

/// The CPU frequency governor of the first core right now ("performance", "powersave", "schedutil", ...).
pub fn governor() -> Option<String> {
    std::fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polaris_cards_are_recognised() {
        for d in [0x67DF, 0x67EF, 0x67FF, 0x699F, 0x6985, 0x6FDF, 0x67C4] {
            assert!(is_polaris_id(0x1002, d), "{d:#x}");
        }
    }

    #[test]
    fn other_cards_are_not() {
        assert!(!is_polaris_id(0x1002, 0x687F)); // Vega 10
        assert!(!is_polaris_id(0x1002, 0x73BF)); // RDNA 2
        assert!(!is_polaris_id(0x1002, 0x7550)); // RDNA 4
        assert!(!is_polaris_id(0x10DE, 0x67DF)); // NVIDIA with the same number
    }

    #[test]
    fn sysfs_ids_parse() {
        assert_eq!(parse_hex("0x1002\n"), Some(0x1002));
        assert_eq!(parse_hex("67df"), Some(0x67DF));
        assert_eq!(parse_hex("zz"), None);
    }

    #[test]
    fn cpu_model_is_squeezed() {
        let t = "processor\t: 0\nmodel name\t: Intel(R) Xeon(R) CPU E5-1660 0 @ 3.30GHz\nflags\t: fpu\n";
        assert_eq!(model_from_cpuinfo(t), "Intel(R) Xeon(R) CPU E5-1660 0 @ 3.30GHz");
        assert_eq!(model_from_cpuinfo("nothing"), "");
    }

    #[test]
    fn newer_cpu_proton_names() {
        assert!(is_newer_cpu_build("proton-cachyos-10.0-20251106-slr-x86_64_v3"));
        assert!(is_newer_cpu_build("Proton-CachyOS-x86_64-v4"));
        assert!(!is_newer_cpu_build("proton-cachyos-10.0-20251106-slr"));
        assert!(!is_newer_cpu_build("GE-Proton10-3"));
    }

    #[test]
    fn mitigation_texts() {
        assert!(mitigations_active(&["Not affected\n".into(), "Mitigation: PTI\n".into()]));
        assert!(!mitigations_active(&["Not affected".into(), "Vulnerable".into()]));
        assert!(!mitigations_active(&[]));
    }
}
