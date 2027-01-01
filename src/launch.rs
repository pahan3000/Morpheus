//! Starting games. Steam games are handed to Steam (the global launch options are put into
//! Steam's own settings by `steamopts`); local games are started directly with the global
//! launch options applied.

use crate::library::{expand_tilde, Entry, LocalGame};
use crate::steam::SteamGame;
use crate::options::Resolved;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, PartialEq)]
pub struct Plan {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    /// Extra environment variables for the child (inherited by everything it starts).
    pub env: Vec<(String, String)>,
    /// What runs a Windows program ("Proton 9.0", "umu-run", "Wine"); empty otherwise.
    pub via: String,
}

pub fn find_in_path(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".local/bin"));
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

pub fn steam_plan(appid: u32, steam_available: bool) -> Plan {
    let url = format!("steam://rungameid/{appid}");
    Plan {
        program: if steam_available { "steam".into() } else { "xdg-open".into() },
        args: vec![url],
        cwd: None,
        env: Vec::new(), // Steam marks its games itself (SteamGameId); never tag the Steam client
        via: String::new(),
    }
}

/// Builds the command for a local game: the launch options' command with `%command%`
/// replaced by the game's own command line (or the options added as arguments, without one).
///
/// A Windows `.exe` (a game dropped on the window, say) is started through Proton / umu-run / Wine
/// (`runner.rs`) in a prefix of its own; `proton` is the Proton chosen in Settings (empty = automatic).
pub fn local_plan(g: &LocalGame, extras: &Resolved, proton: &str) -> Result<Plan, String> {
    let command = g.command.trim();
    if command.is_empty() {
        return Err("this game has no command set".into());
    }
    let expanded = expand_tilde(command);
    let mut runner_env: Vec<(String, String)> = Vec::new();
    let mut via = String::new();
    let is_exe = expanded.is_file() && expanded.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    let mut game: Vec<String> = if is_exe {
        let w = crate::runner::for_local_exe(&g.id, &expanded, proton)?;
        runner_env = w.env;
        via = w.via;
        w.argv
    } else if expanded.exists() {
        vec![expanded.to_string_lossy().into_owned()]
    } else {
        shlex::split(command).filter(|v| !v.is_empty()).ok_or("could not parse the command")?
    };
    if !g.args.trim().is_empty() {
        game.extend(shlex::split(&g.args).ok_or("could not parse the arguments")?);
    }
    if let Some(app) = g.id.strip_prefix("heroic-epic-") {
        match crate::heroic::epic_args(app) {
            Ok(args) => {
                let new: Vec<String> = args.into_iter().filter(|a| !game.contains(a)).collect();
                game.extend(new);
            }
            // offline and DRM-free games still start without it
            Err(e) => crate::launchlog::log(&format!("  no Epic login for this launch: {e}")),
        }
    }
    if g.id.starts_with("heroic-gog-") {
        crate::heroic::start_comet();
    }
    let argv = extras.expand(&game);
    let cwd = if !g.workdir.trim().is_empty() {
        Some(expand_tilde(g.workdir.trim()))
    } else if expanded.is_file() {
        expanded.parent().map(Path::to_path_buf)
    } else {
        None
    };
    if let Some(dir) = &cwd {
        if !dir.is_dir() {
            return Err(format!("working directory {} does not exist", dir.display()));
        }
    }
    let mut it = argv.into_iter();
    let program = it.next().ok_or("nothing to run")?;
    let args: Vec<String> = it.collect();
    // Lets Morpheus find this game's processes again to suspend them.
    let mut env = vec![(crate::procs::MARKER.to_string(), format!("local:{}", g.id))];
    env.extend(runner_env);
    // A Heroic game's program often sits in a subfolder: the container must see the whole install folder.
    if g.id.starts_with(crate::heroic::ID_PREFIX) {
        if let Some(dir) = &cwd {
            if env.iter().any(|(k, _)| k == "STEAM_COMPAT_MOUNTS") {
                with_mount(&mut env, dir);
            } else {
                env.push(("STEAM_COMPAT_MOUNTS".into(), dir.to_string_lossy().into_owned()));
            }
        }
    }
    env.extend(extras.env.iter().filter(|(k, _)| k != crate::procs::MARKER).cloned());
    let mut args = args;
    flatpak_forward(&program, &mut args, &env);
    log_limiter(&env);
    Ok(Plan { program, args, cwd, env, via })
}

