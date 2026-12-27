//! Keeps Num Lock on (trainer hotkeys are numpad keys, and do nothing useful with it off).
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;

const KEY_NUMLOCK: u16 = 69;
static ENABLED: AtomicBool = AtomicBool::new(false);
static START: Once = Once::new();

/// The state of the keyboards' Num Lock lights: `None` when there is no light to read.
fn is_on() -> Option<bool> {
    let lights: Vec<bool> = std::fs::read_dir("/sys/class/leds")
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with("::numlock"))
        .filter_map(|e| std::fs::read_to_string(e.path().join("brightness")).ok())
        .map(|v| v.trim() != "0")
        .collect();
    (!lights.is_empty()).then(|| lights.contains(&true))
}

/// Presses Num Lock if it is off. Without a light to read nothing is pressed, as that could turn it off.
pub fn ensure_on() {
    if is_on() == Some(false) {
        let _ = crate::ovfs::uinput_press(&[KEY_NUMLOCK]);
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    if on {
        START.call_once(|| {
            let _ = std::thread::Builder::new().name("morpheus-numlock".into()).spawn(|| {
                // A press that does not light it is not repeated: it would only flip the state back and forth.
                let mut stuck = false;
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    if !ENABLED.load(Ordering::Relaxed) {
                        continue;
                    }
                    match is_on() {
                        Some(true) => stuck = false,
                        Some(false) if !stuck => {
                            ensure_on();
                            stuck = is_on() == Some(false);
                        }
                        _ => {}
                    }
                }
            });
        });
    }
}
