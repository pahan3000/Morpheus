//! Settings → Emulators: get, update and remove emulators, and their launch settings.
//! On Arch-based systems (pacman) an emulator is installed as the native package when the repositories have it
//! (no sandbox, so vkBasalt and ReShade work). Otherwise it comes from Flathub (installed for this user only),
//! except DuckStation, whose developer recommends the AppImage from the official releases.
//! Nothing is downloaded until a button is pressed.

use crate::library::LocalGame;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

struct Emu {
    id: &'static str,
    name: &'static str,
    systems: &'static str,
    platforms: &'static [&'static str],
    flatpak: &'static str,
    /// Native package names on Arch-based systems; the first one the repositories have is used.
    pacman: &'static [&'static str],
    /// Set instead of `flatpak`: where the official AppImage is.
    appimage: &'static str,
    /// GitHub `owner/repo` whose newest release has an AppImage (used on pacman systems when the repositories
    /// have no package: an AppImage isn't sandboxed, so vkBasalt and ReShade work), and a part of its file name.
    appimage_repo: &'static str,
    appimage_pick: &'static str,
    bins: &'static [&'static str],
    /// Command line words that start a game in fullscreen; empty = set it inside the emulator.
    fullscreen: &'static [&'static str],
}

const EMUS: &[Emu] = &[
    Emu { id: "duckstation", name: "DuckStation", systems: "PlayStation", platforms: &["Sony PlayStation"], flatpak: "", pacman: &["duckstation"], appimage: "https://github.com/stenzek/duckstation/releases/download/latest/DuckStation-x64.AppImage", appimage_repo: "", appimage_pick: "", bins: &["duckstation-qt", "duckstation"], fullscreen: &["-fullscreen"] },
    Emu { id: "pcsx2", name: "PCSX2", systems: "PlayStation 2", platforms: &["Sony PlayStation 2"], flatpak: "net.pcsx2.PCSX2", pacman: &["pcsx2"], appimage: "", appimage_repo: "PCSX2/pcsx2", appimage_pick: "appimage-x64-Qt", bins: &["pcsx2-qt", "pcsx2"], fullscreen: &["-fullscreen"] },
    Emu { id: "rpcs3", name: "RPCS3", systems: "PlayStation 3", platforms: &["Sony PlayStation 3"], flatpak: "net.rpcs3.RPCS3", pacman: &[], appimage: "", appimage_repo: "RPCS3/rpcs3-binaries-linux", appimage_pick: "linux64", bins: &["rpcs3"], fullscreen: &[] },
    Emu { id: "shadps4", name: "shadPS4", systems: "PlayStation 4", platforms: &["Sony PlayStation 4"], flatpak: "net.shadps4.shadPS4", pacman: &["shadps4"], appimage: "", appimage_repo: "", appimage_pick: "", bins: &["shadps4", "shadPS4"], fullscreen: &[] },
    Emu { id: "retroarch", name: "RetroArch", systems: "many systems (cores)", platforms: &["RetroArch"], flatpak: "org.libretro.RetroArch", pacman: &["retroarch"], appimage: "", appimage_repo: "", appimage_pick: "", bins: &["retroarch"], fullscreen: &["-f"] },
    Emu { id: "ppsspp", name: "PPSSPP", systems: "PSP", platforms: &["Sony PSP"], flatpak: "org.ppsspp.PPSSPP", pacman: &["ppsspp"], appimage: "", appimage_repo: "", appimage_pick: "", bins: &["PPSSPPSDL", "PPSSPPQt", "ppsspp"], fullscreen: &["--fullscreen"] },
    Emu { id: "dolphin", name: "Dolphin", systems: "GameCube, Wii", platforms: &["Nintendo GameCube", "Nintendo Wii"], flatpak: "org.DolphinEmu.dolphin-emu", pacman: &["dolphin-emu"], appimage: "", appimage_repo: "", appimage_pick: "", bins: &["dolphin-emu"], fullscreen: &["-C", "Dolphin.Display.Fullscreen=True"] },
    Emu { id: "rmg", name: "Rosalie's Mupen GUI", systems: "Nintendo 64", platforms: &["Nintendo 64"], flatpak: "com.github.Rosalie241.RMG", pacman: &["rmg"], appimage: "", appimage_repo: "Rosalie241/RMG", appimage_pick: "Linux64", bins: &["RMG"], fullscreen: &["--fullscreen"] },
    Emu { id: "superzsnes", name: "Super ZSNES", systems: "Super Nintendo", platforms: &["Super Nintendo"], flatpak: "", pacman: &[], appimage: "", appimage_repo: "", appimage_pick: "", bins: &["superzsnes", "SuperZSNES", "zsnes"], fullscreen: &[] },
    Emu { id: "nestopia", name: "Nestopia", systems: "NES", platforms: &["Nintendo Entertainment System"], flatpak: "ca._0ldsk00l.Nestopia", pacman: &["nestopia"], appimage: "", appimage_repo: "", appimage_pick: "", bins: &["nestopia"], fullscreen: &[] },
    Emu { id: "mgba", name: "mGBA", systems: "Game Boy, Color, Advance", platforms: &["Game Boy", "Game Boy Color", "Game Boy Advance"], flatpak: "io.mgba.mGBA", pacman: &["mgba-qt"], appimage: "", appimage_repo: "", appimage_pick: "", bins: &["mgba-qt", "mgba"], fullscreen: &["-f"] },
    Emu { id: "melonds", name: "melonDS", systems: "Nintendo DS", platforms: &["Nintendo DS"], flatpak: "net.kuribo64.melonDS", pacman: &["melonds"], appimage: "", appimage_repo: "", appimage_pick: "", bins: &["melonDS", "melonds"], fullscreen: &["-f"] },
    Emu { id: "vita3k", name: "Vita3K", systems: "PS Vita", platforms: &["Sony PlayStation Vita"], flatpak: "", pacman: &[], appimage: "", appimage_repo: "Vita3K/Vita3K", appimage_pick: "x86_64", bins: &["Vita3K", "vita3k"], fullscreen: &[] },
    Emu { id: "xemu", name: "xemu", systems: "Xbox", platforms: &["Microsoft Xbox"], flatpak: "app.xemu.xemu", pacman: &[], appimage: "", appimage_repo: "xemu-project/xemu", appimage_pick: "x86_64", bins: &["xemu"], fullscreen: &["-full-screen"] },
    Emu { id: "cemu", name: "Cemu", systems: "Wii U", platforms: &["Nintendo Wii U"], flatpak: "info.cemu.Cemu", pacman: &[], appimage: "", appimage_repo: "cemu-project/Cemu", appimage_pick: "x86_64", bins: &["cemu", "Cemu"], fullscreen: &["-f"] },
    Emu { id: "azahar", name: "Azahar", systems: "Nintendo 3DS", platforms: &["Nintendo 3DS"], flatpak: "org.azahar_emu.Azahar", pacman: &[], appimage: "", appimage_repo: "azahar-emu/azahar", appimage_pick: "azahar", bins: &["azahar"], fullscreen: &[] },
    Emu { id: "flycast", name: "Flycast", systems: "Dreamcast", platforms: &["Sega Dreamcast"], flatpak: "org.flycast.Flycast", pacman: &[], appimage: "", appimage_repo: "", appimage_pick: "", bins: &["flycast"], fullscreen: &[] },
    Emu { id: "mame", name: "MAME", systems: "Arcade", platforms: &["Arcade"], flatpak: "org.mamedev.MAME", pacman: &["mame"], appimage: "", appimage_repo: "", appimage_pick: "", bins: &["mame"], fullscreen: &[] },
];