/// OpenGL games don't go through the Vulkan layer: the same library is preloaded for every capped game.
fn preload_limiter(cmd: &mut Command, env: &[(String, String)]) {
    if !env.iter().any(|(k, v)| k == "MORPHEUS_LIMITER" && v == "1") || !crate::limiter::available() {
        return;
    }
    let current = env.iter().find(|(k, _)| k == "LD_PRELOAD").map(|(_, v)| v.clone()).or_else(|| std::env::var("LD_PRELOAD").ok()).unwrap_or_default();
    if let Some(v) = crate::limiter::preload(&current) {
        cmd.env("LD_PRELOAD", v);
    }
}

/// `flatpak run` starts the app in a sandbox that doesn't inherit Morpheus's environment and can't see
/// files outside its own folders. So that vkBasalt (the Vulkan layer from the
/// `org.freedesktop.Platform.VulkanLayer.vkBasalt` extension) switches on and finds its config and shaders,
/// its variables go in as `--env=` and the folders holding the config and the shader library are opened
/// read-only. Other programs are left alone.
/// Writes to the launch log whether the Live frame limiter goes into this game: the switch, the cap file and what it
/// says, and whether the layer's manifest is where the Vulkan loader looks. Makes "the limiter does nothing" in one
/// game checkable from the log (`Settings → Maintenance` / the launch log).
fn log_limiter(env: &[(String, String)]) {
    let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    if get("MORPHEUS_LIMITER") != Some("1") {
        return;
    }
    let file = get("MORPHEUS_LIMIT_FILE").unwrap_or("");
    let cap = std::fs::read_to_string(file).map(|t| t.trim().to_string()).unwrap_or_else(|_| "(missing)".into());
    let manifest = dirs::data_dir().map(|d| d.join("vulkan/implicit_layer.d/morpheus_limiter64.json").is_file()).unwrap_or(false);
    crate::launchlog::log(&format!("  frame limiter: layer on, cap file {file} says \"{cap}\", 64-bit layer registered: {manifest}"));
}

fn flatpak_forward(program: &str, args: &mut Vec<String>, env: &[(String, String)]) {
    let is_flatpak = |s: &str| Path::new(s).file_name().is_some_and(|n| n == "flatpak");
    // `flatpak run` is often not the first word: launch options and wrappers (gamemoderun, a governor,
    // GOverlay's bgmod ...) go in front of it. Find it wherever it is; the extra options go right after `run`.
    let at = if is_flatpak(program) && args.first().map(String::as_str) == Some("run") {
        1
    } else if let Some(j) = (0..args.len()).find(|&j| is_flatpak(args[j].as_str()) && args.get(j + 1).map(String::as_str) == Some("run")) {
        j + 2
    } else {
        return;
    };
    // Morpheus's Live frame limiter: the sandbox doesn't see the host's Vulkan layer folder or Morpheus's variables,
    // so the layer folder is opened read-only, added to the app's layer search path and switched on by name, and
    // the cap file's folder is opened too. (An emulator such as the PCSX2 Flatpak never got the limiter before.)
    if env.iter().any(|(k, v)| k == "MORPHEUS_LIMITER" && v == "1") {
        if let Some(dir) = crate::limiter::sandbox_layer_dir() {
            let mut lx: Vec<String> = vec![
                format!("--filesystem={}:ro", dir.display()),
                format!("--env=VK_ADD_LAYER_PATH={}", dir.join("explicit").display()),
                "--env=VK_INSTANCE_LAYERS=VK_LAYER_MORPHEUS_limiter_64".to_string(),
                format!("--env=LD_PRELOAD={}", dir.join("libmorpheus_limiter64.so").display()),
            ];
            for (k, v) in env.iter().filter(|(k, _)| k == "MORPHEUS_LIMITER" || k == "MORPHEUS_LIMIT_FILE") {
                lx.push(format!("--env={k}={v}"));
            }
            if let Some((_, f)) = env.iter().find(|(k, _)| k == "MORPHEUS_LIMIT_FILE") {
                if let Some(p) = Path::new(f).parent() {
                    lx.push(format!("--filesystem={}:ro", p.display()));
                }
            }
            crate::launchlog::log("  Flatpak: the Morpheus frame limiter layer is passed into the sandbox");
            args.splice(at..at, lx);
        }
    }
    if !env.iter().any(|(k, v)| k.starts_with("ENABLE_VKBASALT") && v == "1") {
        return;
    }
    let mine = |k: &str| k.starts_with("ENABLE_VKBASALT") || k.starts_with("VKBASALT_");
    // The Flatpak extension is the classic vkBasalt, which only looks at ENABLE_VKBASALT, so the overlay
    // fork's own switch turns that on too.
    let mut extra: Vec<String> = vec!["--env=ENABLE_VKBASALT=1".to_string()];
    extra.extend(
        env.iter()
            .filter(|(k, _)| mine(k) && k != "ENABLE_VKBASALT")
            .map(|(k, v)| format!("--env={k}={v}")),
    );
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some((_, conf)) = env.iter().find(|(k, _)| k == "VKBASALT_CONFIG_FILE") {
        dirs.extend(Path::new(conf).parent().map(Path::to_path_buf));
    }
    dirs.push(crate::reshade::Library::default_root());
    if let Some(h) = dirs::home_dir() {
        dirs.push(h.join(".config/vkBasalt-overlay")); // the overlay fork's own settings
    }
    if let Some(h) = dirs::home_dir() {
        // Shader files the library links to from other places (GOverlay's shader folder, a custom folder): a link
        // whose target the sandbox can't see is an empty file there, and the effect silently fails to load.
        dirs.push(h.join(".local/share/goverlay"));
    }
    for d in dirs.into_iter().filter(|d| d.is_dir()) {
        let opt = format!("--filesystem={}:ro", d.display());
        if !args.contains(&opt) && !extra.contains(&opt) {
            extra.push(opt);
        }
    }
    // vkBasalt's own log, written from inside the sandbox to a folder opened for writing: it says whether the layer
    // loaded at all, which config it read and which effect failed to compile.
    let id = env.iter().find(|(k, _)| k == "MORPHEUS_GAME").map(|(_, v)| v.replace([':', '/'], "_")).unwrap_or_else(|| "game".into());
    if let Some(cache) = dirs::cache_dir().map(|c| c.join("morpheus/vkbasalt-logs")) {
        if std::fs::create_dir_all(&cache).is_ok() {
            let log = cache.join(format!("{id}.log"));
            let _ = std::fs::remove_file(&log);
            extra.push(format!("--filesystem={}", cache.display()));
            extra.push("--env=VKBASALT_LOG_LEVEL=debug".to_string());
            extra.push(format!("--env=VKBASALT_LOG_FILE={}", log.display()));
            crate::launchlog::log(&format!("  vkBasalt log (written inside the sandbox): {}", log.display()));
        }
    }
    let app = args[at..].iter().find(|a| !a.starts_with('-')).cloned();
    flatpak_check(app.as_deref());
    args.splice(at..at, extra);
}

