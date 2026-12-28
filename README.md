# Morpheus

A game launcher for Linux, written in Rust with egui. Playnite-style library, per-game tweaks and an in-game overlay.

## Screenshots

Click any picture to see it full size.

<table>
  <tr>
    <td align="center" width="33%"><a href="docs/screenshots/library.jpg"><img src="docs/screenshots/library.jpg" alt="Library"></a><br><sub>Library</sub></td>
    <td align="center" width="33%"><a href="docs/screenshots/game-page.jpg"><img src="docs/screenshots/game-page.jpg" alt="Game page"></a><br><sub>Game page</sub></td>
    <td align="center" width="33%"><a href="docs/screenshots/tweaks.jpg"><img src="docs/screenshots/tweaks.jpg" alt="Tweaks"></a><br><sub>Tweaks</sub></td>
  </tr>
  <tr>
    <td align="center" width="33%"><a href="docs/screenshots/overlay.jpg"><img src="docs/screenshots/overlay.jpg" alt="Overlay"></a><br><sub>Overlay</sub></td>
    <td align="center" width="33%"><a href="docs/screenshots/overlay-achievements.jpg"><img src="docs/screenshots/overlay-achievements.jpg" alt="Overlay achievements"></a><br><sub>Overlay achievements</sub></td>
    <td align="center" width="33%"><a href="docs/screenshots/fps-limiter.jpg"><img src="docs/screenshots/fps-limiter.jpg" alt="FPS limiter"></a><br><sub>FPS limiter</sub></td>
  </tr>
  <tr>
    <td align="center" width="33%"><a href="docs/screenshots/achievements.jpg"><img src="docs/screenshots/achievements.jpg" alt="Achievements"></a><br><sub>Achievements</sub></td>
    <td align="center" width="33%"><a href="docs/screenshots/achievements-console.jpg"><img src="docs/screenshots/achievements-console.jpg" alt="Console style"></a><br><sub>Console style</sub></td>
    <td align="center" width="33%"><a href="docs/screenshots/effects.jpg"><img src="docs/screenshots/effects.jpg" alt="ReShade"></a><br><sub>ReShade</sub></td>
  </tr>
  <tr>
    <td align="center" width="33%"><a href="docs/screenshots/upscaler.jpg"><img src="docs/screenshots/upscaler.jpg" alt="Upscaler"></a><br><sub>Upscaler</sub></td>
    <td align="center" width="33%"><a href="docs/screenshots/unlock-popup.png"><img src="docs/screenshots/unlock-popup.png" alt="Steamstation 5 preset"></a><br><sub>Steamstation 5 preset</sub></td>
    <td align="center" width="33%"><a href="docs/screenshots/unlock-popup-compact.png"><img src="docs/screenshots/unlock-popup-compact.png" alt="Steam preset"></a><br><sub>Steam preset</sub></td>
  </tr>
</table>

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
- GPU booster switch (Settings → Maintenance): remove CachyOS's GPU Boosters if a game is slow until you Alt+Tab.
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

Paste this into a terminal:

    curl -L https://github.com/pahan3000/Morpheus/releases/latest/download/Morpheus-linux.tar.gz | tar -xz && bash Morpheus/install.sh

This installs missing packages (asks for your password), builds Morpheus into `~/.local/bin` and adds a menu entry. The first build takes a few minutes. Rust 1.88+ is installed with rustup if needed.

### Updates

In Morpheus, open **Settings → Updates** and click **Check for a new version**, then **Update Morpheus**. Only versions published on the [Releases page](https://github.com/pahan3000/Morpheus/releases) count. The update builds in a terminal; when it says Done, close Morpheus and open it again. With automatic update checks on, a notification tells you about a new release.

You can also run the install command above again.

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