#[derive(Default, Clone, Serialize, Deserialize)]
struct Pref {
    #[serde(default)]
    fullscreen: bool,
    #[serde(default)]
    args: String,
    /// Which install to use when several exist: `flatpak`, `native`, `appimage`, `steam`; empty = automatic.
    #[serde(default)]
    variant: String,
    /// A program picked with Browse; used instead of anything Morpheus finds.
    #[serde(default)]
    path: String,
}

type Prefs = BTreeMap<String, Pref>;

fn prefs_path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("morpheus/emulators.json")
}

fn load_prefs() -> Prefs {
    std::fs::read_to_string(prefs_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save_prefs(p: &Prefs) -> std::io::Result<()> {
    let path = prefs_path();
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(p)?)
}

/// Puts an emulator's settings into an emulated game's arguments, before the ROM and its `--` / `-e`.
fn with_pref(args: &str, emu: &Emu, pref: &Pref) -> Option<String> {
    let mut words = shlex::split(args)?;
    let mut extra: Vec<String> = Vec::new();
    if pref.fullscreen {
        extra.extend(emu.fullscreen.iter().map(|s| s.to_string()));
    }
    extra.extend(shlex::split(&pref.args)?);
    if extra.is_empty() {
        return None;
    }
    let at = words.iter().position(|w| w == "--" || w == "-e").unwrap_or(words.len().saturating_sub(1));
    words.splice(at..at, extra);
    shlex::try_join(words.iter().map(String::as_str)).ok()
}

/// Called before a game is launched; other games are left as they are.
pub fn apply(g: &mut LocalGame) {
    if !g.id.starts_with(crate::emu::ID_PREFIX) {
        return;
    }
    // A game that RetroArch runs (`-L <core>_libretro.so`) takes RetroArch's settings, whatever its system.
    let via_retroarch = g.args.contains("_libretro.so");
    let Some(emu) = EMUS.iter().find(|e| if via_retroarch { e.id == "retroarch" } else { e.platforms.contains(&g.platform.as_str()) }) else { return };
    let prefs = load_prefs();
    match chosen_variant(emu, &prefs).filter(|_| !via_retroarch) {
        // the Flatpak was picked: games keep (or get back) the way they were started
        Some(Variant::Flatpak) => back_to_flatpak(g, emu),
        Some(Variant::AppImage) => prefer_native_with(g, emu, appimage_file(emu)),
        Some(Variant::Download) => {}
        Some(Variant::Custom) => prefer_native_with(g, emu, custom_path(emu)),
        Some(Variant::Native) => prefer_native_with(g, emu, native_bin(emu)),
        _ if via_retroarch => {}
        _ => prefer_native(g, emu),
    }
    if let Some(args) = prefs.get(emu.id).and_then(|p| with_pref(&g.args, emu, p)) {
        g.args = args;
    }
}

/// The emulator that runs this game, for the "Library" grouping. None for a game that isn't emulated.
pub fn name_for(g: &LocalGame) -> Option<&'static str> {
    let named = |id: &str| EMUS.iter().find(|e| e.id == id).map(|e| e.name);
    if g.args.contains("_libretro.so") {
        return named("retroarch");
    }
    // The program in the command says it best; a game added from a ROM folder also has its platform.
    let words = shlex::split(&g.command).unwrap_or_default();
    let by_program = EMUS.iter().find(|e| {
        words.iter().any(|w| {
            let file = Path::new(w).file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            (!e.flatpak.is_empty() && w == e.flatpak)
                || e.bins.iter().any(|b| {
                    let b = b.to_lowercase();
                    file == b || (file.ends_with(".appimage") && file.starts_with(&format!("{b}-")))
                })
                || (file.ends_with(".appimage") && file.starts_with(&e.id.to_lowercase()))
        })
    });
    by_program
        .or_else(|| g.id.starts_with(crate::emu::ID_PREFIX).then(|| EMUS.iter().find(|e| e.platforms.contains(&g.platform.as_str()))).flatten())
        .map(|e| e.name)
}

/// Rewrites saved `flatpak run` entries to the native build or AppImage in use, so that the Edit game
/// window shows what really starts. Returns true when something changed.
pub fn migrate(games: &mut [LocalGame]) -> bool {
    let prefs = load_prefs();
    let mut changed = false;
    for g in games.iter_mut().filter(|g| g.id.starts_with(crate::emu::ID_PREFIX) && !g.args.contains("_libretro.so")) {
        let Some(emu) = EMUS.iter().find(|e| e.platforms.contains(&g.platform.as_str())) else { continue };
        let before = g.command.clone();
        match chosen_variant(emu, &prefs) {
            Some(Variant::Flatpak | Variant::Download) => {}
            Some(Variant::AppImage) => prefer_native_with(g, emu, appimage_file(emu)),
            Some(Variant::Native) => prefer_native_with(g, emu, native_bin(emu)),
            _ => prefer_native(g, emu),
        }
        changed |= before != g.command;
    }
    changed
}

/// The way back, for a saved native entry when the Flatpak is picked on the Emulators page.
fn back_to_flatpak(g: &mut LocalGame, emu: &Emu) {
    let program = shlex::split(&g.command).and_then(|w| w.into_iter().next()).unwrap_or_default();
    let name = Path::new(&program).file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let ours = emu.bins.iter().any(|b| name == *b) || (name.starts_with(&emu.id.to_lowercase()) && name.ends_with(".appimage"));
    let Some(mut words) = shlex::split(&g.args).filter(|_| ours && !emu.flatpak.is_empty()) else { return };
    let Some(dir) = words.last().and_then(|rom| Path::new(rom).parent()) else { return };
    let mut all = vec!["run".to_string(), format!("--filesystem={}:ro", dir.display()), emu.flatpak.to_string()];
    all.append(&mut words);
    let Ok(args) = shlex::try_join(all.iter().map(String::as_str)) else { return };
    g.command = "flatpak".into();
    g.args = args;
}

/// Games imported while only the Flatpak existed start `flatpak run ...`. Once a native build is on the PATH
/// they start that instead (no sandbox: vkBasalt, ReShade and the overlay work there).
fn prefer_native(g: &mut LocalGame, emu: &Emu) {
    if emu.flatpak.is_empty() {
        return;
    }
    let bin = emu.bins.iter().find_map(|b| crate::launch::find_in_path(b)).or_else(|| appimage_file(emu));
    prefer_native_with(g, emu, bin);
}

fn prefer_native_with(g: &mut LocalGame, emu: &Emu, bin: Option<PathBuf>) {
    let Some(bin) = bin else { return };
    let is_flatpak = shlex::split(&g.command).and_then(|w| w.into_iter().next()).is_some_and(|c| Path::new(&c).file_name().is_some_and(|n| n == "flatpak"));
    if !is_flatpak {
        return;
    }
    let Some(words) = shlex::split(&g.args) else { return };
    let Some(at) = words.iter().take(4).position(|w| w == emu.flatpak) else { return };
    if words.first().map(String::as_str) != Some("run") {
        return;
    }
    let bin = bin.to_string_lossy().into_owned();
    let (Ok(cmd), Ok(args)) = (shlex::try_join([bin.as_str()]), shlex::try_join(words[at + 1..].iter().map(String::as_str))) else { return };
    g.command = cmd;
    g.args = args;
}

// ---- What is installed -------------------------------------------------------------------------

#[derive(Clone, PartialEq)]
enum Have {
    No,
    /// Flatpak; true = installed for this user (so Morpheus may update and remove it).
    Flatpak(bool),
    /// A program from the system's own package (pacman): `/usr/bin/...` on an Arch-based system.
    Native(PathBuf),
    /// An AppImage or a program on the PATH; true = the AppImage Morpheus manages.
    Program(PathBuf, bool),
}