/// Writes to the launch log what the Flatpak app has to run vkBasalt with: the layer extension(s) installed and the
/// app's runtime. A missing or wrong-branch extension is the usual reason nothing is drawn.
fn flatpak_check(app: Option<&str>) {
    use std::process::Command;
    let out = |c: &mut Command| c.output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let ext = out(Command::new("flatpak").args(["list", "--runtime", "--columns=application,branch"])).unwrap_or_default();
    let found: Vec<String> = ext
        .lines()
        .filter(|l| l.contains("VulkanLayer.vkBasalt"))
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    if found.is_empty() {
        crate::launchlog::log("  vkBasalt: the Flatpak extension org.freedesktop.Platform.VulkanLayer.vkBasalt is NOT installed: run  flatpak install flathub org.freedesktop.Platform.VulkanLayer.vkBasalt");
    } else {
        crate::launchlog::log(&format!("  vkBasalt Flatpak extension installed: {}", found.join("; ")));
    }
    if let Some(app) = app {
        if let Some(info) = out(Command::new("flatpak").args(["info", app])) {
            let pick = |key: &str| info.lines().find_map(|l| l.trim().strip_prefix(key)).map(|v| v.trim().to_string()).unwrap_or_default();
            crate::launchlog::log(&format!("  {app}: runtime {}, sdk {}", pick("Runtime:"), pick("Sdk:")));
        }
    }
}

/// Instant Play: the Steam game's own program, started directly (see `instant.rs`), with the launch
/// options wrapped around it the way Steam would. Steam must be running for the game to reach it.
#[cfg(test)]
pub fn instant_plan(g: &SteamGame, exe_override: Option<&str>, proton: &str, extras: &Resolved) -> Result<Plan, String> {
    instant_plan_exe(g, exe_override, proton, extras).map(|(p, _)| p)
}

/// `instant_plan`, and the game's own program it found (the log watches for it).
fn instant_plan_exe(g: &SteamGame, exe_override: Option<&str>, proton: &str, extras: &Resolved) -> Result<(Plan, PathBuf), String> {
    let ip = crate::instant::plan(g, exe_override, proton)?;
    let argv = extras.expand(&ip.argv);
    let mut it = argv.into_iter();
    let program = it.next().ok_or("nothing to run")?;
    let mut env = ip.env;
    env.extend(extras.env.iter().cloned());
    Ok((Plan { program, args: it.collect(), cwd: Some(ip.cwd), env, via: ip.via }, ip.exe))
}

