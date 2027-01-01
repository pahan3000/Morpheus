# Changelog

- **Cheat Engine for Linux:** Download / Update button with the version and a check for updates.
- **Keep drives awake** (Settings → Maintenance): turns off NVMe sleep and hard drive spin-down, with Undo.
- **HelixSR Speed boost and GPU mode** in the OptiScaler.ini options.
- **Performance log: what a freeze waited for.** For seconds with a freeze: what the game's main threads were doing,
  lowest graphics card clock and power, disk delay and shader cache growth; Proton, Mesa and game build at the start.
- **Much more detailed performance log.** Every second: FPS and frame times, CPU, GPU, video memory, RAM, swap, disk,
  other busy programs, driver errors; system details at the start and a summary at the end.
- **DLL bars.** A game's WINEDLLOVERRIDES list is now one small bar per DLL; ✕ stops that DLL being loaded, found ones too.
  Under them is the full WINEDLLOVERRIDES line Morpheus will set.
- **Download Cheat Engine button.** Opens the official page, then **Install Cheat Engine** runs the downloaded installer; Morpheus finds it by itself.
- **Use the add-on as the default upscaler.** Tick for the HelixSR type (global and per game): untick to start with
  HelixSR's DLSS and keep HLX FSR 4 / DittoSR for OptiScaler's menu.
- **Cover and playtime bar are the same width** in the overlay, as in Playnite.
- **FPS panel highlight like Playnite.** Softer fade on the chosen preset and sync mode, faint controller focus; "Disable FPS cap" no longer stays lit.
- **DittoSR with HelixSR.** Upscaler add-on **DittoSR** can now be picked with the HelixSR type. It is swapped in as the FSR
  upscaler (the old way stopped games from booting there).
- **Overlay looks more like the Playnite one.** Segoe-style font, thin card borders, new playtime bar and spacing; volume sits under the
  FPS card. The "Show Morpheus" button and the text under SYNC MODE are removed.
- **Taskbar no longer stays invisible after Suspend** (KDE). Suspending now restores the Plasma panel itself instead of
  waiting for the overlay to finish closing, and so does quitting Morpheus.
- **In-game menu saves stick.** Values saved in the OptiScaler / HelixSR menu (upscaler, DLSS and spoofing included) are no longer
  overwritten at launch; changing the option in Morpheus still overrides them. A saved `helixsr.ini` is also kept when GOverlay reinstalls its files.
- **Ray tracing on Polaris.** New "RT performance" preset. "Emulates RT" now sets `RADV_EXPERIMENTAL` and `RADV_PERFTEST`, and there is a new
  `radv_enable_float16_gfx8` tweak (both under Graphics). Gears of War: E-Day, DOOM: The Dark Ages and Indiana Jones get both switched on once.
- **RUNE / CODEX achievements.** Manage Achievements now shows the emulator's save folder before the first unlock.
A small game launcher for Linux (Rust + egui). First version:

- **Steam library, display only.** Reads the installed games straight from Steam's own
  files (library folders and app manifests, native and Flatpak, multiple drives).
  No login, no network, no sync. Proton/runtimes are hidden; covers come from Steam's
  local artwork cache when Steam has downloaded them.
- **Local games.** Drag a game's `.exe` (or AppImage, or its folder) onto the window, or let Morpheus scan your
  games folders (see 0.9.8 below). You can still add anything by hand with "Add game": a path, or a full
  command such as `wine /path/game.exe`, plus optional arguments, working directory and cover image.
  Stored in `~/.config/morpheus/local_games.json`.
- **Per-game toggles (details panel).** FPS limit (custom presets, decimals ok), ReShade/vkBasalt,
  FSR upscaler, and Tweaks (GameMode + DXVK helpers). Written into Steam launch options or
  applied directly for local games. Settings live in `~/.config/morpheus/settings.json`.
- **Settings window.** Editable FPS preset list (add as many as you want, including 59.94 etc.),
  default toggles for new games. Launch options are written even while Steam is open.
- **GOverlay.** Still available from the top bar for the full overlay UI. Morpheus's toggles inject
  the same kind of env vars GOverlay would set.

- **Suspend / Resume.** While a game is running, the details panel has a Suspend button,
  and a global hotkey (default **Ctrl+Alt+S**) suspends/resumes the running game even while it
  has focus. Morpheus finds the game's whole process tree (Wine/Proton included) and freezes it
  with SIGSTOP; resume sends SIGCONT. A suspended game gets an orange dot. No daemon needed.
  - Local games are found through a `MORPHEUS_GAME` variable Morpheus sets when it starts them;
    Steam games through the `SteamGameId` variable Steam sets. A game started some other way
    (outside Morpheus and Steam) is not found.
  - The hotkey reads keyboards from `/dev/input`, so it needs the `input` group:
    `sudo usermod -aG input $USER`, then log out and in. The status bar says if it can't work.
    The key press is not grabbed; the game still receives it.
  - Change it in Settings → Overlay and alerts → Suspend hotkey (type it, or press **Capture** and then the key), or in
    `~/.config/morpheus/settings.json`: `{"suspend_hotkey": "ctrl+alt+f9"}`
    (needs Ctrl, Alt or Super plus one key: a-z, 0-9, F1-F12, Pause, Insert, ...). Changes apply at once,
    no restart.
  - Suspending also stops audio and network for that game; online games may disconnect.
  - **Minimize on suspend** (Settings, on by default): the window is minimized *before* the game is
    frozen, from the button and from the hotkey, and brought back on resume. On **KDE Plasma** (Wayland
    or X11) this uses KWin's own scripting interface through `gdbus`, nothing to install. On other
    desktops it needs `xdotool` (X11 / XWayland, which is where Proton games run by default). The
    status bar says which method took the request, or what is missing.
  - Desktop notification on each press if `notify-send` is installed.

- **Controller support and hotkeys.** Morpheus can be used with a game controller, and the hotkeys
  work from the keyboard and from the controller. Moving around follows Playnite's desktop mode.
  - **Moving around** (only while Morpheus has the focus; Settings → Overlay and alerts → Controller turns it off):
    D-pad or left stick moves (hold to repeat), **A** selects / plays the game, **B** opens the selected
    game's menu (play, folder, FPS, effects ...); from the top bar, a group header or the details panel B goes
    back to the game list; with a menu or dropdown open B closes just that; inside a window B closes it.
    **X** folds / unfolds the group (or suspends / resumes the selected running game), **Y** jumps to the search box,
    **LB / RB** step along the top bar icons (menu, All / Steam / Local, FPS / FX / UP / AVX / TW; the first press enters the
    bar), **LT / RT** jump across the gap in the top bar (left icons / right icons), **Start** opens / closes the main
    "Morpheus" menu (Settings is in it; Start also closes Settings when it is open). Right from the list goes into the
    details panel. In **Settings**, LB / RB go to the previous / next section, LT jumps to the top and RT to the
    Close button. In other windows LB / RB step through the fields, like Shift+Tab / Tab. After a menu opened
    with the controller closes, the focus goes back to where it was.
    The first press after using the mouse only shows the highlight ring, then it moves. Using the mouse
    or keyboard hides the ring again. The bottom bar shows the button hints (Cross / Circle / Square /
    Triangle on PlayStation pads). On a keyboard, Tab, the arrow keys, Enter and Esc move the same way once something has the focus.
  - **Ignore the mouse while using a controller** (Settings → Overlay and alerts, off by default): a bumped mouse or
    touchpad cannot steal the focus or click something over Morpheus's window. A quick shake of the mouse, or any key,
    gives it back. Saved as `pad_block_mouse`.
  - **Controller hotkeys** work while a game has the focus: Settings → Overlay and alerts → **Suspend hotkey** and
    **Show overlay**. Click **Capture**, hold the buttons (for example `Back + A` or `LB + RB + Y`),
    let go. Pick combos that start with Back, Start or Guide: the buttons of a combo that went off are not
    used for moving in Morpheus until you let go, but the game still sees them. None are set by default.
    The bigger combo wins when two complete at once.
  - **Show overlay** brings the window to the front from inside a game and minimizes it again.
    Also available on the keyboard (Settings → Overlay and alerts → Show overlay, `window_hotkey`). Some
    desktops (Wayland) may not let a program take the focus; minimizing always works.
  - Controllers are read from `/dev/input` like the keyboard hotkey, with nothing extra to install, and
    plugging one in later is noticed within two seconds. Logged-in users normally may read them already;
    otherwise the status bar says so, and `sudo usermod -aG input $USER` (then log out and in) fixes it.
    Several controllers work together; a controller that Steam Input shows twice does not press twice.
  - Face buttons follow where they sit (A = bottom). Xbox, PlayStation, Switch Pro and Steam Deck
    controllers are mapped; other pads work when the kernel reports them as a gamepad.
  - Saved in settings.json as `pad_hotkey_suspend`, `pad_hotkey_window` (like `"Back+A"`), `window_hotkey`, `pad_nav`.

- **Launch options (global).** The "Launch options" button in the top bar opens one editor for
  everything you want added to every game. Paste or type anything, in any mix:
  - a Steam line: `MANGOHUD=1 DXVK_ASYNC=1 gamemoderun %command% -novid`
  - one `KEY=value` per line (`export KEY=value` and `# comments` are fine)
  - plain arguments: `-windowed`
  - wrappers with their own arguments and `%command%` anywhere, even more than once:
    `gamescope -W 1920 -H 1080 -- env gamemoderun %command%`
  Morpheus shows how it read the text, warns about likely mistakes (a `KEY=value` stuck behind
  arguments, `%command%` twice, a program that isn't installed) and can rewrite it as one clean
  line ("Tidy up"). Only an unclosed quote is rejected.
  - **Local games** get it applied directly when Morpheus starts them.
  - **Steam games** get it automatically too: Morpheus writes the line into each game's Launch Options
    in Steam's own settings (`userdata/<id>/config/localconfig.vdf`). Steam rewrites that file when it
    closes, so Morpheus writes only while Steam is closed, and catches up as soon as you close it
    (the status bar says when something is waiting). Starting a Steam game from Morpheus while Steam is
    closed applies it first.
  - **Safe by design:** a game is only touched when its Launch Options in Steam are empty or are
    exactly what Morpheus wrote before, so anything you set in Steam yourself (or with GOverlay) stays.
    Clearing Morpheus's options removes only Morpheus's lines. A copy of the original file is saved as
    `localconfig.vdf.morpheus-backup` before the first change.
  - Saved in `~/.config/morpheus/launch_options.json`; what Morpheus wrote in `steam_applied.json`.

## Automatic releases

- Changing the RELEASE file on main publishes a release with Morpheus-linux.tar.gz.

## Morpheus updates

- Settings → Updates can check for a newer Morpheus release and update to it.

## Faster rebuilds

- The release build keeps its earlier work (incremental, no LTO), so small changes build faster.

## Experimental: grouped patching

- RCJIT "Experimental" preset: code spots are patched in groups instead of one at a time.

## Unreleased: Cheat Engine

- "Find table" searches FearLess and adds the next table that is downloaded (also from a zip, rar or 7z).
- The table's entries are listed in the trainer panel and settings and can be switched there (through a script Morpheus gives Cheat Engine, or the table's hotkeys).
- Cheat Engine in the trainer settings: choose its program once, add a cheat table per game, start it in the game's Proton prefix (also from the overlay). It closes with the game.

## Unreleased: overlay look

- Fixed: cheats left switched on are now switched on in a freshly started trainer, without opening the overlay.
- The overlay is laid out like the Playnite overlay: Show Morpheus in the main menu, FPS and volume cards in the same places and sizes, output devices under the volume bar.

## Unreleased: trainer layout

- The overlay's trainer panel takes the place of the main buttons, with plain text rows like the Playnite overlay.
- Trainer section with cheat switches in the Edit Game window (Trainer tab) and the trainer window.

## Unreleased: the rest of the Playnite overlay's settings

- Fixed: the mouse did not work in the in-game overlay with a controller connected.
- Num Lock is now kept on (can be turned off under Settings > Overlay).
- Trainer button in the overlay: start, start with game, download / update / find / import / remove, and cheat switches with remembered values (keys are pressed when the overlay closes).
- Overlay buttons: Suspend, Show Morpheus, Discord, Web browser, Screenshot folder, Record, Record recent, Streaming; switches for the battery, FPS limiter and sound panels.
- Playtime: subtract suspended time, exclude short sessions.

## Experimental: faster index shuffle

- RCJIT "Experimental" preset: vpermd / vpermps done with AVX instructions instead of one value at a time.

## Experimental preset, HLX FSR 4 for HelixSR

- RCJIT: "Legacy" preset replaced by "Experimental".
- HelixSR: HLX FSR 4 and HLX FSR 4 Full can be chosen as upscaler add-on.

## GPU booster switch and RCJIT preset

- Settings → Maintenance → GPU booster: remove or restore CachyOS's GPU Boosters.
- RCJIT: new "Recommended" preset (the old one is now "Original") and checkboxes for the speed fixes.

## RCJIT more AVX1 translations (experimental)

- Permutes, widening moves, shifts and shuffles now use AVX only.
- "Fast but not fused packed-double FMA" now covers all FMA forms (faster, slightly less precise). Off by default.

## RCJIT AVX1 fast translations (experimental)

- Older Intel CPUs: common AVX2 operations now use AVX only, with much shorter code.

## RCJIT fewer AVX/SSE switches

- Older Intel CPUs: translated code no longer writes upper register halves twice.

## RCJIT hottest spot fixed

- The spot causing 99% of slow exceptions in Gears of War: E-Day now uses a normal jump.

## RCJIT hot spot report

- rcjit.log now lists the spots that raise the most slow exceptions (HOT-INT3).

## RCJIT speed patch 2

- The translator can now reach free space further away, fixing more slow spots.

## RCJIT speed patch

- "Build from source" now patches the translator so fewer spots raise a slow exception.
- Fixed the build failing while compiling AsmJit.

## ReShade

Per game, "Enable ReShade" picks one of three routes (Method: Auto / ReShade DLL / Vulkan):

- **ReShade DLL** (Direct3D 9/10/11/12, OpenGL games under Wine / Proton): GOverlay's ReShade if it is
  installed there, otherwise Morpheus's own library (the DLL is linked into the game folder under the
  hook name you pick in "ReShade setup…").
- **With an OptiScaler / HelixSR upscaler** the DLL doesn't take `dxgi.dll` (OptiScaler wants that
  name). It is linked as `ReShade64.dll` and `LoadReshade=true` is set in the game's `OptiScaler.ini`,
  the method OptiScaler documents. If the game folder has no `OptiScaler.ini` yet, Morpheus starts from
  the payload's copy; if there is none either, start the game once, then launch again.
- **vkBasalt** (Vulkan-native games, where a ReShade DLL hooks nothing: it starts, logs, draws
  nothing): a native Vulkan layer, `ENABLE_VKBASALT=1` plus a per-game config Morpheus writes to
  `~/.config/morpheus/vkbasalt/` from the game's ReShade preset (effects in order, plain numeric
  settings). Works with any upscaler. Needs `vkbasalt` (and `lib32-vkbasalt` for 32-bit games).
  No in-game ReShade menu and no depth-buffer effects; Home toggles the effects.

Auto chooses vkBasalt when the exe imports Vulkan and no Direct3D / OpenGL DLL, when ReShade's DLL
library isn't downloaded but vkBasalt is installed, or for DLSS Enabler / DLSS-NR. If the detection
is wrong, set the method by hand. The details panel shows the route that will be used.

## Setup wizard

Opens on a fresh install, and from Settings → Maintenance → Setup wizard. One screen each for games, display, controller and hotkeys, the compatibility tool (with the Proton version and "use for all games"), overlay, upscaling, ReShade, startup and a health check. Every screen can be skipped.

## Build and install (CachyOS)

    ./install.sh --deps      # installs base-devel and rust with pacman, builds, installs
    # or manually: cargo build --release

The first build takes a few minutes (it compiles the GUI toolkit). Needs Rust 1.88+.

## Use

Click a game to see details, double-click or press Play to start it. Search box and
All/Steam/Local filters at the top. "Rescan" re-reads Steam and the config files.

## FPS limiter methods

The limiter picker has five buttons. The first three run on Morpheus's own limiter (`limiter.c`, built with gcc on
first use): a Vulkan layer (which covers DXVK and VKD3D) that is also preloaded to hook the OpenGL buffer swap. The cap
and the method switch live in a running game: Morpheus only rewrites a small `.limit` file, nothing is reloaded.
Early and Late mean the same as MangoHud's `fps_limit_method`.

- **Early** (default): waits before the frame is shown. Smoothest frametimes.
- **Late**: waits after the frame is shown. Lowest latency.
- **Hybrid**: Early's present timing, plus the next frame is held back until (its slot - the game's predicted CPU
  time - a margin), so input is read later. Morpheus's own.

All three methods share what was taken from Special K's limiter (read from its source, `framerate.cpp`): the
frame slots sit on an exact grid (`start + n * 1e9/fps`, no rounding drift, so 59.94 stays 59.94); a late frame skips
whole slots so the grid keeps its phase instead of restarting (no burst of catch-up frames after a hitch); and the wait
sleeps until shortly before the deadline and spins the rest, with the spin window sized from the wake-up lateness
measured at run time (SK sizes it from the Windows timer resolution).

Not ported: Latent Sync (tearline steering, needs VSync-off and the scanline position), the NVIDIA Reflex sleep, and
Low-Latency's temporary cap reduction when the present queue grows past one frame (it needs the swapchain's queue
depth, which a layer on Linux doesn't get without more hooks and a VRR display to test on). 

On a VRR display
(Settings > FPS limiter > Monitors) the VRR-safe cap (Refresh - Refresh^2/3600, from the highest refresh mode) is
added as a preset button; turn it off there if you don't want it.

## Notes and limits

- Launch options apply to local games started from Morpheus and, through Steam's own settings, to Steam games.
- A local `.exe` is started through Proton / umu-run / Wine automatically (0.9.8). A command you write yourself
  (`wine game.exe`) is still run exactly as written.
- Steam's artwork cache only has covers for games Steam has displayed; others get a
  colored placeholder.
- Older versions kept Tweaks, ReShade and FPS limiter settings in `~/.config/morpheus/` (`tweaks.json`,
  `reshade.json`, `limiter.json`, `mangohud/`) and ReShade files in `~/.local/share/morpheus/reshade/`.
  Those are no longer used; delete them if you like.

## Tests

`cargo test` runs the unit tests (Steam file parsing, library scanning with fake Steam trees,
local game storage, launch-options parsing and conversion, editing a fake `localconfig.vdf`
(replace, insert, backup, never overwriting your own options), launch command building, search
filtering, process matching and freeze/thaw of a real `sleep`, hotkey parsing).

## GOverlay integration (0.7.2)

bgmod ignores `GOVERLAY_*` env vars; it reads `~/.local/share/goverlay/gameconfig/<Game>/bgmod.conf`.
Morpheus now writes that profile (+ `goverlay-profile.conf`, `games.index`) for any game with ReShade
or an upscaler enabled, and puts `~/.local/share/goverlay/bgmod/bgmod` in front of the game.
Requires GOverlay opened once, with OptiScaler / ReShade installed from its own tabs.
Morpheus-made profiles carry `MORPHEUS_MANAGED=1`; profiles you made in GOverlay are never turned off by Morpheus.