fn applications() -> PathBuf {
    dirs::home_dir().unwrap_or_default().join("Applications")
}

fn managed_appimage(e: &Emu) -> PathBuf {
    applications().join(format!("{}-morpheus.AppImage", e.name))
}

/// The program picked with Browse, when it is still there.
fn custom_path(e: &Emu) -> Option<PathBuf> {
    let p = load_prefs().get(e.id)?.path.trim().to_string();
    (!p.is_empty()).then(|| crate::library::expand_tilde(&p)).filter(|p| p.is_file())
}

fn have(e: &Emu) -> Have {
    if let Some(p) = custom_path(e) {
        return Have::Program(p, false);
    }
    if e.id == "superzsnes" {
        return zsnes_exe().map_or(Have::No, |p| Have::Program(p, true));
    }
    let own = managed_appimage(e);
    // The AppImage Morpheus downloaded, whether its link is fixed (`appimage`) or looked up on GitHub (`appimage_repo`).
    if (!e.appimage.is_empty() || !e.appimage_repo.is_empty()) && own.is_file() {
        return Have::Program(own, true);
    }
    if let Some(p) = e.bins.iter().find_map(|b| crate::launch::find_in_path(b)) {
        if p.starts_with("/usr/bin") && crate::launch::find_in_path("pacman").is_some() {
            return Have::Native(p);
        }
        return Have::Program(p, false);
    }
    if let Some(p) = appimage_file(e) {
        return Have::Program(p, false);
    }
    if !e.flatpak.is_empty() {
        let user = dirs::home_dir().unwrap_or_default().join(".local/share/flatpak/app").join(e.flatpak);
        if user.is_dir() {
            return Have::Flatpak(true);
        }
        if Path::new("/var/lib/flatpak/app").join(e.flatpak).is_dir() {
            return Have::Flatpak(false);
        }
    }
    if steam_version_installed(e) {
        return Have::Program(PathBuf::from("steam"), false);
    }
    Have::No
}

// ---- Which install to use ---------------------------------------------------------------------

/// The ways an emulator can be installed. Several can exist side by side; the page lets you pick one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Variant {
    Flatpak,
    Native,
    AppImage,
    Steam,
    /// Super ZSNES: the official tar.gz from zsnes.com, unpacked into ~/Applications/SuperZSNES.
    Download,
    /// The program picked with Browse.
    Custom,
}

impl Variant {
    fn id(self) -> &'static str {
        match self {
            Variant::Flatpak => "flatpak",
            Variant::Native => "native",
            Variant::AppImage => "appimage",
            Variant::Steam => "steam",
            Variant::Download => "download",
            Variant::Custom => "custom",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Variant::Flatpak => "Flatpak",
            Variant::Native => "Native (system package)",
            Variant::AppImage => "AppImage",
            Variant::Steam => "Steam version",
            Variant::Download => "Official download (zsnes.com)",
            Variant::Custom => "Chosen program",
        }
    }
    fn from_id(s: &str) -> Option<Variant> {
        [Variant::Flatpak, Variant::Native, Variant::AppImage, Variant::Steam, Variant::Download].into_iter().find(|v| v.id() == s)
    }
}

const RETROARCH_STEAM_APP: &str = "1118310";

/// The builds that exist for this emulator at all (whether installed or not).
fn variants_of(e: &Emu) -> Vec<Variant> {
    if e.id == "superzsnes" {
        return vec![Variant::Download];
    }
    let mut v = Vec::new();
    if !e.flatpak.is_empty() {
        v.push(Variant::Flatpak);
    }
    if !e.pacman.is_empty() || !e.bins.is_empty() {
        v.push(Variant::Native);
    }
    if !e.appimage.is_empty() || !e.appimage_repo.is_empty() {
        v.push(Variant::AppImage);
    }
    if e.id == "retroarch" {
        v.push(Variant::Steam);
    }
    v
}

fn native_bin(e: &Emu) -> Option<PathBuf> {
    e.bins.iter().find_map(|b| crate::launch::find_in_path(b)).filter(|p| p.starts_with("/usr/") || p.starts_with("/bin"))
}

fn appimage_file(e: &Emu) -> Option<PathBuf> {
    crate::memo::get(&format!("appimage:{}", e.id), std::time::Duration::from_secs(3), || find_appimage(e))
}

fn find_appimage(e: &Emu) -> Option<PathBuf> {
    let own = managed_appimage(e);
    if own.is_file() {
        return Some(own);
    }
    let prefix = e.id.to_lowercase();
    let home = dirs::home_dir().unwrap_or_default();
    let dirs = [applications(), home.join("AppImages"), home.join(".local/bin"), home.join("Downloads")];
    dirs.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()).map(|f| f.path()).find(|p| {
        p.file_name().is_some_and(|n| {
            let n = n.to_string_lossy().to_lowercase();
            n.starts_with(&prefix) && n.ends_with(".appimage")
        })
    })
}

fn flatpak_installed(e: &Emu) -> bool {
    !e.flatpak.is_empty()
        && (dirs::home_dir().unwrap_or_default().join(".local/share/flatpak/app").join(e.flatpak).is_dir() || Path::new("/var/lib/flatpak/app").join(e.flatpak).is_dir())
}

fn steam_version_installed(e: &Emu) -> bool {
    e.id == "retroarch" && crate::steam::steam_roots().iter().any(|r| r.join(format!("steamapps/appmanifest_{RETROARCH_STEAM_APP}.acf")).is_file())
}

fn variant_installed(e: &Emu, v: Variant) -> bool {
    match v {
        Variant::Flatpak => flatpak_installed(e),
        Variant::Native => native_bin(e).is_some(),
        Variant::AppImage => appimage_file(e).is_some(),
        Variant::Steam => steam_version_installed(e),
        Variant::Download => zsnes_exe().is_some() && e.id == "superzsnes",
        Variant::Custom => custom_path(e).is_some(),
    }
}

/// The name of the running distribution (`PRETTY_NAME` in /etc/os-release).
pub fn distro_name() -> String {
    std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim().trim_matches('"').to_string())))
        .unwrap_or_else(|| "this system".into())
}

/// The build that suits this distribution best: DuckStation's developer recommends the AppImage; on Arch-based
/// systems an emulator in the repositories is best as the system package (no sandbox, so vkBasalt and ReShade
/// work), one that is not gets its AppImage; everywhere else the Flatpak.
fn recommended(e: &Emu) -> Variant {
    let have_pacman = crate::launch::find_in_path("pacman").is_some();
    let can = variants_of(e);
    if e.id == "superzsnes" {
        return Variant::Download;
    }
    if e.id == "duckstation" {
        return Variant::AppImage;
    }
    if e.flatpak.is_empty() && !e.appimage_repo.is_empty() {
        return Variant::AppImage;
    }
    if have_pacman {
        if !e.pacman.is_empty() && native_pkg(e).is_some() {
            return Variant::Native;
        }
        if can.contains(&Variant::AppImage) {
            return Variant::AppImage;
        }
    }
    if can.contains(&Variant::Flatpak) {
        return Variant::Flatpak;
    }
    *can.first().unwrap_or(&Variant::Flatpak)
}

/// What the user picked, when that build is installed.
fn chosen_variant(e: &Emu, prefs: &Prefs) -> Option<Variant> {
    if custom_path(e).is_some() {
        return Some(Variant::Custom);
    }
    prefs.get(e.id).and_then(|p| Variant::from_id(&p.variant)).filter(|v| variant_installed(e, *v))
}