/// Starts a Steam game through Instant Play.
pub fn launch_instant(g: &SteamGame, exe_override: Option<&str>, proton: &str, extras: &Resolved, lt: &mut crate::launchlog::Timer) -> Result<String, String> {
    if let Some(w) = missing_program(extras) {
        return Err(format!("“{w}” from the launch options isn't installed"));
    }
    lt.step("launch options checked (wrapper program exists)");
    let (plan, exe) = instant_plan_exe(g, exe_override, proton, extras)?;
    lt.step("Instant Play plan built (program search + Proton lookup, details above)");
    crate::launchlog::log(&format!("  command: {} {}", plan.program, crate::heroic::redact(&plan.args.join(" "))));
    crate::launchlog::log(&format!("  cwd: {}", plan.cwd.as_ref().map(|d| d.display().to_string()).unwrap_or_default()));
    crate::launchlog::log(&format!("  env added: {}", plan.env.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("  ")));
    let spawned = std::time::Instant::now();
    spawn(&plan).map_err(|e| format!("could not start {}: {e}", plan.program))?;
    lt.step("process spawned (Morpheus's part is over; the game's start-up is timed by the watch lines)");
    let exe_name = exe.file_name().map(|n| n.to_string_lossy().into_owned());
    crate::launchlog::watch(format!("steam:{}", g.appid), g.name.clone(), spawned, exe_name, "Instant Play");
    let via = if plan.via.is_empty() { String::new() } else { format!(" through {}", plan.via) };
    Ok(format!("Instant Play: starting {}{via}", g.name))
}


/// The program the launch options start in front of the game, if it can't be found.
pub fn missing_program(r: &Resolved) -> Option<String> {
    let first = r.words.first().filter(|w| r.has_command() && *w != crate::options::PLACEHOLDER)?;
    let found = if first.contains('/') { expand_tilde(first).is_file() } else { find_in_path(first).is_some() };
    (!found).then(|| first.clone())
}

/// Starts a program on its own (not tied to Morpheus).
pub fn open_program(name: &str) -> Result<(), String> {
    let path = find_in_path(name).ok_or_else(|| format!("{name} isn't installed"))?;
    spawn(&Plan { program: path.to_string_lossy().into_owned(), args: Vec::new(), cwd: None, env: Vec::new(), via: String::new() }).map_err(|e| format!("could not start {name}: {e}"))
}

fn spawn(plan: &Plan) -> std::io::Result<()> {
    let mut cmd = Command::new(&plan.program);
    cmd.args(&plan.args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(dir) = &plan.cwd {
        cmd.current_dir(dir);
    }
    cmd.envs(plan.env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    preload_limiter(&mut cmd, &plan.env);
    cmd.process_group(0); // don't die with the launcher
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait(); // reap, so it doesn't linger as a zombie
    });
    Ok(())
}

/// Where a trainer's output goes (Proton prints why a program did not start).
pub fn trainer_log_path() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/trainer.log")
}

