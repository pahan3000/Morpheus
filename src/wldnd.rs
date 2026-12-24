//! File drag and drop on Wayland. winit (under eframe) only reports dropped files on X11, so on a Wayland
//! session this listens on the window's own connection, with a separate event queue on its own thread.

use std::io::Read;
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_data_device, wl_data_device_manager, wl_data_offer, wl_registry, wl_seat};
use wayland_client::{backend::Backend, event_created_child, Connection, Dispatch, Proxy, QueueHandle};

const MIME: &str = "text/uri-list";
static DROPPED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static HOVER: AtomicBool = AtomicBool::new(false);

/// Files dropped since the last call.
pub fn take() -> Vec<PathBuf> {
    std::mem::take(&mut *DROPPED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Files are being dragged over the window.
pub fn hovering() -> bool {
    HOVER.load(Ordering::Relaxed)
}

/// Does nothing unless the window is a Wayland one.
pub fn start(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
    let Ok(handle) = cc.display_handle() else { return };
    let RawDisplayHandle::Wayland(w) = handle.as_raw() else { return };
    let display = w.display.as_ptr() as usize;
    let ctx = cc.egui_ctx.clone();
    let _ = std::thread::Builder::new().name("morpheus-drop".into()).spawn(move || {
        // SAFETY: the display belongs to the window, which lives as long as the program does.
        let backend = unsafe { Backend::from_foreign_display(display as *mut _) };
        if let Err(e) = run(Connection::from_backend(backend), ctx) {
            eprintln!("morpheus: drag and drop is not available: {e}");
        }
    });
}

struct State {
    ctx: eframe::egui::Context,
    offer: Option<wl_data_offer::WlDataOffer>,
}

fn run(conn: Connection, ctx: eframe::egui::Context) -> Result<(), Box<dyn std::error::Error>> {
    let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
    let qh = queue.handle();
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=1, ())?;
    let manager: wl_data_device_manager::WlDataDeviceManager = globals.bind(&qh, 3..=3, ())?;
    let _device = manager.get_data_device(&seat, &qh, ());
    let mut state = State { ctx, offer: None };
    loop {
        queue.blocking_dispatch(&mut state)?;
    }
}

/// `file:///a%20b\r\n` lines to paths.
pub fn parse_uri_list(text: &str) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    text.lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix("file://")?;
            let path = rest[rest.find('/')?..].as_bytes();
            let mut out = Vec::new();
            let mut i = 0;
            while i < path.len() {
                let hex = (path[i] == b'%').then(|| path.get(i + 1..i + 3)).flatten();
                match hex.and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()) {
                    Some(b) => {
                        out.push(b);
                        i += 3;
                    }
                    None => {
                        out.push(path[i]);
                        i += 1;
                    }
                }
            }
            Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
        })
        .collect()
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for State {
    fn event(s: &mut Self, _: &wl_data_device::WlDataDevice, event: wl_data_device::Event, _: &(), conn: &Connection, _: &QueueHandle<Self>) {
        use wl_data_device::Event;
        match event {
            Event::Enter { serial, id: Some(offer), .. } => {
                use wl_data_device_manager::DndAction;
                offer.accept(serial, Some(MIME.into()));
                offer.set_actions(DndAction::Copy, DndAction::Copy);
                s.offer = Some(offer);
                HOVER.store(true, Ordering::Relaxed);
            }
            Event::Leave => {
                if let Some(o) = s.offer.take() {
                    o.destroy();
                }
                HOVER.store(false, Ordering::Relaxed);
            }
            Event::Drop => {
                HOVER.store(false, Ordering::Relaxed);
                let Some(offer) = s.offer.take() else { return };
                if let Ok((mut reader, writer)) = std::io::pipe() {
                    offer.receive(MIME.into(), writer.as_fd());
                    drop(writer);
                    let _ = conn.flush();
                    let mut text = String::new();
                    if reader.read_to_string(&mut text).is_ok() {
                        DROPPED.lock().unwrap_or_else(|e| e.into_inner()).extend(parse_uri_list(&text));
                        offer.finish();
                    }
                }
                offer.destroy();
            }
            // Clipboard offers are not ours to handle.
            Event::Selection { id: Some(offer) } => offer.destroy(),
            _ => return,
        }
        let _ = conn.flush();
        s.ctx.request_repaint();
    }

    event_created_child!(State, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: <wl_registry::WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

macro_rules! ignore {
    ($($t:ty),*) => {$(
        impl Dispatch<$t, ()> for State {
            fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ignore!(wl_seat::WlSeat, wl_data_device_manager::WlDataDeviceManager, wl_data_offer::WlDataOffer);

#[cfg(test)]
mod tests {
    #[test]
    fn uri_lists_become_paths() {
        let got = super::parse_uri_list("file:///g/My%20Game.exe\r\nhttps://x\r\n");
        assert_eq!(got, [std::path::PathBuf::from("/g/My Game.exe")]);
    }
}