## Live FPS limit (0.7.3)

The limit is written to `~/.config/morpheus/mangohud/<game>.conf` (seeded from your MangoHud.conf,
which Morpheus never edits) and the game is started with `MANGOHUD_CONFIGFILE` pointing at it.
MangoHud watches that file and reloads it itself, so changing the FPS in Morpheus applies to the
running game within a moment. Pick any value (even Unlimited) before launching to make a game
live-adjustable; games started with the limiter "Off" aren't watching a file.

## ReShade shaders and presets (0.7.5)

Settings → ReShade → Shader library:
- **Import shaders**: a folder (with `Shaders`/`Textures` inside, or loose `.fx`/`.fxh`), a `.zip`/`.7z`/`.rar`,
  or one `.fx` file. They go to `~/.local/share/morpheus/reshade/shaders/custom` and the shared shader tree
  is rebuilt; every game links to that one tree. Custom shaders win over the downloaded ones.
- **Add preset**: a ReShade `.ini` (or a folder of them). **Global preset**: pick one; every game follows it
  unless its ReShade window says otherwise (Global / Game's own / a specific preset).
- Games read presets through a link (`Morpheus_presets/`), not a copy, so edits made in the in-game ReShade
  menu are saved to the library preset and shared by every game using it. Applied at launch.

## Older CPU box (0.13.97 - 0.13.99)

Settings → Tweaks and a game's Tweaks window show an **Older CPU** box, only on a CPU without AVX2. It shows the CPU
model and governor, NTSYNC, Proton builds made for newer CPUs and the 10 GB shader cache tweak. 0.13.98 adds a switch
for the kernel's CPU security fixes (Spectre, Meltdown, ...): after a warning it adds `mitigations=off` to GRUB or
systemd-boot (password prompt, a `.morpheus-bak` backup of the file, takes effect after a restart) and can remove it again. 0.13.99: it edits only the boot loader that really started this boot (systemd-boot sets
the `LoaderInfo` EFI variable, GRUB does not), so a leftover config of the other one is never touched. 0.13.104:
when systemd-boot's partition (`/boot`) is unreadable for a normal user, one script run through the password prompt edits
the entry files, `/etc/kernel/cmdline` and `/etc/sdboot-manage.conf` (CachyOS) as root.
The AVX2 compatibility tool (top bar AVX button, game menu, Settings → Integrations) is shown only on CPUs without AVX2
(or for a game that already has it switched on).

## Unlock sound (0.13.100 / 0.13.101)

The unlock sound is the PlayStation trophy sound (`src/assets/unlock.wav`, built into Morpheus and written to
`~/.cache/morpheus/unlock-trophy.wav`). It is played with `paplay`, `pw-play` or `aplay`, then `canberra-gtk-play` with the
system's "complete" sound, until one works. Before, a missing sound theme or a failing player made it silent without a
trace. Settings → Notifications has a "Test the sound" button that shows what happened; the same line is in the
achievements log.

## AVX2 compatibility / RCJIT (0.8.0)

Port of `rcjit-tool.sh` (RuntimeCompatJIT, github.com/Sekhems/VEX_SSE_4.1_4.2) for CPUs without AVX2.
Settings → Integrations → AVX2 compatibility: point Morpheus at the rcjit folder or `.zip` (RCJITInject.exe + RuCoJIT.dll)
once. Per game: tick "Run through the AVX2/FMA/BMI translator", pick the game exe. Morpheus then copies the
files into the game folder (existing rcjit ini files are kept, backed up first), sets `Launch=<exe>` in
`rcjit_inject.ini`, and wraps `%command%` so Proton starts RCJITInject.exe instead of the game exe.

### RCJIT options (0.13.34)

Per game, in the AVX2 compatibility tool: **RCJIT options** (collapsed section). They are written into the game's
`rcjit.ini` at every launch; other keys and comments in that file stay as they are. Defaults are the config the author of
github.com/Sekhems/RuntimeCompatJIT ships for Indiana Jones and the Great Circle:

- **Tell the game this CPU has AVX2** (`SpoofAvx2`) is off: the game sees AVX1 only and takes its non-AVX2 code path.
  Turned on, the translator must cover every AVX2 instruction the game then uses, which it does not fully do.
- **Profiles** (`ForceSseProfiles`): JSON byte patches from the `Profiles` folder (`TheGreatCircle.json`, ...). They are
  applied in memory only when the game's bytes match. Morpheus copies `Profiles/*.json` (or unpacks `Profiles.zip`) from the
  rcjit folder into the game folder.
- **FMA mode**, **CPUID spoofing** (real CPU / main exe / listed sites), and under *Advanced*: early install, inline hook,
  worker thread, main-exe scan, thread boost, resume wait, `UdSkip`, log.
- Presets: **Recommended** (the author's config) and **Legacy (old zip)**. **Load from the game's rcjit.ini** reads the
  options back. **Let Morpheus write these options** off = Morpheus never touches `rcjit.ini`.
- *Advanced > Audio and threads*: thread boost, `BoostThreads` (thread-name parts), `BoostUnnamedHotThread`, and the
  `Diagnostics` / `AudioProfile` log lines. With Diagnostics on, rcjit.log lists real thread names and CPU load, which is the
  place to look when audio crackles or drifts.
- Morpheus warns at launch when the DLL is the older `RuCoJIT.dll` (it ignores `SpoofAvx2` and the profiles) or when no
  `Profiles` folder is found. The rcjit folder may hold `RuntimeCompatJIT.dll` (newer, preferred) and/or `RuCoJIT.dll`.
Arguments after `%command%` are dropped (the injector rejects them). Buttons: remove from game folder,
restore ini backup. Not for online anti-cheat games.

## FPS limit with GOverlay (0.8.1)

When a game goes through GOverlay's `bgmod` (an upscaler or GOverlay ReShade is on), MangoHud belongs to
GOverlay. Morpheus now writes the FPS limit into that game's own `MangoHud.conf`
(`~/.local/share/goverlay/gameconfig/<Game>/MangoHud.conf`, inside a `# morpheus-fps` block; your other lines
there are kept) and points the profile's `[Env] MANGOHUD_CONFIGFILE` at it, instead of a second config on the
launch line. Changing the FPS in Morpheus updates that file too, so live adjust still works. Games that don't use
bgmod keep using `~/.config/morpheus/mangohud/<game>.conf`.

## No toggling in GOverlay (0.8.2)

If GOverlay's "Automatic game profile selection" is off, bgmod ignores per-game profiles. Morpheus now turns it on
itself (`RUNTIME_PROFILE=1` in `gameconfig/global/bgmod.conf`) whenever a game uses an upscaler or GOverlay ReShade,
after saving the original as `bgmod.conf.morpheus-backup`. Nothing needs to be switched in GOverlay any more.

## Matching bgmod exactly (0.8.3)

Checked against GOverlay's `bgmod.lpr`:
- With an FPS limit set, Morpheus sets `GOVERLAY_MANGOHUD=1` in the game's profile (profiles cloned while MangoHud was off
  in the global config kept it off).
- HelixSR: bgmod seeds `OptiScaler.ini` / `helixsr.ini` from HelixSR's templates only if the profile has none. Morpheus
  now removes the copies cloned from the global config once, when a profile switches to HelixSR (tracked with
  `MORPHEUS_UPSCALER` in `goverlay-profile.conf`).
- bgmod's log for each game: `~/.local/share/goverlay/logs/<Game>/bgmod.log`.

## GOverlay through the `morpheus-gov` wrapper (0.8.5)

Games that use an upscaler or GOverlay ReShade now start through a small shell script Morpheus installs at
`~/.local/share/morpheus/morpheus-gov` (the script is embedded in Morpheus and refreshed automatically). The launch line looks like

    MORPHEUS_FPS=29.989 MORPHEUS_FPS_METHOD=early MORPHEUS_UPSCALER=helixsr MORPHEUS_RESHADE=0 ~/.local/share/morpheus/morpheus-gov %command%

At game start the script writes those values into GOverlay's **global** `bgmod.conf` and `MangoHud.conf` (the files
bgmod really loads) and then runs GOverlay's own `gameconfig/global/bgmod` launcher. Originals are saved once as
`*.morpheus-original`; Morpheus's `# morpheus-fps` block is removed again when a game has no limit. Log:
`~/.local/share/morpheus/morpheus-gov.log`. Changing the FPS in Morpheus while the game runs edits the global `MangoHud.conf`
live. Per-game profiles made by 0.7-0.8.3 are switched off. Trade-off: the global config holds what the last
game needed. HelixSR must be compiled once in GOverlay.

## Steam compatibility tool: no launch options (0.9.0)

Settings → General → Compatibility tool → "Use the Morpheus compatibility tool instead of launch options".

Steam has no global launch-options field, so Morpheus used to write a line into every game's entry. With this switched on it
installs a tool into `<Steam>/compatibilitytools.d/Morpheus/` instead. Do this once:

1. Tick the box in Morpheus (pick the Proton to run underneath, or leave it on Automatic).
2. Restart Steam.
3. Steam → Settings → Compatibility → "Run other titles with" → **Morpheus**.

From then on every Windows game starts through Morpheus's `proton` script. It starts the real Proton through the Steam Linux
Runtime the same way Steam does, and puts the game's settings (FPS limit, ReShade/vkBasalt, upscaler, tweaks, AVX2, your
global options) around it. The settings are read from `~/.local/share/morpheus/compat/profiles/<appid>.env` / `.argv`, which Morpheus
rewrites whenever you change something, so Steam's `localconfig.vdf` is not touched and Steam can do what it likes with it.
Lines Morpheus wrote there earlier are removed when you switch the tool on.

- Wrappers (gamescope, gamemoderun, GOverlay's bgmod) run on the host, like with a launch option.
- Only Windows games (run through Proton) are covered. Native Linux games don't use compatibility tools; they get nothing in
  this mode. Switch the tool off to go back to launch options.
- A game with its own compatibility tool chosen in its Steam Properties keeps that one, so Morpheus's settings don't apply to it.
- Native (non-Flatpak) Steam only.
- Log: `~/.local/share/morpheus/compat/compat.log` (one line per game start, and the reason when something is missing).

## OptiScaler.ini options (0.9.2)

Ported from the Playnite OptiScalerInjector extension. With an upscaler that goes through GOverlay on, the per-game panel
(and Settings, for the defaults) has an **OptiScaler.ini options** section:

- Upscaler family (DLSS / XeSS / FSR 2.1 / 2.2 / 3.1 / 4), written to the DX11, DX12 and Vulkan keys with the spelling each wants
  (`ffx` on new builds, `fsr31` on old ones, `fsr21_12` for DX11)
- Sharpness override, quality ratios (Quality / Balanced / Performance / Ultra)
- Frame generation: Enabled, FG input / output, NVNGX replacement
- Latency & FPS: OptiScaler FPS limit, low latency input / output, Reflex
- V-Sync: override, force, sync interval, Vulkan present mode, V-Sync through Vulkan
- Menu: disable splash
- Logging: also crash dumps (`CreateDumps`)

Everything starts on **Default** (not touched). Morpheus edits only keys in the game's own `OptiScaler.ini`, in place (comments, spacing,
CRLF and other keys stay), when it applies the upscaler. Each key it changes is remembered in
`~/.local/share/morpheus/opti-ini-state.json` with the value it replaced; setting an option back to Default puts that value back
(or removes the key). GOverlay's global `OptiScaler.ini` is never edited, so one game's values can't leak into another.
The ini appears in the game folder after the first launch with the upscaler on; until then Morpheus says so in the status bar.

## OptiScaler.ini overrides survive the launch (0.9.7 fix)

bgmod deploys a fresh `OptiScaler.ini` when the game starts, which used to wipe every override Morpheus had written to the game folder
beforehand. Morpheus now also leaves the resolved edits in `~/.local/share/morpheus/opti-overrides/<appid>.tsv`, and `morpheus-gov` re-applies
them in the background right after bgmod has deployed, before the game reads the ini. The watcher stops once `OptiScaler.log` shows
OptiScaler has loaded (or the game exits), so changes made in the in-game menu aren't reverted mid-session. Log lines: `opti-ini:` in
`~/.local/share/morpheus/morpheus-gov.log`. Re-apply once in Morpheus (any change, or sync) so the launch line and wrapper are refreshed.

## OptiScaler proxy DLL + ReShade (0.9.3)

- **Proxy DLL** (top of the OptiScaler.ini options): sent to the wrapper as `MORPHEUS_DLL`, which sets `[Config] DLL=` in
  GOverlay's `bgmod.conf` at game start. The name GOverlay had is kept in `~/.local/share/morpheus/dll.orig` and put back for
  games that don't pick one. Pick a name other than ReShade's hook (e.g. `winmm.dll`) and the two no longer fight over `dxgi.dll`.
- **Apply from global** and **Reset** moved to the top of that section.
- Morpheus's OptiScaler → ReShade loader now also fills the `[ReShade]` section (`Enabled`, `Path`) when the ini has one, next to
  `LoadReshade=true`, so it works with both ini styles.
- If OptiScaler was moved to another proxy name and the game folder still holds its old DLL under ReShade's hook name
  (e.g. `dxgi.dll`), Morpheus removes that OptiScaler file before linking ReShade; bgmod deploys it again as the new name at launch.
  A `dxgi.dll` that isn't OptiScaler's is never touched, and the error now says which kind it is.

## Startup (0.9.5)

- **No more freeze at start.** The Steam library is read in the background and the per-game launch settings (which walk every
  game folder) are worked out on a background thread, also after settings changes. A splash ("Reading your Steam library…")
  shows until the library is in, and the status bar shows "Applying game settings…" while the second part runs.
  Play no longer redoes that whole-library pass unless a change is waiting.
- **Settings → Startup:** *Start Morpheus when I log in* writes `~/.config/autostart/morpheus.desktop`; *Start minimized* adds
  `--minimized` to it, so opening Morpheus yourself still shows the window. Only an entry carrying Morpheus's own marker is ever
  rewritten or removed, and the path is refreshed at each start.

## vkBasalt overlay, a config per game (0.9.6)

**Per-game config file.** For Vulkan games ReShade goes through vkBasalt. Each game now gets its own config file in the
game's folder (`vkBasalt-overlay.conf`, or `vkBasalt.conf` for the classic layer), next to where ReShade would keep its
`ReShade.ini`. `VKBASALT_CONFIG_FILE` points at it. If the folder can't be written, the old place
(`~/.config/morpheus/vkbasalt/<game>.conf`) is used and the status bar says so.