/// Like `spawn`, but the program's output is written to `trainer.log` instead of being thrown away.
fn spawn_logged(plan: &Plan, ended_old: usize, note: &str) -> std::io::Result<()> {
    let path = trainer_log_path();
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let mut cmd = Command::new(&plan.program);
    cmd.args(&plan.args).stdin(Stdio::null());
    let file = if crate::advanced::log_enabled("trainer") { std::fs::File::create(&path) } else { Err(std::io::Error::other("trainer log is switched off")) };
    match file.and_then(|f| f.try_clone().map(|g| (f, g))) {
        Ok((o, e)) => {
            use std::io::Write;
            let mut hdr = &o;
            if ended_old > 0 {
                let _ = writeln!(hdr, "# ended {ended_old} process(es) of an earlier trainer instance first");
            }
            if !note.is_empty() {
                let _ = write!(hdr, "{note}");
            }
            let _ = writeln!(hdr, "$ {} {}", plan.program, crate::heroic::redact(&plan.args.join(" ")));
            cmd.stdout(Stdio::from(o)).stderr(Stdio::from(e));
        }
        Err(_) => {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
    }
    if let Some(dir) = &plan.cwd {
        cmd.current_dir(dir);
    }
    cmd.envs(plan.env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    preload_limiter(&mut cmd, &plan.env);
    // No PROTON_LOG: it makes Wine trace every exception and stack unwind (+seh, +unwind, ...), which slows
    // a trainer's memory search badly. Also dropped when Morpheus itself inherited it. Proton's own messages
    // about a program that did not start still reach trainer.log.
    if !plan.env.iter().any(|(k, _)| k == "PROTON_LOG") {
        cmd.env_remove("PROTON_LOG");
    }
    cmd.process_group(0);
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Ends every earlier instance of the trainer, then starts it. One start at a time: two starts that overlap (the
/// "start with the game" timer and a click on Start, say) would each find nothing to end and then run two
/// instances side by side, which is exactly what FLiNG's "multiple instances of this trainer are running" is about.
fn restart_trainer(plan: &Plan, key: &str, name: &str) -> std::io::Result<()> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let (old, note) = crate::procs::stop_trainer_noted(key, name);
    let r = spawn_logged(plan, old, &note);
    // keep the next start (if one is waiting) from beginning before this instance has registered itself
    std::thread::sleep(std::time::Duration::from_millis(1500));
    r
}

/// `extras` apply to local games; Steam starts its own games with the launch options saved in
/// Steam (see `steamopts`).
pub fn launch(entry: &Entry, extras: &Resolved, proton: &str) -> Result<String, String> {
    let (plan, note) = match entry {
        Entry::Steam(g) => (steam_plan(g.appid, find_in_path("steam").is_some()), "via Steam"),
        Entry::Local(g) => {
            if let Some(w) = missing_program(extras) {
                return Err(format!("“{w}” from the launch options isn't installed"));
            }
            let note = if extras.is_empty() { "" } else { "with launch options" };
            let mut g = g.clone();
            crate::emulators::apply(&mut g);
            (local_plan(&g, extras, proton)?, note)
        }
    };
    let spawned = std::time::Instant::now();
    spawn(&plan).map_err(|e| format!("could not start {}: {e}", plan.program))?;
    crate::launchlog::log(&format!("  spawned: {} {} (not Instant Play)", plan.program, crate::heroic::redact(&plan.args.join(" "))));
    crate::launchlog::log(&format!("  env added: {}", plan.env.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("  ")));
    crate::launchlog::watch(entry.key(), entry.name().to_string(), spawned, None, if matches!(entry, Entry::Steam(_)) { "through Steam" } else { "local game" });
    let via = if plan.via.is_empty() { String::new() } else { format!(" ({})", plan.via) };
    Ok(format!("Starting {} {note}{via}", entry.name()).replace("  ", " ").trim_end().to_string())
}

/// Makes the container Proton runs in see `dir` too (a trainer lives outside the game's folder).
fn with_mount(env: &mut [(String, String)], dir: &Path) {
    let d = dir.to_string_lossy();
    if let Some((_, v)) = env.iter_mut().find(|(k, _)| k == "STEAM_COMPAT_MOUNTS") {
        if !v.split(':').any(|m| m == d) {
            v.push(':');
            v.push_str(&d);
        }
    }
}

/// Starts a game's trainer (`trainer.rs`) the way the game itself runs: the same Windows program
/// launcher, in the game's own prefix, so the trainer can see the game's process. `delay_s` > 0
/// waits that long first, on a background thread (the trainer wants the game's window to exist).
///
/// `proton` is the Proton picked in Settings; for a Steam game started by Steam pass an empty one,
/// so it is the one Steam uses for that game.
pub fn launch_trainer(entry: &Entry, exe: &Path, proton: &str, delay_s: u32) -> Result<String, String> {
    if !exe.is_file() {
        return Err("the trainer's program is missing, import it again".into());
    }
    let plan = tool_plan(entry, exe, proton)?;
    let name = exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let via = if plan.via.is_empty() { String::new() } else { format!(" ({})", plan.via) };
    let key = entry.key();
    if delay_s == 0 {
        // Ending the old instance takes a second or two: not on the window's thread.
        let name2 = name.clone();
        std::thread::spawn(move || {
            if let Err(e) = restart_trainer(&plan, &key, &name2) {
                use std::io::Write;
                if let Ok(mut f) = std::fs::File::create(trainer_log_path()) {
                    let _ = writeln!(f, "could not start {name2}: {e}");
                }
            }
        });
        Ok(format!("Starting trainer {name}{via}"))
    } else {
        let name2 = name.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(delay_s as u64));
            let _ = restart_trainer(&plan, &key, &name2);
        });
        Ok(format!("Trainer {name} starts in {delay_s} s{via}"))
    }
}

