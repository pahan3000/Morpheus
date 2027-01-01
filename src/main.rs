mod achievements;
mod advanced;
mod autostart;
mod compat;
mod emuach;
mod compatmap;
mod cursor;
mod deps;
mod gpubooster;
mod drivesleep;
mod selfupdate;
mod exefind;
mod extras;
mod fps;
mod gpu;
mod limiter;
mod migrate;
mod goverlay;
mod dittosr;
mod hlx;
mod wiki;
mod hlxvk;
mod rcjit;
mod rcjitcfg;
mod retrosetup;
mod settings;
mod hotkey;
mod instance;
mod instant;
mod keys;
mod lact;
mod launch;
mod launchlog;
mod library;
mod localadd;
mod metadata;
mod mitig;
mod memo;
mod moddll;
mod monitors;
mod names;
mod notices;
mod notify;
mod toast;
mod toast_assets;
mod optiini;
mod options;
mod overlay;
mod ovfs;
mod pad;
mod padmouse;
mod perflog;
mod perfsys;
mod perfwait;
mod procs;
mod railitems;
mod recomp;
mod heroic;
mod retroach;
mod reshade;
mod retro;
mod shaderimport;
mod runner;
mod sgdb;
mod steam;
mod steamopts;
mod support;
mod ui;
mod updates;
mod vdf;
mod vkpatch;
mod vortex;
mod nativers;
mod appicon;
mod vulkan;
mod windows;
mod winstate;
mod hltb;
mod hltb_probe;
mod numlock;
mod cheattable;
mod celinux;
mod trainer;
mod trainercheats;
mod install;
mod favs;
mod filtering;
mod gameedit;
mod grouping;
mod shortcut;
mod wldnd;
mod sizes;
mod playtime;
mod links;
mod linkicons;
mod toastsoft;
mod toastwl;
mod tray;
mod emu;
mod emulators;
mod progress;

fn main() -> eframe::Result {
    // The program used to be called "lumen": move its settings, data and autostart entry over once.
    migrate::run();
    // `morpheus --toast <json>`: the achievement pop-up helper (see toast.rs); never opens the main window.
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("--toast") {
        return toast::run_helper(&args.next().unwrap_or_default());
    }
    // The autostart entry passes --minimized (Settings → Start Morpheus when I log in).
    let minimized = std::env::args().any(|a| a == "--minimized");
    // Only one Morpheus: a second start shows the running one (say it sits in the tray) and exits.
    let listener = match instance::claim(minimized) {
        instance::Claim::Other => return Ok(()),
        instance::Claim::First(l) => l,
    };
    windows::cleanup_stale_guard();
    std::thread::spawn(appicon::ensure);
    std::thread::spawn(|| reshade::Library::open().remove_seeded_presets());
    let ws = winstate::load();
    let mut vp = eframe::egui::ViewportBuilder::default()
        .with_inner_size([ws.w.max(760.0), ws.h.max(480.0)])
        .with_min_inner_size([760.0, 480.0])
        .with_decorations(false)
        .with_maximized(ws.maximized)
        .with_title("Morpheus")
        .with_app_id("morpheus");
    if let Ok(img) = image::load_from_memory(include_bytes!("assets/icon.png")) {
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        vp = vp.with_icon(eframe::egui::IconData { rgba: rgba.into_raw(), width: w, height: h });
    }
    if let (Some(x), Some(y)) = (ws.x, ws.y) {
        vp = vp.with_position([x, y]);
    }
    // No vsync: while a game covers Morpheus's window the compositor sends it (almost) no frame callbacks, and a vsynced
    // swap then blocks the whole UI thread, so the overlay's window was not taken away when the overlay closed
    // (the game's picture stayed frozen under it until a mouse click). Morpheus only draws on demand anyway.
    let options = eframe::NativeOptions { viewport: vp, vsync: false, ..Default::default() };
    let result = eframe::run_native(
        "Morpheus",
        options,
        Box::new(|cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            instance::serve(listener, cc.egui_ctx.clone());
            wldnd::start(cc);
            ui::install_fonts(&cc.egui_ctx);
            Ok(Box::new(ui::App::new(cc.egui_ctx.clone(), minimized)))
        }),
    );
    // Quitting with the overlay up must not leave the panels invisible.
    windows::release_overlay();
    result
}
