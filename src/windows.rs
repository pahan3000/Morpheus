//! Minimizing and restoring a game's windows when it is suspended / resumed.
//!
//! A frozen game can't minimize itself, so the window manager has to do it. Two ways, tried in order:
//!
//! 1. **KDE Plasma (Wayland or X11):** a tiny KWin script, loaded and run through KWin's own D-Bus
//!    scripting interface with `gdbus` (part of GLib, always there). It finds the game's windows by
//!    PID, so nothing extra has to be installed. This is the one that works on Wayland.
//! 2. **X11 / XWayland:** `xdotool`. Proton games run under XWayland by default, so this also covers
//!    GNOME and most other Wayland desktops, as long as `xdotool` is installed.
//!
//! Nothing here can know for sure that a window moved (KWin scripts report nothing back), so the
//! result says which method *accepted* the request, and an error says what is missing.

use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Window ids xdotool minimized, per game, so resume can bring back exactly those.
fn remembered() -> &'static Mutex<HashMap<String, Vec<String>>> {
    static M: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

fn is_kde() -> bool {
    let var = |k: &str| std::env::var(k).unwrap_or_default().to_ascii_uppercase();
    var("XDG_CURRENT_DESKTOP").contains("KDE") || var("XDG_SESSION_DESKTOP").contains("KDE") || std::env::var_os("KDE_FULL_SESSION").is_some()
}

// ---------------------------------------------------------------- KWin

/// The KWin script that minimizes (or restores and focuses) every window owned by one of `pids`.
/// Works with KWin 5 (`clientList`, `activeClient`) and KWin 6 (`windowList`, `activeWindow`).
pub fn kwin_script(pids: &[u32], minimize: bool) -> String {
    let list = pids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    let action = if minimize {
        "w.minimized = true;"
    } else {
        "w.minimized = false; var sc = (w.fullScreen ? 1e9 : 0) + w.width * w.height; print(\"morpheus-overlay: restore candidate \" + w.resourceClass + \" / \" + w.caption + \" pid=\" + w.pid + \" score=\" + sc); if (sc >= lastScore) { last = w; lastScore = sc; }"
    };
    let focus = if minimize {
        ""
    } else {
        "if (last) { if (typeof workspace.activeWindow !== \"undefined\") { workspace.activeWindow = last; } else { workspace.activeClient = last; } print(\"morpheus-overlay: gave the focus to \" + last.resourceClass + \" / \" + last.caption + \" pid=\" + last.pid); } else { print(\"morpheus-overlay: no game window to give the focus to\"); }"
    };
    format!(
        "(function () {{\n  var pids = [{list}];\n  var last = null;\n  var lastScore = -1;\n  var all = (typeof workspace.windowList === \"function\") ? workspace.windowList() : workspace.clientList();\n  for (var i = 0; i < all.length; i++) {{\n    var w = all[i];\n    if (pids.indexOf(w.pid) < 0) {{ continue; }}\n    if (w.desktopWindow || w.dock) {{ continue; }}\n    {action}\n  }}\n  {focus}\n}})();\n"
    )
}

/// After a resume a fullscreen / borderless game can come back with the panel on top of it until its fullscreen
/// is switched off and on again, so do that once the thawed game has had a moment to react.
fn refullscreen_later(pids: &[u32]) {
    // The second pass only acts if the thawed game has dropped out of fullscreen since the first.
    let passes = [(600, refullscreen_script(pids, true)), (1500, refullscreen_script(pids, false))];
    std::thread::spawn(move || {
        for (wait, js) in passes {
            std::thread::sleep(Duration::from_millis(wait));
            if let Err(e) = kwin_run(&js) {
                crate::advanced::overlay_log(&format!("resume: could not re-apply fullscreen: {e}"));
            }
        }
    });
}

fn refullscreen_script(pids: &[u32], toggle: bool) -> String {
    let list = pid_list(pids);
    format!(
        r#"(function () {{
  var pids = [{list}];
  var all = (typeof workspace.windowList === "function") ? workspace.windowList() : workspace.clientList();
  var best = null, size = 0;
  for (var i = 0; i < all.length; i++) {{
    var w = all[i];
    if (pids.indexOf(w.pid) < 0 || w.desktopWindow || w.dock) {{ continue; }}
    if (w.width * w.height >= size) {{ best = w; size = w.width * w.height; }}
  }}
  if (!best || best.minimized) {{ return; }}
  var a = workspace.clientArea(KWin.FullScreenArea, best);
  // A game that fell out of fullscreen comes back a little smaller than the screen; a real window is much smaller.
  if (!best.fullScreen && (best.width < a.width * 0.9 || best.height < a.height * 0.9)) {{ return; }}
  if (best.fullScreen && !{toggle}) {{ return; }}
  best.fullScreen = false;
  best.fullScreen = true;
  if (typeof workspace.activeWindow !== "undefined") {{ workspace.activeWindow = best; }} else {{ workspace.activeClient = best; }}
  print("morpheus-overlay: re-applied fullscreen to " + best.resourceClass);
}})();"#
    )
}

/// The script id out of `gdbus call` output such as `(5,)` or `(int32 5,)`.
pub fn parse_script_id(out: &str) -> Option<i32> {
    let inner = out.trim().trim_start_matches('(');
    let first = inner.split(',').next()?.trim();
    let num = first.rsplit(' ').next()?.trim();
    num.parse().ok()
}