/// The build that is used now: the pick, or else what `have` finds first.
fn effective_variant(e: &Emu, prefs: &Prefs) -> Option<Variant> {
    chosen_variant(e, prefs).or_else(|| match have(e) {
        Have::No => None,
        Have::Flatpak(_) => Some(Variant::Flatpak),
        Have::Native(_) => Some(Variant::Native),
        Have::Program(_, true) if e.id == "superzsnes" => Some(Variant::Download),
        Have::Program(p, managed) => Some(if managed || p.extension().is_some_and(|x| x.eq_ignore_ascii_case("appimage")) {
            Variant::AppImage
        } else if steam_version_installed(e) && p.as_os_str() == "steam" {
            Variant::Steam
        } else {
            Variant::Native
        }),
    })
}

/// Starts the emulator's own window, with the build the user picked.
fn open_variant(e: &Emu, v: Variant) -> Result<(), String> {
    let mut c = match v {
        Variant::Flatpak => {
            let mut c = Command::new("flatpak");
            c.args(["run", e.flatpak]);
            c
        }
        Variant::Native => Command::new(native_bin(e).ok_or("the system package isn't installed")?),
        Variant::AppImage => Command::new(appimage_file(e).ok_or("the AppImage isn't installed")?),
        Variant::Custom => Command::new(custom_path(e).ok_or("the chosen program is gone")?),
        Variant::Download => Command::new(zsnes_exe().ok_or("Super ZSNES isn't downloaded")?),
        Variant::Steam => {
            let mut c = Command::new("steam");
            c.arg(format!("steam://rungameid/{RETROARCH_STEAM_APP}"));
            c
        }
    };
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|err| format!("could not open {}: {err}", e.name))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

// ---- Super ZSNES ---------------------------------------------------------------------------------

const ZSNES_SITE: &str = "https://www.zsnes.com/";
/// Used when the site's page can't be read (the newest known release).
const ZSNES_FALLBACK: &str = "https://www.zsnes.com/files/SuperZSNES_v0.321.tar.gz";

fn zsnes_dir() -> PathBuf {
    applications().join("SuperZSNES")
}

/// The link to the Linux build in the site's HTML: `files/SuperZSNES_v<version>.tar.gz`.
fn zsnes_link(html: &str) -> Option<String> {
    let at = html.find("files/SuperZSNES_v")?;
    let rest = &html[at..];
    let end = rest.find(".tar.gz")? + ".tar.gz".len();
    let path = &rest[..end];
    if path.contains(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '<' || c == '>') {
        return None;
    }
    Some(format!("{ZSNES_SITE}{path}"))
}

fn is_elf(p: &Path) -> bool {
    let mut magic = [0u8; 4];
    std::fs::File::open(p).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic)).is_ok() && &magic == b"\x7fELF"
}

/// The Super ZSNES program inside `dir` (the unpacked archive; its layout is not known in advance): an
/// executable called like the program, else an AppImage, shallowest first.
fn find_zsnes_exe(dir: &Path) -> Option<PathBuf> {
    fn collect(dir: &Path, depth: u32, out: &mut Vec<(u32, PathBuf)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth > 0 {
                    collect(&p, depth - 1, out);
                }
            } else {
                out.push((3 - depth, p));
            }
        }
    }
    let mut files = Vec::new();
    collect(dir, 3, &mut files);
    files.sort();
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    files
        .iter()
        .map(|(_, p)| p)
        .find(|p| {
            let n = name(p);
            n.contains("zsnes") && !n.ends_with(".so") && !n.contains(".so.") && !n.ends_with(".sh") && !n.ends_with(".png") && !n.ends_with(".txt") && !n.ends_with(".desktop") && is_elf(p)
        })
        .or_else(|| files.iter().map(|(_, p)| p).find(|p| name(p).ends_with(".appimage")))
        .cloned()
}

fn zsnes_exe() -> Option<PathBuf> {
    find_zsnes_exe(&zsnes_dir())
}

/// Downloads the newest Linux build from zsnes.com and unpacks it into ~/Applications/SuperZSNES.
fn fetch_zsnes(h: &crate::progress::Handle) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    h.stage("Looking for the newest release…");
    let page = Command::new("curl")
        .args(["-fsL", "--proto", "=https", "--proto-redir", "=https", "--connect-timeout", "20", "-A", "Mozilla/5.0 (Morpheus)", ZSNES_SITE])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let url = page.as_deref().and_then(zsnes_link).unwrap_or_else(|| ZSNES_FALLBACK.to_string());
    std::fs::create_dir_all(applications()).map_err(|e| e.to_string())?;
    let part = applications().join("SuperZSNES.tar.gz.part");
    h.stage("Downloading Super ZSNES…");
    let r = crate::progress::run(
        h,
        Command::new("curl").args(["-fL", "--progress-bar", "--proto", "=https", "--proto-redir", "=https", "--retry", "2", "--connect-timeout", "20", "-A", "Mozilla/5.0 (Morpheus)", "-o"]).arg(&part).arg(&url),
        Duration::from_secs(120),
    );
    let staging = applications().join("SuperZSNES.new");
    let done = r.and_then(|()| {
        h.stage("Unpacking…");
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
        let st = Command::new("tar").args(["-xzf"]).arg(&part).arg("-C").arg(&staging).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map_err(|e| format!("tar failed: {e}"))?;
        if !st.success() {
            return Err("the download could not be unpacked".to_string());
        }
        let exe = find_zsnes_exe(&staging).ok_or("the download has no Super ZSNES program in it")?;
        let _ = std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755));
        h.stage("Finishing…");
        let _ = std::fs::remove_dir_all(zsnes_dir());
        std::fs::rename(&staging, zsnes_dir()).map_err(|e| e.to_string())
    });
    let _ = std::fs::remove_file(&part);
    let _ = std::fs::remove_dir_all(&staging);
    done
}

/// RetroArch's start command and where its cores are, for the build in use: (program, words before the
/// arguments, core folders). None when RetroArch isn't installed.
pub fn retroarch_setup(rom_dir: &Path) -> Option<(String, Vec<String>, crate::retro::CoreDirs)> {
    let e = EMUS.iter().find(|e| e.id == "retroarch")?;
    let home = dirs::home_dir().unwrap_or_default();
    let same = |p: PathBuf| (p.clone(), p);
    match effective_variant(e, &load_prefs())? {
        Variant::Flatpak => {
            let mut dirs = vec![same(home.join(".var/app/org.libretro.RetroArch/config/retroarch/cores"))];
            for base in [home.join(".local/share/flatpak/app"), PathBuf::from("/var/lib/flatpak/app")] {
                dirs.push((base.join("org.libretro.RetroArch/current/active/files/lib/libretro"), PathBuf::from("/app/lib/libretro")));
            }
            let pre = vec!["run".to_string(), format!("--filesystem={}:ro", rom_dir.display()), e.flatpak.to_string()];
            Some(("flatpak".into(), pre, dirs))
        }
        Variant::Steam => {
            let root = crate::steam::steam_roots().into_iter().map(|r| r.join("steamapps/common/RetroArch")).find(|d| d.is_dir())?;
            let bin = ["retroarch", "retroarch.sh"].iter().map(|b| root.join(b)).find(|p| p.is_file())?;
            Some((bin.to_string_lossy().into_owned(), Vec::new(), vec![same(root.join("cores"))]))
        }
        _ => {
            let bin = custom_path(e).or_else(|| native_bin(e)).or_else(|| e.bins.iter().find_map(|b| crate::launch::find_in_path(b)))?;
            let mut dirs = vec![same(home.join(".config/retroarch/cores"))];
            for d in ["/usr/lib/libretro", "/usr/lib64/libretro", "/usr/lib/x86_64-linux-gnu/libretro", "/usr/lib/retroarch/cores", "/usr/local/lib/libretro"] {
                dirs.push(same(PathBuf::from(d)));
            }
            Some((bin.to_string_lossy().into_owned(), Vec::new(), dirs))
        }
    }
}

