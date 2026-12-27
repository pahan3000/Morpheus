//! While a controller is in use the mouse is left out, so the pointer (or a pad that also acts as a mouse,
//! as with Steam Input) cannot highlight or click a second thing next to the controller's selection.
//! The main window filters its input in `raw_input_hook`; every other window (achievements, overlay)
//! goes through the egui plugin here. A shake of the mouse, or a few idle seconds of the pad, give it back.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Event, Pos2, RawInput, ViewportId};

/// The mouse comes back this long after the last controller input.
const IDLE_MS: u64 = 8000;
/// A shake: this much movement (points) within this time.
const SHAKE_DISTANCE: f32 = 700.0;
const SHAKE_MS: u64 = 600;
/// Controller input this long after a shake takes the mouse out again.
const AGAIN_MS: u64 = 1000;

#[derive(Default)]
struct Shake {
    start: u64,
    dist: f32,
    last: Option<Pos2>,
}

impl Shake {
    fn feed(&mut self, p: Pos2, now: u64) -> bool {
        if now.saturating_sub(self.start) > SHAKE_MS {
            self.start = now;
            self.dist = 0.0;
        }
        if let Some(l) = self.last {
            self.dist += (p.x - l.x).abs() + (p.y - l.y).abs();
        }
        self.last = Some(p);
        self.dist >= SHAKE_DISTANCE
    }
}

#[derive(Default)]
struct State {
    shakes: HashMap<ViewportId, Shake>,
    /// When a shake gave the mouse back.
    released: Option<u64>,
}

#[derive(Clone, Default)]
pub struct PadMouse {
    on: Arc<AtomicBool>,
    blocking: Arc<AtomicBool>,
    state: Arc<Mutex<State>>,
}

impl PadMouse {
    pub fn set_enabled(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }

    /// The mouse was left out of the last frame that was filtered.
    pub fn blocking(&self) -> bool {
        self.blocking.load(Ordering::Relaxed)
    }

    pub fn filter(&self, input: &mut RawInput) {
        // The in-game overlay always takes the mouse: it is opened with the controller as often as not, and
        // leaving the mouse out there made it unusable with a controller connected.
        if input.viewport_id == ViewportId::from_hash_of("morpheus_overlay") {
            self.blocking.store(false, Ordering::Relaxed);
            return;
        }
        let front = input.focused;
        self.filter_at(input, front, crate::cursor::pad_at(), crate::cursor::now_ms());
    }

    /// `pad_at`: the last controller input (0 = none yet), on the same clock as `now`.
    fn filter_at(&self, input: &mut RawInput, front: bool, pad_at: u64, now: u64) {
        let Ok(mut st) = self.state.lock() else { return };
        let mut block = self.on.load(Ordering::Relaxed) && front && pad_at != 0 && now.saturating_sub(pad_at) <= IDLE_MS;
        if st.released.is_some_and(|r| pad_at <= r + AGAIN_MS) {
            block = false;
        }
        if block {
            let shake = st.shakes.entry(input.viewport_id).or_default();
            let mut shaken = false;
            for ev in &input.events {
                if let Event::PointerMoved(p) = ev {
                    shaken |= shake.feed(*p, now);
                }
            }
            if shaken {
                st.released = Some(now);
                st.shakes.clear();
                block = false;
            }
        } else {
            st.shakes.clear();
        }
        self.blocking.store(block, Ordering::Relaxed);
        if block {
            // A button let go still gets through, so nothing stays held down.
            input.events.retain(|ev| !matches!(ev, Event::PointerMoved(_) | Event::MouseMoved(_) | Event::PointerButton { pressed: true, .. } | Event::MouseWheel { .. } | Event::Touch { .. }));
            // Last, so no hover highlight is left where the pointer rests.
            input.events.push(Event::PointerGone);
        }
    }
}

impl egui::Plugin for PadMouse {
    fn debug_name(&self) -> &'static str {
        "morpheus-pad-mouse"
    }

    fn input_hook(&mut self, input: &mut RawInput) {
        if input.viewport_id != ViewportId::ROOT {
            self.filter(input);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(x: f32) -> RawInput {
        RawInput { events: vec![Event::PointerMoved(Pos2::new(x, 0.0))], ..Default::default() }
    }

    fn passes(m: &PadMouse, x: f32, pad_at: u64, now: u64) -> bool {
        let mut i = moved(x);
        m.filter_at(&mut i, true, pad_at, now);
        matches!(i.events[..], [Event::PointerMoved(_)])
    }

    #[test]
    fn the_mouse_is_left_out_while_the_pad_is_in_use() {
        let m = PadMouse::default();
        assert!(passes(&m, 0.0, 100, 200), "off");
        m.set_enabled(true);
        assert!(passes(&m, 0.0, 0, 200), "no controller input yet");
        assert!(!passes(&m, 5.0, 100, 200));
        assert!(m.blocking());
        assert!(passes(&m, 6.0, 100, 100 + IDLE_MS + 1), "pad idle");
    }

    #[test]
    fn a_shake_gives_the_mouse_back_until_the_pad_is_used_again() {
        let m = PadMouse::default();
        m.set_enabled(true);
        assert!(!passes(&m, 0.0, 1000, 1010));
        assert!(passes(&m, 800.0, 1000, 1020));
        assert!(passes(&m, 801.0, 1000, 1030));
        assert!(!passes(&m, 802.0, 3000, 3010));
    }
}