fn gdbus(args: &[&str]) -> Result<String, String> {
    let out = Command::new("gdbus")
        .args(["call", "--session", "--timeout", "3"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "gdbus isn't installed".to_string() } else { e.to_string() })?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn kwin_run(js: &str) -> Result<(), String> {
    static N: AtomicU32 = AtomicU32::new(0);
    let name = format!("morpheus-window-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
    let path = std::env::temp_dir().join(format!("{name}.js"));
    std::fs::write(&path, js).map_err(|e| format!("can't write the KWin script: {e}"))?;
    let path_s = path.to_string_lossy().into_owned();
    let result = (|| {
        let out = gdbus(&["--dest", "org.kde.KWin", "--object-path", "/Scripting", "--method", "org.kde.kwin.Scripting.loadScript", &path_s, &name])?;
        let id = parse_script_id(&out).filter(|i| *i >= 0).ok_or_else(|| "KWin did not accept the script".to_string())?;
        // Plasma 6 puts the script at /Scripting/Script<id>, Plasma 5 at /<id>.
        let run = |obj: String| gdbus(&["--dest", "org.kde.KWin", "--object-path", &obj, "--method", "org.kde.kwin.Script.run"]);
        let ran = run(format!("/Scripting/Script{id}")).or_else(|_| run(format!("/{id}")));
        std::thread::sleep(Duration::from_millis(60));
        let _ = gdbus(&["--dest", "org.kde.KWin", "--object-path", "/Scripting", "--method", "org.kde.kwin.Scripting.unloadScript", &name]);
        ran.map(|_| ())
    })();
    let _ = std::fs::remove_file(&path);
    result
}

/// Set when the overlay closes because "Show Morpheus" was pressed: Morpheus keeps the focus then.
pub static KEEP_FOCUS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const GUARD: &str = "morpheus-overlay-guard";

/// Counts overlay openings, so a late clean-up never touches an overlay that was opened again meanwhile.
static OVERLAY_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The KWin script that takes a leftover overlay window away: not above anything, not fullscreen, then closed.
/// A window that stays up after the overlay closed covers the game (its picture looks frozen while the sound goes on).
const REAP_OVERLAY: &str = r#"(function () {
  var all = (typeof workspace.windowList === "function") ? workspace.windowList() : workspace.clientList();
  var n = 0;
  for (var i = 0; i < all.length; i++) {
    var w = all[i];
    try {
      if (!(w.caption === "Morpheus overlay" || w.resourceClass === "morpheus-overlay" || w.desktopFileName === "morpheus-overlay")) { continue; }
      w.opacity = 0; w.keepAbove = false; w.fullScreen = false; w.minimized = true;
      n++;
    } catch (e) { print("morpheus-overlay: could not remove the overlay window: " + e); }
  }
  if (n > 0) { print("morpheus-overlay: removed " + n + " leftover overlay window(s)"); }
})();
"#;

/// A little after the overlay closed: if its window is still on screen (the window did not get the frame that removes
/// it), KWin removes it, and the game gets the focus again. Does nothing when the overlay was opened again meanwhile.
fn reap_overlay_later(generation: u64, pids: Vec<u32>, refocus: bool) {
    std::thread::spawn(move || {
        for wait in [30u64, 150, 350, 700] {
            std::thread::sleep(Duration::from_millis(wait));
            if OVERLAY_UP.load(Ordering::Relaxed) || OVERLAY_GEN.load(Ordering::Relaxed) != generation {
                return;
            }
            if kwin_run(REAP_OVERLAY).is_ok() && refocus && !pids.is_empty() {
                let _ = kwin_run(&kwin_script(&pids, false));
            }
        }
    });
}

/// The in-game overlay is up: the focus watcher must leave the focus alone.
static OVERLAY_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The person deliberately brought Morpheus forward (hotkey / Guide button): the focus watcher gives up
/// until the next game starts, so it never fights them.
pub static USER_WANTS_MORPHEUS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Hides Morpheus's main window into the tray (KWin only): minimized and left out of the taskbar and Alt+Tab,
/// or the reverse. Returns false when this is not KDE, so the caller has to do it another way.
pub fn set_morpheus_hidden(hidden: bool) -> bool {
    if !is_kde() {
        return false;
    }
    let pid = std::process::id();
    let act = if hidden { "" } else { "workspace.activeWindow !== undefined ? (workspace.activeWindow = w) : (workspace.activeClient = w);" };
    let js = format!(
        "var l = workspace.windowList ? workspace.windowList() : workspace.clientList();\n\
         for (var i = 0; i < l.length; i++) {{ var w = l[i];\n\
         if (w.pid != {pid} || String(w.resourceClass).toLowerCase() != 'morpheus') continue;\n\
         w.skipTaskbar = {hidden}; w.skipSwitcher = {hidden}; w.skipPager = {hidden}; w.minimized = {hidden}; {act} }}\n"
    );
    std::thread::spawn(move || {
        if let Err(e) = kwin_run(&js) {
            eprintln!("morpheus: tray: {e}");
        }
    });
    true
}

fn pid_list(pids: &[u32]) -> String {
    pids.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
}