/// Starts Cheat Engine in the game's Proton prefix, so it sees the game's process; `table` is opened with it.
pub fn launch_cheat_engine(entry: &Entry, exe: &Path, table: Option<&Path>, proton: &str) -> Result<String, String> {
    if !exe.is_file() {
        return Err("its program is missing, choose it again".into());
    }
    let mut plan = tool_plan(entry, exe, proton)?;
    if let Some(t) = table {
        if let Some(d) = t.parent() {
            with_mount(&mut plan.env, d);
        }
        // Wine sees the Linux file system as drive Z:
        plan.args.push(format!("Z:{}", t.to_string_lossy().replace('/', "\\")));
    }
    spawn(&plan).map_err(|e| e.to_string())?;
    Ok("Starting Cheat Engine".into())
}

/// Where "Install Cheat Engine" puts it, one copy for all games.
fn ce_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_default().join("morpheus/cheatengine")
}

/// The Cheat Engine to run: the one the user chose, else the one Morpheus installed, else empty.
pub fn cheat_engine_exe(chosen: &str) -> String {
    if chosen.is_empty()
        && let Some(linux) = crate::celinux::exe()
    {
        return linux.to_string_lossy().into_owned();
    }
    let ours = ce_dir().join("cheatengine-x86_64.exe");
    if chosen.is_empty() && ours.is_file() {
        ours.to_string_lossy().into_owned()
    } else {
        chosen.to_string()
    }
}

/// The newest official installer in `dir` (`CheatEngine75.exe` and the like).
pub fn find_ce_installer(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            n.strip_prefix("cheatengine").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()) && r.ends_with(".exe"))
        })
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

/// Runs the installer in the game's prefix, pointed at Morpheus's own folder.
pub fn install_cheat_engine(entry: &Entry, installer: &Path, proton: &str) -> Result<String, String> {
    let to = ce_dir();
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    let mut plan = tool_plan(entry, installer, proton)?;
    with_mount(&mut plan.env, &to);
    plan.args.push(format!("/DIR=Z:{}", to.to_string_lossy().replace('/', "\\")));
    spawn(&plan).map_err(|e| e.to_string())?;
    Ok("Starting the Cheat Engine installer".into())
}

/// How to run a Windows tool beside a game, in the game's own prefix.
fn tool_plan(entry: &Entry, exe: &Path, proton: &str) -> Result<Plan, String> {
    let w = match entry {
        Entry::Steam(g) => {
            let prefix = crate::achievements::steam_prefix(&g.install_dir, g.appid);
            if !prefix.join("pfx").is_dir() {
                return Err("this game has no Proton prefix yet. Trainers are Windows programs: run the game once through Proton first".into());
            }
            crate::runner::for_steam_game(g.appid, &g.install_dir, exe, proton)?
        }
        Entry::Local(g) => {
            let cmd = expand_tilde(g.command.trim());
            if !(cmd.is_file() && cmd.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))) {
                return Err("trainers are Windows programs: this game isn't a Windows .exe that Morpheus runs through Proton / Wine".into());
            }
            crate::runner::for_local_exe(&g.id, exe, proton)?
        }
    };
    let dir = exe.parent().map(Path::to_path_buf);
    let mut env = w.env;
    if let Some(d) = &dir {
        with_mount(&mut env, d);
    }
    // `waitforexitandrun` first waits for the prefix's wineserver to exit, i.e. for the running game to
    // quit, so a trainer started with it never appeared. `run` joins the prefix that is already up.
    let argv_run: Vec<String> = w
        .argv
        .into_iter()
        .map(|a| match a.as_str() {
            "waitforexitandrun" => "run".to_string(),
            "--verb=waitforexitandrun" => "--verb=run".to_string(),
            _ => a,
        })
        .collect();
    let mut argv = argv_run.into_iter();
    let program = argv.next().ok_or("nothing to run")?;
    let plan = Plan { program, args: argv.collect(), cwd: dir, env, via: w.via };
    Ok(plan)
}

