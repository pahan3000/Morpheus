# Morpheus

A game launcher for Linux, written in Rust with egui. Playnite-style library, per-game tweaks and an in-game overlay.

![Library](docs/screenshots/library.jpg)

| | |
|---|---|
| ![Overlay](docs/screenshots/overlay.jpg) | ![Overlay achievements](docs/screenshots/overlay-achievements.jpg) |
| ![Achievements](docs/screenshots/achievements.jpg) | ![Console style](docs/screenshots/achievements-console.jpg) |
| ![Game page](docs/screenshots/game-page.jpg) | ![FPS limiter](docs/screenshots/fps-limiter.jpg) |
| ![Effects](docs/screenshots/effects.jpg) | ![Upscaler](docs/screenshots/upscaler.jpg) |

![Tweaks](docs/screenshots/tweaks.jpg)

| Unlock pop-up | Unlock pop-up |
|---|---|
| ![Achievement unlock pop-up](docs/screenshots/unlock-popup.png) | ![Achievement unlock pop-up with description](docs/screenshots/unlock-popup-compact.png) |

## Features

**Library**
- Steam (native and Flatpak), Epic and GOG via Heroic, RecompLauncher imports, local games and emulated games.
- Add by drag and drop, folder scan or by hand (`.exe`, AppImage, Linux binary, script, shortcut or command).
- Search window, filters, sorting, grouping, favorites, ratings, completion status and notes.
- Game info and art from Steam, Wikipedia and SteamGridDB. Edit any game's details, cover or background.
- Playtime, game activity, install size, HowLongToBeat times.
- Links to PCGamingWiki, ProtonDB, GameBanana, Nexus Mods, Vortex, SteamDB, the Steam store, and config and save folders.
- Install and uninstall.

**Launching**
- Proton, umu-run or Wine for Windows games. Instant Play starts Steam games directly.
- Global and per-game launch options. Optional Steam compatibility tool, so no launch options are needed.
- Start, stop, suspend and resume. Optional minimize on suspend and LACT default profile while suspended.
- Trainers (FLiNG) run in the game's prefix, optionally starting with the game.

