#!/usr/bin/env bash
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"; cd "$here"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/morpheus-target}"
mkdir -p "$CARGO_TARGET_DIR"
STABLE_SRC="${MORPHEUS_SRC:-$HOME/.local/share/morpheus/src}"
pause_and_exit() {
  local code="${1:-1}"; echo
  [[ "$code" -ne 0 ]] && echo "FAILED (exit $code)" && echo "Copy errors above if you need help."
  echo "Press Enter to close…"; read -r _ </dev/tty 2>/dev/null || read -r _ || true; exit "$code"
}
trap 'pause_and_exit $?' ERR
if [[ ! -t 0 ]] && [[ -z "${MORPHEUS_INSTALL_IN_TERM:-}" ]]; then
  export MORPHEUS_INSTALL_IN_TERM=1
  for term in xdg-terminal-exec konsole kitty alacritty wezterm gnome-terminal xfce4-terminal xterm; do
    command -v "$term" >/dev/null 2>&1 || continue
    case "$term" in
      xdg-terminal-exec) exec "$term" -- "$here/install.sh" "$@" ;;
      konsole) exec konsole -e "$here/install.sh" "$@" ;;
      gnome-terminal) exec gnome-terminal -- "$here/install.sh" "$@" ;;
      *) exec "$term" -e "$here/install.sh" "$@" ;;
    esac
  done
fi
bin="$HOME/.local/bin/morpheus"
echo "========================================"
echo "  Morpheus (features + native ReShade)"
echo "========================================"
echo "Cache: $CARGO_TARGET_DIR"; echo
need_deps=0; force=0
for a in "$@"; do [[ "$a" == --deps ]] && need_deps=1; [[ "$a" == --force ]] && force=1; done
# Package manager: pacman (Arch), apt (Debian / Ubuntu), dnf (Fedora), zypper (openSUSE), xbps (Void).
# Names differ, so one column per manager.
pm=""
command -v pacman >/dev/null 2>&1 && pm=pacman
[[ -z "$pm" ]] && command -v apt-get >/dev/null 2>&1 && pm=apt
[[ -z "$pm" ]] && command -v dnf >/dev/null 2>&1 && pm=dnf
[[ -z "$pm" ]] && command -v zypper >/dev/null 2>&1 && pm=zypper
[[ -z "$pm" ]] && command -v xbps-install >/dev/null 2>&1 && pm=xbps
# Read-only systems (SteamOS, Bazzite, Silverblue ...): packages cannot be installed this way.
immutable=0
if [[ -e /run/ostree-booted ]] || { command -v steamos-readonly >/dev/null 2>&1 && steamos-readonly status 2>/dev/null | grep -q enabled; }; then
  immutable=1; pm=""
fi
# "program|pacman pkg|apt pkg|dnf pkg|zypper pkg|xbps pkg" (empty = none for that manager)
RUNTIME=(
  "curl|curl|curl|curl|curl|curl"
  "flatpak|flatpak|flatpak|flatpak|flatpak|flatpak"
  "wpctl|wireplumber|wireplumber|wireplumber|wireplumber|wireplumber"
  "xdotool|xdotool|xdotool|xdotool|xdotool|xdotool"
  "xprop|xorg-xprop|x11-utils|xorg-x11-utils|xprop|xprop"
  "xrandr|xorg-xrandr|x11-xserver-utils|xrandr|xrandr|xrandr"
  "xdg-open|xdg-utils|xdg-utils|xdg-utils|xdg-utils|xdg-utils"
  "notify-send|libnotify|libnotify-bin|libnotify|libnotify-tools|libnotify"
  "zenity|zenity|zenity|zenity|zenity|zenity"
  "unzip|unzip|unzip|unzip|unzip|unzip"
  "7z|7zip|7zip|p7zip|7zip|7zip"
  "git|git|git|git|git|git"
  "python3|python|python3|python3|python3|python3"
  "gdbus|glib2|libglib2.0-bin|glib2|glib2-tools|glib"
  "paplay|libpulse|pulseaudio-utils|pulseaudio-utils|pulseaudio-utils|pulseaudio-utils"
  "pkexec|polkit|pkexec|polkit|polkit|polkit"
  "mangohud|mangohud|mangohud|mangohud|mangohud|MangoHud"
)
# Needed to build Morpheus, plus the libraries the window / graphics stack loads at run time.
BUILD_PACMAN=(base-devel rust pkgconf libxkbcommon wayland libx11 libxcursor libxrandr libxi mesa vulkan-icd-loader fontconfig)
BUILD_APT=(build-essential cargo rustc pkg-config libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev libgl1-mesa-dri libvulkan1 libfontconfig1-dev)
BUILD_ZYPPER=(gcc gcc-c++ make cargo rust pkg-config libxkbcommon-devel wayland-devel libX11-devel libXcursor-devel libXrandr-devel libXi-devel Mesa-dri libvulkan1 fontconfig-devel)
BUILD_XBPS=(base-devel cargo rust pkg-config libxkbcommon-devel wayland-devel libX11-devel libXcursor-devel libXrandr-devel libXi-devel mesa-dri vulkan-loader fontconfig-devel)
BUILD_DNF=(gcc gcc-c++ make cargo rust pkgconf-pkg-config libxkbcommon-devel wayland-devel libX11-devel libXcursor-devel libXrandr-devel libXi-devel mesa-dri-drivers vulkan-loader fontconfig-devel)
pkg_install() {
  case "$pm" in
    pacman) sudo pacman -S --needed --noconfirm "$@" ;;
    apt) sudo apt-get install -y "$@" ;;
    dnf) sudo dnf install -y "$@" ;;
    zypper) sudo zypper --non-interactive install "$@" ;;
    xbps) sudo xbps-install -Sy "$@" ;;
    *) return 1 ;;
  esac
}
if [[ "$immutable" -eq 1 ]]; then
  echo "Read-only system: no packages will be installed. If the build fails, run this inside a distrobox container."
