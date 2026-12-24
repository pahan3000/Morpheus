//! The achievement pop-up as a native Wayland overlay (`wlr-layer-shell`, layer "overlay").
//!
//! A normal window, XWayland ones included, cannot go over a fullscreen game on Wayland. A layer-shell overlay
//! surface can: it is what the desktop's own notification popups and OSDs use, and KDE Plasma (KWin), Sway,
//! Hyprland and the other wlroots compositors draw it above fullscreen windows. GNOME has no layer-shell; there
//! `run` returns an error and the caller falls back to the XWayland window (see `toast::show_via_helper`).
//!
//! The card is painted by the same `toast::paint` as everywhere else, rasterised on the CPU (`toastsoft.rs`)
//! into a shared-memory buffer, ~30 times a second. The surface takes no input, so clicks and keys reach the game.

use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_layer, delegate_output, delegate_registry, delegate_shm,
    output::{OutputHandler, OutputState},
    reexports::client::{
        Connection, QueueHandle,
        globals::registry_queue_init,
        protocol::{wl_output, wl_shm, wl_surface},
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};

use crate::notify::ToastCorner;
use crate::toast::{self, Toast};
use crate::toastsoft::SoftRenderer;

const FRAME: Duration = Duration::from_millis(33);

/// (anchor edges, margin top / right / bottom / left), the same corners and gaps as `toast::position`.
fn placement(corner: ToastCorner) -> (Anchor, (i32, i32, i32, i32)) {
    let (mx, top, bottom) = (24, 24, 56);
    match corner {
        ToastCorner::TopLeft => (Anchor::TOP | Anchor::LEFT, (top, 0, 0, mx)),
        ToastCorner::TopCenter => (Anchor::TOP, (top, 0, 0, 0)),
        ToastCorner::TopRight => (Anchor::TOP | Anchor::RIGHT, (top, mx, 0, 0)),
        ToastCorner::BottomLeft => (Anchor::BOTTOM | Anchor::LEFT, (0, 0, bottom, mx)),
        ToastCorner::BottomCenter => (Anchor::BOTTOM, (0, 0, bottom, 0)),
        ToastCorner::BottomRight => (Anchor::BOTTOM | Anchor::RIGHT, (0, mx, bottom, 0)),
    }
}

struct App {
    registry: RegistryState,
    outputs: OutputState,
    shm: Shm,
    pool: SlotPool,
    layer: LayerSurface,
    render: SoftRenderer,
    toast: Toast,
    total: Duration,
    scale: i32,
    configured: bool,
    closed: bool,
    started: Option<Instant>,
}

impl App {
    fn draw(&mut self) {
        let started = *self.started.get_or_insert_with(Instant::now);
        let elapsed = started.elapsed();
        let ppp = self.scale.max(1) as f32;
        let (w, h, px) = self.render.render(self.toast.size(), ppp, elapsed.as_secs_f64(), |ui| toast::paint(ui, &self.toast, elapsed, self.total));
        let stride = (w * 4) as i32;
        let Ok((buffer, canvas)) = self.pool.create_buffer(w as i32, h as i32, stride, wl_shm::Format::Argb8888) else { return };
        canvas[..px.len()].copy_from_slice(&px);
        let surface = self.layer.wl_surface();
        surface.set_buffer_scale(self.scale.max(1));
        surface.damage_buffer(0, 0, w as i32, h as i32);
        if buffer.attach_to(surface).is_ok() {
            self.layer.commit();
        }
    }
}

/// Shows the card for `total` and returns. `Err` = no layer-shell (or no Wayland): nothing was shown.
pub fn run(t: &Toast, corner: ToastCorner, total: Duration) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland connection: {e}"))?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn).map_err(|e| format!("Wayland registry: {e}"))?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|e| format!("wl_compositor: {e}"))?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "the compositor has no wlr-layer-shell".to_string())?;
    let shm = Shm::bind(&globals, &qh).map_err(|e| format!("wl_shm: {e}"))?;

    let surface = compositor.create_surface(&qh);
    let layer = layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some("morpheus-toast"), None);
    let (anchor, (mt, mr, mb, ml)) = placement(corner);
    layer.set_anchor(anchor);
    layer.set_margin(mt, mr, mb, ml);
    layer.set_size(t.size().x as u32, t.size().y as u32);
    layer.set_exclusive_zone(-1); // do not push other surfaces around
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    // An empty input region: every click and key goes through to the game.
    if let Ok(region) = Region::new(&compositor) {
        layer.wl_surface().set_input_region(Some(region.wl_region()));
    }
    layer.commit();

    let pool = SlotPool::new((t.size().x * t.size().y) as usize * 4 * 2, &shm).map_err(|e| format!("shared memory: {e}"))?;
    let mut app = App {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &qh),
        shm,
        pool,
        layer,
        render: SoftRenderer::new(),
        toast: t.clone(),
        total,
        scale: 1,
        configured: false,
        closed: false,
        started: None,
    };

    let began = Instant::now();
    let mut last_draw: Option<Instant> = None;
    loop {
        queue.dispatch_pending(&mut app).map_err(|e| format!("Wayland: {e}"))?;
        if app.closed {
            return Ok(());
        }
        if !app.configured && began.elapsed() > Duration::from_secs(3) {
            return Err("the compositor never configured the overlay surface".into());
        }
        if app.configured {
            if app.started.is_some_and(|s| s.elapsed() >= app.total) {
                return Ok(());
            }
            if last_draw.is_none_or(|l| l.elapsed() >= FRAME) {
                app.draw();
                last_draw = Some(Instant::now());
            }
        }
        queue.flush().map_err(|e| format!("Wayland: {e}"))?;
        if let Some(guard) = queue.prepare_read() {
            let mut pfd = libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
            let wait = last_draw.map(|l| FRAME.saturating_sub(l.elapsed())).unwrap_or(Duration::from_millis(50)).as_millis().max(1) as i32;
            // SAFETY: one valid pollfd, count 1.
            let n = unsafe { libc::poll(&mut pfd, 1, wait) };
            if n > 0 && pfd.revents & libc::POLLIN != 0 {
                guard.read().map_err(|e| format!("Wayland: {e}"))?;
            }
        }
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, new_factor: i32) {
        self.scale = new_factor.clamp(1, 4);
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.closed = true;
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, _: LayerSurfaceConfigure, _: u32) {
        self.configured = true;
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_layer!(App);
delegate_registry!(App);

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState];
}