**Performance and graphics**
- FPS limiter: Early, Late and Hybrid, live changes, decimal presets, VSync, frametime graph.
- Refresh-rate and VRR presets per monitor.
- ReShade (DLL or native Linux) and vkBasalt, with shader and preset import.
- OptiScaler (Stable or Nightly), HelixSR, DittoSR, HLX FSR 4 and Helix DLSS, with `OptiScaler.ini` options.
- Tweaks: GameMode, Proton, Mesa and controller variables, larger shader cache, kernel mitigations switch.
- AVX2 bypass: AVX2/BMI/FMA translation for older CPUs, with [RuntimeCompatJIT](https://github.com/Sekhems/RuntimeCompatJIT) (RCJIT) by Sekhems.
- Mod loader DLLs and `WINEDLLOVERRIDES`.
- GOverlay integration. Morpheus installs and updates OptiScaler, ReShade and GE-Proton itself.

**In-game overlay**
- Suspend, exit, FPS limit, volume and mute, achievements, playtime, clock, performance and Steam Friends buttons.
- Works with fullscreen, borderless and windowed games.

**Achievements**
- Steam, Epic, GOG (experimental), RetroAchievements, RPCS3, shadPS4, Vita3K and local saves (Goldberg, GSE, OnlineFix, CODEX, RUNE).
- Overview page, Desktop and Console styles, rarity, pinning, manual management and unlock pop-ups with sound.

**Emulators**
- Install, update and remove: DuckStation, PCSX2, RPCS3, shadPS4, RetroArch, PPSSPP, Dolphin, Rosalie's Mupen GUI, Nestopia, mGBA, melonDS, Vita3K, xemu, Cemu, Azahar, Flycast, MAME. Super ZSNES is detected if installed.
- ROM folder import and ready-to-use RetroArch setup. BIOS files are not included.

**Interface**
- Full controller navigation and configurable keyboard and controller hotkeys.
- Customizable sidebar with your own programs and shortcuts.
- Setup wizard, tray icon, autostart, notifications, window memory, single instance.
- Download progress, logs and folder shortcuts.

## Install

    bash install.sh

This installs missing packages (asks for your password), builds Morpheus into `~/.local/bin` and adds a menu entry. Run it again to update. The first build takes a few minutes. Rust 1.88+ is installed with rustup if needed.

| Distribution | Packages |
|---|---|
| Arch and derivatives, Debian, Ubuntu, Fedora | Automatic |
| openSUSE, Void | Automatic (not yet tested) |
| SteamOS, Bazzite, Silverblue | Build inside distrobox if needed |
| Others | Install dependencies yourself |

- Controllers and hotkeys need access to `/dev/input`. If denied: `sudo usermod -aG input $USER`, then log in again.
- Flatpak emulators need the vkBasalt extension: see [FLATPAK-VKBASALT.txt](FLATPAK-VKBASALT.txt).
- Trainers are for single-player games. Anti-cheat can ban you.

## Credits

**Design and ported features**
- [Playnite](https://github.com/JosefNemec/Playnite) by Josef Nemec and contributors
- Playnite add-ons: Game Overlay (Game Overlay 3000), FPS Limiter 3000, OptiScalerInjector, ReShade Injector, PlayniteAchievements (Santodan fork)
- [ThemeExtras](https://github.com/felixkmh/ThemeExtras-for-Playnite) by felixkmh, the Helium theme's sidebar, the Steamstation 5 pop-up style
- [Special K](https://github.com/SpecialKO/SpecialK) (limiter ideas)

**Graphics and performance**
- [OptiScaler](https://github.com/optiscaler/OptiScaler), [OptiScaler builds](https://github.com/benjamimgois/OptiScaler-builds) and [GOverlay](https://github.com/benjamimgois/goverlay) by benjamimgois
- [HelixSR](https://github.com/lonewolf0622/HelixSR) by lonewolf0622, [DittoSR](https://github.com/Vancete/DittoSR) by Vancete, HLX FSR 4
- [ReShade](https://reshade.me) by crosire, [Linux Vulkan port](https://github.com/TheForgotten69/reshade) by TheForgotten69
- [vkBasalt](https://github.com/DadSchoorse/vkBasalt) by DadSchoorse, and the vkBasalt overlay fork
- Shaders: [reshade-shaders](https://github.com/crosire/reshade-shaders), [SweetFX](https://github.com/CeeJayDK/SweetFX) (CeeJayDK), [qUINT](https://github.com/martymcmodding/qUINT) (martymcmodding), [AstrayFX](https://github.com/BlueSkyDefender/AstrayFX) (BlueSkyDefender), [prod80](https://github.com/prod80/prod80-ReShade-Repository), CShade
- [MangoHud](https://github.com/flightlessmango/MangoHud) by flightlessmango, [GameMode](https://github.com/FeralInteractive/gamemode) by Feral Interactive
- [Sekhems](https://github.com/Sekhems): the AVX2 bypass, [RuntimeCompatJIT](https://github.com/Sekhems/RuntimeCompatJIT), with [AsmJit](https://github.com/asmjit/asmjit) and [Zydis](https://github.com/zyantific/zydis)
- [LACT](https://github.com/ilya-zlobintsev/LACT) by ilya-zlobintsev

**Compatibility, stores and tools**
- Proton (Valve), [GE-Proton](https://github.com/GloriousEggroll/proton-ge-custom) by GloriousEggroll, [umu-launcher](https://github.com/Open-Wine-Components/umu-launcher), Wine
- [Heroic](https://github.com/Heroic-Games-Launcher/HeroicGamesLauncher), [legendary](https://github.com/derrod/legendary) by derrod, [comet](https://github.com/imLinguin/comet) by imLinguin
- [RecompLauncher](https://recomplauncher.com), [VortexLinux](https://github.com/Arkazzae/VortexLinux) by Arkazzae, Vortex by Nexus Mods, FLiNG

**Emulators**
- The teams behind every emulator listed above, and [libretro](https://www.libretro.com)

**Data**
- Steam, SteamDB, SteamGridDB, HowLongToBeat, RetroAchievements, Wikipedia, PCGamingWiki, ProtonDB, GameBanana, Nexus Mods, GOG, Epic Games

**Libraries, fonts and icons**
- [egui / eframe](https://github.com/emilk/egui) by emilk, and every crate in [Cargo.toml](Cargo.toml)
- Carlito, IcoFont, Font Awesome
- Bundled file licenses: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)

Game names and artwork in the screenshots belong to their owners. Missing from this list? Open an issue.

## License

[MIT](LICENSE). Bundled third-party files keep their own licenses. History: [CHANGELOG.md](CHANGELOG.md).