/// Sets RetroArch up in the background when something is missing (see `retrosetup`). `games`: the folder
/// "Load Content" should open in. Does nothing when RetroArch isn't installed or is being installed.
pub fn set_up_retroarch(games: Option<String>) {
    let Some(e) = EMUS.iter().find(|e| e.id == "retroarch") else { return };
    if JOBS.lock().is_ok_and(|j| j.contains_key(e.id)) {
        return;
    }
    std::thread::spawn(move || {
        let home = dirs::home_dir().unwrap_or_default();
        let Some((program, _, dirs)) = retroarch_setup(Path::new("/")) else { return };
        let dir = match effective_variant(e, &load_prefs()) {
            Some(Variant::Flatpak) => home.join(".var/app").join(e.flatpak).join("config/retroarch"),
            Some(Variant::Steam) => match Path::new(&program).parent() {
                Some(p) => p.to_path_buf(),
                None => return,
            },
            _ => dirs::config_dir().unwrap_or_else(|| home.join(".config")).join("retroarch"),
        };
        let cores = dirs.into_iter().map(|d| d.0).collect();
        let target = crate::retrosetup::Target { dir, cores, games };
        if crate::retrosetup::needed(&target) {
            start(e, "is ready to use", move |h| crate::retrosetup::run(h, &target));
        }
    });
}

/// The program that starts this emulator's games when it is not a Flatpak (the picked build, or the one found
/// first); None when the Flatpak is the one in use, so the caller falls back to `flatpak run`.
pub fn program_for(id: &str) -> Option<String> {
    let e = EMUS.iter().find(|e| e.id == id)?;
    let p = match effective_variant(e, &load_prefs())? {
        Variant::Flatpak | Variant::Steam => return None,
        Variant::Native => native_bin(e)?,
        Variant::AppImage => appimage_file(e)?,
        Variant::Download => zsnes_exe()?,
        Variant::Custom => custom_path(e)?,
    };
    Some(p.to_string_lossy().into_owned())
}

// ---- Downloading -------------------------------------------------------------------------------

/// None = running, Some = finished and not yet reported.
static JOBS: Mutex<BTreeMap<&'static str, Option<Result<String, String>>>> = Mutex::new(BTreeMap::new());

fn pm_hint() -> &'static str {
    if crate::launch::find_in_path("pacman").is_some() {
        "sudo pacman -S flatpak"
    } else if crate::launch::find_in_path("apt-get").is_some() {
        "sudo apt install flatpak"
    } else if crate::launch::find_in_path("dnf").is_some() {
        "sudo dnf install flatpak"
    } else if crate::launch::find_in_path("zypper").is_some() {
        "sudo zypper install flatpak"
    } else {
        "install the flatpak package with your package manager"
    }
}

const STALL: Duration = Duration::from_secs(600);

fn flatpak(h: &crate::progress::Handle, args: &[&str]) -> Result<(), String> {
    if crate::launch::find_in_path("flatpak").is_none() {
        return Err(format!("Flatpak isn't installed. Install it first ({}) and press Download again", pm_hint()));
    }
    crate::progress::run(h, Command::new("flatpak").args(args), STALL)
}

fn quiet(c: &mut Command) -> &mut Command {
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
}

/// The package the repositories have for this emulator (Arch-based systems only).
fn native_pkg(e: &Emu) -> Option<&'static str> {
    crate::launch::find_in_path("pacman")?;
    // `pacman -Si` takes a long moment and the Emulators page asks about every emulator while it is drawn.
    crate::memo::get(&format!("pkg:{}", e.id), std::time::Duration::from_secs(1800), || {
        e.pacman.iter().copied().find(|p| quiet(Command::new("pacman").args(["-Si", p])).status().is_ok_and(|s| s.success()))
    })
}

/// Asks pacman about every emulator in the background, so the page opens without waiting.
pub fn warm_up() {
    std::thread::spawn(|| {
        for e in EMUS {
            let _ = native_pkg(e);
        }
    });
}

/// Runs pacman as root through polkit (a password prompt).
fn pacman_root(h: &crate::progress::Handle, args: &[&str]) -> Result<(), String> {
    if crate::launch::find_in_path("pkexec").is_none() {
        return Err(format!("pkexec (polkit) isn't installed. Run this in a terminal instead: sudo pacman {}", args.join(" ")));
    }
    crate::progress::run(h, Command::new("pkexec").arg("pacman").args(args), STALL).map_err(|err| {
        format!("{err}. If pacman says a file was not found, update the system first (sudo pacman -Syu) and try again")
    })
}

/// The newest release's AppImage of an emulator whose releases are on GitHub.
fn latest_appimage(e: &Emu) -> Result<String, String> {
    let get = |url: &str| -> Result<String, String> {
        let out = Command::new("curl").args(["-fsSL", "--max-time", "30", "-A", "Mozilla/5.0 (Morpheus)", url]).output().map_err(|e| format!("curl: {e}"))?;
        if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).into_owned()) } else { Err(format!("could not reach {url}")) }
    };
    let atom = get(&format!("https://github.com/{}/releases.atom", e.appimage_repo))?;
    let tags = newest_tags(&atom);
    if tags.is_empty() {
        return Err("no release found".into());
    }
    // The newest release is sometimes published before its files are uploaded: take the newest one that has the AppImage.
    for tag in tags.iter().filter(|t| !t.contains("alpha") && !t.contains("pre-release")).take(8) {
        let html = get(&format!("https://github.com/{}/releases/expanded_assets/{tag}", e.appimage_repo))?;
        if let Some(link) = appimage_link(&html, e.appimage_pick) {
            return Ok(link);
        }
    }
    Err(format!("the newest releases ({}) have no AppImage", tags.iter().take(3).cloned().collect::<Vec<_>>().join(", ")))
}

/// The tags in a GitHub releases feed, newest first.
fn newest_tags(atom: &str) -> Vec<String> {
    atom.split(":Repository/")
        .skip(1)
        .filter_map(|r| r.split('<').next()?.rsplit('/').next().map(|t| t.trim().to_string()))
        .filter(|t| !t.is_empty())
        .collect()
}

/// The AppImage link (whose file name has `pick`) among a release's asset links.
fn appimage_link(html: &str, pick: &str) -> Option<String> {
    html.split('"')
        .find(|s| s.contains("/releases/download/") && s.ends_with(".AppImage") && s.contains(pick) && !s.contains("-dbg") && !s.contains("aarch64"))
        .map(|p| if p.starts_with("http") { p.to_string() } else { format!("https://github.com{p}") })
}

fn install_native(h: &crate::progress::Handle, pkg: &str) -> Result<(), String> {
    h.stage(format!("Installing {pkg} with pacman (a password prompt opens)…"));
    pacman_root(h, &["-S", "--needed", "--noconfirm", pkg])
}