/// Puts Morpheus's in-game overlay window (caption "Morpheus overlay") over the WHOLE screen, panels included,
/// above everything and out of the taskbar. The window is made truly fullscreen (`w.fullScreen = true` plus
/// `KWin.FullScreenArea`): the maximize area stops at the taskbar, which is why the Plasma panel stayed
/// visible under the overlay. The window is found by its caption OR its app id (`morpheus-overlay`), so it is
/// placed even when the caption is not what was asked for.
///
/// Two ways, like the Playnite extension:
/// * `aside == false` (borderless / windowed games): the overlay becomes the active window so a fullscreen
///   game drops out of KWin's top layer, and a guard script keeps the game's windows from minimizing or
///   leaving fullscreen while the overlay is up.
/// * `aside == true` (exclusive-fullscreen games): no guard. The game is minimized (Alt+Tab), the overlay is
///   made truly fullscreen over an opaque backdrop, and `end_overlay` brings the game back.
///
/// KDE only for the placement (Wayland or X11); the minimizing also works through xdotool elsewhere.
pub fn raise_overlay(pids: &[u32], aside: bool) {
    OVERLAY_UP.store(true, Ordering::Relaxed);
    OVERLAY_GEN.fetch_add(1, Ordering::Relaxed);
    let kde = is_kde();
    crate::advanced::overlay_log(&format!("raise: kde={kde} aside={aside} pids={}", pid_list(pids)));
    if !kde && !aside {
        crate::advanced::overlay_log("raise: not KDE and not stepping aside, so nothing places the window (the window manager decides)");
        return;
    }
    let list = pid_list(pids);
    let pids = pids.to_vec();
    // Only the translucent overlay needs it: a game stepped aside sits under an opaque, fullscreen overlay.
    let hide_panels = !aside && hide_panels_wanted();
    // The guard goes in first, and on the caller's thread: the overlay window is created right after this returns,
    // and a panel that is not hidden yet shows for a moment. It stays loaded until `end_overlay`.
    if kde {
        let _ = kwin_run_keep(&guard_script(&list, hide_panels), GUARD);
        std::thread::sleep(Duration::from_millis(30)); // KWin runs a started script asynchronously
    }
    std::thread::spawn(move || {
        if kde {
            // The overlay may have been closed while the guard was still loading (a quick open / close): its
            // `end_overlay` then unloaded nothing, and this guard would stay in KWin for good, forcing the game's
            // windows to stay as they were and the panel hidden until KWin restarts (it also kept the compositor
            // from tearing / direct scanout). Take it out again.
            if !OVERLAY_UP.load(Ordering::Relaxed) {
                let _ = gdbus(&["--dest", "org.kde.KWin", "--object-path", "/Scripting", "--method", "org.kde.kwin.Scripting.unloadScript", GUARD]);
                let _ = kwin_run(PANELS_BACK);
                return;
            }
        }
        if aside && !kde {
            // Step the game aside first; it needs a moment to leave exclusive mode. (On KDE the game is not
            // minimized: no minimize animation, the opaque fullscreen overlay just covers it, like Steam's.)
            std::thread::sleep(Duration::from_millis(150));
            let _ = minimize(ASIDE_KEY, &pids);
        }
        if !kde {
            return;
        }
        // Both modes: fullscreen is what hides the panel / taskbar.
        let full = "w.fullScreen = true;";
        let js_for = |dump: bool| format!(
            r#"(function () {{
  var all = (typeof workspace.windowList === "function") ? workspace.windowList() : workspace.clientList();
  for (var i = 0; i < all.length; i++) {{
    var w = all[i];
    var mine = w.caption === "Morpheus overlay" || w.resourceClass === "morpheus-overlay" || w.desktopFileName === "morpheus-overlay";
    if (!mine) {{ continue; }}
    w.minimized = false; w.opacity = 1;
    w.keepAbove = true; w.skipTaskbar = true; w.skipPager = true; w.skipSwitcher = true; w.noBorder = true;
    {full}
    var a = workspace.clientArea(KWin.FullScreenArea, w);
    w.frameGeometry = {{ x: a.x, y: a.y, width: a.width, height: a.height }};
    if (typeof workspace.activeWindow !== "undefined") {{ workspace.activeWindow = w; }} else {{ workspace.activeClient = w; }}
    var act = (typeof workspace.activeWindow !== "undefined") ? workspace.activeWindow : workspace.activeClient;
    print("morpheus-overlay: fullScreen=" + w.fullScreen + " keepAbove=" + w.keepAbove + " active=" + (act === w) + " activeIs=" + (act ? act.resourceClass + "/" + act.caption : "none") + " geom=" + w.x + "," + w.y + " " + w.width + "x" + w.height + " area=" + a.width + "x" + a.height);
  }}
  if ({dump}) {{
    var pl = [{list}];
    for (var j = 0; j < all.length; j++) {{
      var x = all[j];
      try {{
        if (!(x.dock || pl.indexOf(x.pid) >= 0 || x.caption === "Morpheus overlay" || x.resourceClass === "morpheus-overlay")) {{ continue; }}
        print("morpheus-overlay: win " + (x.dock ? "DOCK " : "") + x.resourceClass + " / " + x.caption + " pid=" + x.pid + " fs=" + x.fullScreen + " above=" + x.keepAbove + " below=" + x.keepBelow + " active=" + x.active + " min=" + x.minimized + " opacity=" + x.opacity + " geom=" + x.x + "," + x.y + " " + x.width + "x" + x.height);
      }} catch (err) {{ print("morpheus-overlay: win dump failed: " + err); }}
    }}
  }}
}})();"#
        );
        let passes = [250u64, 600, 900, 1400, 2200];
        for (n, ms) in passes.iter().enumerate() {
            std::thread::sleep(Duration::from_millis(*ms));
            if !OVERLAY_UP.load(Ordering::Relaxed) {
                return; // closed meanwhile: don't place / focus a window that is gone
            }
            // the window list is dumped on the first and the last pass only: the rest would just repeat it
            if let Err(e) = kwin_run(&js_for(n == 0 || n == passes.len() - 1)) {
                crate::advanced::overlay_log(&format!("placement pass {n} failed: {e}"));
            }
        }
        std::thread::sleep(Duration::from_millis(400));
        crate::advanced::overlay_log_kwin(20);
    });
}

