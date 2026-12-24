//! System tray icon (StatusNotifierItem) and hiding the main window into it.
//!
//! The window is only hidden while the icon is really registered, so it can always be brought back.
//! How it is hidden depends on the desktop: a KWin script on KDE (Wayland or X11), an unmapped window
//! on other X11 desktops. Other Wayland compositors don't let a program hide its window, so there it
//! is only minimized.

use eframe::egui;
use ksni::blocking::{Handle, TrayMethods};
use std::sync::mpsc::{Receiver, Sender, channel};

#[derive(Debug, Clone, Copy)]
pub enum Action {
    Show,
    Quit,
}

struct Item {
    tx: Sender<Action>,
    ctx: egui::Context,
}

impl Item {
    fn send(&self, a: Action) {
        let _ = self.tx.send(a);
        self.ctx.request_repaint();
    }
}

/// The tray icon: Morpheus's gamepad in white (src/assets/trayicon.png; the grey app icon is too dim on a dark panel), at the sizes
/// trays ask for. ARGB32.
fn icons() -> Vec<ksni::Icon> {
    let Ok(base) = image::load_from_memory(include_bytes!("assets/trayicon.png")) else { return Vec::new() };
    let base = base.to_rgba8();
    [22u32, 32, 48, 64]
        .iter()
        .map(|&n| {
            let img = image::imageops::resize(&base, n, n, image::imageops::FilterType::Lanczos3);
            let mut data = Vec::with_capacity((n * n * 4) as usize);
            for px in img.pixels() {
                data.extend_from_slice(&[px[3], px[0], px[1], px[2]]);
            }
            ksni::Icon { width: n as i32, height: n as i32, data }
        })
        .collect()
}

impl ksni::Tray for Item {
    fn id(&self) -> String {
        "morpheus".into()
    }
    fn title(&self) -> String {
        "Morpheus".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        icons()
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(Action::Show);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem { label: "Show Morpheus".into(), activate: Box::new(|t: &mut Self| t.send(Action::Show)), ..Default::default() }.into(),
            StandardItem { label: "Quit".into(), activate: Box::new(|t: &mut Self| t.send(Action::Quit)), ..Default::default() }.into(),
        ]
    }
}

#[derive(Default)]
pub struct Tray {
    handle: Option<Handle<Item>>,
    rx: Option<Receiver<Action>>,
    /// Registering failed: not retried until the settings are switched off and on.
    failed: bool,
    hidden: bool,
    /// Quit was picked: let the window close.
    pub quitting: bool,
}

impl Tray {
    pub fn available(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| !h.is_closed())
    }

    pub fn hidden(&self) -> bool {
        self.hidden
    }

    /// Creates or removes the icon.
    pub fn sync(&mut self, ctx: &egui::Context, want: bool) {
        if !want {
            self.failed = false;
            if let Some(h) = self.handle.take() {
                self.show(ctx);
                h.shutdown();
            }
            return;
        }
        if self.handle.is_some() || self.failed {
            return;
        }
        let (tx, rx) = channel();
        match (Item { tx, ctx: ctx.clone() }).spawn() {
            Ok(h) => {
                self.handle = Some(h);
                self.rx = Some(rx);
            }
            Err(e) => {
                eprintln!("morpheus: no system tray: {e}");
                self.failed = true;
            }
        }
    }

    pub fn take_action(&self) -> Option<Action> {
        self.rx.as_ref()?.try_recv().ok()
    }

    pub fn hide(&mut self, ctx: &egui::Context) {
        self.hidden = true;
        if crate::windows::set_morpheus_hidden(true) {
            return;
        }
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.hidden) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            crate::windows::set_morpheus_hidden(false);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }
}

/// Set by Morpheus's own close button. Only that close goes to the tray: a close from outside (the desktop logging
/// out or shutting down, the taskbar) has to be obeyed, or Morpheus holds up the shutdown.
static OWN_CLOSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn close_from_button(ctx: &egui::Context) {
    OWN_CLOSE.store(true, std::sync::atomic::Ordering::Relaxed);
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}

pub fn take_own_close() -> bool {
    OWN_CLOSE.swap(false, std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    #[test]
    fn tray_icon_has_every_size_and_is_not_blank() {
        let v = super::icons();
        assert_eq!(v.iter().map(|i| i.width).collect::<Vec<_>>(), vec![22, 32, 48, 64]);
        for i in &v {
            assert_eq!(i.data.len(), (i.width * i.height * 4) as usize);
            assert!(i.data.chunks(4).any(|p| p[0] > 200), "the gamepad must be visible");
            assert_eq!(i.data[0], 0, "corners stay transparent");
        }
    }
}