elif [[ -z "$pm" ]]; then
  echo "No supported package manager (pacman / apt / dnf / zypper / xbps): install curl, wpctl, xdotool, xprop, xrandr, xdg-open, notify-send, zenity, unzip, 7z, git, python3, gdbus, paplay, pkexec, mangohud and a Rust toolchain by hand."
else
  command -v cargo >/dev/null 2>&1 || command -v rustc >/dev/null 2>&1 || need_deps=1
  if [[ "$need_deps" -eq 1 ]]; then
    echo "Installing build tools…"
    case "$pm" in pacman) pkg_install "${BUILD_PACMAN[@]}" ;; apt) sudo apt-get update; pkg_install "${BUILD_APT[@]}" ;; dnf) pkg_install "${BUILD_DNF[@]}" ;; zypper) pkg_install "${BUILD_ZYPPER[@]}" ;; xbps) pkg_install "${BUILD_XBPS[@]}" ;; esac || echo "(some build tools could not be installed; continuing if cargo is there)"
  fi
  # Programs Morpheus calls at run time (Settings > Dependencies does the same later): fetch what is missing.
  miss=()
  for row in "${RUNTIME[@]}"; do
    IFS="|" read -r prog p_pac p_apt p_dnf p_zyp p_xbps <<<"$row"
    command -v "$prog" >/dev/null 2>&1 && continue
    [[ "$prog" == 7z ]] && { command -v 7zz >/dev/null 2>&1 || command -v 7za >/dev/null 2>&1; } && continue
    case "$pm" in pacman) pk="$p_pac" ;; apt) pk="$p_apt" ;; dnf) pk="$p_dnf" ;; zypper) pk="$p_zyp" ;; xbps) pk="$p_xbps" ;; esac
    [[ -n "$pk" ]] && miss+=("$pk")
  done
  # Arch / CachyOS: libraries have no program to look for, so ask pacman which are missing.
  # fuse2 runs AppImages (DuckStation). A rustup toolchain counts as "rust".
  if [[ "$pm" == pacman && "$need_deps" -eq 0 ]]; then
    while read -r p; do [[ -n "$p" ]] && miss+=("$p"); done < <(pacman -T "${BUILD_PACMAN[@]}" fuse2)
  elif [[ "$pm" == pacman ]]; then
    while read -r p; do [[ -n "$p" ]] && miss+=("$p"); done < <(pacman -T fuse2)
  fi
  if [[ ${#miss[@]} -gt 0 ]]; then
    echo "Installing missing programs: ${miss[*]}"
    [[ "$pm" == apt ]] && sudo apt-get update
    # All at once; if one name is unknown on this release, go one by one so the rest still get installed.
    pkg_install "${miss[@]}" || { for p in "${miss[@]}"; do pkg_install "$p" || echo "(could not install $p; Settings > Dependencies can retry)"; done; }
  fi
fi
# Morpheus uses Rust edition 2024 (Rust 1.88 or newer). Distro packages can be older (Ubuntu / Debian), so if the
# toolchain is missing or too old, rustup installs a current one in ~/.cargo. Crates are downloaded by cargo itself.
[[ -d "$HOME/.cargo/bin" ]] && export PATH="$HOME/.cargo/bin:$PATH"
rust_ok() {
  command -v cargo >/dev/null 2>&1 || return 1
  local v; v="$(rustc --version 2>/dev/null | sed -E 's/^rustc ([0-9]+)\.([0-9]+).*/\1 \2/')"
  set -- $v; [[ -n "${1:-}" ]] && { [[ "$1" -gt 1 ]] || [[ "$2" -ge 88 ]]; }
}
if ! rust_ok; then
  echo "Rust 1.88 or newer is needed (found: $(rustc --version 2>/dev/null || echo none)). Installing it with rustup…"
  if command -v rustup >/dev/null 2>&1; then rustup update stable || true; rustup default stable || true
  else curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal || true; fi
  [[ -f "$HOME/.cargo/env" ]] && . "$HOME/.cargo/env"
fi
rust_ok || { echo "No usable Rust toolchain (need cargo 1.88+). Install it from rustup.rs and run this again."; false; }
if ! command -v kdotool >/dev/null 2>&1; then
  for h in paru yay; do command -v "$h" >/dev/null 2>&1 && { "$h" -S --needed --noconfirm kdotool || true; break; }; done
  command -v kdotool >/dev/null 2>&1 || cargo install kdotool --root "$HOME/.local" 2>/dev/null || echo "(kdotool not installed: only matters on KDE Wayland)"
fi
if [[ -f Cargo.toml && -d src ]]; then
  mkdir -p "$STABLE_SRC"
  if command -v rsync >/dev/null; then rsync -a --delete --exclude target --exclude .git "$here/" "$STABLE_SRC/"
  else cp -a "$here/." "$STABLE_SRC/"; rm -rf "$STABLE_SRC/target"; fi
  cd "$STABLE_SRC"; echo "Source → $STABLE_SRC"
  # rsync -a keeps the zip's file times; if they look older than the last build cargo skips the rebuild
  find src Cargo.toml -type f -exec touch {} + 2>/dev/null
fi
[[ "$force" -eq 1 ]] && cargo clean
echo "Building…"; cargo build --release || pause_and_exit 1
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications"
install -Dm755 "$CARGO_TARGET_DIR/release/morpheus" "$bin"
# Remember what was built, for Settings > Updates
mkdir -p "$HOME/.local/share/morpheus"
if [[ -e "$here/.git" ]] && commit="$(git -C "$here" rev-parse HEAD 2>/dev/null)"; then
  echo "$commit" > "$HOME/.local/share/morpheus/installed_commit"
  echo "$here" > "$HOME/.local/share/morpheus/source_repo"
elif [[ -f "$here/.release_commit" ]]; then
  cp "$here/.release_commit" "$HOME/.local/share/morpheus/installed_commit"
else
  rm -f "$HOME/.local/share/morpheus/installed_commit"
fi
[[ -f morpheus.desktop ]] && install -Dm644 morpheus.desktop "$HOME/.local/share/applications/morpheus.desktop"
# The menu entry points at the icon file itself (no theme lookup), so a stale cache or another theme's "morpheus" icon can't win
[[ -f "$HOME/.local/share/applications/morpheus.desktop" ]] && sed -i "s|^Icon=.*|Icon=$HOME/.local/share/icons/hicolor/256x256/apps/morpheus.png|" "$HOME/.local/share/applications/morpheus.desktop"
# Own app icon (the generic "applications-games" theme icon looks like KDE's Game Controller settings entry)
if [[ -f src/assets/icon.png ]]; then
  install -Dm644 src/assets/icon.png "$HOME/.local/share/icons/hicolor/256x256/apps/morpheus.png"
  # smaller sizes so the taskbar / menu never have to scale a 256px picture down badly
  command -v python3 >/dev/null 2>&1 && python3 - "$PWD/src/assets/icon.png" "$HOME/.local/share/icons/hicolor" <<'PY' 2>/dev/null || true
import sys, os
try:
    from PIL import Image
except ImportError:
    sys.exit(0)
im = Image.open(sys.argv[1])
for n in (16, 22, 24, 32, 48, 64, 96, 128):
    d = os.path.join(sys.argv[2], f"{n}x{n}", "apps"); os.makedirs(d, exist_ok=True)
    im.resize((n, n), Image.LANCZOS).save(os.path.join(d, "morpheus.png"))
PY
fi
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t -f "$HOME/.local/share/icons/hicolor" 2>/dev/null || true
command -v kbuildsycoca6 >/dev/null 2>&1 && kbuildsycoca6 --noincremental >/dev/null 2>&1 || true
# ~/.local/bin is not on every desktop's PATH: give the menu entry the full path
[[ -f "$HOME/.local/share/applications/morpheus.desktop" ]] && sed -i "s|^Exec=morpheus|Exec=\"$bin\"|" "$HOME/.local/share/applications/morpheus.desktop"
# The program used to be called lumen: drop the old binary and menu entry (settings move over on first start)
rm -f "$HOME/.local/bin/lumen" "$HOME/.local/share/applications/lumen.desktop"
echo; echo "Done: $bin"; echo "Settings + GOverlay FPS + native ReShade restored."
trap - ERR; pause_and_exit 0