/// The guard script (see `raise_overlay`). `hide_panels`: the Plasma panels are made fully transparent while the
/// overlay is up (translucent overlay over a borderless game), and restored when the overlay's window goes.
fn guard_script(list: &str, hide_panels: bool) -> String {
    let hide = hide_panels;
    format!(
        r#"(function () {{
  var pids = [{list}];
  var all = (typeof workspace.windowList === "function") ? workspace.windowList() : workspace.clientList();
  all.forEach(function (g) {{
    if (pids.indexOf(g.pid) < 0 || g.desktopWindow || g.dock || g.caption === "Morpheus overlay") {{ return; }}
    var wasFull = g.fullScreen === true;
    g.minimizedChanged.connect(function () {{ if (g.minimized) {{ g.minimized = false; }} }});
    g.fullScreenChanged.connect(function () {{ if (wasFull && !g.fullScreen) {{ g.fullScreen = true; }} }});
  }});
  // A translucent overlay over a borderless game: the Plasma panel is drawn UNDER it and shows through the dimming
  // (a fullscreen game covers the panel while it is the active window; once the overlay is active the game falls out
  // of KWin's top layer and the panel is back). Layering can't fix that, so the panels are made fully transparent
  // while the overlay is up and brought back when its window goes (or by `end_overlay`, see PANELS_BACK).
  var hidePanels = {hide};
  var hidden = [];
  all.forEach(function (o) {{ if (o.caption === "Morpheus overlay" || o.resourceClass === "morpheus-overlay") {{ o.opacity = 1; o.minimized = false; }} }});
  function isOverlay(o) {{ return o && (o.caption === "Morpheus overlay" || o.resourceClass === "morpheus-overlay" || o.desktopFileName === "morpheus-overlay"); }}
  function panelsBack() {{
    hidden.forEach(function (d) {{ try {{ if (d.opacity === 0) {{ d.opacity = 1; }} }} catch (e) {{}} }});
    hidden = [];
  }}
  if (hidePanels) {{
    all.forEach(function (d) {{
      try {{ if (d.dock && d.opacity !== 0) {{ d.opacity = 0; hidden.push(d); }} }} catch (e) {{ print("morpheus-overlay: could not hide a panel: " + e); }}
    }});
    print("morpheus-overlay: hid " + hidden.length + " panel window(s) while the overlay is up");
    var gone = workspace.windowRemoved || workspace.clientRemoved;
    if (gone) {{ gone.connect(function (o) {{ if (isOverlay(o)) {{ panelsBack(); }} }}); }}
  }}
  // The overlay is placed the moment KWin creates its window, not after the first timer: until then it is an
  // ordinary unfocused window and the panel is drawn over it (Wayland shows that most).
  var added = workspace.windowAdded || workspace.clientAdded;
  if (added) {{
    added.connect(function (o) {{
      if (!(o.caption === "Morpheus overlay" || o.resourceClass === "morpheus-overlay" || o.desktopFileName === "morpheus-overlay")) {{ return; }}
      o.minimized = false; o.opacity = 1;
      o.keepAbove = true; o.skipTaskbar = true; o.skipPager = true; o.skipSwitcher = true; o.noBorder = true;
      o.fullScreen = true;
      if (typeof workspace.activeWindow !== "undefined") {{ workspace.activeWindow = o; }} else {{ workspace.activeClient = o; }}
      print("morpheus-overlay: placed at creation");
    }});
  }}
  // While the overlay opens something else (a trainer, a splash) can grab the focus; a fullscreen window that is
  // not the active one falls back under the panel. For the first seconds the overlay takes the focus back.
  var t0 = Date.now();
  var sig = workspace.windowActivated || workspace.clientActivated;
  if (sig) {{
    sig.connect(function (a) {{
      if (Date.now() - t0 > 3000) {{ return; }}
      var l = (typeof workspace.windowList === "function") ? workspace.windowList() : workspace.clientList();
      var ov = null;
      for (var i = 0; i < l.length; i++) {{
        if (l[i].caption === "Morpheus overlay" || l[i].resourceClass === "morpheus-overlay" || l[i].desktopFileName === "morpheus-overlay") {{ ov = l[i]; }}
      }}
      if (!ov || a === ov) {{ return; }}
      if (typeof workspace.activeWindow !== "undefined") {{ workspace.activeWindow = ov; }} else {{ workspace.activeClient = ov; }}
    }});
  }}
}})();"#
    )
}

