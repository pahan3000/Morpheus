#!/usr/bin/env bash
# Morpheus compatibility tool: this file is installed as `proton` inside
#   <Steam>/compatibilitytools.d/Proton-Morpheus/
# Pick "Morpheus" once in Steam -> Settings -> Compatibility -> "Run other titles with".
#
# Steam runs:   proton <verb> <game.exe> [args]            (verb is usually waitforexitandrun)
# This script:  1. finds the real Proton chosen in Morpheus (real_proton)
#               2. finds the Steam Linux Runtime that Proton needs and starts the game through
#                  its entry point, exactly like Steam does for a "%command%" launch line
#               3. puts this game's Morpheus settings around that command, the same way a launch
#                  line "ENV=1 wrapper %command% args" would:
#                    profiles/<appid>.env    export lines
#                    profiles/<appid>.argv   words separated by NUL, "%command%" marks the game
#                    profiles/<appid>.proton folder of a Proton just for this game (optional)
# A game without a profile just runs through the real Proton unchanged.
# Log: ~/.local/share/morpheus/compat/compat.log
data="${XDG_DATA_HOME:-$HOME/.local/share}/morpheus/compat"
# Settings -> Advanced -> Logs: a marker file in logs-off/ means this log is switched off.
log() { [ -e "$data/../logs-off/compat" ] && return 0; mkdir -p "$data" 2>/dev/null; printf '%s %s\n' "$(date '+%F %T')" "$*" >>"$data/compat.log" 2>/dev/null; }
die() { log "ERROR: $*"; echo "Morpheus compatibility tool: $*" >&2; exit 1; }

verb="${1:-run}"

gid="${SteamGameId:-${STEAM_COMPAT_APP_ID:-}}"
case "$gid" in ''|*[!0-9]*) gid="" ;; esac

real=""
[ -f "$data/real_proton" ] && real="$(head -n1 "$data/real_proton")"
# A Proton chosen for this game alone (Morpheus > the game's Tweaks) wins over the global one, as long as
# it is still installed.
if [ -n "$gid" ] && [ -f "$data/profiles/$gid.proton" ]; then
  own="$(head -n1 "$data/profiles/$gid.proton")"
  if [ -n "$own" ] && [ -x "$own/proton" ]; then
    real="$own"
    log "app $gid: its own Proton $own"
  else
    log "app $gid: its own Proton \"$own\" is gone, using the global one"
  fi
fi
[ -n "$real" ] && [ -x "$real/proton" ] || die "real Proton not found (\"$real\"). Open Morpheus > Settings > Steam compatibility tool and pick one."

# ---- the Steam Linux Runtime the real Proton asks for ----
rt_appid=""
[ -f "$real/toolmanifest.vdf" ] && rt_appid="$(awk -F'"' '$2=="require_tool_appid"{print $4; exit}' "$real/toolmanifest.vdf")"

rt_dir=""
entry=""
if [ -n "$rt_appid" ]; then
  root="${STEAM_COMPAT_CLIENT_INSTALL_PATH:-$HOME/.local/share/Steam}"
  libs=("$root/steamapps")
  if [ -f "$root/steamapps/libraryfolders.vdf" ]; then
    while IFS= read -r p; do
      [ -n "$p" ] && libs+=("$p/steamapps")
    done < <(awk -F'"' '$2=="path"{print $4}' "$root/steamapps/libraryfolders.vdf")
  fi
  for l in "${libs[@]}"; do
    m="$l/appmanifest_$rt_appid.acf"
    [ -f "$m" ] || continue
    d="$(awk -F'"' '$2=="installdir"{print $4; exit}' "$m")"
    if [ -n "$d" ] && [ -x "$l/common/$d/_v2-entry-point" ]; then
      rt_dir="$l/common/$d"
      entry="$rt_dir/_v2-entry-point"
      break
    fi
  done
  [ -n "$entry" ] || die "Steam Linux Runtime (app $rt_appid) needed by $real is not installed. Start any Proton game once through Steam, or install it from Steam's Tools."
fi

# Steam lists the tools in use here; Proton and the runtime look at it.
if [ -n "$rt_dir" ]; then
  export STEAM_COMPAT_TOOL_PATHS="$real:$rt_dir"
else
  export STEAM_COMPAT_TOOL_PATHS="$real"
fi

# What Steam sets itself when it starts a Proton tool directly. Because this tool starts the
# runtime on its own, Steam never set these: the game saw a different environment than under
# plain Proton (and started with a fresh profile instead of loading its saves).
export STEAM_COMPAT_PROTON=1
if [ -n "$rt_dir" ]; then
  case ":${STEAM_COMPAT_MOUNTS:-}:" in
    *":$rt_dir:"*) ;;
    *) export STEAM_COMPAT_MOUNTS="${STEAM_COMPAT_MOUNTS:+$STEAM_COMPAT_MOUNTS:}$rt_dir" ;;
  esac
fi

# ---- what a normal "%command%" would be ----
if [ -n "$entry" ]; then
  inner=("$entry" "--verb=$verb" -- "$real/proton" "$@")
else
  inner=("$real/proton" "$@")
fi

# ---- this game's Morpheus settings ----
final=("${inner[@]}")
# Steam also calls this tool for helper jobs (run, runinprefix, getcompatpath, installscript...).
# Only the game start itself, waitforexitandrun, gets the wrappers: that is what "%command%" means
# in a launch option, and it keeps the splash/overlay from showing once per helper call.
if [ "$verb" != "waitforexitandrun" ]; then
  log "app ${gid:-?} verb $verb: helper call, plain Proton"
elif [ -n "$gid" ]; then
  prof="$data/profiles"
  [ -f "$prof/$gid.env" ] && . "$prof/$gid.env"
  if [ -s "$prof/$gid.argv" ]; then
    words=()
    mapfile -d '' words <"$prof/$gid.argv"
    has=0
    for w in "${words[@]}"; do [ "$w" = '%command%' ] && has=1; done
    if [ "$has" = 1 ]; then
      final=()
      for w in "${words[@]}"; do
        if [ "$w" = '%command%' ]; then final+=("${inner[@]}"); else final+=("$w"); fi
      done
    else
      final=("${inner[@]}" "${words[@]}")   # plain words are game arguments
    fi
    log "app $gid verb $verb: ${#words[@]} words, env $([ -f "$prof/$gid.env" ] && echo yes || echo no) -> ${final[0]}"
  elif [ -f "$prof/$gid.env" ]; then
    log "app $gid verb $verb: env only"
  else
    log "app $gid verb $verb: no Morpheus settings, plain Proton"
  fi
else
  log "no app id in the environment, plain Proton"
fi

exec "${final[@]}"