fn fetch(h: &crate::progress::Handle, e: &Emu, update: bool) -> Result<(), String> {
    if e.id == "superzsnes" {
        return fetch_zsnes(h);
    }
    let managed = managed_appimage(e).is_file();
    if !update && !managed {
        if let Some(pkg) = native_pkg(e) {
            install_native(h, pkg)?;
            if !update {
                adopt_flatpak_data(h, e);
            }
            return Ok(());
        }
    }
    // On a pacman system without a repository package, an emulator that publishes an AppImage gets that instead
    // of the sandboxed Flatpak.
    let want_appimage = !e.appimage.is_empty() || managed || (e.flatpak.is_empty() && !e.appimage_repo.is_empty()) || (!e.appimage_repo.is_empty() && crate::launch::find_in_path("pacman").is_some());
    let url = if !want_appimage {
        String::new()
    } else if e.appimage.is_empty() {
        h.stage("Looking for the newest release…");
        latest_appimage(e)?
    } else {
        e.appimage.to_string()
    };
    if !want_appimage && !e.flatpak.is_empty() {
        if update {
            h.stage("Updating…");
            return flatpak(h, &["update", "--user", "--noninteractive", "-y", e.flatpak]);
        }
        h.stage("Adding the Flathub source…");
        flatpak(h, &["remote-add", "--user", "--if-not-exists", "flathub", "https://dl.flathub.org/repo/flathub.flatpakrepo"])?;
        h.stage("Downloading from Flathub (the first one also fetches a runtime, which is large)…");
        return flatpak(h, &["install", "--user", "--noninteractive", "-y", "flathub", e.flatpak]);
    }
    std::fs::create_dir_all(applications()).map_err(|e| e.to_string())?;
    let target = managed_appimage(e);
    let part = target.with_extension("part");
    h.stage(format!("Downloading {}…", e.name));
    let r = crate::progress::run(
        h,
        Command::new("curl").args(["-fL", "--progress-bar", "--proto", "=https", "--proto-redir", "=https", "--retry", "2", "--connect-timeout", "20", "-A", "Mozilla/5.0 (Morpheus)", "-o"]).arg(&part).arg(&url),
        Duration::from_secs(120),
    );
    let done = r.and_then(|()| {
        use std::os::unix::fs::PermissionsExt;
        let mut magic = [0u8; 4];
        std::fs::File::open(&part).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic)).map_err(|e| e.to_string())?;
        if &magic != b"\x7fELF" {
            return Err("the download is not a program".to_string());
        }
        h.stage("Finishing…");
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755)).and_then(|()| std::fs::rename(&part, &target)).map_err(|e| e.to_string())
    });
    let _ = std::fs::remove_file(&part);
    if done.is_ok() && !update {
        adopt_flatpak_data(h, e);
    }
    done
}

// ---- Taking the Flatpak's settings along ----------------------------------------------------------

/// A Flatpak keeps its files in `~/.var/app/<id>/{config,data}`; the same program outside the sandbox looks in
/// `~/.config` and `~/.local/share`. Which entries of those two folders belong to the emulator (not the
/// runtime's own: fonts, dconf, pulse ...) is told by the name: it holds the emulator's id or one of its programs.
fn flatpak_entries(e: &Emu) -> Vec<(PathBuf, PathBuf)> {
    flatpak_entries_in(e, &dirs::home_dir().unwrap_or_default())
}

fn flatpak_entries_in(e: &Emu, home: &Path) -> Vec<(PathBuf, PathBuf)> {
    if e.flatpak.is_empty() {
        return Vec::new();
    }
    let app = home.join(".var/app").join(e.flatpak);
    let mut needles: Vec<String> = vec![e.id.to_lowercase()];
    needles.extend(e.bins.iter().map(|b| b.to_lowercase()));
    let mut out = Vec::new();
    for (from, to) in [("config", home.join(".config")), ("data", home.join(".local/share"))] {
        let Ok(rd) = std::fs::read_dir(app.join(from)) else { continue };
        let mut found: Vec<_> = rd
            .flatten()
            .filter(|f| {
                let n = f.file_name().to_string_lossy().to_lowercase();
                needles.iter().any(|w| n.contains(w.as_str()))
            })
            .map(|f| (f.path(), to.join(f.file_name())))
            .collect();
        found.sort();
        out.extend(found);
    }
    out
}

/// Is there anything of the Flatpak's to take along?
fn has_flatpak_data(e: &Emu) -> bool {
    flatpak_entries(e).iter().any(|(from, _)| from.exists())
}

/// Copies the Flatpak's settings, BIOS, memory cards and saves to where the native build or the AppImage looks,
/// with `cp -a` (nothing is moved: the Flatpak keeps working). A folder that already exists is left alone unless
/// `replace` is set; then the old one is renamed `<name>.morpheus-backup` first, so nothing is lost.
/// Returns what was copied, or Ok(empty) when there was nothing to do.
fn copy_flatpak_data(e: &Emu, replace: bool) -> Result<Vec<String>, String> {
    let mut done = Vec::new();
    for (from, to) in flatpak_entries(e) {
        let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if to.exists() {
            if !replace {
                continue;
            }
            let backup = to.with_file_name(format!("{name}.morpheus-backup"));
            if backup.exists() {
                return Err(format!("{} already exists; move it away first", backup.display()));
            }
            std::fs::rename(&to, &backup).map_err(|err| format!("could not back up {}: {err}", to.display()))?;
        }
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d).map_err(|err| err.to_string())?;
        }
        let out = Command::new("cp").arg("-a").arg(&from).arg(&to).stdin(Stdio::null()).output().map_err(|err| format!("cp: {err}"))?;
        if !out.status.success() {
            return Err(format!("could not copy {}: {}", from.display(), String::from_utf8_lossy(&out.stderr).trim()));
        }
        done.push(name);
    }
    Ok(done)
}

/// After a native build or an AppImage was installed: brings along the Flatpak's data if the Flatpak had any.
fn adopt_flatpak_data(h: &crate::progress::Handle, e: &Emu) {
    if !has_flatpak_data(e) {
        return;
    }
    h.stage("Copying the Flatpak's settings and saves…");
    match copy_flatpak_data(e, false) {
        Ok(done) if !done.is_empty() => crate::launchlog::log(&format!("{}: copied the Flatpak's data ({}) to the native one", e.name, done.join(", "))),
        Ok(_) => {}
        Err(err) => crate::launchlog::log(&format!("{}: could not copy the Flatpak's data: {err}", e.name)),
    }
}

fn remove(h: &crate::progress::Handle, e: &Emu, have: &Have) -> Result<(), String> {
    h.stage("Removing…");
    match have {
        Have::Flatpak(true) => flatpak(h, &["uninstall", "--user", "--noninteractive", "-y", e.flatpak]),
        Have::Program(_, true) if e.id == "superzsnes" => std::fs::remove_dir_all(zsnes_dir()).map_err(|e| e.to_string()),
        Have::Program(p, true) => std::fs::remove_file(p).map_err(|e| e.to_string()),
        Have::Native(p) => {
            let out = Command::new("pacman").args(["-Qoq"]).arg(p).stdin(Stdio::null()).stderr(Stdio::null()).output().map_err(|e| e.to_string())?;
            let pkg = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if pkg.is_empty() || pkg.contains(char::is_whitespace) {
                return Err("could not tell which package owns it".into());
            }
            pacman_root(h, &["-Rs", "--noconfirm", &pkg])
        }
        _ => Err("it wasn't installed for this user by Morpheus or Flatpak".into()),
    }
}

/// The progress task of each emulator that is being worked on.
static TASK_OF: Mutex<BTreeMap<&'static str, u64>> = Mutex::new(BTreeMap::new());

fn start(e: &'static Emu, verb: &'static str, work: impl FnOnce(&crate::progress::Handle) -> Result<(), String> + Send + 'static) {
    let h = crate::progress::begin(format!("{} — {}", e.name, if verb.contains("removed") { "removing" } else if verb.contains("up to date") { "updating" } else { "installing" }));
    if let Ok(mut j) = JOBS.lock() {
        j.insert(e.id, None);
    }
    if let Ok(mut t) = TASK_OF.lock() {
        t.insert(e.id, h.id);
    }
    std::thread::spawn(move || {
        let r = work(&h).map(|()| format!("{} {verb}", e.name)).map_err(|err| format!("{}: {err}", e.name));
        if let Ok(mut t) = TASK_OF.lock() {
            t.remove(e.id);
        }
        drop(h);
        if let Ok(mut j) = JOBS.lock() {
            j.insert(e.id, Some(r));
        }
    });
}