/// Brings back the panels `guard_script` made transparent (a dock whose opacity is exactly 0; nothing else is
/// touched). Run when the overlay closes, whatever else happened to the guard.
const PANELS_BACK: &str = r#"(function () {
  var all = (typeof workspace.windowList === "function") ? workspace.windowList() : workspace.clientList();
  for (var i = 0; i < all.length; i++) {
    var d = all[i];
    try { if (d.dock && d.opacity === 0) { d.opacity = 1; } } catch (e) {}
  }
})();
"#;

/// Takes the overlay's hold on the desktop away without waiting for Morpheus to draw another frame: the guard is
/// unloaded, a window still up is removed and the panels are made visible again. `end_overlay` only runs from the UI,
/// and a covered or hidden window may get no frame for a long time (the taskbar stayed invisible after a suspend).
/// Blocks until KWin has the requests. Does nothing outside KDE.
pub fn release_overlay() {
    if !is_kde() {
        return;
    }
    let was_up = OVERLAY_UP.swap(false, Ordering::Relaxed);
    let _ = gdbus(&["--dest", "org.kde.KWin", "--object-path", "/Scripting", "--method", "org.kde.kwin.Scripting.unloadScript", GUARD]);
    if was_up {
        let _ = kwin_run(REAP_OVERLAY);
    }
    if let Err(e) = kwin_run(PANELS_BACK) {
        crate::advanced::overlay_log(&format!("bringing the panel back failed: {e}"));
    }
}

/// Puts the panels back unless the overlay is up right now (then closing it does that).
pub fn restore_panels_if_idle() {
    if is_kde() && !OVERLAY_UP.load(Ordering::Relaxed) {
        let _ = kwin_run(PANELS_BACK);
    }
}

/// Whether the overlay hides the Plasma panel while it is up over a borderless / windowed game (the default).
/// `MORPHEUS_OVERLAY_KEEP_PANEL=1` leaves the panel alone.
fn hide_panels_wanted() -> bool {
    !std::env::var("MORPHEUS_OVERLAY_KEEP_PANEL").is_ok_and(|v| !v.is_empty() && v != "0")
}

/// Startup: takes out a guard script and a hidden panel an earlier run left in KWin (a crash, or a quick open / close
/// that raced). Does nothing outside KDE.
pub fn cleanup_stale_guard() {
    if !is_kde() {
        return;
    }
    std::thread::spawn(|| {
        let _ = gdbus(&["--dest", "org.kde.KWin", "--object-path", "/Scripting", "--method", "org.kde.kwin.Scripting.unloadScript", GUARD]);
        let _ = kwin_run(PANELS_BACK);
    });
}

/// Key under which xdotool remembers the windows it minimized for the overlay.
const ASIDE_KEY: &str = "morpheus-overlay";

/// The overlay closed. Stepped aside: bring the game back (when `restore`). Otherwise drop the guard and give
/// the game its focus back. Either way nothing is touched when "Show Morpheus" was pressed (Morpheus keeps the focus).
pub fn end_overlay(pids: &[u32], aside: bool, restore: bool) {
    OVERLAY_UP.store(false, Ordering::Relaxed);
    let keep = KEEP_FOCUS.swap(false, Ordering::Relaxed);
    let pids = pids.to_vec();
    if is_kde() {
        reap_overlay_later(OVERLAY_GEN.load(Ordering::Relaxed), pids.clone(), !keep);
    }
    crate::advanced::overlay_log(&format!(
        "---- overlay closes: aside={aside} restore_setting={restore} leave_focus_alone={keep} pids={}",
        pid_list(&pids)
    ));
    if aside && !is_kde() {
        if !keep && restore && !pids.is_empty() {
            std::thread::spawn(move || {
                let _ = self::restore(ASIDE_KEY, &pids);
            });
        }
        return;
    }
    if !is_kde() {
        return;
    }
    std::thread::spawn(move || {
        let _ = gdbus(&["--dest", "org.kde.KWin", "--object-path", "/Scripting", "--method", "org.kde.kwin.Scripting.unloadScript", GUARD]);
        let to_game = !keep && !pids.is_empty();
        if to_game {
            if let Err(e) = kwin_run(&kwin_script(&pids, false)) {
                crate::advanced::overlay_log(&format!("giving the focus back failed: {e}"));
            }
        } else {
            crate::advanced::overlay_log("focus left alone (Show Morpheus, Alt+Tab, friends list or the game ended)");
        }
        // The panel comes back only once the game covers it again, so it doesn't flash up: the overlay's empty
        // window is still there for a moment (see `blank_overlay`). Switching away shows it at once.
        if to_game {
            std::thread::sleep(Duration::from_millis(800));
        }
        // Opened again meanwhile: the panel stays hidden, the next close brings it back.
        if !OVERLAY_UP.load(Ordering::Relaxed) {
            if let Err(e) = kwin_run(PANELS_BACK) {
                crate::advanced::overlay_log(&format!("bringing the panel back failed: {e}"));
            }
        }
        std::thread::sleep(Duration::from_millis(700));
        crate::advanced::overlay_log_kwin(8);
    });
}