/// Opens Steam's install dialog for a game in the library.
pub fn install(appid: u32) -> std::io::Result<()> {
    let url = format!("steam://install/{appid}");
    std::process::Command::new("steam")
        .arg(&url)
        .spawn()
        .or_else(|_| std::process::Command::new("xdg-open").arg(&url).spawn())
        .map(|mut c| {
            std::thread::spawn(move || c.wait());
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(command: &str, args: &str, workdir: &str) -> LocalGame {
        LocalGame {
            id: "1".into(),
            name: "My Game".into(),
            command: command.into(),
            args: args.into(),
            workdir: workdir.into(),
            ..Default::default()
        }
    }

    #[test]
    fn finds_only_the_cheat_engine_installer() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("cheatengine-x86_64.exe"), b"").unwrap();
        assert_eq!(find_ce_installer(tmp.path()), None);
        std::fs::write(tmp.path().join("CheatEngine75.exe"), b"").unwrap();
        assert_eq!(find_ce_installer(tmp.path()), Some(tmp.path().join("CheatEngine75.exe")));
    }

    #[test]
    fn steam_plan_prefers_steam_binary() {
        let p = steam_plan(620, true);
        assert_eq!((p.program.as_str(), p.args.as_slice()), ("steam", ["steam://rungameid/620".to_string()].as_slice()));
        assert_eq!(steam_plan(620, false).program, "xdg-open");
    }

    #[test]
    fn local_plan_keeps_paths_with_spaces_and_defaults_the_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("My Games");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("run game.sh");
        std::fs::write(&exe, "#!/bin/sh\n").unwrap();

        let g = game(exe.to_str().unwrap(), "--fullscreen --name 'Player One'", "");
        let p = local_plan(&g, &Resolved::default(), "").unwrap();
        assert_eq!(p.program, exe.to_str().unwrap());
        assert_eq!(p.args, ["--fullscreen", "--name", "Player One"]);
        assert_eq!(p.cwd.as_deref(), Some(dir.as_path())); // defaults to the exe's folder
        assert_eq!(p.env, [("MORPHEUS_GAME".to_string(), "local:1".to_string())]); // so suspend can find it
        assert!(steam_plan(620, true).env.is_empty());
    }

    #[test]
    fn flatpak_gets_the_vkbasalt_variables_and_the_config_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let conf = tmp.path().join("x.conf");
        let env = vec![
            ("ENABLE_VKBASALT".to_string(), "1".to_string()),
            ("VKBASALT_CONFIG_FILE".to_string(), conf.to_string_lossy().into_owned()),
            ("DXVK_ASYNC".to_string(), "1".to_string()),
        ];
        let mut args: Vec<String> = ["run", "net.pcsx2.PCSX2", "-batch", "--"].map(String::from).to_vec();
        flatpak_forward("flatpak", &mut args, &env);
        assert_eq!(args[0], "run");
        assert!(args.contains(&"--env=ENABLE_VKBASALT=1".to_string()));
        assert!(args.contains(&format!("--env=VKBASALT_CONFIG_FILE={}", conf.display())));
        assert!(args.contains(&format!("--filesystem={}:ro", tmp.path().display())));
        assert!(!args.iter().any(|a| a.contains("DXVK_ASYNC")));
        assert_eq!(&args[args.len() - 3..], ["net.pcsx2.PCSX2", "-batch", "--"]);
        // behind wrappers (gamemoderun ...), and the overlay switch turns the classic one on for the extension
        let ov = vec![
            ("ENABLE_VKBASALT_OVERLAY".to_string(), "1".to_string()),
            ("ENABLE_VKBASALT".to_string(), "0".to_string()),
        ];
        let mut wrapped: Vec<String> = ["gamemoderun", "flatpak", "run", "net.pcsx2.PCSX2", "-batch"].map(String::from).to_vec();
        flatpak_forward("/home/u/morpheus-gov", &mut wrapped, &ov);
        assert_eq!(&wrapped[..3], ["gamemoderun", "flatpak", "run"]);
        assert_eq!(wrapped[3], "--env=ENABLE_VKBASALT=1");
        assert!(wrapped.contains(&"--env=ENABLE_VKBASALT_OVERLAY=1".to_string()));
        assert!(!wrapped.contains(&"--env=ENABLE_VKBASALT=0".to_string()));
        assert_eq!(&wrapped[wrapped.len() - 2..], ["net.pcsx2.PCSX2", "-batch"]);
        // not for other programs, nor when vkBasalt is off
        let mut other: Vec<String> = vec!["run".into(), "x".into()];
        flatpak_forward("/usr/bin/pcsx2-qt", &mut other, &env);
        assert_eq!(other, ["run", "x"]);
        let mut off = args.clone();
        let n = off.len();
        flatpak_forward("flatpak", &mut off, &[("DXVK_ASYNC".into(), "1".into())]);
        assert_eq!(off.len(), n);
    }

    #[test]
    fn local_plan_accepts_command_lines_and_validates() {
        let none = Resolved::default();
        let p = local_plan(&game("wine 'C:/Games/x.exe'", "-w", ""), &none, "").unwrap();
        assert_eq!((p.program.as_str(), p.args.as_slice()), ("wine", ["C:/Games/x.exe".to_string(), "-w".to_string()].as_slice()));
        assert!(local_plan(&game("  ", "", ""), &none, "").is_err());
        assert!(local_plan(&game("game", "'unterminated", ""), &none, "").is_err());
        assert!(local_plan(&game("game", "", "/definitely/not/here"), &none, "").is_err());
    }

    #[test]
    fn local_plan_applies_launch_options_in_the_right_order() {
        let extras = crate::options::parse("PROTON_ENABLE_HDR=1 MORPHEUS_GAME=hijack gamescope -f -- gamemoderun %command% -novid").unwrap().resolved;
        let g = game("wine 'C:/Games/x.exe'", "-w", "");
        let p = local_plan(&g, &extras, "").unwrap();
        assert_eq!(p.program, "gamescope");
        assert_eq!(p.args, ["-f", "--", "gamemoderun", "wine", "C:/Games/x.exe", "-w", "-novid"]);
        // our own marker can't be overridden by launch options
        assert_eq!(p.env, [("MORPHEUS_GAME".to_string(), "local:1".to_string()), ("PROTON_ENABLE_HDR".to_string(), "1".to_string())]);
    }

    #[test]
    fn plain_arguments_go_after_the_game() {
        let extras = crate::options::parse("DXVK_ASYNC=1 -novid").unwrap().resolved;
        let p = local_plan(&game("wine x.exe", "-w", ""), &extras, "").unwrap();
        assert_eq!((p.program.as_str(), p.args.as_slice()), ("wine", ["x.exe".to_string(), "-w".to_string(), "-novid".to_string()].as_slice()));
    }

    #[test]
    fn instant_play_wraps_the_launch_options_around_the_games_program() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Celeste");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Celeste");
        std::fs::write(&exe, b"\x7fELF\x02\x01\x01\0....").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let g = SteamGame { appid: 504230, name: "Celeste".into(), install_dir: dir.clone(), size_on_disk: 0, last_played: 0, cover: None, installed: true };
        let extras = crate::options::parse("DXVK_ASYNC=1 gamemoderun %command% -novid").unwrap().resolved;
        let p = instant_plan(&g, None, "", &extras).unwrap();
        assert_eq!(p.program, "gamemoderun");
        assert_eq!(p.args, [exe.to_string_lossy().into_owned(), "-novid".to_string()]);
        assert_eq!(p.cwd.as_deref(), Some(dir.as_path()));
        assert!(p.env.contains(&("SteamGameId".to_string(), "504230".to_string())));
        assert!(p.env.contains(&("DXVK_ASYNC".to_string(), "1".to_string())));
        // no launch options: the program itself
        let plain = instant_plan(&g, None, "", &Resolved::default()).unwrap();
        assert_eq!((plain.program.as_str(), plain.args.len()), (exe.to_str().unwrap(), 0));
    }

    #[test]
    fn trainer_folder_is_added_to_the_container_mounts() {
        let mut env = vec![("A".to_string(), "1".to_string()), ("STEAM_COMPAT_MOUNTS".to_string(), "/games/x:/rt".to_string())];
        with_mount(&mut env, Path::new("/home/me/.local/share/morpheus/trainers/steam_1"));
        assert_eq!(env[1].1, "/games/x:/rt:/home/me/.local/share/morpheus/trainers/steam_1");
        with_mount(&mut env, Path::new("/games/x")); // already there: not repeated
        assert_eq!(env[1].1, "/games/x:/rt:/home/me/.local/share/morpheus/trainers/steam_1");
        let mut none = vec![("A".to_string(), "1".to_string())]; // no container: nothing to add
        with_mount(&mut none, Path::new("/t"));
        assert_eq!(none.len(), 1);
    }

    #[test]
    fn trainers_need_a_windows_game() {
        let g = LocalGame { id: "1".into(), name: "Native".into(), command: "/usr/bin/true".into(), ..Default::default() };
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("t.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        let e = launch_trainer(&Entry::Local(g), &exe, "", 0).unwrap_err();
        assert!(e.contains("Windows"), "{e}");
        let missing = launch_trainer(&Entry::Local(LocalGame::default()), &tmp.path().join("nope.exe"), "", 0).unwrap_err();
        assert!(missing.contains("import it again"), "{missing}");
    }

    #[test]
    fn finds_missing_programs() {
        let p = |t: &str| crate::options::parse(t).unwrap().resolved;
        assert_eq!(missing_program(&Resolved::default()), None);
        assert_eq!(missing_program(&p("sh %command%")), None);
        assert_eq!(missing_program(&p("%command% -x")), None);
        assert_eq!(missing_program(&p("-x")), None); // plain arguments run nothing extra
        assert_eq!(missing_program(&p("definitely-not-installed-xyz %command%")).as_deref(), Some("definitely-not-installed-xyz"));
        assert_eq!(missing_program(&p("/no/such/prog %command%")).as_deref(), Some("/no/such/prog"));
    }
}