pub fn any_job() -> bool {
    JOBS.lock().is_ok_and(|j| !j.is_empty())
}

/// Messages of the jobs that finished since the last call.
pub fn finished() -> Vec<String> {
    let Ok(mut j) = JOBS.lock() else { return Vec::new() };
    let done: Vec<&str> = j.iter().filter(|(_, v)| v.is_some()).map(|(k, _)| *k).collect();
    done.iter().filter_map(|k| j.remove(k).flatten()).map(|r| r.unwrap_or_else(|e| e)).collect()
}

fn open(e: &Emu, have: &Have) -> Result<(), String> {
    let mut c = match have {
        Have::Flatpak(_) => {
            let mut c = Command::new("flatpak");
            c.args(["run", e.flatpak]);
            c
        }
        Have::Program(p, _) | Have::Native(p) => Command::new(p),
        Have::No => return Ok(()),
    };
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|err| format!("could not open {}: {err}", e.name))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

// ---- The sidebar's emulator menu ---------------------------------------------------------------

/// An installed emulator, for the sidebar.
#[derive(Clone)]
pub struct Installed {
    pub id: &'static str,
    pub name: &'static str,
    pub systems: &'static str,
}

static INSTALLED_CACHE: Mutex<Option<(std::time::Instant, Vec<Installed>)>> = Mutex::new(None);

/// The emulators that are installed (Flatpak, AppImage or on the PATH). The check looks at the disk, so the
/// answer is kept for a few seconds: the sidebar asks every frame while its menu is open.
pub fn installed() -> Vec<Installed> {
    if let Ok(c) = INSTALLED_CACHE.lock() {
        if let Some((at, v)) = c.as_ref() {
            if at.elapsed() < Duration::from_secs(3) {
                return v.clone();
            }
        }
    }
    let v: Vec<Installed> = EMUS
        .iter()
        .filter(|e| have(e) != Have::No)
        .map(|e| Installed { id: e.id, name: e.name, systems: e.systems })
        .collect();
    if let Ok(mut c) = INSTALLED_CACHE.lock() {
        *c = Some((std::time::Instant::now(), v.clone()));
    }
    v
}

/// Starts an emulator's own window (the same as Settings → Emulators → Open).
pub fn open_by_id(id: &str) -> Result<(), String> {
    let e = EMUS.iter().find(|e| e.id == id).ok_or_else(|| "unknown emulator".to_string())?;
    match effective_variant(e, &load_prefs()) {
        Some(v) => open_variant(e, v),
        None => Ok(()),
    }
}

// ---- The settings page -------------------------------------------------------------------------

#[derive(Default)]
pub struct Page {
    prefs: Option<Prefs>,
}