/// Like `kwin_run`, but the script stays loaded under `name` (until it is unloaded by that name).
fn kwin_run_keep(js: &str, name: &str) -> Result<(), String> {
    let _ = gdbus(&["--dest", "org.kde.KWin", "--object-path", "/Scripting", "--method", "org.kde.kwin.Scripting.unloadScript", name]);
    let path = std::env::temp_dir().join(format!("{name}-{}.js", std::process::id()));
    std::fs::write(&path, js).map_err(|e| format!("can't write the KWin script: {e}"))?;
    let path_s = path.to_string_lossy().into_owned();
    let out = gdbus(&["--dest", "org.kde.KWin", "--object-path", "/Scripting", "--method", "org.kde.kwin.Scripting.loadScript", &path_s, name])?;
    let id = parse_script_id(&out).filter(|i| *i >= 0).ok_or_else(|| "KWin did not accept the script".to_string())?;
    let run = |obj: String| gdbus(&["--dest", "org.kde.KWin", "--object-path", &obj, "--method", "org.kde.kwin.Script.run"]);
    let ran = run(format!("/Scripting/Script{id}")).or_else(|_| run(format!("/{id}")));
    std::thread::sleep(Duration::from_millis(60));
    let _ = std::fs::remove_file(&path);
    ran.map(|_| ())
}

// ---------------------------------------------------------------- xdotool

fn xdotool(args: &[&str]) -> Result<String, String> {
    let out = Command::new("xdotool")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "xdotool isn't installed".to_string() } else { e.to_string() })?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn xdotool_minimize(key: &str, pids: &[u32]) -> Result<(), String> {
    let mut ids: Vec<String> = Vec::new();
    for p in pids {
        for id in xdotool(&["search", "--onlyvisible", "--pid", &p.to_string()])?.split_whitespace() {
            if !ids.iter().any(|i| i == id) {
                ids.push(id.to_string());
            }
        }
    }
    if ids.is_empty() {
        return Err("xdotool found no visible window for the game".into());
    }
    for id in &ids {
        let _ = xdotool(&["windowminimize", id]);
    }
    remembered().lock().unwrap().insert(key.to_string(), ids);
    Ok(())
}

fn xdotool_restore(key: &str, pids: &[u32]) -> Result<(), String> {
    let mut ids = remembered().lock().unwrap().remove(key).unwrap_or_default();
    if ids.is_empty() {
        // Minimized by something else: any window of the game will do.
        for p in pids {
            ids.extend(xdotool(&["search", "--onlyvisible", "--pid", &p.to_string()])?.split_whitespace().map(String::from));
        }
        if ids.is_empty() {
            for p in pids {
                ids.extend(xdotool(&["search", "--pid", &p.to_string()])?.split_whitespace().map(String::from));
            }
        }
    }
    if ids.is_empty() {
        return Err("xdotool found no window for the game".into());
    }
    for id in &ids {
        let _ = xdotool(&["windowactivate", id]);
    }
    Ok(())
}

// ---------------------------------------------------------------- public

const NOTHING: &str = "install xdotool (or use KDE Plasma) so Morpheus can minimize windows";

/// Minimizes the windows of the game's processes. Returns the method that took the request.
pub fn minimize(key: &str, pids: &[u32]) -> Result<&'static str, String> {
    run(key, pids, true)
}

/// Brings the windows back (and focuses the game).
pub fn restore(key: &str, pids: &[u32]) -> Result<&'static str, String> {
    run(key, pids, false)
}

fn run(key: &str, pids: &[u32], minimize: bool) -> Result<&'static str, String> {
    if pids.is_empty() {
        return Err("no game process to find windows for".into());
    }
    let mut errors: Vec<String> = Vec::new();
    if is_kde() {
        match kwin_run(&kwin_script(pids, minimize)) {
            Ok(()) => {
                if !minimize {
                    refullscreen_later(pids);
                }
                return Ok("KWin");
            }
            Err(e) => errors.push(format!("KWin: {e}")),
        }
    }
    match if minimize { xdotool_minimize(key, pids) } else { xdotool_restore(key, pids) } {
        Ok(()) => Ok("xdotool"),
        Err(e) => {
            errors.push(e);
            // Nothing but "not installed" went wrong: give the one helpful instruction.
            if errors.iter().all(|e| e.contains("isn't installed") || e.starts_with("KWin")) && errors.iter().any(|e| e.contains("xdotool isn't installed")) && !is_kde() {
                Err(NOTHING.to_string())
            } else {
                Err(errors.join("; "))
            }
        }
    }
}



// ---------------------------------------------------------------- game focus