- A file Morpheus wrote starts with a `# morpheus-generated` line and is rebuilt from the game's ReShade preset at every launch.
- Remove that line, or copy your own config over the file, and it is **yours**: Morpheus never rewrites it. The game's
  ReShade panel says which of the two it is, and has *Open folder*, *Rebuild from preset* (puts your file aside as `.bak`)
  and, with the overlay fork, *Use a saved overlay config…* (copies one saved from the overlay's menu into the game).
- The overlay's in-game *Save* writes named configs to `~/.config/vkBasalt-overlay/configs/`, not to the game's file. To make
  such a config the game's own, use *Use a saved overlay config…*.

**The overlay fork** (`vkbasalt-overlay-git`, End opens the in-game menu) is detected from its layer file
(`vkBasalt-overlay.json`). It differs from the classic vkBasalt in three ways, and Morpheus now handles them:

1. It reads shader settings as `Effect.Name = value` (vectors as `Effect.Name[0]`), not as plain `Name = value`; the plain form
   was silently ignored. The preset's values are written the new way, every shader with its own, and the preset's
   `PreprocessorDefinitions` are passed as `Effect@MACRO = value` to the shaders that mention that macro.
2. Its shader compiler is stricter than Windows ReShade. Morpheus keeps a patched copy of your merged shaders in
   `~/.local/share/morpheus/reshade/vkbasalt-overlay/` (a port of `fix-includes.py`: `#include` backslashes become slashes,
   `#pragma` lines other than `once` are commented out, and three small CShade compatibility patches). Your originals are
   only read. The copy is rebuilt at launch when the merged shaders change.
3. It finds include files only through its own `~/.config/vkBasalt-overlay/shader_manager.conf`. Morpheus adds its copy there
   (lines are only added, a backup is saved once as `shader_manager.conf.morpheus-backup`). If you already point the overlay at
   your own patched folder, the in-game effect list may show both; the per-game config uses Morpheus's copy.

Notes: Morpheus doesn't set `LD_PRELOAD` for the overlay. If your build of the fork wants it for input blocking, put
`LD_PRELOAD=/usr/lib/libvkbasalt-overlay.so` in Morpheus's global launch options. The overlay and the classic vkBasalt can't be
installed together (they share `ENABLE_VKBASALT` unless the overlay manifest is renamed, see 0.9.7). The patch rules differ from `fix-includes.py` in one corner: a
`#pragma  once` written with two spaces is kept, where the script would comment it out.

## vkBasalt overlay: its own switch (0.9.7)

The overlay fork and the classic vkBasalt both switch on with `ENABLE_VKBASALT=1`, so one `=1` turns on **both** whenever a
stock vkBasalt is registered somewhere else. Proton builds such as Proton-CachyOS bundle one (the loader finds it through
`VK_IMPLICIT_LAYER_PATH`), and GOverlay's global vkBasalt option exports the variable from `~/.profile`. The result is two
profiles at once: the overlay's menu changes nothing, because the other layer keeps applying its own config.

Morpheus now reads the overlay's own manifest (`vkBasalt-overlay.json`, `enable_environment`) and sets whatever variable it
names. Nothing changes for an unmodified manifest. To give the overlay a switch of its own, rename it once:

```
sudo sed -i 's/"ENABLE_VKBASALT"/"ENABLE_VKBASALT_OVERLAY"/' /usr/share/vulkan/implicit_layer.d/vkBasalt-overlay.json
```

From then on, for Vulkan games that use the overlay, Morpheus launches with `ENABLE_VKBASALT_OVERLAY=1` and also sets
`ENABLE_VKBASALT=0`, so a stock layer cannot switch on beside it, wherever the variable came from.

- A package update can restore the original manifest. Run the command again if the doubled look comes back.
- The overlay's README warns that a renamed variable doesn't work with gamescope.
- Games started outside Morpheus need `ENABLE_VKBASALT_OVERLAY=1` in their launch options now, and plain `ENABLE_VKBASALT=1`
  no longer starts the overlay.

**Global setting.** Settings → *ReShade → ReShade / vkBasalt* now has the ReShade *Method* picker (Auto / ReShade DLL / Vulkan (vkBasalt)),
which applies to every game without its own setting, and a line saying which vkBasalt layer is installed and which variable
switches it on. "Vulkan (vkBasalt)" there sends all such games through vkBasalt; the per-game panel still overrides it.

**Global vkBasalt actions.** Under the method picker, Settings → *ReShade → ReShade / vkBasalt* has the same three helpers as a game's
panel, working on every game that uses vkBasalt (ReShade on, not set to the ReShade DLL, and either forced to vkBasalt or
already having a config, so a game that never went the vkBasalt way gets no stray file):

Settings → ReShade → Shader library → **vkBasalt** tab: import `.ini` / `.conf` presets and pick a global one.

**Apply global to all** (top bar) gives every game the global defaults after a confirmation: FPS limit and method,
ReShade / vkBasalt method, upscaler, tweaks, AVX2 compatibility and the OptiScaler.ini options. A game that then matches
the defaults has no entry of its own and follows them from then on. Kept per game: its AVX2 exe name, its ReShade hook and
its config files. The launch options in Steam are brought up to date right after.

**Upscalers and "Apply global to all".** OptiScaler, DLSS Enabler, HelixSR and DLSS-NR take over a game's own DLSS / FSR /
XeSS library, so they are only applied to games whose folder has one (`nvngx_dlss*.dll`, `libxess*.dll`,
`amd_fidelityfx*.dll`, `ffx_fsr*.dll`, Streamline's `sl.*.dll`, up to ten folders deep). Every other game keeps the upscaler it
already had of its own, or Off when it only followed the defaults, and still gets all the other settings. Off and Proton's FSR
don't need a library and go to every game. A game that builds FSR into its exe, with no library of its own, isn't detected:
set its upscaler by hand in its panel.

## Epic and GOG achievements (experimental)

Epic games imported from Heroic show their achievements through `legendary`, using Heroic's Epic login. This may not work with every game.

GOG games imported from Heroic show their achievements, and `comet` is started with the game so it can unlock them. Not yet tried with a real GOG account or game. Games that need the `GalaxyCommunication.exe` service in their prefix may not unlock anything.

## Settings layout

Settings is now a tree of branches instead of one long list: **FPS** (open, first: the limit for all games and the preset
buttons), **Global defaults** (ReShade / vkBasalt, ReShade library, Upscaler, Tweaks), **Steam** (launch options, compatibility
tool, a launch option for every game), **Hotkeys**, **AVX2 compatibility**, **GOverlay / bgmod** and **Startup**. A game's own
panel has the same shape: **FPS limit** first and open, then Effects, Upscaler, AVX2 compatibility and Tweaks, only FPS starts open (a branch you open stays open for the other games too). The game's folder ("Installed at" / "Working dir") is a link that opens it in Dolphin (xdg-open when
Dolphin isn't installed), and so are the vkBasalt "Open folder" buttons.

A game's panel now reads: cover and Play, then the game's info (App ID, folder, size, last played; Edit / Remove for local games),
then its settings, and the launch options (with the Copy button) last.

## Instant Play, easy local games, game info (0.9.8)

Ported from the Playnite overlay extension (`SteamInstantPlay`, `LocalGamesStore`).

### Instant Play (Steam games)
Starts the game's own program directly instead of asking Steam to launch it, so there is no launch step and no
cloud sync before the game. **Steam must be running** (the game talks to it); if it isn't, Morpheus says so and
starts the game the usual way. Switch it on in Settings → *Library → Instant Play* (off by default) or per game with
the **⚡ Instant Play** checkbox in the game's panel; the Play button then shows ⚡.

- The program is found like the overlay does: the file named like the game / its folder, shallow before deep,
  bigger before smaller, installers / crash handlers / redistributables skipped. A native Linux build beats the
  Windows one. The panel shows what it picked; **Choose program…** overrides it.
- Native games run as they are with `SteamAppId` / `SteamGameId` set (so Suspend and the running dot still work).
- Windows games run through **Proton** in the game's own prefix (`compatdata/<appid>`), started through the Steam
  Linux Runtime the same way `morpheus-proton.sh` does. Proton: the one picked in Settings, else the one Steam has for
  that game (`config.vdf` → `CompatToolMapping`), else the newest found.
- Your global launch options, FPS limit, ReShade / vkBasalt, upscaler and tweaks are applied by Morpheus itself (Steam's
  launch options aren't read when Steam doesn't start the game).
- If Instant Play can't work out the program or a Proton, the game is started through Steam and the status bar says why.
- Not carried over from the overlay: GOG / Epic / Ubisoft / Xbox (Morpheus has no store libraries).

### Adding local games
- **Drag and drop** a program, a game folder or a folder of games onto the window. A program is one game; a game
  folder is one game (its best program is picked); a folder of games adds each subfolder.
- **Add game → Pick a program… / Scan a games folder…**, or Settings → *Library → Local games*
  to keep a list of folders. They are scanned when Morpheus starts (switchable), on *Rescan* and on *Scan now*.
- Programs: Windows `.exe`, AppImages, ELF binaries and start scripts (`start.sh`, `run.sh`, ...). Setup / uninstall /
  crash handler / redistributable files are skipped, as are `*_Data`, `Engine`, `_CommonRedist` folders, up to three
  folders deep. Games inside Steam's own `steamapps` are left to Steam.
- Nothing is added twice, and a game you removed after a scan isn't brought back (history in
  `~/.local/share/morpheus/scan_history.txt`; *Forget scan history* resets it). Dropping a game always works.
- Names are cleaned like the overlay does: `DarksidersGenesis` → *Darksiders Genesis*, `Game-Win64-Shipping.exe` →
  the folder's name, `my_game_v1.2` → *my game*.
- **`.exe` games just run:** Morpheus uses the Proton picked in Settings with a prefix of its own
  (`~/.local/share/morpheus/prefixes/<id>`), else `umu-run`, else a Proton it finds, else Wine.

### Game info for local games
Description, developer, publisher, genres, release date, Metacritic score and a cover, from **Steam's public store**
(no account or key). Only the game's name is sent, through `curl`. Switch it off in Settings.

- Looked up in the background after a game is added, and once for existing games that were never looked up.
- Spellings tried like the overlay does (cleaned name, run-together name, then without "Remastered" / "Edition" / "(Fan Port)").
  A near miss (*Hades II* for *Hades*, *Half-Life 2* for *Half-Life*) is never taken: no info beats wrong info.
- Existing values are never overwritten: a cover or description you set stays. A name that looks machine-made gets
  Steam's spelling when it is the same title. **Refresh info** in the panel looks the game up again.
- Games Steam doesn't know (itch.io, GOG-only, homebrew) simply get no info. Covers go to `~/.local/share/morpheus/covers/`.

### Not verified
This version was written without a Rust toolchain or network access in reach. The new modules (`names`, `exefind`,
`runner`, `instant`, `localadd`, `metadata`) have unit tests; the Steam store requests are tested against canned answers
only. Run `cargo test` first. Things worth a look on a real machine: Instant Play with a Proton game whose prefix
Steam already made, and a cover download.


## Renamed to Morpheus

The program (formerly "Lumen", with the splash reading "Geezer") is now Morpheus everywhere: binary, folders, `MORPHEUS_*`
variables and menu entries. On first start it moves `~/.config/lumen`, `~/.local/share/lumen` and `~/.cache/lumen` to
`morpheus`, rewrites the old names inside the small text files it moves, and replaces the login autostart entry.
`install.sh` removes the old `lumen` binary and menu entry. Steam launch options written by the old version still point at
the old paths; they are not migrated, so re-apply the per-game toggles once.
The Steam compatibility tool is now `Proton-Morpheus`. Installing it (Reinstall in the compatibility settings) also turns an
existing `Proton-Lumen` folder into a forwarder, so games still set to the old name keep working until you pick the new one.
## 0.9.9

**Settings window, Playnite style.** A tree of tabs on the left (General, Library, FPS limiter, Upscalers,
ReShade, Tweaks, Controls, Integrations), the chosen tab on the right. Clicking a group shows its tabs as
wide rows, like a Playnite add-on's settings page. Every area has its own tab; nothing is merged. ReShade
hotkeys are under ReShade → Hotkeys, OptiScaler hotkeys under Upscalers → Hotkeys. Changes still save
the moment you make them; Close (bottom right) shuts the window.

**Quieter controller focus.** The focus ring is now a thin grey edge with a faint lift instead of a thick
white outline.

## Achievements (0.10.0)

Per-game **Achievements** panel (game options). Reads unlocks from the game's Wine prefix and folder
(Goldberg / GSE, OnlineFix, CODEX, RUNE: `achievements.json` / `achievements.ini`), refreshes every 3 s while
the panel is open, and gets names / descriptions from `steam_settings/achievements.json` or the Steam Web API
(optional key) plus public global percentages. Local games need a Steam app id (auto-read from `steam_appid.txt`).


- **In-game overlay (port of Playnite Game Overlay 3000).** The Show overlay hotkey (keyboard or controller)
  opens a full-screen, transparent, always-on-top overlay window over the running game (and closes it again;
  Esc or B too). It has Show Morpheus, Suspend / Resume, Exit Game (SIGTERM), the game title and cover, a clock, battery
  (laptops) and a master volume panel (needs `wpctl`). With no game running the hotkey still shows / hides Morpheus itself. Turn the
  overlay off with `{"overlay_menu": false}` in `settings.json`. The overlay also has the FPS limiter panel (your presets + method; same live
  MangoHud path as the details panel, so the game must have started with a limit set to adjust it live). Not ported
  yet: audio device list, achievements panel.

## FPS limiter in the overlay (0.12.2)
The in-game overlay (Show / hide hotkey while a game runs) now has an **FPS LIMITER** panel under the
volume panel: Off, your own preset buttons (Settings > FPS limiter > Preset buttons) and the Late / Early
method. A change is saved for that game and written to its MangoHud file (and to GOverlay's
`MangoHud.conf` when the game runs through `morpheus-gov`), which MangoHud reloads by itself, so the limit
changes live. If the game was started with no limit at all, MangoHud isn't loaded yet and the new limit
applies from the next launch (the notice at the bottom says so).

## Volume hotkeys (0.12.3)
Three keyboard hotkeys change the system volume (PipeWire / WirePlumber, through `wpctl`) while a game has
the focus: **volume up**, **volume down** (10 % per press) and **mute / unmute**. Defaults: `Ctrl+Alt+PageUp`,
`Ctrl+Alt+PageDown`, `Ctrl+Alt+M`. Change or clear them in Settings > Controls > Volume hotkeys (Capture
also takes arrow keys now; `volumeup`, `volumedown` and `mute` work as key names for media keys). Volume
up also unmutes. Each press shows in Morpheus's status bar and, with `notify-send` installed, as a desktop
notification. The overlay's volume slider follows the change. Like the other keyboard hotkeys these need
the `input` group.

Controller buttons for the volume hotkeys (0.12.4): in the same Settings page each of the three actions also
has a controller combo (Capture, hold the buttons, let go), like the suspend hotkey. Empty by default. A combo
such as `Back+DUp` / `Back+DDown` / `Back+DLeft` works while a game has the focus.

## Notifications (0.12.5)
Settings > Notifications > Desktop notifications lets you choose what Morpheus tells you through `notify-send`:
a master switch, then game suspended / resumed, volume changed, achievement unlocked (and its sound), how long
the suspend and volume notifications stay up, and a "Send a test notification" button. The status bar inside
Morpheus is not affected. The old "notify when an achievement unlocks" checkbox in the achievements panel is the
same setting (an earlier choice to turn it off is carried over). Everything is on by default.

## Achievement pop-up, Steamstation 5 style (0.12.6)
Achievement unlocks now show Morpheus's own pop-up by default: the "Steamstation 5" notification style from the
Playnite Achievements workshop (`Steamstation_5.panotif`). A dark 550x92 card with the animated Steam-logo
background, the achievement icon, name, description, and a rarity trophy (common / uncommon / rare / ultra
rare, by the global unlock percentage) with the percentage beside it. It is its own always-on-top window that
doesn't take the focus or the mouse, so it appears over a running game. Settings > Notifications: choose the
corner, how long it stays (2 to 15 s) or switch back to the plain system notification; "Preview achievement
pop-up" shows it at once. The background video was baked into frames and the badges are embedded in the
program, nothing to install. Not carried over from the style: the "completion" variant (Morpheus has no
100 % event yet) and the Source Sans Pro font (Morpheus's own font is used, sizes scaled to fit). Trophy
thresholds: up to 5 % ultra rare, up to 10 % rare, up to 50 % uncommon, above that common.

## Window buttons (0.12.7)
The minimize / maximize (restore) / close buttons in the top bar are drawn as thin grey one-pixel icons, like
the Windows caption buttons: a bar, a square (two overlapping squares when the window is maximized) and a thin X.
They turn white on hover; close keeps its red hover.

## Achievements from Steam's own stats files (0.12.8)
For Steam games Morpheus now reads the same files Windows tools read: `<Steam>/appcache/stats/UserGameStats_<account>_<app>.bin`
(your unlocks and their times; the account that played last is used) and `UserGameStatsSchema_<app>.bin` (names,
descriptions, hidden flags, icons). Native and Flatpak Steam are both found. No Web API key and no network are
needed for names / descriptions / icons; the "% of players" still comes from Steam's public list. The sidebar
counts and the unlock pop-ups use the same data. Steam writes these files when it syncs your stats (when the
game starts or closes), so an unlock made through Steam shows up then. Goldberg / GSE / OnlineFix / CODEX / RUNE
saves are still read, and their schema wins if the game has one.

The panel layout was redone: a progress bar (unlocked / total) with Rescan, an All / Unlocked / Locked filter, and
one card per achievement (icon, name, two-line description, unlock date and rarity on the right; locked icons are
dimmed, unlocked ones have a gold edge). The list scrolls without redrawing every row. The folder / API key /
notification / compare-links settings moved into a collapsed **Options** section under the list.

## Theme (0.13.59)

Morpheus uses one look: Darker Helium **OLED** (true black, neutral gray). The blue Steam Helium theme and the
Appearance page are gone; an old `ui_theme` / overlay `look` value in your settings files reads as OLED.

## Global FPS limits: monitors (0.12.10)

Settings → FPS limiter → Monitors and refresh rate (ported from FPS Limiter 3000, without scanline sync
and "VRR at lower Hz"):

- **Limit by** FPS or frametime (ms) for the values shown on this page (caps are stored as FPS).
- **Detected monitors** via `xrandr --props` (works under XWayland); a refresh rate can be typed by hand.
- **Display type** per monitor: VRR or fixed refresh, detected automatically (`vrr_capable`) or chosen.
- **Fixed refresh:** match the preset buttons to the refresh rate (Hz, Hz/2, Hz/3 … down to 28 FPS),
  optionally over all refresh modes, optionally 0.01 FPS below each step (low-lag VSync).
- **VRR:** the VRR-safe cap (Hz − Hz²/3600) can be set as the limit for all games in one click.
- The matched presets replace the preset buttons while matching is on (preferred monitor if several).

## 0.13.2: FPS limiter window

- The top-bar **FPS** button (or "Open FPS limiter…" in the details panel) opens one per-game window,
  modelled on FPS Limiter 3000: the FPS cap and the MangoHud options (MangoHud is the Linux counterpart of RTSS).

## Changes in 0.13.13 (achievement pop-ups for Steam games)

Steam only writes `UserGameStats_*.bin` when it syncs (game start / close), so an unlock made while playing a Steam game
was never seen until after you quit. While a Steam game runs, Morpheus now also asks your public Steam profile
(`steamcommunity.com/profiles/<id>/stats/<app>/?xml=1`) every 10 s, which Steam updates at once, so the pop-up shows
right when you unlock. This needs your profile's **Game details** set to Public (Steam > Profile > Edit Profile > Privacy
Settings); the achievements already unlocked when the game starts never pop up. The pop-up itself no longer flickers
(the card's pictures are decoded once into textures), is an X11 "notification" window so a fullscreen game does not cover it,
and a stuck helper can no longer block later pop-ups. `~/.cache/morpheus/achievements.log` records each unlock, whether the
profile could be read, and helper failures.

## Changes in 0.13.10 (Special K removed + FPS presets)

**Special K removed.** It does not work on Linux, so everything for it is gone: the injection code, its download/update
logic, the Settings → Special K page, the Special K vs ReShade buttons and the per-game Special K options. The FPS limiter
window is MangoHud only. Old `specialk` / `sk_dll` entries in `settings.json` are ignored, and `~/.config/morpheus/specialk.json`
and `~/.local/share/morpheus/specialk/` are no longer used (delete them if you like; DLLs Morpheus copied into game folders earlier
stay there until you remove them by hand).

**FPS presets for fixed refresh rates**: the matched presets (Hz, Hz/2, Hz/3 …, low-lag VSync offset) are now worked out live
instead of being read from a saved copy that was only rebuilt while the Monitors page was open. Monitor detection is repeated
every 20 s, and when xrandr finds nothing a "Display (manual)" entry lets you type the refresh rate. New option "Also keep my
own presets" merges your list with the matched buttons.

## Per-game tools moved to top-bar windows

The collapsible sections in the game's detail panel (Effects, Upscaler, AVX2 compatibility, Tweaks) are gone. Each is now a
window opened from a button in the top bar, next to the existing **FPS** button: **FX** (ReShade / vkBasalt), **UP** (upscaler),
**AVX** (AVX2 compatibility, new button) and **TW** (tweaks). A button is lit while its tool is on for the selected game. The
detail panel keeps a one-line summary of the game's tools and the launch-options preview. B on the controller closes the window.

## Right-click menu on games

Right-clicking a game in the library list selects it and opens a menu (like Playnite's): Play, Open installation location,
Achievements, Edit / Refresh artwork (local games), **FPS limiter** (Off / Unlimited / your presets, or open the window),
and Effects, Upscaler, AVX2 compatibility and Tweaks, each opening its own window. A dot marks tools that are on for the game.
The top-bar buttons stay as a second way in.

## 0.13.14 - HowLongToBeat fixed, own settings tab
- HowLongToBeat moved its search API (`/api/bleed` -> `/api/search/site`, filters now `{mode, values}`), which is why the details panel said "unavailable". Morpheus now tries the known routes newest first, remembers the one that answers, and matches titles more carefully (exact, then without subtitle).
- New Settings > HowLongToBeat > Playtime lookup: on/off, re-check period for unknown games, request timeout, cache buttons, a "Test" button that shows what was tried, and the route in use.
- The details panel has a Retry button when a game was not found or HowLongToBeat could not be reached.

## 0.13.15 - overlay

- In-game overlay restyled after the Playnite Game Overlay (no cover-colour theming): bigger menu, recent-achievement card (icon, rarity, count, bar), key-chip hint bar, fill-only focus.
- Overlay is placed over the whole screen by caption or app id (it could stay a small window before).
- Fullscreen games: same method as the extension. The game is minimized (not frozen), the overlay opens over a blurred game-artwork backdrop and the game is restored on close.
- New Settings tab: Overlay > In-game overlay (step aside Auto / Always / Never, restore, backdrop, darkness, achievement card). Automatic detection uses xdotool + xprop.

## 0.13.16 - VSync

- VSync (Default / Adaptive / Off / Mailbox / On) like GOverlay's MangoHud tab, written as `vsync=` / `gl_vsync=` into the game's MangoHud file and GOverlay's MangoHud.conf (also by the morpheus-gov wrapper via MORPHEUS_VSYNC). Settings > FPS limiter > Limit for all games, and the per-game FPS panel. Default leaves it alone.

## 0.13.17 - Gamescope limiter

- New FPS limit method **Gamescope** next to Late / Early: the game starts inside `gamescope --framerate-limit N [arguments] -- %command%` (whole numbers, applies at the next launch). Extra arguments are a text box (empty = `-f`), global and per game. The MangoHud limit lines are left out for this method.

## 0.13.18 - Changing the FPS limit several times no longer freezes the game

- The live FPS change (overlay LB/RB and presets, FPS window, right-click menu) used to truncate and rewrite MangoHud's config, which made MangoHud reload it two or three times per change, once on an empty or half-written file. Three quick changes in a row then froze the game.
- The config is now written with a single write and never truncated (a shorter text is padded with blank lines), so each change is exactly one reload.
- Changes are also coalesced: the file is written once the changes stop for 0.6 s (at most 2.5 s later), so only the last value reaches the game. The new value is in Morpheus's settings at once; only the file write waits. Writes done right before a launch are still immediate.

## 0.13.19 - Stop button, tidier details page, no pointer with a controller

- While a game runs the big Play button turns into a red **Stop** button (asks the game to quit, like Steam), and the little arrow next to it is no longer green.
- The "MORPHEUS OPTIONS" block under the game details is gone. What was in it now lives in the right-click menu of a game: Stop / Suspend while it runs, Refresh artwork (SteamGridDB), Instant Play with Choose program / Automatic program, Overwrite Steam's launch options with Morpheus's, Copy launch options, and Remove (local games).
- While the controller is in use the mouse pointer is hidden over Morpheus and its in-game overlay; moving the mouse brings it back.

## 0.13.20 - Pointer hidden over games too

- While a game runs and a controller button or stick was used more recently than the mouse, the pointer is hidden over the game as well (`XFixesHideCursor`, loaded at run time, nothing to install). It comes back with the first mouse movement and when the game ends. Settings > Controller > "Hide the mouse pointer while using a controller" turns it off.
- Works for games that run through X11 / XWayland, which is what Proton does. On a Wayland desktop only those game windows are affected, not the desktop. A native Wayland game (gamescope, SDL on Wayland) can't be reached this way.

## 0.13.21 - Black blocks in the overlay

- The in-game overlay's window was cleared with the theme's opaque colour before the dimming was painted over it, which could leave solid black blocks (seen around the volume card when the system volume pop-up appeared). While the overlay is open its window is now cleared fully transparent.

## 0.13.22 - Per-game windows centered, tidier Tweaks

- The per-game windows (FPS limiter, Effects / Upscaler / AVX2 / Tweaks, ReShade) now open centered on Morpheus's window.
- Tweaks: on / off switches instead of check boxes, in one aligned table (switch, description, variable), grouped under their headings. The window has a fixed width and never grows taller than Morpheus's window; the list scrolls.

## 0.13.23 - Tweaks sections start collapsed

- In the Tweaks window every section (General, Graphics, ...) is a collapsible heading that starts closed, with the number of tweaks switched on shown next to its name.

## 0.13.28 - HowLongToBeat search request updated

- The search request now matches the current filter format (`year` replaces `rangeYear`). Old "not found" answers are asked again.
- A rate limit (HTTP 429) stops the lookup instead of trying more request shapes.

## 0.13.29 - HowLongToBeat: finds the search route on its own

- HowLongToBeat answers a path it no longer knows with its normal web page (HTTP 200, not an error), which is what Settings > HowLongToBeat showed as "200 but not JSON" on every line. When none of the known routes answers, Morpheus now reads the current route out of the site's own scripts (the ones that ask `<route>/init` for a token), tries it, and remembers it.
- A route whose token request is not JSON is dropped at once instead of being tried with five request shapes each (about 24 requests per game before; HLTB allows about 60 a minute). After a failed lookup new ones wait 20 seconds; Retry and the Test button skip the wait.
- The trace says what came back instead of data: the page title, or "block / bot-check page" for a Cloudflare-style challenge. If a line says that, the site is refusing this connection (VPN, region, shared address) rather than having moved its API.
- Requests accept compressed answers and send `Origin` only on the search POST, like a browser.

## 0.13.30 - Game trainers (FLiNG and the like)

- New **Trainer** line on a game's details page. Morpheus does not download or run anything by itself: **Find on FLiNG** opens the site's search for the game in your browser, you download the trainer, then **Import…** takes the file (`.zip`, `.rar`, `.7z` or a bare `.exe`; the dialog opens in your Downloads folder). A zip is unpacked into `~/.local/share/morpheus/trainers/<game>/` and the trainer program inside it is picked (a file with "trainer" in its name first, never an uninstaller or redistributable). A failed import keeps the trainer the game already had.
- **Start** runs the trainer in the game's own Proton prefix, with the same Proton the game uses (a Steam game: the tool Steam has for it; Settings' Proton for local games and Instant Play), so it can see the game's process. Start the game first, most trainers look for its window.
- **Start with the game** (with a delay, 12 s by default) starts the trainer after Play. Replacing a trainer keeps this choice. **Folder** opens the trainer's folder, **Remove** deletes it.
- Needs a Windows game: a Steam game must have its Proton prefix already (run it once through Proton); a local game must be a Windows `.exe`. Native Linux games can't use these trainers.
- Needs `unzip`, `bsdtar`, `7z` or `python3` for zips and `7z` (package 7zip) or `bsdtar` for `.rar` / `.7z`.
- For single-player games: a trainer in a game with anti-cheat (EAC, BattlEye) can get you banned.

## 0.13.38 - Late / Early no longer crashes a running game

- **Fix:** switching **Late <-> Early** in a running game could take it down. MangoHud rebuilds its whole frame limiter on every config reload while the game's render thread is using it, and unlike a plain number change, a method change always goes through that rebuild. Morpheus can't make that reload safe, so a running game now keeps the method it started with: the new Late / Early is saved at once and takes effect at the next launch (the message says so). Changing the FPS number still applies live, paced as in 0.13.36.
- Same for GOverlay's `MangoHud.conf` (games that go through `morpheus-gov`) and for the background Steam sync, which could have written the new method into a running game's file.

## 0.13.37 - Switching the FPS limit in a running game: no stale or needless reloads

- **Fix:** going back to the value that is already in the game's MangoHud file within a couple of seconds (for example 60 -> 30 -> 60 with the overlay's LB / RB or the preset buttons) did not replace the 30 still waiting in the paced writer. The 30 was written anyway: a pointless reload of MangoHud inside the game, and the game ended up capped at 30 while Morpheus showed 60. Every live change now goes through the paced writer, so the newest value always wins, and the writer still skips a write that would leave the file as it is (no reload at all).
- Same fix for GOverlay's `MangoHud.conf` (games that go through `morpheus-gov`).
- Not something Morpheus can remove: MangoHud itself rebuilds its frame limiter on every reload while the game's render thread may be using it, so each reload carries a small risk of its own. Morpheus keeps the number of reloads to the minimum (one per settled change, at least 5 s apart). If a game still crashes on a switch, set the limit before launching or restart it with the new limit.

## 0.13.36 - Switching the FPS limit in a running game: slower, safer reloads

- **Fix:** switching the FPS limit three or more times in a running game could still crash it. Every change makes MangoHud re-read its config inside the game (in Proton, in every process that has MangoHud loaded), and that reload is not safe to repeat in quick succession. 0.13.18 merged changes made within 0.6 s, but someone switching every second or so still caused a reload every ~2.5 s.
- Live writes now wait until you stop changing the value for 1.2 s (at most 4 s), and two writes to the same file are never closer than **5 s**. Only the newest value is written, so a few quick picks end up as one reload. The new limit is saved in Morpheus at once; it reaches the game a few seconds later.
- **The actual culprit:** every FPS change also queued Morpheus's background Steam sync (1.2 s later), which rewrote the MangoHud file of every game that uses it *immediately*, apart from the paced write. So each change reloaded MangoHud twice, at unpredictable moments. The sync now goes through the same paced writer.
- A change that leaves the MangoHud config the same (for example after the blank-line padding from 0.13.18) no longer rewrites the file, so it no longer makes MangoHud reload for nothing.

## 0.13.33 - Overlay: Console preset for the achievement browser

- **New:** the achievement browser has the Playnite extension's second preset, **Console**, now the default. A header with the cover, the game name, PROGRESS, EARNED and the gold / silver / bronze trophy counts (gold: unlocked and earned by under 10% of players, silver: under 50%, bronze: the rest); 100 px cards with a 84 px icon, the name in bold with the unlock date at its right, the Unlocked / Locked state, the rarity line (`Very rare | 9.6% of players earned`, tier colour on the triangle) and a description pane tinted by rarity (gold, purple, blue, green, silver, bronze) with fine diagonal stripes. Locked achievements are dimmed; the selected card has the accent bar. The window is 1280 x 760 (all sizes scale with the screen like the rest of the overlay).
- **Settings > Overlay > Achievement browser** switches between Console and Desktop (the compact 58 px rows of 0.13.32 and before). Tabs, pinning and the controller keys are the same in both.

## 0.13.32 - Overlay: the pointer hides while you use the controller

- **Fix:** "Hide the mouse pointer while using a controller" did nothing in the in-game overlay. The overlay's controller presses never set the flag it checked, and the main window being unfocused cleared it anyway. The overlay now keeps its own flag: a pad press hides the pointer, a mouse move or click brings it back, and opening the overlay with the controller starts without a pointer.
- The pointer over the game itself is unchanged in this version (still the X server's hide on XWayland / X11; a native Wayland game is out of its reach).

## 0.13.31 - Overlay: matching icons, smoother panels, tidier achievements card

- **Icons:** the Show Morpheus / Suspend / Exit Game icons were all drawn at one font size, but their glyphs fill very different parts of it (the gamepad is small, the pause bars tall, the cross tiny). Every overlay icon is now sized by its drawn shape, so they look equally big: the three menu icons, resume, mute / volume and the clock / stopwatch under the cover.
- **Panels:** no more 1 px outline (it is what made the rounded corners look rough); the corners are rounder (12 at 1080p, the Playnite overlay's 10 x 1.2) and panels, buttons and rows are placed on whole pixels so no edge lands between two pixels. The menu is laid out like Playnite's: 24 px padding, separate 312 x 84 buttons with a gap.
- **Achievements card:** laid out like Playnite's overlay card (all its sizes x 1.2): a small rounded icon at the left; beside it the header, the name in bold, up to two lines of description, the rarity, then "Unlocked n/m Achievements" with the percentage at the right and a slim rounded bar (same greys as before). It is wider than the menu, like in Playnite.
- **Colours:** the palette is unchanged except "Rare" on the card, which is now blue (red before): common grey, rare blue, ultra rare gold.

## 0.13.39: live FPS changes no longer reload MangoHud
New default method **Live**: a small Vulkan layer (`src/limiter.c`, built with gcc/clang on first use) re-reads the cap from a file.
Without a compiler it behaves like Late. Relaunch the game once. OpenGL games: use Late. 32-bit games need gcc multilib.

## 0.13.41 - Achievement pop-ups: first unlock no longer swallowed, late progress files found
- **Fix:** while a Steam game runs, the first unlock of a game with nothing unlocked on your profile yet was taken for the starting point and never announced (the starting point was only set once the profile listed at least one unlock). The first successful look at the profile is now the starting point even when it is empty.
- **Fix:** Goldberg / GSE / OnlineFix games: the progress file appears with the first unlock, but Morpheus only looked for new files every 2 minutes once it had found any (a schema in the game folder counts), so the pop-up came very late or, with several unlocks in a row, never. While a game runs Morpheus now looks every 6 s.
- `~/.cache/morpheus/achievements.log` now says when the system notification could not be sent (`notify-send` missing or failing).
- Steam's own stats files (`appcache/stats/UserGameStats_*.bin`) are the source of unlocks, no profile or account setting needed: a running game's files are now looked at every second (every other game every 5 s), so the pop-up shows about a second after Steam writes an unlock. The public-profile check stays only as an extra and is not needed.
- `achievements.log` now also records each game's starting point (`baseline for ...`) and `steam stats file of ... was written` while a game runs, so it shows whether Steam wrote the file when you unlocked something.
- **Splash until everything is loaded:** the "Morpheus" splash used to disappear as soon as the Steam library was read. It now stays until the game-folder scan, the first game-settings sync, the first achievements pass (so the counts are there) and the covers of the first screen are loaded, and says which of these it is waiting for. Internet lookups (game info) are not waited for. After 15 s it goes away whatever is still loading, so it can never get stuck.
- **Removed the "Live" FPS method** (0.13.39): the small Vulkan layer (`limiter.c`) Morpheus built with gcc on first use. Methods are Late (the default now), Early and Gamescope. A game saved with Live loads as Late. On start Morpheus deletes what Live left behind (`~/.local/share/vulkan/implicit_layer.d/morpheus_limiter{64,32}.json`, `~/.local/share/morpheus/limiter/`, the per-game `.limit` files). Changing the number in a running game still works through MangoHud, as before 0.13.39.

## 0.13.50 - Import installed games from RecompLauncher
- **New:** Morpheus reads RecompLauncher's `library.json` (`~/.local/share/com.recomplauncher.app/`, or the Flatpak's `~/.var/app/com.recomplauncher.RecompLauncher/data/com.recomplauncher.app/`) and adds every installed recomp as a local game. Names come from RecompLauncher's own catalog copy (`cache/pc-catalog.json`); apps with several games (COGBox) become one game each.
- Games start through RecompLauncher (`recomplauncher --play <id>`, found in the PATH, as an AppImage in the usual folders, or as the Flatpak), so its own setup (disc image, settings, Proton for Windows-only recomps) still applies.
- New games are added when Morpheus starts and on Rescan (Settings → Library → "Import installed RecompLauncher games"). A game you remove stays removed; **Import now** brings missing ones back, **Forget import history** lets the automatic import add them again.
- New file `src/recomp.rs` (with tests); the hooks are in `ui.rs` (`import_recomp`) and `settings.rs` (`recomp_import`).

## 0.13.51 - RecompLauncher import: custom folder, uninstalled games removed
- **Settings → Library → RecompLauncher data folder:** for a portable install or a non-default place. Accepts the folder, `library.json`, or a portable RecompLauncher's folder (`data/library.json`).
- **Remove games uninstalled in RecompLauncher** (on by default): imported games whose app is no longer installed are removed on start/Rescan/Import now. Nothing is removed when RecompLauncher lists no games (an empty or unreadable file never wipes the library); games you added yourself are never touched.

## 0.13.52 - Overlay works like Steam's: fullscreen, Alt+Tab, no minimize effect
- **Taskbar / panel no longer shows over the overlay:** the overlay window is now truly fullscreen (requested from the window manager when it is created), not just screen-sized, so Plasma's panel and any taskbar are covered on every desktop. The KWin placement script stays as a backup.
- **Alt+Tab works:** when the overlay loses the focus (Alt+Tab, a click on another window) it closes by itself and leaves the focus alone. It waits ~3 s after opening first, while the window manager is still placing it.
- **No more ugly minimize effect on KDE:** a fullscreen game is no longer minimized and restored. The opaque overlay just covers it (the guard that stops the game from minimizing or leaving fullscreen is now used for these games too). Other desktops keep the old step-aside through xdotool.

## 0.13.53 - "Always focus the game window" only for the first 6 seconds
The focus watcher now stops 6 s after the game starts (it used to run up to 3 minutes), so it never pulls the focus back after you Alt+Tab.

## 0.13.54 - "Always focus the game window" removed
The focus watcher (and its checkbox in Settings) is gone: Morpheus no longer touches the focus when a game starts. The overlay's own focus handling (closing on Alt+Tab, giving the game the focus back when it closes) is unchanged.

### Audio buffer (0.13.55)

Per game, Tweaks > **Audio**: *Audio buffer* sets `PULSE_LATENCY_MSEC` (Default, 30, 60, 90 or 120 ms). A bigger buffer helps
against popping or drifting sound when the CPU is busy (for example when the AVX2 translation is running), at the cost of the
sound arriving a little later. It is saved only when it is not Default and counts as an active tweak.

### Achievement unlocks while the window is hidden (0.13.56)

The achievement watcher now works out which games are running itself (every 2 s, from /proc). Before, that list only came
from the window's update loop; a minimised or hidden window draws no frames, so the list went stale and a Steam game never
counted as running. The live profile check (which is what shows an unlock while you play) was then skipped, and the pop-up
only came when Steam synced at game close. `~/.cache/morpheus/achievements.log` now also notes when a game starts and stops.

## 0.13.57 - Advanced tab

Settings → **Advanced** has two sections: **Logs** (view, refresh and copy the end of each log Morpheus writes)
and **Folder shortcuts** (open Morpheus's settings, data, cache, prefix and Steam folders).

## 0.13.58 - HLX FSR 4 / HLX FSR 4 Full on OptiScaler (stable)

The Playnite OptiScaler Injector's "HLX FSR 4" now exists in Morpheus: Game → OptiScaler.ini options → **HLX FSR 4**
(HLX FSR 4 or HLX FSR 4 Full), with the Upscaler type on **OptiScaler**.

- At launch the `morpheus-gov` wrapper waits for bgmod to deploy OptiScaler, then copies HelixSR's HLX FSR 4 DLL over
  the game's `amd_fidelityfx_upscaler_dx12.dll` (next to `OptiScaler.ini`, or in its `OptiScaler/` folder). The
  game's own DLL is kept as `amd_fidelityfx_upscaler_dx12.amd.dll`; `hlx_fsr4.ini` (HelixSR 3.4.0+ Full) is copied
  along if the game has none. It is redone if bgmod puts the stock DLL back. Log lines start with `hlx-fsr4:` in
  `~/.local/share/morpheus/morpheus-gov.log`.
- The ini side is the injector's: Dx11/Dx12/Vulkan upscaler = FSR 4 (`ffx` / `ffx_12`, or `fsr31` names on older
  builds), `Fsr4ForceEnableInt8` on (`1` on 0.9.5+ builds, `true` before), `Fsr4ForceModel` back to `auto`. It
  replaces the generic Upscaler choice while it is on; going back to Default gives the old values back.
- Going back to Default (or switching the upscaler type away from OptiScaler) puts the game's own DLL back and
  removes `hlx_fsr4.ini` if you never edited it.
- Where the HelixSR files come from: GOverlay's `optiscaler-helixsr` folder (HelixSR compiled once in GOverlay),
  `~/.local/share/morpheus/helixsr`, or a folder named in `MORPHEUS_HLX_DIR`. Standard is `HLX-FSR4/`, Full is
  `HLX FSR 4 Full/ffx/` (folder names are matched loosely). If nothing is found Morpheus warns and leaves the game
  alone (no INT8 force on a stock DLL).
- Settings → Upscaler → "Build Vulkan kernels" runs `./helixsr-setup.sh --yes --vulkan --rebuild` in the HelixSR folder
  (HelixSR 3.3.0+, native Vulkan DLSS kernels; GOverlay's own compile leaves them out and uses the DX12 bridge).
  Live log, can take very long. A GOverlay HelixSR update drops the kernels again: press it after each update.
  Untested in a real game (the flag comes from HelixSR's release notes).
- Not used with the HelixSR Scaler upscaler type: that one already has HLX FSR 4 in its own upscaler list.

## 0.13.59 - Settings look, quiet splash and status bar

- The blue Steam Helium theme is removed (window and in-game overlay).
- The splash shows "Morpheus" and the spinner (no stage text or timer).
- The bottom bar only appears for an error (failed action, suspend hotkey off, hotkey not applied, controller
  without access). Progress and info messages no longer show it.
- Settings window follows Playnite's layout: a tree on the left (groups open to their tabs), the chosen tab in a
  Darker Helium group box on the right.
- Every tick box in Settings is now a toggle row (label left, switch right).
- Settings → Tweaks is one page that looks exactly like a game's Tweaks window (categories, switches, audio buffer).

## 0.13.59 - Guide button like the Playnite overlay

The Guide button now acts the moment it is pressed (once per press, even with another button held), exactly like
the Playnite overlay's Guide shortcut: a suspended game is only resumed; with a game running the overlay opens, a
press right after opening (700 ms) is not a close, a game behind other windows is brought to the front first;
with no game running Morpheus comes to the front; a repeat within 400 ms counts once. Before, it waited for the
button to be released and ignored a press made with another button held.

Guide with a game running: the overlay now opens only when the game is known to be in front. If Morpheus can't tell
(no `kdotool` on KDE Wayland, no `xdotool` on X11) the press brings the game to the front instead of opening the overlay.
Install `kdotool` to get the overlay on the second press.

Hide the pointer while using a controller: whether the mouse was used now comes from the mouse devices in
`/dev/input` (needs the `input` group, like the hotkeys), not from the pointer position. A game that re-centres the
pointer by itself no longer counts as mouse use, so the pointer stays hidden until the mouse is really moved or
clicked. Without access to `/dev/input` the old position check is used.

The splash and the top-bar menu button used to carry a different name; everything now reads "Morpheus".

## 0.13.60 - OptiScaler Nightly, HLX FSR 4 and Helix DLSS on it

GOverlay can install a bleeding-edge (nightly) OptiScaler next to the stable one. Morpheus can now pick it per game,
and the HelixSR add-ons of the Playnite OptiScaler Injector work on either build.

- **Build** (Game → OptiScaler.ini options → OptiScaler): Stable or Nightly (bleeding edge); Default leaves
  whatever GOverlay has selected. The `morpheus-gov` wrapper writes `OPT_CHANNEL` (0 / 1) into GOverlay's global
  `bgmod.conf` at game start (`MORPHEUS_OPTI_CHANNEL=stable|nightly|default`) and keeps GOverlay's own value in
  `~/.local/share/morpheus/channel.orig`, so a game on Default gets it back. Only used with the Upscaler type on
  OptiScaler. If the Nightly build isn't installed in GOverlay (`optiscaler-edge` empty) Morpheus warns.
- **HelixSR add-on** (same page) now has three choices: HLX FSR 4, HLX FSR 4 Full and **Helix DLSS**. They are
  alternatives, as in the extension's FSR 4 mode list. HLX FSR 4 is no longer tied to the Stable build.
- **Helix DLSS** is the extension's "HelixSR DLSS" add-on. The wrapper copies HelixSR's `helixsr.dll` to
  `HelixSR/helixsr.dll` next to `OptiScaler.ini`, sets `[Libraries] NvngxDlssPath` to it (a `Z:` path, since the game
  runs in Proton) and Morpheus sets Dx11 / Dx12 / Vulkan upscaler = `dlss` and `[DLSS] Enabled = true`. Log lines start
  with `helix-dlss:` in `morpheus-gov.log`. The file is searched in the same HelixSR folders as HLX FSR 4
  (`optiscaler-helixsr` in GOverlay, `~/.local/share/morpheus/helixsr`, `MORPHEUS_HLX_DIR`); Preset K copies (`k/`) are
  skipped, so it is Model E. If it isn't found Morpheus warns and leaves OptiScaler on its own DLSS library.
- Going back to Default (or another upscaler type) deletes `HelixSR/helixsr.dll` (the folder too when it is empty, a
  `helixsr.ini` keeps it) and puts `NvngxDlssPath` back to `auto` if it still pointed into a HelixSR folder.

## 0.13.61 - Achievement pop-up over a fullscreen game (Wayland)

On Wayland the Steamstation 5 card is drawn by a helper process through XWayland. A fullscreen game in front can
hide it, even though `achievements.log` shows the helper running its full time with exit status 0. While a watched
game is running, Morpheus now also sends the desktop's own notification (`notify-send`), which Plasma shows over a
fullscreen game. The log line says `a game is running, also a system notification`. With no game running only the
card is shown, as before. The "Both" style in Settings still sends both at all times.

## 0.13.62 - Steamstation pop-up over a fullscreen game (Wayland)

The pop-up card is now a native Wayland overlay (`wlr-layer-shell`, layer "overlay"), the kind of surface the
desktop's own notification popups use. KDE Plasma, Sway, Hyprland and other wlroots compositors draw it above a
fullscreen game, which the old XWayland window could not do. The card is the same Steamstation 5 one, painted by
egui and rasterised on the CPU into a shared-memory buffer (no GPU context needed), at 30 fps, in the corner you
picked, with an empty input region so clicks and keys still reach the game. It follows the output's integer scale.

- GNOME has no layer-shell. There the helper exits with status 3, logs `pop-up overlay not available: ...` and
  Morpheus shows the XWayland card as before; because a fullscreen game can cover that one, a system notification is
  sent as well while a game runs (this replaces the always-on notification of 0.13.61).
- Log lines in `achievements.log` now say which kind of helper ran: `pop-up helper (overlay)` or `(XWayland window)`.

## 0.13.63

- **Game links cleaned up.** The SCSKiller link is a guess from the game's name, and most games have no page there, so it
  is now shown only after Morpheus has asked the wiki (curl, background, answer kept in `~/.config/morpheus/scskiller_pages.txt`)
  and the page exists. Vortex is the same page for every game, so it is off until you tick it in Settings → Game links.
- **GameBanana** is shown only for games GameBanana has a page for: Morpheus asks its game-name lookup once per game
  (curl, background, answer kept in `~/.config/morpheus/gamebanana_games.txt`) and the link opens the game's own
  GameBanana page instead of a search. No match, no link.

## 0.13.64

- **Overlay with a trainer running.** The trainer (FLiNG and the like) runs inside the game's prefix with the game's markers,
  so Morpheus counted its windows as the game's: closing the overlay raised the trainer instead of the game. The overlay now
  leaves the trainer's processes out, and when it gives the focus back it picks the game's main window (fullscreen first,
  then the biggest).
- **Panel / taskbar over the overlay (borderless and windowed games).** While the overlay opens, a trainer or splash window can
  grab the focus, and a fullscreen window that isn't the active one drops back under the panel. For the first three seconds
  the overlay now takes the focus back, so it stays above the panel.

## 0.13.65

- **Overlay on Wayland (KDE).** The guard script now places the overlay window (above everything, fullscreen, out of the
  taskbar, active) the moment KWin creates it, instead of after the first 250 ms timer, so the panel no longer shows over the
  overlay while it opens. The placement script also prints what it sees (fullscreen / above / active, geometry) to KWin's log:
  `journalctl --user -b | grep morpheus-overlay`.

## 0.13.66

- **Overlay log (Settings → Advanced → Logs → In-game overlay).** Every time the overlay opens and closes Morpheus writes
  `~/.local/share/morpheus/overlay.log`: the game's processes, the trainer's processes it left out, whether it stepped the game
  aside, and what it did with the focus. On KDE it also copies what KWin printed (read from the journal): the overlay's own
  state (fullscreen / above / active) and every game, trainer, overlay and panel window with its geometry, plus which window
  got the focus back. The file is cut back to its newest half above 256 KB.

## 0.13.67 - DittoSR on OptiScaler

[DittoSR](https://github.com/Vancete/DittoSR) 0.3.1 (a light temporal upscaler for handhelds and low-end PCs) can now be
used as an OptiScaler v10 custom upscaler: Game → OptiScaler.ini options → **Upscaler add-on** → **DittoSR**, with the
Upscaler type on **OptiScaler**. It sits with HLX FSR 4, HLX FSR 4 Full and Helix DLSS as one more alternative.

- At launch the `morpheus-gov` wrapper waits for bgmod to deploy OptiScaler, then copies DittoSR's `amd_fidelityfx_dx12.dll`
  to `custom/DittoSR/ffx/` (inside the `OptiScaler` folder next to `OptiScaler.ini`, or in the ini's folder when there is
  none), together with DittoSR's default `dittosr.ini` if the game has none. It is checked again on every round, in case
  bgmod clears the folder. Log lines start with `dittosr:` in `~/.local/share/morpheus/morpheus-gov.log`.
- The ini side: `Dx11Upscaler`, `Dx12Upscaler` and `VulkanUpscaler` are set to `DittoSR` (OptiScaler selects a custom
  upscaler by its folder's name). It replaces the generic Upscaler choice while it is on. OptiScaler's own **Override
  sharpness** (here) and FSR presets then drive DittoSR; the rest is in `custom/DittoSR/ffx/dittosr.ini`.
- Going back to Default (or switching the upscaler type away from OptiScaler) removes the DLL, a `dittosr.ini` you never
  edited, and the `custom/DittoSR` folders it leaves empty; other custom upscalers in `custom/` stay.
- Morpheus carries DittoSR 0.3.1 (MIT, see `src/assets/dittosr/`), so nothing has to be installed first. A newer DittoSR wins
  over it: put the extracted `DittoSR` folder (or just `build/amd_fidelityfx_dx12.dll`) in `~/.local/share/morpheus/dittosr`,
  or a folder named in `MORPHEUS_DITTO_DIR`. Only a DLL that really is DittoSR's is used, never AMD's of the same name.
- Needs an OptiScaler v10 build with custom upscaler support (a recent Nightly: Game → OptiScaler.ini options → Build).
- The add-on choice was named "HelixSR add-on" and is now "Upscaler add-on"; the saved value is unchanged.

## 0.13.71 - GOverlay no longer touches the game's OptiScaler.ini

- With an upscaler on, the launch wrapper switches GOverlay's bgmod to its "unmanaged ini" mode
  (`OPT_UNMANAGED_INI=1`, `PRESERVE_INI=true`): bgmod still deploys the upscaler files, but an `OptiScaler.ini` that
  is already in the game folder is left exactly as it is, and the game's ini is no longer copied back into GOverlay's
  global one. A game without an ini still gets one made from GOverlay's stock file.
- GOverlay's own values for those two settings are remembered and put back for a game without an upscaler.
- Together with 0.13.70 (Morpheus writes only the keys you changed in Morpheus), values changed in OptiScaler's menu stay.

## 0.13.70 - OptiScaler.ini: Morpheus no longer overrides changes made in OptiScaler's menu

- Morpheus writes a key into `OptiScaler.ini` only when **you change that option in Morpheus**, and only the keys of the
  options that are set in Morpheus (never the rest of the file). Before, every apply and every launch put all of Morpheus's
  values back, so a value changed in OptiScaler's in-game menu was overwritten again.
- Morpheus remembers what it asked for last time; an option whose value did not change in Morpheus is left alone.
- At game start the launch wrapper puts Morpheus's values into the freshly deployed ini, but only into keys that still
  have the stock value: a key that has another value (changed in the menu) is skipped.
- Setting an option back to Default still restores the original value, unless the key was changed in the menu since.

## 0.13.69 - No more lag when switching games

- **Switching games no longer stutters.** Two things ran on the UI thread the first time a game's page opened, and
  the window froze until they finished (later visits were fast because the answers were cached, which is why it
  "worked normally after a while"):
  - the blurred copies of the game's banner (decode the picture, shrink it, gaussian blur, twice) are now made on a
    background thread, once per picture; the banner is drawn at once and the blur fades in when it is ready;
  - the Config / Save folder links searched the whole Wine prefix (AppData, Documents, one level into every publisher
    folder) in the frame that switches games, and again every 5 seconds. That is now a background lookup too: the page
    shows what is known, and the folder links appear a moment later.

## 0.13.68 - Panel hidden under the overlay (borderless / windowed games)

- **The taskbar no longer shows through the overlay.** `overlay.log` showed the overlay itself was right (fullscreen,
  above, active, covering the whole 1600x900 screen), so the Plasma panel was not on top of it: it was drawn *under* the
  translucent overlay and showed through the dimming. A fullscreen game covers the panel while it is the active window;
  once the overlay is active the game falls out of KWin's top layer and the panel is back behind the overlay. No stacking
  order fixes that, so while the overlay is up over a borderless / windowed game the panel windows are now made fully
  transparent, and are brought back when the overlay's window goes (the KWin guard does it, and `end_overlay` does it
  again after unloading the guard, so a closed or crashed overlay never leaves the panel hidden). Only panels at opacity
  exactly 0 are touched on the way back. Games that are stepped aside (opaque overlay) are unchanged.
  `MORPHEUS_OVERLAY_KEEP_PANEL=1` turns this off.
- **Overlay log: the window dump works now.** The `win ...` lines (every panel, the game's windows and the overlay with
  fullscreen / above / opacity / geometry) were never printed: the script tested a variable that didn't exist. They
  are now written, with `opacity=`, and a line `hid N panel window(s)` says what the guard did.

- Guide button: no game running → focuses Morpheus; game running → focuses the game (and, with the overlay on, a press while the game is in front opens / closes the overlay). It never minimizes Morpheus.

- Upscaler set to Off (or "Remove upscaler files"): Morpheus takes everything back out of the game folder: OptiScaler / fakenvapi / DLSS Enabler DLLs, their ini and log files, the `OptiScaler` and `HelixSR` folders, Helix DLSS and DittoSR, and puts a swapped HLX FSR 4 FidelityFX DLL back from its `.amd.dll` copy. Anything else a game lost: Steam → Verify integrity of game files.

## Tray, OptiScaler logging / spoofing, overlay FPS box (0.13.79)

- OptiScaler.ini options: DXGI spoofing, OptiPatcher, and logging (to file, level, console, console window, NVNGX, single file). `[Log]` keys are re-written on every launch because GOverlay's bgmod changes them.
- OptiPatcher uses `OptiPatcher.asi` from GOverlay (or `~/.local/share/morpheus/OptiPatcher.asi`). Copying and removing it at launch works for Steam games.
- Settings → Startup: "Start minimized to tray" and "Close button minimizes to tray". Hidden fully on KDE and X11; other Wayland desktops only minimize. Needs a system tray.
- In-game overlay: double-click the current FPS cap to type a value (Enter applies, Esc cancels, empty or "off" removes the cap, 0 = unlimited).


## 0.13.90 - MangoHud frametime graph style

- New "Frametime graph" choice next to VSync (Settings > FPS limiter > Limit for all games, and the per-game FPS panel):
  Default / Dynamic range / Histogram. One frame-time spike makes MangoHud's line graph scale to it, so every normal frame is
  drawn as a flat line. Dynamic range writes `dynamic_frame_timing` (the range follows the recent frame times), Histogram writes
  `histogram`. Written into the game's MangoHud file and GOverlay's MangoHud.conf (and by the morpheus-gov wrapper via
  `MORPHEUS_HUDGRAPH`) in a `# morpheus-graph` block; Default leaves your own lines alone. The graph itself still has to be on
  (GOverlay's frametime graph option, `frame_timing`).

## 0.13.89 - Trainer closes when the game quits

- When the game exits, Morpheus closes its trainer too (it used to stay up, keep the Wine prefix alive and make Morpheus show the game as
  still running). It is decided by the game's own process (its Steam folder name, or the program of a local game that is a plain file);
  Wine's helper processes don't count. Needs two checks in a row (about 6 s) without the game, and only applies once the game was seen
  running with the trainer up, so a trainer started before the game is left alone. A local game started through `wine ...` has no plain
  program to look for and is not closed automatically.

## 0.13.88 - Trainer starts cleanly; OptiScaler.ini panel stays open

- Trainers: before Morpheus starts a game's trainer it ends any earlier instance of that same trainer in the game's Proton prefix
  (also ghosts left behind when its window was closed or Morpheus started it twice, e.g. Start plus "start with the game"). FLiNG / WeMod
  trainers otherwise stop with "Previous trainer instance did not exit properly or multiple instances of this trainer are running
  simultaneously". The trainer log notes when it did this.
- The "OptiScaler.ini options" panel (per game and in the defaults) no longer folds shut after every change: its title shows
  "· N set", and egui used the title as the panel's identity, so each edit made it a new, closed panel. It now has a fixed id.
  "Manage presets" got a fixed id for the same reason.

## 0.13.87 - Vulkan kernels switch finds HelixSR's own folder

- The "Use Vulkan kernels" switch also looks in `~/.local/share/HelixSR` (HelixSR's data folder, where its build cache keeps
  `helixsr_kernels.pak`), not only in GOverlay's and Morpheus's HelixSR folders. It stayed greyed out when the kernels lived only there.

## 0.13.86 - HelixSR: "Rebuild DirectX 12 bridge" button

- Settings → Upscaler / OptiScaler: next to "Build Vulkan kernels" there is "Rebuild DirectX 12 bridge". It runs the same HelixSR setup without
  `--vulkan` (`./helixsr-setup.sh --yes --rebuild`), which puts the normal DirectX 12 install back after the Vulkan build replaced it.

## 0.13.85 - Vulkan kernels switch: says why it is greyed out

- Settings → Upscaler / OptiScaler: when "Use Vulkan kernels" is greyed out, a line under it now lists which `helixsr_kernels.pak` Morpheus found
  (or which folders it searched) and the entries inside it, so a pack Morpheus does not recognise can be told apart from one it cannot find.

## 0.13.84 - Equal-size buttons in Settings, no white outline in the achievements list

- The selected row in the achievements window is a faint fill now, not a 2 px white outline. Nothing else changed in that window.
- Settings → Notifications no longer lists "Achievement unlocked" or points to another page: everything about the achievement pop-up is in
  Settings → Achievements. Reset on the Notifications page leaves those achievement options as they are.
- Every "Reset" / "Clear" / "Open folder"-style button in Settings is a normal-size button (they were the small variant, so they sat
  shorter than the button next to them, e.g. "Send a test notification" and "Reset").

## 0.13.83 - Late / Early limiter buttons are back (Live stays the hidden default)

- **Limiter: Late | Early** buttons in the FPS limiter window, in Settings → FPS limit (global default) and in the in-game overlay.
  Live has no button: it is what a game gets while neither is chosen, and clicking the chosen one again goes back to Live
  (Live changes apply in a running game; Late / Early apply from the next launch).
- A saved Late / Early now stays saved (0.13.80 turned every saved method into Live when loading).

## 0.13.82 - Overlay window left behind after closing (vsync)

- The 0.13.81 log showed it: `removed 1 leftover overlay window(s)` came out of the clean-up, so Morpheus had closed the overlay but its
  window was still on screen over the game (frozen picture, sound still playing). While a game covers Morpheus's window the compositor
  sends it almost no frame callbacks; a vsynced swap then blocks the UI thread, and the overlay's window is only removed after that
  frame. Morpheus's windows no longer use vsync (they draw on demand only), so closing is not held up.
- The leftover-window clean-up starts after 150 ms (then 350 and 700 ms) instead of 450 / 900 ms.

## 0.13.81 - Guide button: overlay no longer sticks, frozen games resume, Morpheus comes forward

- **Overlay stuck after the second press (game picture frozen, sound still playing).** The overlay's window is only removed in a
  window frame, and nothing made sure one came after Guide / the hotkey closed it. Closing now asks for a burst of frames, and a
  KWin clean-up removes a leftover "Morpheus overlay" window about half a second after the overlay closed (and gives the game the focus
  again). It does nothing if the overlay was opened again meanwhile.
- **Guide press race.** The window used to write its own (older) "overlay open" state back over the one the Guide press had just
  decided, so the next press could be decided on a stale flag. The window now leaves the flag alone while a Guide message is on its way.
- **Guide resumes a frozen game.** A game counted as frozen only when every one of its processes was stopped; one helper that started
  after the freeze made it look running, so Guide opened the overlay over a frozen game (or froze it again) instead of resuming it. Any stopped
  process now counts. After the thaw the game is focused twice (right away and again a moment later). The suspend hotkey uses the same rule.
- **"Guide" alone bound to Show / hide window** no longer switches the smart Guide off: that combo only toggled the overlay or minimized
  Morpheus. It is now handled by the Guide logic (resume / focus the game / overlay / no game: Morpheus comes forward and is not minimized).
  Other show / hide combos resume a frozen game first.
- **No game running:** Morpheus is asked to come forward twice through KWin (the second time after the window has been mapped).
- `overlay.log`: `hotkey: show / hide message ...` lines say when the overlay was opened by a hotkey / combo instead of Guide, and
  `guide:` lines now report how many processes were stopped.

## 0.13.80 - Guide button, in-game overlay, Live FPS limiter

- **Guide never opens the overlay as the first press.** With Morpheus's own window in front a press now always brings the game
  forward; the overlay only opens when the game is known to be in front. The check no longer needs `kdotool`: on KDE it asks
  KWin for the active window (kdotool and xdotool are still tried first).
- **Guide closes the overlay for real.** The open / close messages are explicit (no more toggle that could flip the wrong way when a
  press and a frame crossed), the shared open flag is written the moment the press is decided, and while the overlay is up the
  window keeps drawing (100 ms) so a Guide or B press is always read.
- **Guide with no game running** takes Morpheus out of the tray / minimized state through KWin, then focuses it.
- **B on a game opens its menu on the first press**, also right after the mouse moved or the window got the focus back (that press
  used to only show the focus ring). With nothing focused it opens the selected game's menu.
- `overlay.log` now has `guide:` lines (what the press saw: overlay open, Morpheus focused, game in front, and what it did) and a
  `pad B dropped:` line if a B press was not delivered to Morpheus, so a wrong decision can be read back.
- **Live FPS method is back (default).** Morpheus's own small Vulkan layer (`limiter.c`, built with gcc / clang on first use, 32-bit
  needs gcc multilib) reads the cap from `~/.config/morpheus/mangohud/<game>.limit`, so changing FPS in a running game (overlay,
  FPS window, presets) rewrites a few bytes and reloads nothing inside the game. MangoHud's Late / Early still exist, but
  every change there reloads MangoHud's whole limiter, which is what crashed games. Relaunch a game once to load the layer; a game
  started without any cap has no layer. OpenGL games: use Late. A saved "live" / "gamescope" loads as Live.
- **Gamescope method removed** (the option, its arguments box and the launch wrapping).
- **Overlay vs vsync / tearing:** the KWin guard script of the overlay could be left loaded when the overlay was opened and closed
  quickly (the unload ran before the load finished). It forces the game's windows to stay fullscreen and hides the panel, and
  KWin does not allow tearing / direct scanout then, until KWin restarts. The load now checks that the overlay is still up, and
  Morpheus unloads any stale guard (and un-hides the panel) at start. Morpheus does not write any vsync setting when VSync is "Default".
- **The limit method is hidden; Live is always on.** The Method rows are gone from the details panel, the FPS window and the in-game overlay, and a method saved in an older settings.json (Late / Early / Gamescope) loads as Live.

## 0.13.91 - OptiScaler options that did nothing

- **Disable splash (and other [Menu] / [V-Sync] / [FrameGen] keys) never reached the ini.** The launch wrapper only wrote a key
  when the game's ini still held the stock value recorded from GOverlay's ini. A newer OptiScaler (v10 nightly) ships `auto`
  where an older stock ini says `false`, so the key was skipped for good. A key that is still `auto` or empty now counts as untouched.
- **HLX FSR 4 add-ons on OptiScaler v10:** the FSR 4 INT8 keys were renamed (`Fsr4ForceEnableInt8` -> `Fsr4GpuSupport`,
  `Fsr4ForceModel` -> `Fsr4Model`). Morpheus now writes the new names when the ini has them (old names for older builds).
- **Vulkan V-Sync:** Force / Sync interval only act on the DXGI present of D3D games. New "Vulkan present mode" and
  "V-Sync through Vulkan" options write `VulkanPresentMode` / `VsyncThroughVulkan`.
- New: low latency output "LatencyFleX 2", FG output "flipmeter", and "Crash dumps" (`[Log] CreateDumps`).

## 0.13.92 - overlay no longer shares the controller with the game

- While the overlay is open, Morpheus now takes the pads exclusively (`EVIOCGRAB`), so what you press to move around the overlay
  no longer reaches the game as well. Morpheus reads the pad straight from `/dev/input/event*`, and without the grab the game read
  the same presses. The grab is taken once no button or stick is held (so the game never misses a button release) and given back
  when the overlay closes. It is dropped by the kernel if Morpheus exits, so a pad can't stay stuck. `overlay.log` says
  "pad grabbed for the overlay" / "pad given back to the game" (or "pad grab failed" when another program already holds the pad).

## 0.13.93 - Tweaks presets for AMD Polaris cards

- New: when the machine has an AMD Polaris card (RX 460 / 470 / 480 / 550 / 560 / 570 / 580 / 590, found through
  `/sys/class/drm`), Tweaks (a game's window and Settings → Tweaks) show an "AMD Polaris presets" box. It is not
  there on any other card. **Best performance** (GameMode, per-game shader cache, AMD memory optimisation, threaded
  OpenGL), **Best performance, busy CPU** (the same plus a 60 ms audio buffer) and **Safe** (GameMode + shader cache).
  Clicking a preset sets its tweaks and clears the other presets' ones, clicking it again switches them off;
  your other tweaks are never touched. Nothing ray-tracing, FSR 4 or Anti-Lag related is set (Polaris can't use it).
- New tweak: `mesa_glthread=true` (Performance), threaded OpenGL for OpenGL games.
- On a CPU without AVX2 (Sandy / Ivy Bridge, Xeon E5 v1 / v2) the box also says to use AVX2 compatibility for games
  that crash at start, and to use a plain x86-64 Proton build (the v3 ones need AVX2).

## 0.13.94 - LACT goes back to its default profile while a game is suspended

- A LACT profile with a GameMode rule stays active on a frozen game (it is still registered with GameMode), so the GPU
  kept its gaming clocks and power while suspended. Now, while any game is suspended (the button, the hotkey, the pad
  hotkey or the overlay), Morpheus switches LACT to a plain profile (`Default` unless you pick another in Settings →
  Suspend hotkey) and pauses LACT's automatic profile switching, so the GameMode rule can't put the gaming profile back.
  On resume, when the game quits, or when Morpheus closes, LACT is set back to the profile it had and automatic
  switching is turned on again if it was on (the GameMode rule then picks the gaming profile itself).
- Uses `lact cli profile get / set / auto-switch`; `lact` must be in PATH and your user allowed by the LACT daemon
  (`admin_user` or `admin_group` in `/etc/lact/config.yaml`). Without `lact` nothing happens and the setting says so.
  What it did (and any error from `lact`) is in `overlay.log`, lines starting `lact:`.
- Switch it off with "Switch LACT to a plain profile while a game is suspended".

## 0.13.95 - achievement pop-ups show their icon

- The pop-up came without the icon: an icon was only downloaded at the moment of the unlock, and the pop-up did not
  wait for it. Now the icons of a running game's achievements are downloaded in the background as soon as the game
  runs, and if one is still on its way when something unlocks the pop-up waits up to 6 seconds for it.
- A failed icon download was never tried again until Morpheus restarted; it is now retried after 30 seconds.
- `achievements.log` says which icon each pop-up used (`pop-up icon for ...`), or why there was none.

## 0.13.96 - achievement icons are downloaded before you play

- 0.13.95 downloaded a game's icons when it started (and made the pop-up wait for them). Now they are downloaded in
  the background for **every game in the library** as soon as Morpheus knows its achievements: for the games that are
  already there when Morpheus starts, and for a game the moment it is added. Three downloads at a time, one retry round a
  minute for the ones that failed. `achievements.log` says `<game>: downloading N achievement icon(s) in the background`.
- A pop-up now only uses an icon that is already on disk and never downloads anything while a game runs.
  `pop-up icon for <id>: not downloaded yet` in the log means that icon had not arrived by then.

## 0.13.97 - an "Older CPU" box in Tweaks

- On a CPU without AVX2 (Sandy / Ivy Bridge, Xeon E5 v1 / v2) Tweaks (a game's window and Settings → Tweaks) show an
  "Older CPU" box. It is not there on any newer CPU. It shows the CPU model and the governor right now, whether GameMode
  is on (with a button to switch it on), whether NTSYNC is available and switched on, Proton builds installed for newer
  CPUs (x86-64-v3 / v4, which crash on start here), whether the kernel's Spectre / Meltdown fixes are on (information
  only, Morpheus never changes them) and the AVX2 compatibility hint (moved here from the Polaris box).
- New tweak, shown only in that box: `MESA_SHADER_CACHE_MAX_SIZE=10G`, a bigger Mesa shader cache, so a slow CPU
  recompiles fewer shaders.


## Group by (0.13.118)

Ported from Playnite's grouping menu. The **Group** button in the top bar picks how the game list is
split into collapsible headers with a count badge: Don't group, Genre, Developer, Install Size, Name
(first letter), Platform, Publisher, Release Year, Source (the old Steam / Local split, still the
default) and Time Played. The choice is saved in `settings.json` (`group_by`). Only fields Morpheus has
data for are offered; Steam games have no genre / developer / publisher / year yet, so they sit under
"Not set" in those modes (always the last group).

Prepared for emulators: local games have an optional **Platform** (editor field, `platform` in
`local_games.json`, e.g. "Sony PlayStation 2"). Empty means a plain "PC" game. Emulator support only has
to fill that field in; grouping by Platform then works with no UI change. A new group key is one
`GroupBy` variant plus one arm in `grouping::label()` (`src/grouping.rs`, with tests).
A game is in one group per mode (Genre uses its first genre).

Not ported: Playnite's Age Rating, Category, Community / Critic / User Score, Completion Status, Date
Added / Modified, Feature, Install Drive, Last Played, Library, Recent Activity, Region, Series, Source
(as a store), Tag. Morpheus has no such data yet.

## 0.13.122 - One-click trainers, faster injection

- **Download** (or **Update**) on the Trainer line fetches the newest trainer for the game from flingtrainer.com and sets it up. It only takes a page whose name matches the game exactly; otherwise use **Find on FLiNG** and **Import…**. Needs `curl`. Nothing is downloaded until you press it, and nothing new is run.
- Trainers no longer start with `PROTON_LOG=1`, whose exception tracing slowed their memory search.

## 0.13.123 - Install and uninstall

- Right-click a game → **Uninstall…**. Steam games: Steam's own uninstall dialog. Local games: the game's folder (an emulated game: its ROM file) is moved to the Trash after you confirm; shared and system folders are refused.

## 0.13.124 - Emulators

- New **Settings → Emulators** tab: download, open, update and remove emulators (Flathub, per user; DuckStation as its official AppImage in `~/Applications`), plus fullscreen and extra launch arguments per emulator. The ROM folder and **Import ROMs** moved here from Local games. Needs `flatpak` (and `curl` for DuckStation). BIOS files are not included.

## 0.13.125 - The installer brings the dependencies

- `install.sh` now also installs `flatpak`, and on Arch / CachyOS any missing build library and `fuse2`. It asks for your password and needs internet. Steam itself is not installed.

## 0.13.143 - progress bar for game info
- While Morpheus downloads game info (description, genres, cover), the bar at the bottom of the window shows which game it is on and how far along it is: "Downloading game info - Hades (12/459)", with a progress bar and a Cancel button. It goes away when the last game is done. If there is no connection it says so and tries again later.

## 0.13.144 - Playnite-style filters, optional import of non-installed games
- Settings > Library > "Import Steam games that are not installed": off = Morpheus doesn't read them at all (faster start, shorter list). Changing it rescans Steam at once.
- The filter panel looks like Playnite's: toggle rows (Installed, Not installed, Favorite, Match all filters), then a drop-down box per field (Platform, Library, Genre, Release Year, Developer, Publisher, Time Played, Install Size) that opens a list of switches. "Match all filters" makes a game need every ticked value of a field instead of any one. The Installed / Not installed buttons moved from the top bar into this panel.
- Games that are not installed are greyed out in the list (dimmed name and icon).

## 0.13.160 - RetroAchievements, and achievements for RecompLauncher games
- **New: RetroAchievements** (new file `src/retroach.rs`, with tests). Settings > Achievements > RetroAchievements takes your user name and Web API key (retroachievements.org > Settings > Keys). A game is tied to a RetroAchievements game id: type it into **Edit Achievements > RetroAchievements game id** (this always wins), or, for emulated games on cartridge systems (Game Boy / Color / Advance, Super Nintendo, NES, Nintendo 64 `.z64`), Morpheus hashes the ROM the way RetroAchievements does and looks the id up itself. Disc systems and Nintendo DS use a console specific hash, so for them the id is typed in once.
- Names, descriptions, badges, the global percentage and your unlocks come from RetroAchievements (cached on disk, refreshed about every 20 s while the game runs and every 10 minutes otherwise). Unlocks show up in the list, the sidebar count and the pop-ups like any other achievement.
- RetroAchievements only records an unlock when the emulator itself reports it (RetroArch, DuckStation, PCSX2, Dolphin, ... with RetroAchievements switched on and logged in). Morpheus shows what the site holds for your account; it does not award anything itself.
- **Fixed: RecompLauncher games had no game folder for achievements,** so an `achievements.json` / `achievements.ini` next to a recomp was never found. They now use the folder RecompLauncher installed them to (unless the game has a working folder of its own).

## 0.13.161 - Local achievements (GSE, Goldberg, OnlineFix, CODEX, RUNE) on Linux
- **Fixed: folder names are matched without regard to case.** A Wine/Proton prefix on Linux is case sensitive, so `documents/onlinefix`, `My Documents`, `Application Data` or `goldberg steamemu saves` were missed before. `Documents`/`documents` side by side are both searched.
- **New: RUNE in `AppData/Roaming/Steam/RUNE`**, and native Linux Goldberg / GSE builds (`~/.local/share` and `~/.config`, `GSE Saves` and `Goldberg SteamEmu Saves`).
- **Fixed: symlinked folders are followed** when looking for achievement files (a prefix's `Documents` or a linked save folder was skipped).
- **Fixed: files that are not plain UTF-8 are read:** UTF-16 `.ini` files and schemas with a legacy-code-page character used to be dropped silently.
- Tests build fake Linux prefixes (Proton `pfx/`, plain Wine, `Public` user, odd capitalisation, symlinks, UTF-16).

## 0.13.162 - Choose cover / background from SteamGridDB
- **New:** right-click the cover (or the banner) on a game's page > **Choose cover...** (**Choose background...**). A window lists the pictures SteamGridDB has for the game (covers in three columns, banners in two, thumbnails appear as they download); click one and press **Select** (or double-click it). **Load more** asks for the next page. Needs the SteamGridDB API key in Settings; works for Steam games and local games (a local game is looked up by its Steam app id when it has one, else by name).
- The picture you choose wins over every automatic source and is kept in `~/.local/share/morpheus/art/`, so "Clear cache" and "Refresh artwork" don't undo it. **Reset to default** (same right-click menu) brings the automatic art back.
- Code: `src/ui/artpick.rs` (window), `src/sgdb.rs` (listing, thumbnails, the stored pick; with tests).

## 0.13.193 - Trainer: "Previous trainer instance did not exit properly" fixed

- **Fixed:** Morpheus ended an earlier trainer instance only when it found it among the game's processes by the trainer's full file name. Wine shortens the command line of a Windows program, so a long name such as `The Blood of Dawnwalker v1.0-v1.2.x Plus 37 Trainer.exe` was not always found, the old instance stayed, and FLiNG's trainer refused to start. Old instances are now also found by the trainer's folder (any process of yours, not only the game's group), and anything still left after the first round is ended too. A file manager with the folder open is not touched.
- **Fixed:** two starts at once (the "start with the game" timer and a click on Start) could each find nothing to end and then run two instances side by side. Starts now go one at a time.
- **Changed:** Start no longer waits for the old instance to end on the window's thread.
- **New:** `trainer.log` begins with the old processes it found and ended, so a trainer that still complains can be diagnosed.
- Code: `procs::cmdline_runs_trainer`, `procs::trainer_procs_wide`, `procs::stop_trainer_noted`, `launch::restart_trainer`.

## 0.13.192 - Achievements window: Morpheus colours, Steam's blur, click outside to close; a switch for every log

- **Changed:** the Steam-style achievements window uses Morpheus's own neutral panel colour and greys (the blue tint of Steam's dialog is gone).
- **Changed:** the blur behind the window works like Steam's: only the page behind the dialog (the details panel) is blurred, harder than before; the library list and the top bar stay sharp and are only dimmed.
- **New:** a click on the empty space around the achievements window (the dimmed main window) closes it.
- **New:** Settings > Advanced > Logs: every log has its own switch in front of it. Switched off, nothing more is written to that log (Proton-Morpheus tool, upscaler launcher, Steam launch options, launch timing, trainer, overlay, achievements, RCJIT build); the diagnostics log keeps its own switch, now in the same place. The two shell scripts read marker files in `~/.local/share/morpheus/logs-off/`.
- Code: `achwin.rs` (`achievements_veil`, `blur_screenshot`), `achdesk.rs` (colours, `backdrop`), `advanced.rs` (`logs`, `log_enabled`, `apply_log_switches`), `Settings::logs_off`, `logs_page` in `ui.rs`.

## 0.13.191 - Proton log folder shortcut

- **New:** right-click a game's banner > **Open Proton log folder**. It opens Dolphin on the game's `steam-<appid>.log` (the file Proton writes with `PROTON_LOG=1`) when it exists, otherwise on the folder Proton writes it to (`$PROTON_LOG_DIR`, else your home folder).
- **New:** Settings > Advanced > folders has a **Proton logs (PROTON_LOG=1)** entry.
- Code: `advanced::proton_log_dir`, `advanced::proton_log_file`, the banner menu in `src/ui.rs`.

## 0.13.190 - Launch log: ">>>" marker no longer fires on Proton's own command line

- **Fixed:** the line "the game's own program is running now" appeared as soon as Proton's `python3 proton waitforexitandrun <game>.exe` started, because that command line contains the exe name. It now waits for the process Wine runs.
- **New:** the idle-start-up dump also lists the sockets and files Proton's python process has open.
- Code: `src/launchlog.rs`.

## 0.13.189 - Launch log: no false "prefix upgrade" warning, and it says what a stalled start-up waits for

- **Fixed:** the launch log claimed "prefix was made by a different Proton ... Proton upgrades the prefix on this launch, which is slow" on every start. A prefix's `version` file holds the prefix version constant of Proton's `proton` script, which was compared with the build id in Proton's `version` file, so they never matched. It now compares with `CURRENT_PREFIX_VERSION` from the script.
- **Fixed:** the `pfx.lock` note appeared whenever the file existed (it stays in every prefix). It now appears only when a process has it open, and names the process.
- **New:** when a game's start-up sits idle (under 3% CPU after 9 s, before the game's own program runs), the log lists what each process is blocked in (state, kernel wait channel, lock files it has open). Up to four times per launch.
- Code: `src/launchlog.rs`.

## 0.13.188 - Game page links row packed from the left

- **Changed:** the links under the play button (PCGamingWiki, GameBanana, ...) are no longer spread over equal-width columns. They start at the left edge with a fixed gap between them, like Playnite's Helium theme.
- Code: links bar in `src/ui.rs`.

## 0.13.187 - Right-click menu on the game page's Achievements block

- **New:** right-click the **ACHIEVEMENTS** block on a game's page for **Open achievements**, **Edit Achievements...** (Steam app id and RetroAchievements game id for local games, Steam Web API key, notifications) and **Edit Local Achievements...** (extra save folder, the files watched, scan again). The window opens with that panel already open. They are the panels the removed buttons of the window used to open.
- The two hints in the window that name the panels say where they are now.
- Code: `Action::OpenAchievementsEdit`, `AchWin::editing`.

## 0.13.186 - Achievements window: Steam's blurred backdrop, cover fixed, no edit buttons, hidden ones reveal on double click

- **Changed (Desktop preset): the window background is the game's artwork, blurred and darkened, like the library behind Steam's achievements dialog.** The progress card is see-through over it. The picture is made on a background thread, so the first frame is plain dark.
- **Fixed: the cover was missing** for games whose picture isn't the entry's own cover file (local games, art picked from SteamGridDB). The window now uses the same cover and banner as the game's page.
- **Removed: the "Edit Achievements" and "Edit Local Achievements" buttons** in both the Desktop and the Console preset. The two hints that pointed at them are reworded.
- **Changed: hidden achievements show a question mark** instead of a plain grey block (Console cards in the window and the overlay, and the Desktop rows).
- **New: double-click a hidden achievement to reveal it** (its name, description and picture); double-click again to hide it. In the Desktop preset the hidden ones are now rows of their own under HIDDEN ACHIEVEMENTS (n), no longer one folded row. A revealed one also takes part in the search.
- Code: `achdesk::backdrop`, `AchWin::revealed`, `ovwin::paint_hidden_tile`, `OvRow::from_def(.., revealed)`.

## 0.13.185 - Launch timing log (why does a game take long to start?)

- **New: Settings > Advanced > Logs > Game launch (timing)** (`~/.local/share/morpheus/launch.log`, always on, a few dozen lines per Play). After one Play it shows, with times:
  - the steps Morpheus does on its own before the game is started (toggles, GOverlay / upscaler files, ReShade, launch line, the Instant Play program search, the Proton lookup), each in ms, and `<-- SLOW` on any step of 100 ms or more;
  - the Proton chosen and why, whether the game's prefix is current or is being **upgraded / created** by this launch, and the file system of the game folder and of the prefix (NTFS / exFAT / network shares are flagged);
  - debug variables Morpheus itself inherited that slow Proton down (`PROTON_LOG`, `WINEDEBUG`, `DXVK_LOG_LEVEL`, ...);
  - after the spawn, a **watch** of the game: every new process (reaper, pv-bwrap, proton, wineserver, the game's own .exe) with the time since Play, a `>>>` line when the game's own program is running, and every 5 s the CPU use and disk read rate of the game's processes. Games started through Steam are watched the same way, so Instant Play and Steam's own start can be compared.
- Code: `launchlog.rs` (with tests), timing calls in `ui.rs` (Play), `launch.rs`, `instant.rs`, `runner.rs`.

## 0.13.184 - RUNNING button like Steam's, RetroAchievements finds games on its own

- **Changed:** while a game runs, the big button reads **RUNNING** with a cross, in Steam's blue (it still asks the game to quit when clicked; **Stop game** is also the first item of the arrow menu next to it).
- **RetroAchievements: signed in or not.** Settings > Achievements shows a line under the user name and key: *Checking...*, **Signed in as <name> (<points> points)**, or why it failed (key not accepted, no such user, no connection). It checks by itself a moment after you stop typing.
- **RetroAchievements: no more game ids.** An emulated game is found by the ROM's hash (as before) and now, when that doesn't tell (disc systems like PlayStation, PS2, PSP, GameCube, Wii and DS, or an unknown hash), by its **name** in RetroAchievements' list for that console (downloaded once, kept a week; hacks and subsets are ignored). The id in Edit Achievements is only a manual override. The window says *Looking for this game...* or that the name wasn't found.
- Code: `retroach.rs` (`Who`, `pick_by_title`, `login`, with tests).

## 0.13.183 - Progress counters in the Desktop achievements

- **New:** a locked achievement that Steam counts (e.g. "Collect 10 Blackstones") shows `5 / 10` over a thin progress bar in the Desktop preset, in the Achievements window and in the overlay. Morpheus reads it from Steam's own stats cache: the schema (`UserGameStatsSchema_<app>.bin`) says which stat counts and where it ends, `UserGameStats_<account>_<app>.bin` has the value. Steam only writes that file when it syncs (game start / close), so the number can lag behind a running game. Steam games only.
- Code: `achievements::steam_progress` (with a test), `ui/achdesk.rs`.

## 0.13.182 - Desktop preset for the achievements, like Steam's dialog

- **New:** the **Desktop** choice of Settings > Overlay > **Achievement browser** is now Steam's achievements dialog in Morpheus's grey, and it applies to both the **Achievements window** and the overlay's browser (Console stays the default).
- The window: tall cover, title, `Achievements: 31 / 66 | Playtime: 28.7 hours`, a card with `31/66 achievements unlocked (47%)` over a progress bar; **Show Global Stats** and **Pin Achievements** switches; **All Achievements** filter (All / Unlocked / Locked / Pinned, plus the rarity tiers), the sort box with its direction arrow, and **Search...**.
- The list has the sections **UNLOCKED / LOCKED ACHIEVEMENTS (n)**, 78 px rows (icon, name, description; `Unlocked Nov 10, 2026, 7:13 PM`; globe and share of players) and one folded **N hidden achievements** row. With Pin Achievements on, a click on a locked row pins it.
- Code: `src/ui/achdesk.rs` (with tests), `achievements::steam_datetime`.

## 0.13.181 - Wrong descriptions fixed, Ctrl+F, search looks through every game

- **Wrong description (e.g. "Assassin's Creed" showing Valhalla's):** when a Steam game has no store page of its own (delisted), Morpheus looks for it by name, and the match accepted any longer title that merely started with the name ("Assassin's Creed" -> "Assassin's Creed Valhalla", "Tomb Raider" -> "Rise of the Tomb Raider"). Now only an exact title, an edition of it, or a franchise name in front ("The Elder Scrolls V: Skyrim Special Edition") counts; everything else is treated as another game. Games Steam doesn't know fall through to Wikipedia (exact title) as before.
- **Existing wrong entries are cleaned once:** Steam games whose stored information came from a different app id are dropped and looked up again, and local games that were matched to a Steam page lose what that page filled in and get it again (a copy of the list is kept as `~/.config/morpheus/local_games.json.before-match-fix`; marker `~/.config/morpheus/meta_rev`). A description you typed yourself on such a game is lost too: restore it from that copy if needed.
- **Ctrl+F** opens the search window (pressed again, it refocuses the box).
- **The library's search box ignores every filter** while it has text: the Steam / Local switch, installed / missing, hidden and the filter panel no longer hide matches. The search window already did this.
- Code: `pick`, `after_separator`, `migrate_matches` in `src/metadata.rs`; `visible()` and the Ctrl+F key in `src/ui.rs`.

## 0.13.180 - Upscaler versions shown, updates left to GOverlay

- Settings -> Install / update now lists every upscaler GOverlay manages with its installed version, read from GOverlay's folders (no network): OptiScaler stable and nightly, **HelixSR** (listed whenever its folder exists, also when Morpheus never installed it), DittoSR, FSR 4 DLLs, DLSS Enabler, fakenvapi and bgmod. Components that don't record a version show the date their files last changed.
- OptiScaler, HelixSR and the rest have **no Update / Install buttons** any more (the OptiScaler download in Morpheus failed with "the download doesn't contain OptiScaler.dll"); update them in GOverlay. When the online check finds a newer OptiScaler build, it is only mentioned ("newer: ...").
- DittoSR keeps its Update button (GOverlay doesn't manage it); ReShade and GE-Proton are unchanged and sit under "Other components".
- Code: `updates::managed()` in `src/updates.rs`, the page in `src/ui.rs`.

## 0.13.179 - Emulators sidebar icon

- The sidebar's **Emulators** button now shows a console-and-controller drawing (`src/assets/emulators.png`, white on transparent, strokes thickened so it stays readable at 32 px) instead of the chip glyph. It is tinted like the other rail icons (grey, white on hover) and resampled to the exact pixel size like the top-bar logo.
- Code: `icon_texture` / `paint_icon` (shared by the logo and the rail) in `src/ui.rs`, `Glyph::Pic` in `src/ui/rail.rs`.

## 0.13.178 - Crisp top-bar logo, narrow Steam-style achievements block, themed progress bar

- The gamepad logo in the top bar looked jagged ("chewed"): the 256 px picture was squeezed down to ~28 px by the GPU, which skips pixels. It is now resampled once (Lanczos, premultiplied alpha) to the exact screen-pixel size and drawn on the pixel grid, so it stays smooth at any scaling.
- The game page's Achievements block no longer spans the whole page: it sits in the narrow right-hand column (as on Steam), above HowLongToBeat, next to the genres.
- Its progress bar follows Morpheus's theme (bordered dark track, grey fill like the header's progress line) instead of the blue one.
- Code: `logo_texture` and the genres / HowLongToBeat row in `src/ui.rs`, `steam_panel` in `src/ui/achwin.rs`.

## 0.13.177 - GE-Proton download fixed, HelixSR left to GOverlay

- GE-Proton install failed with 404: since GE-Proton 11 the files are named `GE-Proton11-19-x86_64.tar.gz` (and `.sha512sum`). Morpheus now reads the release's file list and uses the real names; the architecture suffix of the unpacked folder is ignored when comparing versions.
- HelixSR is no longer looked up or installed from Install / update (GOverlay manages it); the page texts say what GOverlay manages.

## 0.13.176 - No Install buttons for missing upscalers

Settings -> Install / update lists OptiScaler (stable, nightly), HelixSR and DittoSR only when they are installed (so they get Update buttons); missing ones are not shown, and the note points to GOverlay for installing them. ReShade and GE-Proton still offer Install.

## 0.13.175 - Open GOverlay for the rest

Settings -> Install / update now says that FSR 4 DLLs, DLSS Enabler, fakenvapi and bgmod are updated in GOverlay, with an Open GOverlay button (greyed out with a hint when GOverlay isn't installed).

## 0.13.174 - HelixSR build uses GOverlay's Wine fixes

GOverlay compiles HelixSR by running `helixsr-setup.sh --yes` after patching it; Morpheus's build button now does the same patching (on its temporary copy, never the original), read from GOverlay's source:

- a Wine that starts (`wine --version` works) is used first (`HELIXSR_WINE`), then Proton builds;
- the shader compiler's Wine prefix is 64-bit (`WINEARCH=win64`), and a stale prefix is deleted before every build (the usual cause of c0000135 / kernel32 errors);
- `setup/lib/model/launch_synth` is made executable.

Unlike GOverlay's run, Morpheus's copy still stops before HelixSR's game installer, so no game is touched.

## 0.13.173 - Safer HelixSR build, sturdier release lookup

- The HelixSR build button (Settings -> Upscaler) no longer lets HelixSR's setup install itself into every game afterwards. HelixSR's `--yes` hands over to its game installer, which then says "yes" to all your games. Morpheus now runs a temporary copy of `helixsr-setup.sh` that stops after the build (the copy is deleted again). If a future HelixSR has no such separate step, Morpheus refuses to run it and tells you to run the setup yourself.
- Checked against the real releases: HelixSR 3.4.1 (`HelixSR-3.4.1.zip`, one folder with `helixsr-setup.sh`) and DittoSR 0.7.1 (`DittoSR.zip`, `DittoSR/build/amd_fidelityfx_dx12.dll`) both match what the installer expects.
- The HelixSR / DittoSR version lookup falls back to GitHub's release feed and the release's file list when GitHub's API refuses (403 when its anonymous limit is reached). A zip named after the project is preferred over other zips.

## 0.13.172 - Install and update everything from Morpheus, no GOverlay needed
- **Settings → Install / update** now lists every component, installed or not: OptiScaler stable and nightly, ReShade with shaders, **HelixSR**, **DittoSR** and GE-Proton. A component that is missing has an **Install** button; an installed one shows **Update** when a newer release exists. A component installed by hand or by GOverlay (version unknown, e.g. HelixSR) is listed as installed, with a button to fetch the newest release.
- OptiScaler can now be installed for the first time by Morpheus (into GOverlay's folder, `~/.local/share/goverlay/optiscaler-stable|edge`, created if needed). fakenvapi is not part of that first install.
- HelixSR and DittoSR come from their GitHub releases into `~/.local/share/morpheus/helixsr|dittosr`. HelixSR still needs its one-time build (Settings → Upscaler) after the download.
- Settings → GOverlay / bgmod has **Install ReShade + shaders** and a shortcut to the upscaler installs. bgmod itself still comes with the GOverlay package.
- Needs `curl`, and `unzip` or `7z` (OptiScaler: 7z).
- Not compiled or run in the environment this was written in: build with `./install.sh` and report any error.


## Flatpak games (PCSX2 and others) with vkBasalt

Flatpak apps only see the vkBasalt layer if it is installed as a Flatpak extension. Run this once:

    flatpak install flathub org.freedesktop.Platform.VulkanLayer.vkBasalt

If several branches are listed, pick the one matching the app's runtime (installing all of them is fine). Then, in the
emulator, set the renderer to **Vulkan** (in PCSX2: Settings → Graphics → Renderer). vkBasalt cannot draw over OpenGL,
Direct3D or Software. The Flatpak extension is classic vkBasalt, so the overlay fork's End-key menu does not appear there.

## ReShade DLL: CShade `cMath.fxh` patched (0.13.202)

Some CShade versions define `CMath_Med3_FLT1` twice in `shared/cMath.fxh` (once by the `CMATH_MAX_MIN_MED(float, 1)` macro, once
by hand), so every CShade effect failed in Windows ReShade (`redefinition of 'CMath_Med3_FLT1'`, 30 errors per launch). Games
using the ReShade DLL now see `~/.local/share/morpheus/reshade/merged-dll`: links to everything in `merged`, except that
`cMath.fxh` is a patched copy with the hand-written duplicate removed. Your original is never changed. The same fix is part of the
vkBasalt overlay's shader patches (its copy is rebuilt once). `merged-dll` is rebuilt whenever the shaders are merged, and
created at launch if it is missing. Updating CShade to a version that already has the fix needs nothing: the patch only applies
when the duplicate is there.

## Flatpak + vkBasalt: diagnostics (0.13.203)

For a `flatpak run` game with vkBasalt on, the launch log now says whether `org.freedesktop.Platform.VulkanLayer.vkBasalt` is
installed (and which branches), and which runtime the app uses. vkBasalt writes its own debug log from inside the sandbox to
`~/.cache/morpheus/vkbasalt-logs/<game>.log` (new at every launch): it shows whether the layer loaded, which config it read and
which effect failed to compile. GOverlay's shader folder (`~/.local/share/goverlay`) is also opened read-only for the app, so
shader links pointing there resolve inside the sandbox.

## Native emulators on Arch-based systems, mute only the game (0.13.204)

* Settings → Emulators: when `pacman` is there and the repositories have the emulator (pcsx2, ppsspp, dolphin-emu,
  rmg, snes9x-gtk, nestopia, mgba-qt, melonds, duckstation), **Download** installs the native package
  (a polkit password prompt) instead of the Flatpak. Without a repository package it falls back to Flatpak
  (DuckStation: the AppImage). A native build isn't sandboxed, so vkBasalt (and its overlay fork) and the native
  ReShade port work in it.
* An emulator that is only installed as a Flatpak gets an **Install native** button. The Flatpak stays, but the
  native build is used first. The Flatpak's own settings, BIOS files and saves are not copied.
* Games imported while only the Flatpak existed are started with the native build as soon as one is on the PATH.
* Native packages are updated with the system (`sudo pacman -Syu`); **Remove** runs `pacman -Rs`.
* The overlay's mute button (and the controller X button) and the mute hotkey now mute **only the game's audio
  streams** (found by the game's process ids, through `pactl`), not the whole output; music, calls and
  notifications keep playing. Streams the game opens later stay muted. With no game running, the mute hotkey still
  mutes the master output. The volume slider is still the master volume. `pactl` comes with `libpulse`.

## ReShade: no duplicate effects, faster start (0.13.205)

* A game's `ReShade.ini` that GOverlay had written also listed GOverlay's own copy of the shaders
  (`...\goverlay\reshade\shaders\Shaders`). Every effect then appeared twice in ReShade's list and was compiled
  twice at start. Morpheus now removes that entry (and repeated entries) from `EffectSearchPaths` and
  `TextureSearchPaths` each time it sets ReShade up for a game; your own other paths stay.
* `SkipLoadingDisabledEffects` is now `1` (new and existing `ReShade.ini`): ReShade compiles an effect when you
  switch it on, not the whole library at start. In the DW3 log that was about 150 shaders and nearly a minute
  (RTGI and RELIGHT alone took 3 to 6 s each).

## Native Linux ReShade for Vulkan games (0.13.206)

* Settings → ReShade → ReShade / vkBasalt → method **Native Linux ReShade**: **Download and install** fetches the newest
  release of TheForgotten69/reshade (the real ReShade as a Vulkan layer, with overlay, effects, presets and
  depth), unpacks it into `~/.local/share/morpheus/reshade-native/` and runs its `install.sh` without the optional
  add-ons. **Update** does the same again, **Remove** runs its `uninstall.sh` (shaders, configurations and logs
  stay in `~/.local/share/reshade`).
* New ReShade method **Native Linux ReShade**, next to Auto, ReShade DLL and Vulkan (vkBasalt): per game, or as
  the default for new games. The game then starts with `RESHADE_ENABLE=1` and vkBasalt is switched off for it.
  Home opens ReShade in the game. Auto still uses vkBasalt for Vulkan games; the native port is chosen by hand.
* It keeps its own shaders and settings (`~/.local/share/reshade/reshade-shaders`, `.../configurations/<game>`),
  not Morpheus's library. Only 64-bit Vulkan games work, and emulators must be the native build (not Flatpak)
  with the Vulkan renderer selected. Gamepad navigation of its overlay isn't there yet.

## PCSX2 and RMG as AppImage when pacman has no package (0.13.207)

* On a pacman system, when the repositories have no package for PCSX2 or Rosalie's Mupen GUI, **Download** and
  **Install native** fetch the newest official AppImage from their GitHub releases into `~/Applications/`
  (`PCSX2-morpheus.AppImage`) instead of the Flatpak. An AppImage isn't sandboxed, so vkBasalt and ReShade work.
  **Update** and **Remove** work on it. It needs FUSE 2 (`sudo pacman -S fuse2`).
* Games imported while only the Flatpak existed start the AppImage once it is installed.

## Mute in containers, Flatpak data, prompts only with a pad (0.13.208)

* **Mute** now finds a game's audio streams inside containers (Proton's pressure-vessel, Flatpak). It matches by the
  audio server's own process id, by the id inside the container (`NSpid`), and by name: under Wine the stream is
  named after the game's exe while the program is `wine64-preloader`. Pressing mute writes what it found and what it
  matched to `~/.local/share/morpheus/launch.log` (lines starting `mute <game>:`), and it checks again a few times
  right after, to catch a stream that opens late.
* **Flatpak data comes along.** When the Flatpak version of an emulator is installed, **Install native** and
  **Download** copy its settings, BIOS, memory cards and saves to where the native build or AppImage looks
  (`~/.var/app/<id>/config/PCSX2` to `~/.config/PCSX2`, and the same for `data`), with `cp -a`. Nothing is moved,
  and a folder that already exists is not touched. The new **Copy Flatpak data** button copies again and keeps the
  old folder as `<name>.morpheus-backup`.
* **Button prompts only with a gamepad.** The LB / RB chips beside the overlay's achievement tabs (L1 / R1 on a
  PlayStation pad) are shown only while a pad is connected and "Show gamepad button prompts" is on, like the hint bar.

## PCSX2 download when the newest release has no files yet (0.13.209)

* Download / Install native looked at the newest GitHub release only. PCSX2 publishes a release a while before its
  files are uploaded, so there was no AppImage to find and nothing got installed. It now goes through the newest
  eight releases and takes the first one that has the AppImage.

## Instant Play only after a game's first run (0.13.210)

* New switch in Settings → Library → Instant Play: **Only after a game's first run** (off by default). With it on, a
  Steam game that has never been run, neither through Steam nor through Morpheus, starts the normal way through
  Steam once, so Steam can set it up (Proton prefix, redistributables, cloud sync). Every run after that is an
  Instant Play. "Has been run" means Steam's own LastPlayed, the playtime Steam recorded, or Morpheus having seen the
  game start. The launch log says when a game is started through Steam for this reason.

## PCSX2 showed "installed (Flatpak)" after the AppImage was downloaded (0.13.211)

* The AppImage Morpheus downloads (`~/Applications/PCSX2-morpheus.AppImage`) was only recognised for emulators with a
  fixed download link. PCSX2 and RMG look their link up on GitHub, so the Flatpak was shown instead and the new
  **Update** / **Remove** / **Copy Flatpak data** buttons for the AppImage never appeared. It is recognised now,
  and a file already downloaded is picked up without downloading again.

## Controls in the overlay group, per-game vkBasalt preset, achievements count (0.13.215)

* The **Controls** tabs (Suspend hotkey, Show / hide, Volume, Controller) now sit under **Overlay and alerts**.
* A game's Effects panel has its own vkBasalt **Preset** list and **Import…**.
* The game page's ACHIEVEMENTS stat counts the same list as the block below it, instead of showing "Set up".

## Edit Game Details (0.13.216)

* **Edit…** (game page menu and list right-click) opens Playnite's window for Steam and local games, with the
  **General**, **Links** and **Installation** tabs. Edits of downloaded information are kept in
  `~/.config/morpheus/game_edits.json`.
* Installation has an **Executable** drop-down listing the programs in the game's folder. For Steam games it is
  what Instant Play starts.
* Local games keep the old small form as **Command and cover…**.

## Achievement Local Overrides (0.13.217)

* **Edit Local Achievements…** is now PlayniteAchievements' Local Overrides page: cached unlock protection,
  a save folder / file override with path variables, and refresh when the game closes, each with a per-game
  value over a global one. Cached unlocks are in `~/.cache/morpheus/unlocked/`.

## One Manage Achievements button (0.13.218)

* **Edit Achievements…** and **Edit Local Achievements…** are replaced by **Manage Achievements…**, one window
  with **General** and **Local Overrides** tabs.

* The **General** tab is gone: the window is the Local Overrides page only. The Steam Web API key and the unlock
  notification switch stay in Settings; a local game's Steam app id moved to the top of Local Overrides.

## Fix files with custom DLL names (0.13.218)

* Tweaks has a new **Extra DLL names** box per game for fix files (OnlineFix and the like) whose DLLs no scan can
  guess. Type `OnlineFix64, winmm` (with or without `.dll`) or paste the `WINEDLLOVERRIDES="OnlineFix64=n,b;winmm=n,b" %command%`
  line from the fix's guide: Morpheus adds `name=n,b` for each to `WINEDLLOVERRIDES` at launch, merged with
  ReShade's entries and anything you wrote yourself. Works with or without "Load mod DLLs from the game folder".
  `OnlineFix.dll` and `OnlineFix64.dll` are also found by that scan now.

## Upscaler, settings tree, MangoHud key, mute, vkBasalt presets (0.13.218)

* Upscaler window: **Off** takes the upscaler's files out of the game folder (the extra button is gone).
* Settings: the upscaler pages left Performance for their own **OptiScaler** group in front of ReShade;
  **Notifications** moved to Maintenance; "Show / hide Morpheus" is now **Show overlay**.
* The MangoHud show / hide key is also written into GOverlay's `MangoHud.conf` (the wrapper reads `MORPHEUS_HUDKEY`),
  so it works for games MangoHud loads through GOverlay.
* Mute: only the game's own audio streams are muted, never the master output. They are found by process id (also
  through the game's child processes and the ids inside Proton's container), by name, and, with one game running,
  as its Wine stream. If none is found the overlay shows "unmuted" and says so; `launch.log` lists every stream.
* vkBasalt: **Always replace with the preset** is gone. Like ReShade, the picked (or global) preset is what the config
  is built from at every launch; a saved overlay config stays until a preset is picked again.

## 0.13.235 - Achievements window in focus, less text in the OptiScaler options, HelixSR defaults to DLSS

- **Changed:** while the achievements window is open, the whole main window behind it is blurred and dimmed (library list and top bar included), in both achievement styles.
- **Removed:** the explanation paragraphs and tooltips in the OptiScaler.ini options, and the profile note in the Upscaler window.
- **Changed:** on the HelixSR type, Upscaler "Default" now means DLSS. An upscaler you pick yourself still wins; the other types are unchanged.
- Code: `achwin.rs` (`achievements_veil`, `blur_screenshot`), `opti_ini_ui` in `ui.rs`, `goverlay::default_upscaler`.

## 0.13.236 - Emulator achievements (RPCS3, shadPS4, Vita3K), emulator-log unlocks, DLSS Enabler hidden

- **New:** trophies / achievements of RPCS3, shadPS4 and Vita3K games, read from the emulator's own files. Settings > Achievements: per emulator on / off, status and data folder.
- A game is matched by the trophy id in its files, else by its title. A trophy folder picked in Manage Achievements wins.
- **New:** RetroAchievements switches (find by ROM hash / by name) and instant unlocks from the RetroArch, Dolphin, PCSX2, DuckStation and PPSSPP logs (turn log-to-file on in the emulator).
- **Fixed:** DLSS Enabler is only offered when a `dlss-enabler*.dll` is in GOverlay's folder (a game already set to it still shows it).
- Code: `emuach.rs`, `App::emulator_settings`.

## 0.13.237 - No line under the top bar

- **Removed:** the grey separator line under the top bar.

## 0.13.238 - Softer blur like Steam, achievements window opens faster

- **Changed:** only the game page behind the achievements window is blurred (much more lightly); the library list and top bar stay sharp.
- **Changed:** opening the window no longer searches the disk for save files first; that runs once the window is up.

## 0.13.239 - One FPS limit page

- **Changed:** Settings > Performance: "FPS limit for all games" and "FPS preset buttons" are now one page, "FPS limit".

## 0.13.240 - Edit launch options

- **Changed:** the game menu's "Copy launch options" is now "Edit launch options": the current line at the top (with Copy), below it any number of the game's own options (variables, wrappers, game arguments).

## 0.13.241 - vkBasalt overlay fork is an optional download

- **Changed:** `install.sh` no longer installs `vkbasalt-overlay-git`. An already installed copy stays and is used as before.
- **New:** Settings > ReShade > ReShade / vkBasalt > **Download and install** fetches the fork from the AUR (Arch / CachyOS with paru or yay). It opens a terminal for the password and any package questions.

## 0.13.242 - Console achievements window has the Desktop header

- **Changed:** with the "Console (big cards)" style, the top of the achievements window now matches the Desktop style: blurred game art, tall cover, progress bar, toolbar on its own row and the round close button. The cards below are unchanged.

## 0.13.243 - Pinning in Console style, local game achievements, install size

- **Fixed:** in the Console achievements style the pin vanished as the pointer reached it, so it could not be clicked. "Pin Achievements" now also shows a pin on every locked card.
- **New:** local PC games get achievements from the Steam app id their store description came from, with nothing to set up. An id set by hand or a `steam_appid.txt` still wins.
- **Fixed:** Install Size measures the whole game folder, not only the folder the program is in (`Binaries/Win64`).

## 0.13.244 - Controller in menus, windows and sidebar pages

- **Fixed:** in the game menu and main menu the focus no longer leaves the menu for the page behind it.
- **Fixed:** in windows it no longer lands on the window frame or resize handles and vanishes. LB / RB step through the controls; sliders take Left / Right.
- **Fixed:** on the sidebar pages it no longer gets stuck in search fields; lists scroll with the focus, and B goes back to the games.
- Code: `ui/padnav.rs`.

## 0.13.245 - Remove from Morpheus works

- **Fixed:** "Remove from Morpheus" in the game menu never got past its first click. It now opens a small submenu with "Yes, remove it". Files stay on disk.
- **Removed:** "Overwrite Steam's launch options with Morpheus's" from the game menu. The setting "Also replace launch options a game already has" is unchanged.

## 0.13.251 - Controller keeps the mouse out, no back / forward arrows, Manage Achievements

- The back / forward arrows are gone from the top bar.
- While a controller is in use the mouse is ignored in every Morpheus window, so it cannot highlight or click a
  second thing. Shake the mouse, or leave the controller idle for 8 seconds, to use it again. On for everyone
  (Settings → Controller turns it off).
- Manage Achievements is a dialog inside the main window instead of a separate window with a large black box
  around it. It uses the window's height, and the controller can move around it (B closes it).

## 0.13.259 - Controller: achievement switches in the card style

- The two switches can now be reached in the achievements window's card (Console) style too.

## 0.13.258 - Pin to top in the game menu

- "Pin to top" / "Unpin" sits directly under Play in the game's menu; the button next to Play is gone.

## 0.13.257 - Rarity in percentages; Steam Style background

- The achievement list and the Steam Style pop-up show the share of players as a percentage.
- Steam Style has its background picture.

## 0.13.256 - "Steam Style" achievement pop-up

- Settings > Notifications has a Preset choice for the pop-up: Steamstation 5 or Steam Style (slate card,
  slides up, stays 6.6 s, its own sound).

## 0.13.255 - Controller: achievement switches

- "Show Global Stats" and "Pin Achievements" work with the controller: Left / Right (or Up from the first
  achievement) goes to them, A flips, Down goes back to the list.

## 0.13.254 - Controller: switches and notifications; pin button

- Switch rows (settings, tweaks) can be reached with the controller, and the focused switch has an outline.
- The notifications panel works with the controller: directions move inside it, A presses, B closes it.
- "Pin to top" / "Unpin" button next to Play on the game page.

## 0.13.253 - Build fix

- Fixed the compile error in 0.13.252 (RetroArch setup ran before the settings were loaded).

## 0.13.252 - RetroArch is ready to use out of the box

At start (and right after installing RetroArch) Morpheus downloads what is missing from libretro's build server:
menu icons and font, controller profiles, core names, game databases and one core for every system. It then
sets the Ozone menu, fullscreen, L3 + R3 for the menu, Start + Select twice to quit, and hides the Images,
Videos, Music, Netplay and Contentless Cores entries. These preferences are written once; your old
`retroarch.cfg` is kept as `retroarch.cfg.morpheus-backup`. Close RetroArch while this runs. Console BIOS files
are not included.

## 0.13.260 - Sidebar settings and your own shortcuts

- New tab: Settings → General → Sidebar (also in the sidebar's right-click menu). "Show the sidebar" moved there
  from Startup.
- Choose the position, switch buttons on or off and change their order. Library always stays.
- Add installed apps, programs, files, folders, links (`https://`, `steam://`) or commands, each with its own
  name, arguments and picture.

## 0.13.293 - Heroic games use Heroic's Proton

- A game imported from Heroic starts with the Proton Heroic has set for it (a Proton picked in Morpheus's
  Settings still wins).
- The whole install folder is visible to the Proton container, not only the program's folder.
- A game moved in Heroic gets its new path on the next import.

## 0.13.294 - Heroic: libraries, launchers, achievements

- Epic and GOG are libraries, not platforms: Heroic games are on the PC platform. "Group by" now calls
  Source "Library".
- The folder scan no longer adds launchers or Wine prefixes as games, and removes those it added before.
- legendary / gogdl / comet are found in more of Heroic's install locations.

## 0.13.295 - Trophy icon, native ReShade in setup, global mod DLLs

- The Achievements header uses the sidebar's trophy, in gold.
- The setup wizard's ReShade step shows Native Linux ReShade's status with its install button.
- Settings → Tweaks has "Load mod DLLs" and "Extra DLL names" for all games.

## 0.13.296 - HelixSR settings on the HelixSR tab

- Settings shows HelixSR's install button and options only when HelixSR is the selected upscaler.

## 0.13.297 - Clearer compatibility tool text

- The setup wizard explains that no launch options need pasting per game.

## 0.13.298 - Heroic games start through umu-run

- A Heroic game starts through umu-run when it is installed, also with a Proton picked in Morpheus.

## 0.13.299 - Heroic has its own Settings tab

- Settings → Library → Heroic holds the Heroic import, no longer under Local games.

## 0.13.300 - Setup starts with the compatibility tool

- The setup wizard opens on "Morpheus compatibility tool"; "Display" is now the second screen.

## 0.13.301 - Simpler achievement notifications

- The "System notification" and "Both" choices are gone: unlocks use Morpheus's pop-up. A system
  notification is still sent when the pop-up can't be shown over the game.
- The setup wizard's "Preview pop-up" plays the sound.
- The wizard shows Native Linux ReShade only while it isn't installed.

## 0.13.302 - Emulators in the Library grouping

- Grouped by Library, an emulated game is under its emulator's name (PCSX2, shadPS4, RetroArch ...), not "Local".

## 0.13.303 - Clearer achievement switch

- The switch now reads "Show a pop-up when I unlock an achievement", in the wizard and in Settings.

## 0.13.304 - Heroic achievements in the overlay
- The in-game overlay reads a game's achievements the same way the game's page does, so Epic and GOG games
  get their achievement card too.
- A running Heroic game's achievements are refreshed even when Morpheus knows no folder for it.

## 0.13.305 - ReShade off means off; overlay hotkeys
- ReShade "Off" now removes ReShade from the game folder, at once and at every launch. Before, a game that had
  it once kept getting it installed again. A ReShade DLL from elsewhere is renamed to `*.reshade-off`.
- Alt+` and Guide are set as the overlay hotkeys once for everyone; change them afterwards as you like.
- Setup wizard (Overlay page): MangoHud overlay key and button, the Guide button warning with the Steam
  settings to switch off, and Select + Start as an alternative. The same notes are in Settings → Overlay.
- The overlay's limiter switch is headed just "Limiter method".

## 0.13.306 - Mod DLL setting
- "Load mod DLLs from the game folder" and its "Extra DLL names" box no longer name any DLL.
- The setting is now in the setup wizard too.

## 0.13.307 - Wizard Skip button
- The setup wizard's Skip button is at the left edge of the bottom bar.

## 0.13.308 - Empty achievements card like the Playnite overlay

- With nothing unlocked (and nothing pinned), the overlay card now shows a grey tile, "RECENT ACHIEVEMENT • recently", "No Achievements Unlocked" and "Keep playing to unlock achievements" above the count and bar.

- Installer and Settings > Dependencies: openSUSE (zypper) and Void (xbps) added; `pkexec` package name fixed for newer Debian / Ubuntu; read-only systems are detected; the menu entry uses the full program path.

## 0.13.309 - Overlay hotkeys in their own tab

- The hotkeys (and the Steam Guide button notes) moved off Settings > Overlay into the tab below, now called "Overlay hotkeys".

## 0.13.310 - Achievement browser setting

- "Achievement browser" moved from Settings > Overlay to the Achievements tab.

## 0.13.311 - SCSKiller link removed

- The SCSKiller link is gone from the game page, Settings > Links and saved link lists; Morpheus no longer contacts that wiki.

## 0.13.312 - WINEDLLOVERRIDES

- The "Load mod DLLs from the game folder" checkbox is now labelled "WINEDLLOVERRIDES" (game page, Settings and setup wizard).

## 0.13.313 - Add DLL button

- Settings > Tweaks and a game's Tweaks window have an "Add DLL" button instead of the "Extra DLL names" box. Names saved before are kept and listed beside it.
- Setup wizard: the WINEDLLOVERRIDES checkbox is now on step 3, with no DLL options.

## 0.13.314 - Sharp overlay achievements, no ReShade tutorial

- Overlay: the Desktop achievement view draws its text at its on-screen size instead of stretching it, so it is no longer blurry.
- ReShade's first-run tutorial is marked as done in every ReShade.ini Morpheus sets up, including ones that were there already.
- Overlay performance button: the temporary virtual keyboard that presses the MangoHud key now looks like a full keyboard to the desktop.

## 0.13.315 - Overlay left on screen after closing

- When the overlay closes, its window is painted empty and click-through for a moment before it is removed, so its last picture can't stay frozen over the game.

## 0.13.316 - No taskbar flash when the overlay closes

- The Plasma panel is brought back only after the game has the screen again, instead of the moment the overlay closes.

## 1.0.0

- First 1.0 release.
- README: AVX2 bypass credit (Sekhems) and achievement unlock pop-up screenshots.
