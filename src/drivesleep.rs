//! Settings → Maintenance → Keep drives awake: turn off the power saving that makes a drive slow to answer after a
//! pause (NVMe sleep states, hard drives spinning down). Works on any distro with udev; asks for the password once.

use eframe::egui::{self, RichText};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

const NVME_FILE: &str = "/etc/tmpfiles.d/nvme-no-sleep.conf";
const NVME_RULE: &str = "/etc/udev/rules.d/69-nvme-no-sleep.rules";
const HDD_FILE: &str = "/etc/udev/rules.d/69-hdd-no-sleep.rules";

/// Busy flag and the last message.
static STATE: Mutex<(bool, String)> = Mutex::new((false, String::new()));

fn read(p: impl AsRef<Path>) -> String {
    std::fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// The sleep setting of every NVMe drive ("0" = never sleeps).
fn nvme() -> Vec<String> {
    let dirs = std::fs::read_dir("/sys/class/nvme").into_iter().flatten().flatten();
    dirs.map(|e| read(e.path().join("power/pm_qos_latency_tolerance_us"))).filter(|v| !v.is_empty()).collect()
}

fn has_hdd() -> bool {
    let dirs = std::fs::read_dir("/sys/block").into_iter().flatten().flatten();
    dirs.filter(|e| e.file_name().to_string_lossy().starts_with("sd")).any(|e| read(e.path().join("queue/rotational")) == "1")
}

/// hdparm is usually in /usr/bin or /usr/sbin, which is not always on a user's PATH.
fn hdparm() -> Option<&'static str> {
    ["/usr/bin/hdparm", "/usr/sbin/hdparm", "/sbin/hdparm"].into_iter().find(|p| Path::new(p).exists())
}

/// The shell script that runs as root.
fn script(on: bool, hdparm: Option<&str>) -> String {
    let value = if on { "0" } else { "100000" };
    let now = format!("for f in /sys/class/nvme/nvme*/power/pm_qos_latency_tolerance_us; do [ -e \"$f\" ] && echo {value} > \"$f\"; done\n");
    if !on {
        return format!("rm -f {NVME_FILE} {NVME_RULE} {HDD_FILE}\n{now}true\n");
    }
    let mut s = format!(
        "set -e\nmkdir -p /etc/tmpfiles.d /etc/udev/rules.d\n\
         echo 'w /sys/class/nvme/nvme*/power/pm_qos_latency_tolerance_us - - - - 0' > {NVME_FILE}\n\
         # also for systems without systemd-tmpfiles\n\
         echo 'ACTION==\"add|change\", SUBSYSTEM==\"nvme\", ATTR{{power/pm_qos_latency_tolerance_us}}=\"0\"' > {NVME_RULE}\n{now}"
    );
    if let Some(h) = hdparm {
        s += &format!(
            "echo 'ACTION==\"add|change\", KERNEL==\"sd?\", ATTR{{queue/rotational}}==\"1\", RUN+=\"{h} -B 255 -S 0 /dev/%k\"' > {HDD_FILE}\n\
             for d in /sys/block/sd*; do [ \"$(cat $d/queue/rotational 2>/dev/null)\" = 1 ] && {h} -B 255 -S 0 /dev/${{d##*/}} || true; done\n"
        );
    }
    s + "true\n"
}

fn run(ctx: &egui::Context, on: bool) {
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = (true, String::new());
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let s = script(on, hdparm());
        let msg = match Command::new("pkexec").args(["sh", "-c", &s]).output() {
            Ok(o) if o.status.success() => if on { "Done." } else { "Done. Restart to let hard drives sleep again." }.to_string(),
            Ok(o) => format!("Nothing changed: {}", String::from_utf8_lossy(&o.stderr).trim()),
            Err(e) => format!("Could not start pkexec: {e}"),
        };
        *STATE.lock().unwrap_or_else(|e| e.into_inner()) = (false, msg);
        ctx.request_repaint();
    });
}

pub fn ui(ui: &mut egui::Ui) {
    ui.label(RichText::new("Keep drives awake").strong());
    let (busy, msg) = STATE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (ssd, disks) = (nvme(), has_hdd());
    let ssd_on = ssd.iter().all(|v| v == "0");
    // an older rule that names one drive does not count
    let disks_on = read(HDD_FILE).contains("rotational");
    if !ssd.is_empty() {
        ui.label(format!("NVMe SSD sleep: {}", if ssd_on { "off" } else { "on" }));
    }
    if disks {
        ui.label(format!("Hard drive spin-down: {}", if disks_on { "off" } else { "on" }));
        if hdparm().is_none() {
            ui.label(RichText::new("Install hdparm for hard drives.").weak());
        }
    }
    let applied = Path::new(NVME_FILE).exists() || Path::new(HDD_FILE).exists();
    ui.horizontal(|ui| {
        if busy {
            ui.spinner();
            return;
        }
        let complete = ssd_on && (!disks || disks_on || hdparm().is_none()) && applied;
        if ui.add_enabled(!complete, egui::Button::new("Keep awake")).clicked() {
            run(ui.ctx(), true);
        }
        if ui.add_enabled(applied, egui::Button::new("Undo")).clicked() {
            run(ui.ctx(), false);
        }
    });
    if !msg.is_empty() {
        ui.label(msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scripts_are_valid_shell() {
        for s in [script(true, Some("/usr/bin/hdparm")), script(true, None), script(false, None)] {
            assert!(Command::new("sh").args(["-n", "-c", &s]).status().unwrap().success(), "{s}");
        }
        assert!(script(true, Some("/usr/bin/hdparm")).contains("rotational"));
        assert!(!script(true, None).contains("hdparm"));
    }
}