/// The KWin script that gives the focus to the game's window. It only acts when the game is not
/// already the active window, and it only takes the focus from something the person did not choose:
/// nothing, Morpheus itself, or (with `from_any`, during the first seconds after the start) anything,
/// which covers a launcher / splash / Steam window that grabbed the focus first.
/// The game's window is found by process id, or by window class (`steam_app_<id>` for Steam games, which
/// Proton names that way) when the window reports another pid.
pub fn kwin_focus_script(pids: &[u32], classes: &[String], morpheus_pid: u32, from_any: bool) -> String {
    let list = pid_list(pids);
    let cls = classes.iter().map(|c| format!("{:?}", c.to_ascii_lowercase())).collect::<Vec<_>>().join(",");
    format!(
        r#"(function () {{
  var pids = [{list}];
  var classes = [{cls}];
  var morpheus = {morpheus_pid};
  var fromAny = {from_any};
  var all = (typeof workspace.windowList === "function") ? workspace.windowList() : workspace.clientList();
  function overlay(w) {{ return w.caption === "Morpheus overlay" || w.resourceClass === "morpheus-overlay" || w.desktopFileName === "morpheus-overlay"; }}
  function isGame(w) {{
    if (!w || w.desktopWindow || w.dock || w.specialWindow || overlay(w)) {{ return false; }}
    if (pids.indexOf(w.pid) >= 0) {{ return true; }}
    var c = String(w.resourceClass || "").toLowerCase();
    return classes.length > 0 && classes.indexOf(c) >= 0;
  }}
  var act = (typeof workspace.activeWindow !== "undefined") ? workspace.activeWindow : workspace.activeClient;
  if (act && (isGame(act) || overlay(act))) {{ return; }}
  if (act && !fromAny && act.pid !== morpheus && !act.desktopWindow && !act.dock) {{ return; }}
  var best = null, bestScore = -1;
  for (var i = 0; i < all.length; i++) {{
    var w = all[i];
    if (!isGame(w) || w.skipTaskbar === true && !w.fullScreen) {{ continue; }}
    var score = (w.fullScreen ? 1e9 : 0) + w.width * w.height;
    if (score > bestScore) {{ best = w; bestScore = score; }}
  }}
  if (!best) {{ return; }}
  best.minimized = false;
  if (typeof workspace.activeWindow !== "undefined") {{ workspace.activeWindow = best; }} else {{ workspace.activeClient = best; }}
}})();
"#
    )
}

/// One attempt to give the game the focus. Returns the method that took the request (nothing is
/// reported back by the window manager, so this is "asked", not "done").
fn focus_game_once(pids: &[u32], classes: &[String], from_any: bool) -> Option<&'static str> {
    if pids.is_empty() {
        return None;
    }
    if is_kde() && kwin_run(&kwin_focus_script(pids, classes, std::process::id(), from_any)).is_ok() {
        return Some("KWin");
    }
    // X11 / XWayland (also GNOME on Xorg): activate the game's biggest visible window.
    if game_in_front(pids) == Some(true) {
        return Some("xdotool");
    }
    if !crate::launch::find_in_path("xdotool").is_some() {
        return None;
    }
    let mut ids: Vec<String> = Vec::new();
    for p in pids {
        if let Ok(out) = xdotool(&["search", "--onlyvisible", "--pid", &p.to_string()]) {
            ids.extend(out.split_whitespace().map(String::from));
        }
    }
    // The last id is the newest window (the real one after a splash screen).
    let id = ids.last()?;
    let _ = xdotool(&["windowactivate", id]);
    let _ = xdotool(&["windowfocus", id]);
    Some("xdotool")
}

/// Games that already have a focus watcher running (by key).
fn watched() -> &'static Mutex<std::collections::HashSet<String>> {
    static M: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// The window classes a game's window can have: Proton names Steam games' windows `steam_app_<id>`.
pub fn focus_classes(key: &str) -> Vec<String> {
    match key.strip_prefix("steam:") {
        Some(id) if !id.is_empty() => vec![format!("steam_app_{id}")],
        _ => Vec::new(),
    }
}

/// Called with every poll of the running games: the first time a game shows up, a background watcher starts
/// handing the focus to its window. Without it the game can start behind Morpheus (or behind a launcher / splash
/// window), unfocused, and on KDE an unfocused game is not unredirected by the compositor: it runs badly until
/// something (Alt+Tab) gives it the focus. `enabled` = the `focus_game` setting.
pub fn watch_game_focus(live: &[String], enabled: bool) {
    let mut set = watched().lock().unwrap();
    // A game that has quit is forgotten, so its next start gets its one nudge. A game that is still running stays
    // in the set even after its watcher has finished: the watcher runs once per start, never again.
    set.retain(|k| live.contains(k));
    if !enabled {
        return;
    }
    for key in live {
        if set.insert(key.clone()) {
            let key = key.clone();
            std::thread::spawn(move || focus_watcher(&key));
        }
    }
}