impl Page {
    /// Draws one card per emulator. Returns a status message.
    pub fn show(&mut self, ui: &mut egui::Ui) -> Option<String> {
        let prefs = self.prefs.get_or_insert_with(load_prefs);
        let mut say = None;
        let mut dirty = false;
        let mut busy: HashMap<&str, bool> = HashMap::new();
        if let Ok(j) = JOBS.lock() {
            busy.extend(j.iter().map(|(k, v)| (*k, v.is_none())));
        }
        let distro = distro_name();
        for e in EMUS {
            let have = have(e);
            let rec = recommended(e);
            let using = effective_variant(e, prefs);
            ui.add_space(6.0);
            egui::Frame::group(ui.style()).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(e.name).strong().size(15.0));
                    ui.weak(e.systems);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match using {
                        Some(v) => ui.label(egui::RichText::new(format!("Using: {}", v.label())).color(egui::Color32::from_rgb(120, 200, 140))),
                        None => ui.weak("Not installed"),
                    });
                });
                ui.add_space(4.0);
                // Which build to use, and which one suits this distribution.
                ui.horizontal(|ui| {
                    ui.label("Version:");
                    let picked = chosen_variant(e, prefs);
                    let current = match picked {
                        Some(v) => v.label().to_string(),
                        None => format!("Automatic{}", using.map(|v| format!(" ({})", v.label())).unwrap_or_default()),
                    };
                    egui::ComboBox::from_id_salt(("emu-variant", e.id)).width(260.0).selected_text(current).show_ui(ui, |ui| {
                        if ui.selectable_label(picked.is_none(), "Automatic").clicked() {
                            let mut p = prefs.get(e.id).cloned().unwrap_or_default();
                            p.variant.clear();
                            prefs.insert(e.id.to_string(), p);
                            dirty = true;
                            say = Some(format!("{}: using the automatic choice", e.name));
                        }
                        for v in variants_of(e) {
                            let installed = variant_installed(e, v);
                            let mut text = v.label().to_string();
                            if v == rec {
                                text.push_str("  · recommended");
                            }
                            text.push_str(if installed { "  · installed" } else { "  · not installed" });
                            let r = ui.add_enabled(installed, egui::Button::selectable(picked == Some(v), text));
                            if r.clicked() {
                                let mut p = prefs.get(e.id).cloned().unwrap_or_default();
                                p.variant = v.id().to_string();
                                prefs.insert(e.id.to_string(), p);
                                dirty = true;
                                say = Some(format!("{} will use the {}", e.name, v.label()));
                            }
                        }
                    });
                    ui.weak(format!("Recommended for {distro}: {}", rec.label()));
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if busy.get(e.id) == Some(&true) {
                        let snap = TASK_OF.lock().ok().and_then(|t| t.get(e.id).copied()).and_then(crate::progress::snapshot);
                        match snap {
                            Some(s) => {
                                match s.frac {
                                    Some(f) => {
                                        ui.add(egui::ProgressBar::new(f).desired_width(180.0).text(format!("{:.0}%", f * 100.0)));
                                    }
                                    None => {
                                        ui.spinner();
                                    }
                                }
                                ui.label(&s.stage);
                                ui.weak(crate::progress::clock(s.elapsed));
                                if ui.button("Cancel").clicked() {
                                    crate::progress::cancel(s.id);
                                }
                            }
                            None => {
                                ui.spinner();
                                ui.label("Finishing…");
                            }
                        }
                        return;
                    }
                    if have == Have::No {
                        if ui.button(format!("Download ({})", rec.label())).clicked() {
                            say = Some(format!("{}: download started", e.name));
                            start(e, "installed. Import ROMs to add its games", move |h| fetch(h, e, false));
                        }
                        return;
                    }
                    if ui.button("Open").on_hover_text("Controllers, graphics and BIOS are set up inside the emulator").clicked() {
                        say = match using.map(|v| open_variant(e, v)) {
                            Some(Err(err)) => Some(err),
                            _ => Some(format!("Opening {}…", e.name)),
                        };
                    }
                    if matches!(have, Have::Flatpak(_)) && crate::launch::find_in_path("pacman").is_some() {
                        if ui
                            .button("Install native")
                            .on_hover_text("Installs the system package (no sandbox, so vkBasalt and ReShade work). The Flatpak stays, but the native one is used first. Its settings, BIOS and saves are copied along")
                            .clicked()
                        {
                            say = Some(format!("{}: installing the native build…", e.name));
                            start(e, "installed (native)", move |h| match native_pkg(e) {
                                Some(pkg) => install_native(h, pkg).map(|()| adopt_flatpak_data(h, e)),
                                None if !e.appimage_repo.is_empty() => fetch(h, e, false),
                                None => Err("the repositories have no native package for it".into()),
                            });
                        }
                    }
                    if custom_path(e).is_some() {
                        return;
                    }
                    if matches!(have, Have::Native(_) | Have::Program(..)) && has_flatpak_data(e) {
                        if ui
                            .button("Copy Flatpak data")
                            .on_hover_text("Copies the Flatpak's settings, BIOS, memory cards and saves to where this install looks (cp -a). A folder that is already there is kept as <name>.morpheus-backup. The Flatpak keeps its own")
                            .clicked()
                        {
                            say = Some(match copy_flatpak_data(e, true) {
                                Ok(done) if done.is_empty() => format!("{}: the Flatpak has no data to copy", e.name),
                                Ok(done) => format!("{}: copied {} from the Flatpak", e.name, done.join(", ")),
                                Err(err) => format!("{}: {err}", e.name),
                            });
                        }
                    }
                    if matches!(have, Have::Native(_)) {
                        ui.weak("updates with the system");
                        if ui.button("Remove").on_hover_text("Removes the package with pacman; its saves and settings stay").clicked() {
                            let have = have.clone();
                            say = Some(format!("{}: removing…", e.name));
                            start(e, "removed", move |h| remove(h, e, &have));
                        }
                    }
                    if matches!(have, Have::Flatpak(true) | Have::Program(_, true)) {
                        if ui.button("Update").clicked() {
                            say = Some(format!("{}: checking for an update…", e.name));
                            start(e, "is up to date", move |h| fetch(h, e, true));
                        }
                        if ui.button("Remove").on_hover_text("Removes the program; its saves and settings stay").clicked() {
                            let have = have.clone();
                            say = Some(format!("{}: removing…", e.name));
                            start(e, "removed", move |h| remove(h, e, &have));
                        }
                    }
                });
                let mut p = prefs.get(e.id).cloned().unwrap_or_default();
                let mut changed = false;
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Program:");
                    if ui.button("Browse…").on_hover_text("Pick the emulator's program or AppImage yourself").clicked()
                        && let Some(path) = crate::ui::pick_program(e.name)
                    {
                        p.path = path;
                        changed = true;
                    }
                    if !p.path.is_empty() {
                        if ui.button("Clear").clicked() {
                            p.path.clear();
                            changed = true;
                        }
                        ui.weak(&p.path);
                    } else {
                        ui.weak("found automatically");
                    }
                });
                ui.horizontal(|ui| {
                    if !e.fullscreen.is_empty() {
                        changed |= ui.checkbox(&mut p.fullscreen, "Start games in fullscreen").changed();
                    }
                    ui.label("Extra arguments:");
                    changed |= ui.add(egui::TextEdit::singleline(&mut p.args).desired_width(220.0)).changed();
                });
                if changed {
                    prefs.insert(e.id.to_string(), p);
                    dirty = true;
                }
            });
        }
        if dirty {
            if let Err(e) = save_prefs(prefs) {
                say = Some(format!("Could not save: {e}"));
            }
        }
        say
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_flatpaks_data() {
        let home = tempfile::tempdir().unwrap();
        let app = home.path().join(".var/app/net.pcsx2.PCSX2");
        std::fs::create_dir_all(app.join("config/PCSX2/inis")).unwrap();
        std::fs::create_dir_all(app.join("config/fontconfig")).unwrap();
        std::fs::write(app.join("config/PCSX2/inis/PCSX2.ini"), "x").unwrap();
        let emu = EMUS.iter().find(|e| e.id == "pcsx2").unwrap();
        let found = flatpak_entries_in(emu, home.path());
        assert_eq!(found, [(app.join("config/PCSX2"), home.path().join(".config/PCSX2"))]);
        let none = flatpak_entries_in(EMUS.iter().find(|e| e.id == "duckstation").unwrap(), home.path());
        assert!(none.is_empty());
    }

    #[test]
    fn super_zsnes_link_and_program() {
        let html = r#"<a href="files/SuperZSNES_v0.322.tar.gz">Download</a> <a href="files/SuperZSNES_v0.322.dmg">"#;
        assert_eq!(zsnes_link(html).unwrap(), "https://www.zsnes.com/files/SuperZSNES_v0.322.tar.gz");
        assert!(zsnes_link("<a href=\"nothing\">").is_none());
        let d = tempfile::tempdir().unwrap();
        let inner = d.path().join("SuperZSNES_v0.322/lib");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("libzsnes.so"), b"\x7fELFxx").unwrap();
        std::fs::write(d.path().join("SuperZSNES_v0.322/SuperZSNES"), b"\x7fELFxx").unwrap();
        std::fs::write(d.path().join("SuperZSNES_v0.322/readme-zsnes.txt"), b"hi").unwrap();
        assert_eq!(find_zsnes_exe(d.path()).unwrap(), d.path().join("SuperZSNES_v0.322/SuperZSNES"));
    }

    #[test]
    fn finds_the_newest_appimage() {
        let atom = "<id>tag:github.com,2008:https://github.com/x/releases</id><id>tag:github.com,2008:Repository/15379620/v2.9.243</id><id>tag:github.com,2008:Repository/15379620/v2.9.242</id>";
        assert_eq!(newest_tags(atom), ["v2.9.243", "v2.9.242"]);
        let html = r#"<a href="/PCSX2/pcsx2/releases/download/v2.9.243/pcsx2-v2.9.243-linux-appimage-x64-Qt.AppImage">a</a><a href="/PCSX2/pcsx2/releases/download/v2.9.243/pcsx2-v2.9.243-linux-flatpak-x64-Qt.flatpak">b</a>"#;
        assert_eq!(appimage_link(html, "appimage-x64-Qt").unwrap(), "https://github.com/PCSX2/pcsx2/releases/download/v2.9.243/pcsx2-v2.9.243-linux-appimage-x64-Qt.AppImage");
        assert!(appimage_link(html, "Linux64").is_none());
    }

    #[test]
    fn flatpak_games_use_the_native_build_when_there_is_one() {
        let emu = EMUS.iter().find(|e| e.id == "pcsx2").unwrap();
        let mut g = LocalGame { command: "'flatpak'".into(), args: "'run' '--filesystem=/r:ro' 'net.pcsx2.PCSX2' '-batch' '--' '/r/a b.iso'".into(), ..Default::default() };
        prefer_native_with(&mut g, emu, Some(PathBuf::from("/usr/bin/pcsx2-qt")));
        assert_eq!(shlex::split(&g.command).unwrap(), ["/usr/bin/pcsx2-qt"]);
        assert_eq!(shlex::split(&g.args).unwrap(), ["-batch", "--", "/r/a b.iso"]);
    }

    #[test]
    fn settings_go_before_the_rom() {
        let emu = |id: &str| EMUS.iter().find(|e| e.id == id).unwrap();
        let on = Pref { fullscreen: true, args: String::new(), variant: String::new(), path: String::new() };
        let words = |a: &str, id: &str| shlex::split(&with_pref(a, emu(id), &on).unwrap()).unwrap();
        assert_eq!(words("-batch -- '/r/a b.iso'", "pcsx2"), ["-batch", "-fullscreen", "--", "/r/a b.iso"]);
        assert_eq!(words("run x.Y -b -e /r/g.iso", "dolphin"), ["run", "x.Y", "-b", "-C", "Dolphin.Display.Fullscreen=True", "-e", "/r/g.iso"]);
        assert_eq!(words("/r/g.gba", "mgba"), ["-f", "/r/g.gba"]);
        assert!(with_pref("/r/g.gba", emu("mgba"), &Pref::default()).is_none());
    }
}