/// A short, one-shot nudge: for at most 20 seconds after the game starts, hand its window the focus until it has
/// been in front for a few checks in a row, then stop for good. It also stops the moment the game was in front and
/// no longer is (you Alt+Tabbed away), so it can never fight you for the focus afterwards.
fn focus_watcher(key: &str) {
    let started = std::time::Instant::now();
    let classes = focus_classes(key);
    let mut gone = 0u32;
    let mut in_front = 0u32;
    let mut seen_front = false;
    let mut logged = false;
    while started.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(1000));
        let (pids, _) = crate::procs::game_pids_split(key);
        if pids.is_empty() {
            gone += 1;
            if gone >= 5 {
                return;
            }
            continue;
        }
        gone = 0;
        if OVERLAY_UP.load(Ordering::Relaxed) {
            return; // the overlay is the person's choice: leave it alone
        }
        match game_in_front(&pids) {
            Some(true) => {
                seen_front = true;
                in_front += 1;
                if in_front >= 3 {
                    return; // the game has the focus: done, for good
                }
                continue;
            }
            Some(false) if seen_front => return, // the person moved away from the game: never take it back
            _ => {}
        }
        let from_any = started.elapsed() < Duration::from_secs(8);
        let how = focus_game_once(&pids, &classes, from_any);
        crate::advanced::perf_log(&format!("[{key}] Morpheus focus nudge ({}): {}", if from_any { "from any window" } else { "only from Morpheus / nothing" }, how.unwrap_or("no way to ask")));
        if !logged {
            logged = true;
            crate::advanced::overlay_log(&format!("focus game {key}: {}", how.unwrap_or("no way to ask")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_script_lists_pids_classes_and_mode() {
        let m = kwin_focus_script(&[12, 345], &["Steam_App_7".to_string()], 99, true);
        assert!(m.contains("var pids = [12,345];"));
        assert!(m.contains("\"steam_app_7\""));
        assert!(m.contains("var morpheus = 99;"));
        assert!(m.contains("var fromAny = true;"));
        assert!(m.contains("activeWindow") && m.contains("activeClient"));
        assert!(kwin_focus_script(&[1], &[], 2, false).contains("var fromAny = false;"));
    }

    #[test]
    fn script_lists_the_pids_and_picks_the_action() {
        let m = kwin_script(&[12, 345], true);
        assert!(m.contains("var pids = [12,345];"));
        assert!(m.contains("w.minimized = true;"));
        assert!(!m.contains("minimized = false"));
        let r = kwin_script(&[7], false);
        assert!(r.contains("w.minimized = false;") && r.contains("last = w;") && r.contains("var lastScore"));
        assert!(r.contains("activeWindow"));
        assert!(r.contains("activeClient"));
    }

    #[test]
    fn guard_hides_the_panels_only_when_asked() {
        let on = guard_script("1,2", true);
        assert!(on.contains("var pids = [1,2];"));
        assert!(on.contains("var hidePanels = true;"));
        assert!(on.contains("d.opacity = 0") && on.contains("d.opacity = 1"));
        assert!(guard_script("1", false).contains("var hidePanels = false;"));
        assert!(PANELS_BACK.contains("d.dock") && PANELS_BACK.contains("d.opacity === 0"));
    }

    #[test]
    fn gdbus_ids_parse() {
        assert_eq!(parse_script_id("(5,)\n"), Some(5));
        assert_eq!(parse_script_id("(int32 12,)"), Some(12));
        assert_eq!(parse_script_id("(-1,)"), Some(-1));
        assert_eq!(parse_script_id("nonsense"), None);
    }

    #[test]
    fn steam_games_are_found_by_window_class() {
        assert_eq!(focus_classes("steam:1245620"), vec!["steam_app_1245620".to_string()]);
        assert!(focus_classes("local:abc").is_empty());
    }

    #[test]
    fn no_pids_is_an_error() {
        assert!(minimize("local:x", &[]).is_err());
    }
}


/// The pid of the window that has the focus, asked of KWin itself (a script prints it into the journal, where it is
/// read back by a nonce). Works on Wayland and X11 without `kdotool`. `Some(0)` = no window is active.
fn kwin_active_pid() -> Option<u32> {
    static N: AtomicU32 = AtomicU32::new(0);
    let nonce = format!("{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
    let js = format!(
        "(function () {{ var a = (typeof workspace.activeWindow !== \"undefined\") ? workspace.activeWindow : workspace.activeClient; print(\"morpheus-overlay: active {nonce} pid=\" + (a ? a.pid : 0)); }})();"
    );
    kwin_run(&js).ok()?;
    let want = format!("morpheus-overlay: active {nonce} pid=");
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(70));
        for l in crate::advanced::kwin_overlay_lines(4) {
            if let Some(rest) = l.strip_prefix(&want) {
                return rest.trim().parse().ok();
            }
        }
    }
    None
}

/// Whether the focused window belongs to one of these processes. `None` when it can't be told (no `kdotool` and no
/// KWin on Wayland, no `xdotool` on X11); callers then bring the game forward instead of opening the overlay.
pub fn game_in_front(pids: &[u32]) -> Option<bool> {
    fn out(cmd: &str, args: &[&str]) -> Option<u32> {
        let o = std::process::Command::new(cmd).args(args).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
        if !o.status.success() {
            return None;
        }
        String::from_utf8_lossy(&o.stdout).trim().lines().last()?.trim().parse().ok()
    }
    let wayland = std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v.eq_ignore_ascii_case("wayland"));
    let mut pid: Option<u32> = None;
    if crate::launch::find_in_path("kdotool").is_some() {
        pid = out("kdotool", &["getactivewindow", "getwindowpid"]);
    }
    if pid.is_none() && is_kde() {
        pid = kwin_active_pid();
    }
    if pid.is_none() && !wayland && crate::launch::find_in_path("xdotool").is_some() {
        pid = out("xdotool", &["getactivewindow", "getwindowpid"]);
    }
    Some(pids.contains(&pid?))
}
