#!/usr/bin/env bash
# morpheus-gov — put in front of %command% in Steam launch options:
#   MORPHEUS_FPS=29.989 MORPHEUS_UPSCALER=helixsr ~/.local/bin/morpheus-gov %command%
# Before the game starts it writes the values into GOverlay's GLOBAL bgmod.conf / MangoHud.conf
# (the files bgmod actually loads), then runs GOverlay's bgmod with the game.
#
#   MORPHEUS_FPS           number (29.989), 0 = unlimited, unset = no limit
#   MORPHEUS_FPS_METHOD    late (default) | early
#   MORPHEUS_VSYNC         adaptive | off | mailbox | on   (unset = leave as is)
#   MORPHEUS_HUDGRAPH      dynamic | histogram   (MangoHud frametime graph; unset = leave as is)
#   MORPHEUS_HUDKEY        MangoHud's show / hide key as toggle_hud= writes it (backslash, Shift_R+F12 ...); unset = GOverlay's own
#   MORPHEUS_UPSCALER      off | optiscaler | dlssenabler | helixsr | dlssnr   (unset = leave as is)
#   MORPHEUS_RESHADE       1 | 0                                              (unset = leave as is)
#   MORPHEUS_TWEAKS        KEY=VALUE;KEY=VALUE  tweaks, written into bgmod.conf [Env] (like GOverlay's Tweaks tab)
#   MORPHEUS_DLL           OptiScaler proxy name (winmm.dll ...), default = what GOverlay had (unset = leave as is)
#   MORPHEUS_OPTI_CHANNEL  stable | nightly (GOverlay's bleeding edge OptiScaler), default = what GOverlay had
#   MORPHEUS_GOVERLAY_DIR  override GOverlay data folder
# HLX FSR 4 (HelixSR's FSR 4 DLL over OptiScaler) and Helix DLSS (HelixSR's helixsr.dll as OptiScaler's DLSS
# library) are put in by the OptiScaler.ini watcher below.
# Originals are saved once as *.morpheus-original. Log: ~/.local/share/morpheus/morpheus-gov.log
set -u

log_dir="${XDG_DATA_HOME:-$HOME/.local/share}/morpheus"
mkdir -p "$log_dir" 2>/dev/null
# Settings -> Advanced -> Logs: a marker file in logs-off/ means this log is switched off.
log() { [ -e "$log_dir/logs-off/gov" ] && return 0; printf '%s %s\n' "$(date '+%F %T')" "$*" >>"$log_dir/morpheus-gov.log"; }

base=""
for c in "${MORPHEUS_GOVERLAY_DIR:-}" "${XDG_DATA_HOME:-$HOME/.local/share}/goverlay" "$HOME/.local/share/goverlay" "$HOME/.var/app/io.github.benjamimgois.goverlay/data/goverlay"; do
  [ -n "$c" ] && [ -d "$c/gameconfig/global" ] && { base="$c"; break; }
done
if [ -z "$base" ]; then log "GOverlay data folder not found; starting game unchanged"; exec "$@"; fi

g="$base/gameconfig/global"
# Use the same launcher GOverlay puts in its own launch command (gameconfig/global/bgmod).
bgmod="$g/bgmod"
[ -x "$bgmod" ] || bgmod="$base/bgmod/bgmod"
if [ ! -x "$bgmod" ]; then log "bgmod launcher not found in $base; starting game unchanged"; exec "$@"; fi

# ini_set FILE SECTION KEY VALUE — edits one key, keeps everything else
ini_set() {
  local file=$1 sec=$2 key=$3 val=$4 tmp
  tmp=$(mktemp "$file.XXXXXX") || return 1
  awk -v sec="$sec" -v key="$key" -v val="$val" '
    function trim(s){gsub(/^[ \t\r]+|[ \t\r]+$/,"",s);return s}
    BEGIN{cur="";done=0;seen=0;n=0}
    {
      t=trim($0)
      if (t ~ /^\[.*\]$/) {
        if (cur==sec && !done) { out[++n]=key"="val; done=1 }
        cur=substr(t,2,length(t)-2); if (cur==sec) seen=1
        out[++n]=$0; next
      }
      if (cur==sec && !done) {
        i=index(t,"=")
        if (i>0 && tolower(trim(substr(t,1,i-1)))==tolower(key)) { out[++n]=trim(substr(t,1,i-1))"="val; done=1; next }
      }
      out[++n]=$0
    }
    END{
      if (!done) {
        if (!seen) { if (n>0 && out[n]!="") out[++n]=""; out[++n]="["sec"]" }
        out[++n]=key"="val
      }
      for(i=1;i<=n;i++) print out[i]
    }' "$file" >"$tmp" && cat "$tmp" >"$file"
  rm -f "$tmp"
}
# ini_get FILE SECTION KEY — the value, empty when missing
ini_get() { awk -v sec="$2" -v key="$3" '/^\[/{s=$0} s=="["sec"]"{i=index($0,"="); if(i>0){k=substr($0,1,i-1); gsub(/[ \t\r]/,"",k); if(tolower(k)==tolower(key)){v=substr($0,i+1); gsub(/\r/,"",v); print v; exit}}}' "$1"; }
# ini_unset FILE SECTION KEY — removes the line
ini_unset() {
  local tmp; tmp=$(mktemp "$1.XXXXXX") || return 1
  awk -v sec="$2" -v key="$3" '/^\[/{s=$0} s=="["sec"]"{i=index($0,"="); if(i>0){k=substr($0,1,i-1); gsub(/[ \t\r]/,"",k); if(tolower(k)==tolower(key)) next}} {print}' "$1" >"$tmp" && cat "$tmp" >"$1"
  rm -f "$tmp"
}
backup_once() { [ -f "$1" ] && [ ! -e "$1.morpheus-original" ] && cp "$1" "$1.morpheus-original"; }

conf="$g/bgmod.conf"
mh="$g/MangoHud.conf"
if [ ! -f "$conf" ]; then log "no global bgmod.conf; open GOverlay once and press Apply"; exec "$bgmod" "$@"; fi
backup_once "$conf"

# ---- upscaler / reshade ----
case "${MORPHEUS_UPSCALER:-}" in
  "") ;;
  off|0|none) ini_set "$conf" Config GOVERLAY_OPTISCALER 0 ;;
  optiscaler)  ini_set "$conf" Config GOVERLAY_OPTISCALER 1; ini_set "$conf" Config UPSCALER_TYPE 0 ;;
  dlssenabler) ini_set "$conf" Config GOVERLAY_OPTISCALER 1; ini_set "$conf" Config UPSCALER_TYPE 1 ;;
  helixsr)     ini_set "$conf" Config GOVERLAY_OPTISCALER 1; ini_set "$conf" Config UPSCALER_TYPE 3 ;;
  dlssnr)      ini_set "$conf" Config GOVERLAY_OPTISCALER 1; ini_set "$conf" Config UPSCALER_TYPE 4 ;;
  *) log "unknown MORPHEUS_UPSCALER=${MORPHEUS_UPSCALER}" ;;
esac
# The game's OptiScaler.ini belongs to the game: with an upscaler on, bgmod is told to leave an existing one
# untouched (OPT_UNMANAGED_INI=1; a game without an ini still gets one made from GOverlay's stock file). Values
# changed in OptiScaler's menu then survive every launch, and Morpheus's own keys are written below, only into
# keys that still have the stock value. GOverlay's own settings are kept in side files and put back for a game
# that has no upscaler, so GOverlay's own launches behave as before.
case "${MORPHEUS_UPSCALER:-}" in
  optiscaler|dlssenabler|helixsr|dlssnr)
    for k in OPT_UNMANAGED_INI PRESERVE_INI; do
      o="$log_dir/$k.orig"
      [ -f "$o" ] || printf '%s' "$(ini_get "$conf" Config "$k")" >"$o"
    done
    ini_set "$conf" Config OPT_UNMANAGED_INI 1
    ini_set "$conf" Config PRESERVE_INI true ;;
  off|0|none)
    for k in OPT_UNMANAGED_INI PRESERVE_INI; do
      o="$log_dir/$k.orig"
      if [ -f "$o" ]; then
        v=$(cat "$o"); rm -f "$o"
        if [ -n "$v" ]; then ini_set "$conf" Config "$k" "$v"; else ini_unset "$conf" Config "$k"; fi
      fi
    done ;;
esac
# OptiScaler's proxy DLL name (bgmod.conf [Config] DLL). The value GOverlay had is kept in a side file
# so a game that does not ask for one gets it back instead of inheriting the previous game's.
if [ -n "${MORPHEUS_DLL:-}" ]; then
  orig="$log_dir/dll.orig"
  cur=$(awk -F= '/^\[/{s=$0} s=="[Config]" && tolower($1)=="dll"{gsub(/[ \t\r]/,"",$2); print $2; exit}' "$conf")
  case "$MORPHEUS_DLL" in
    default)
      if [ -f "$orig" ]; then ini_set "$conf" Config DLL "$(cat "$orig")"; rm -f "$orig"; fi ;;
    *.dll|*.DLL)
      [ -f "$orig" ] || printf '%s' "${cur:-dxgi.dll}" >"$orig"
      ini_set "$conf" Config DLL "$MORPHEUS_DLL" ;;
    *) log "unknown MORPHEUS_DLL=${MORPHEUS_DLL}" ;;
  esac
fi
# OptiScaler build (bgmod.conf [Config] OPT_CHANNEL: 0 = stable, 1 = edge / nightly). GOverlay's own value is kept
# in a side file, so a game that does not ask for a build gets it back instead of inheriting the previous game's.
case "${MORPHEUS_OPTI_CHANNEL:-}" in
  "") ;;
  default)
    chan_orig="$log_dir/channel.orig"
    if [ -f "$chan_orig" ]; then ini_set "$conf" Config OPT_CHANNEL "$(cat "$chan_orig")"; rm -f "$chan_orig"; fi ;;
  stable|nightly)
    chan_orig="$log_dir/channel.orig"
    [ -f "$chan_orig" ] || printf '%s' "$(ini_get "$conf" Config OPT_CHANNEL)" >"$chan_orig"
    if [ "$MORPHEUS_OPTI_CHANNEL" = nightly ]; then ini_set "$conf" Config OPT_CHANNEL 1; else ini_set "$conf" Config OPT_CHANNEL 0; fi ;;
  *) log "unknown MORPHEUS_OPTI_CHANNEL=${MORPHEUS_OPTI_CHANNEL}" ;;
esac
[ -n "${MORPHEUS_RESHADE:-}" ] && ini_set "$conf" Config GOVERLAY_RESHADE "$([ "$MORPHEUS_RESHADE" = 1 ] && echo 1 || echo 0)"

# ---- tweaks (GOverlay Tweaks tab: bgmod exports [Env] when GOVERLAY_TWEAKS=1) ----
# The keys Morpheus added for the previous game are taken out first; a key that was already there (set in
# GOverlay itself) is never recorded, so it is never removed.
tw_keys="$log_dir/tweaks.keys"
if [ -f "$tw_keys" ]; then
  while IFS= read -r k; do [ -n "$k" ] && ini_unset "$conf" Env "$k"; done <"$tw_keys"
  : >"$tw_keys"
fi
if [ -n "${MORPHEUS_TWEAKS:-}" ]; then
  IFS=';' read -ra tw_pairs <<<"$MORPHEUS_TWEAKS"
  for kv in "${tw_pairs[@]}"; do
    k=${kv%%=*}; v=${kv#*=}
    [ -n "$k" ] || continue
    [ -z "$(ini_get "$conf" Env "$k")" ] && printf '%s\n' "$k" >>"$tw_keys"
    ini_set "$conf" Env "$k" "$v"
  done
  ini_set "$conf" Config GOVERLAY_TWEAKS 1
fi

# ---- FPS limit and vsync (MangoHud) ----
# drop the lines Morpheus added before, then add this game's blocks
vs_lines=""
case "${MORPHEUS_VSYNC:-}" in
  adaptive) vs_lines="vsync=0;gl_vsync=-1" ;;
  off)      vs_lines="vsync=1;gl_vsync=0" ;;
  mailbox)  vs_lines="vsync=2" ;;
  on)       vs_lines="vsync=3;gl_vsync=1" ;;
  "") ;;
  *) log "unknown MORPHEUS_VSYNC=${MORPHEUS_VSYNC}" ;;
esac
gr_lines=""
case "${MORPHEUS_HUDGRAPH:-}" in
  dynamic)   gr_lines="dynamic_frame_timing" ;;
  histogram) gr_lines="histogram" ;;
  "") ;;
  *) log "unknown MORPHEUS_HUDGRAPH=${MORPHEUS_HUDGRAPH}" ;;
esac
if [ ! -f "$mh" ] && { [ -n "${MORPHEUS_FPS:-}" ] || [ -n "$vs_lines" ] || [ -n "$gr_lines" ]; }; then
  [ -f "$HOME/.config/MangoHud/MangoHud.conf" ] && cp "$HOME/.config/MangoHud/MangoHud.conf" "$mh" || : >"$mh"
fi
if [ -f "$mh" ]; then
  backup_once "$mh"
  awk -v fps="${MORPHEUS_FPS:-}" -v method="${MORPHEUS_FPS_METHOD:-late}" -v vs="$vs_lines" -v gr="$gr_lines" -v hk="${MORPHEUS_HUDKEY:-}" '
    { t=$0; gsub(/^[ \t\r]+|[ \t\r]+$/,"",t) }
    t=="# morpheus-fps" { after=1; next }
    t=="# morpheus-vsync" { aftervs=1; next }
    t=="# morpheus-graph" { aftergr=1; next }
    t=="# morpheus-hud-key" { afterhk=1; next }
    afterhk && t ~ /^toggle_hud=/ { next }
    aftergr && t ~ /^(histogram|dynamic_frame_timing)(=|$)/ { next }
    t ~ /^(histogram|dynamic_frame_timing)(=|$)/ && gr!="" { next }
    after && t ~ /^fps_limit/ { next }
    t ~ /^fps_limit/ && fps!="" { next }
    aftervs && t ~ /^(gl_)?vsync=/ { next }
    t ~ /^(gl_)?vsync=/ && vs!="" { next }
    { after=0; aftervs=0; aftergr=0; afterhk=0; print }
    END {
      if (fps!="") { print "# morpheus-fps"; print "fps_limit=" fps; print "fps_limit_method=" method }
      if (vs!="") { print "# morpheus-vsync"; n=split(vs, a, ";"); for (i=1;i<=n;i++) print a[i] }
      if (gr!="") { print "# morpheus-graph"; print gr }
      if (hk!="") { print "# morpheus-hud-key"; print "toggle_hud=" hk }
    }
  ' "$mh" >"$mh.tmp" && cat "$mh.tmp" >"$mh"; rm -f "$mh.tmp"
  if [ -n "${MORPHEUS_FPS:-}" ] || [ -n "$vs_lines" ] || [ -n "$gr_lines" ]; then
    ini_set "$conf" Config GOVERLAY_MANGOHUD 1
    ini_set "$conf" Env MANGOHUD_CONFIGFILE "$mh"
  fi
fi

# ---- OptiScaler.ini overrides ----
# bgmod deploys a fresh OptiScaler.ini when the game starts, which wipes the values Morpheus wrote into the
# game folder earlier (and anything changed in OptiScaler's menu). Morpheus leaves this game's resolved edits in
# opti-overrides/<appid>.tsv ("file<TAB>path" / "set<TAB>Section<TAB>Key<TAB>Value"); a background watcher
# re-applies them as soon as the ini (re)appears, and stops once OptiScaler has loaded (OptiScaler.log is
# newer than the watcher) or the game is gone, so values changed in the in-game menu are not fought over.
# HLX FSR 4: OptiScaler's own FidelityFX upscaler DLL (next to the ini, or in its OptiScaler/ subfolder) is
# replaced by HelixSR's HLX FSR 4 DLL; the stock one is kept as *.amd.dll (Morpheus puts it back when the option
# goes off). Redone whenever bgmod has put the stock DLL back.
hlx_swap() {
  local ini=$1 src=$2 d dst orig ss
  [ -f "$src" ] || return 0
  d=$(dirname "$ini"); [ -d "$d/OptiScaler" ] && d="$d/OptiScaler"
  dst="$d/amd_fidelityfx_upscaler_dx12.dll"; orig="$d/amd_fidelityfx_upscaler_dx12.amd.dll"
  cmp -s "$src" "$dst" 2>/dev/null && return 0
  if [ -f "$dst" ] && [ ! -e "$orig" ]; then mv -f "$dst" "$orig" 2>/dev/null; fi
  if cp -f "$src" "$dst" 2>/dev/null; then
    ss="$(dirname "$src")/hlx_fsr4.ini"
    [ -f "$ss" ] && [ ! -e "$d/hlx_fsr4.ini" ] && cp "$ss" "$d/hlx_fsr4.ini" 2>/dev/null
    # DittoSR swapped in (HelixSR type): its settings go along
    for ss in "$(dirname "$src")/dittosr.ini" "$(dirname "$src")/../dittosr.ini"; do
      [ -f "$ss" ] && [ ! -e "$d/dittosr.ini" ] && cp "$ss" "$d/dittosr.ini" 2>/dev/null
    done
    log "hlx-fsr4: $src -> $dst"
  else
    log "hlx-fsr4: could not copy $src to $dst"
  fi
}
# Helix DLSS: HelixSR's helixsr.dll goes to HelixSR/ next to OptiScaler.ini and OptiScaler's DLSS library hook
# ([Libraries] NvngxDlssPath) points at it, as a Windows path (Z: is the Linux root inside Proton). The copy is
# checked on every round; the ini keys are written together with the other overrides (a fresh ini has none).
hlxdlss_copy() {
  local ini=$1 src=$2 d dst
  [ -f "$src" ] || return 0
  d=$(dirname "$ini"); dst="$d/HelixSR/helixsr.dll"
  cmp -s "$src" "$dst" 2>/dev/null && return 0
  mkdir -p "$d/HelixSR" 2>/dev/null
  if cp -f "$src" "$dst" 2>/dev/null; then log "helix-dlss: $src -> $dst"; else log "helix-dlss: could not copy $src to $dst"; fi
}
hlxdlss_hook() {
  local ini=$1 d win
  d=$(dirname "$ini")
  [ -f "$d/HelixSR/helixsr.dll" ] || return 0
  win="Z:${d//\//\\}\\HelixSR\\helixsr.dll"
  # awk -v reads backslash escapes, so every backslash goes in doubled
  ini_set "$ini" Libraries NvngxDlssPath "${win//\\/\\\\}"
}
# DittoSR: an OptiScaler v10 custom upscaler. Its DLL goes to <OptiScaler folder>/custom/DittoSR/ffx/ (the OptiScaler/
# subfolder next to the ini when there is one, else the ini's folder); the ini key side (Dx11/Dx12/VulkanUpscaler =
# DittoSR) is one of the overrides. A dittosr.ini that ships with the DLL is copied along when the game has none.
# Checked on every round, because bgmod may clear the folder when it deploys.
dittosr_copy() {
  local ini=$1 src=$2 d dst sd si
  [ -f "$src" ] || return 0
  d=$(dirname "$ini"); [ -d "$d/OptiScaler" ] && d="$d/OptiScaler"
  dst="$d/custom/DittoSR/ffx/amd_fidelityfx_dx12.dll"
  if ! cmp -s "$src" "$dst" 2>/dev/null; then
    mkdir -p "$d/custom/DittoSR/ffx" 2>/dev/null
    if cp -f "$src" "$dst" 2>/dev/null; then log "dittosr: $src -> $dst"; else log "dittosr: could not copy $src to $dst"; return 0; fi
  fi
  sd=$(dirname "$src"); si=""
  [ -f "$sd/dittosr.ini" ] && si="$sd/dittosr.ini"
  [ -z "$si" ] && [ -f "$sd/../dittosr.ini" ] && si="$sd/../dittosr.ini"
  if [ -n "$si" ] && [ ! -e "$d/custom/DittoSR/ffx/dittosr.ini" ]; then cp "$si" "$d/custom/DittoSR/ffx/dittosr.ini" 2>/dev/null; fi
  return 0
}
# OptiPatcher: copy the plugin into the folder OptiScaler loads plugins from, unless bgmod already put one in.
optipatcher_copy() {
  local d dst
  d=$(dirname "$1")
  [ -f "$2" ] || return 0
  [ -f "$d/plugins/OptiPatcher.asi" ] || [ -f "$d/OptiScaler/plugins/OptiPatcher.asi" ] && return 0
  if [ -d "$d/OptiScaler" ]; then dst="$d/OptiScaler/plugins"; else dst="$d/plugins"; fi
  mkdir -p "$dst" 2>/dev/null
  if cp -f "$2" "$dst/OptiPatcher.asi" 2>/dev/null; then log "optipatcher: copied to $dst"; else log "optipatcher: could not copy to $dst"; fi
}
optipatcher_remove() {
  local d
  d=$(dirname "$1")
  rm -f "$d/plugins/OptiPatcher.asi" "$d/OptiScaler/plugins/OptiPatcher.asi" 2>/dev/null
}
opti_watch() {
  local ovf=$1 parent=$2 appid=$3 dir=${STEAM_COMPAT_INSTALL_PATH:-} stamp kind a b c d cur i f sig lg hlx="" hdl="" dsr="" opa="" nop=""
  local -a known=() sets=() cand=() kept_from=() kept_to=()
  local -A seen=() applied=() wrote=()
  local rec="$log_dir/opti-applied/$appid.tsv" id prev n
  while IFS=$'\t' read -r kind a b c d; do
    case "$kind" in
      file) known+=("$a") ;;
      set)  sets+=("$a"$'\t'"$b"$'\t'"$c"$'\t'"${d:-*}") ;;
      hlx)  hlx="$a" ;;
      helixdlss) hdl="$a" ;;
      dittosr) dsr="$a" ;;
      optipatcher) opa="$a" ;;
      nooptipatcher) nop=1 ;;
    esac
  done <"$ovf"
  # What Morpheus delivered to each ini before ("path<TAB>Section<TAB>Key<TAB>Value"). A key whose value is the
  # same as then was not changed in Morpheus, so whatever the in-game menu saved stays. An ini that is gone
  # is forgotten: its fresh copy gets everything again.
  if [ -f "$rec" ]; then
    while IFS=$'\t' read -r a b c d; do
      [ -f "$a" ] && applied["$a"$'\t'"$b"$'\t'"$c"]=$d
    done <"$rec"
  fi
  while IFS=$'\t' read -r a b; do kept_from+=("$a"); kept_to+=("$b"); done <"$log_dir/helix-keep/$appid.list" 2>/dev/null
  log "opti-ini: watcher started for app $appid (${#known[@]} known ini, ${#sets[@]} edit(s), hlx=${hlx:-none}, helix-dlss=${hdl:-none}, dittosr=${dsr:-none}, dir=${dir:-none})"
  [ ${#sets[@]} -gt 0 ] || [ -n "$hlx" ] || [ -n "$hdl" ] || [ -n "$dsr" ] || [ -n "$opa$nop" ] || [ ${#kept_to[@]} -gt 0 ] || return 0
  stamp="$log_dir/.opti-stamp.$appid"; : >"$stamp"
  for ((i = 0; i < 1800; i++)); do               # 0.1 s steps, 3 minutes at most
    kill -0 "$parent" 2>/dev/null || { log "opti-ini: watcher stopped, launcher process $parent is gone"; break; }
    for n in "${!kept_to[@]}"; do helix_ini_restore "${kept_from[$n]}" "${kept_to[$n]}"; done
    cand=(${known[@]+"${known[@]}"})
    # search the game folder often until an ini is found (it is created by bgmod just before the game starts), then rarely
    if [ -n "$dir" ] && [ -d "$dir" ] && { [ ${#seen[@]} -eq 0 ] && [ $((i % 2)) -eq 0 ] || [ $((i % 20)) -eq 0 ]; }; then
      while IFS= read -r f; do cand+=("$f"); done < <(find "$dir" -maxdepth 4 -iname OptiScaler.ini 2>/dev/null)
    fi
    for f in "${cand[@]}"; do
      [ -f "$f" ] || continue
      sig=$(stat -c '%y.%s' "$f" 2>/dev/null) || continue
      if [ "${seen[$f]:-}" != "$sig" ]; then
        for s in "${sets[@]}"; do
          IFS=$'\t' read -r a b c d <<<"$s"
          id="$f"$'\t'"$a"$'\t'"$b"
          # [Log] is rewritten by bgmod on every launch, so it is always written again
          if [ "$a" != Log ]; then
            prev=${applied[$id]-}
            if [ -n "${wrote[$id]-}" ]; then
              # already written during this launch: only again if the ini was deployed anew
              cur=$(ini_get "$f" "$a" "$b"); read -r cur <<<"$cur"
              [ -z "$cur" ] || [ "${cur,,}" = auto ] || continue
              d="*"
            elif [ -n "${applied[$id]+x}" ]; then
              [ "$prev" != "$c" ] || continue   # not changed in Morpheus: keep what the menu saved
              d="*"                             # changed in Morpheus: override
            fi
          fi
          # d = "=<stock value>": write only while the ini still has the stock value, so a value changed in
          # OptiScaler's menu is not overwritten ("*": stock value unknown, always write)
          if [ "${d:0:1}" = "=" ]; then
            cur=$(ini_get "$f" "$a" "$b"); read -r cur <<<"$cur"; d=${d:1}
            # "auto" / empty means nobody set it (the stock ini of another OptiScaler build can differ from the
            # one recorded as stock, which used to make the key skip forever, e.g. Disable splash)
            [ "${cur,,}" = "${d,,}" ] || [ -z "$cur" ] || [ "${cur,,}" = "auto" ] || continue
          fi
          ini_set "$f" "$a" "$b" "$c"
          wrote[$id]=1
        done
        # remember every value as delivered (also the ones skipped because the menu had another)
        mkdir -p "$log_dir/opti-applied" 2>/dev/null
        {
          [ -f "$rec" ] && F="$f" awk -F'\t' '$1 != ENVIRON["F"]' "$rec"
          for s in "${sets[@]}"; do
            IFS=$'\t' read -r a b c d <<<"$s"
            printf '%s\t%s\t%s\t%s\n' "$f" "$a" "$b" "$c"
          done
        } >"$rec.tmp" && mv -f "$rec.tmp" "$rec"
        if [ -n "$hdl" ]; then hlxdlss_copy "$f" "$hdl"; hlxdlss_hook "$f"; fi
        seen[$f]=$(stat -c '%y.%s' "$f" 2>/dev/null)
        log "opti-ini: checked ${#sets[@]} override(s) for $f (values saved in the in-game menu are kept unless changed in Morpheus)"
      fi
      [ -n "$hlx" ] && hlx_swap "$f" "$hlx"
      [ -n "$hdl" ] && hlxdlss_copy "$f" "$hdl"
      [ -n "$dsr" ] && dittosr_copy "$f" "$dsr"
      [ -n "$opa" ] && optipatcher_copy "$f" "$opa"
      [ -n "$nop" ] && optipatcher_remove "$f"
      lg="$(dirname "$f")/OptiScaler.log"
      if [ -n "${seen[$f]:-}" ] && [ "$lg" -nt "$stamp" ]; then
        log "opti-ini: OptiScaler loaded, watcher done"
        rm -f "$stamp"; return 0
      fi
    done
    sleep 0.1
  done
  log "opti-ini: watcher ended (applied to ${#seen[@]} file(s))"
  rm -f "$stamp"
}
# HelixSR's own menu saves into helixsr.ini (in the game folder or its HelixSR/ subfolder), and bgmod copies
# GOverlay's default over it when it (re)installs the files. A saved file is set aside before bgmod runs.
stock_helix_ini() {   # true when $1 is identical to a helixsr.ini GOverlay ships or keeps
  local s
  while IFS= read -r s; do cmp -s "$s" "$1" && return 0; done < <(find "$base" -iname helixsr.ini 2>/dev/null)
  return 1
}
# helix_ini_restore SAVED TARGET — puts the saved file back when a GOverlay copy replaced it
helix_ini_restore() {
  [ -f "$1" ] && [ -f "$2" ] || return 0
  cmp -s "$1" "$2" && return 0
  stock_helix_ini "$2" || return 0     # not a default copy: saved in the menu just now
  if cp -f "$1" "$2" 2>/dev/null; then log "helixsr: kept the saved $2"; fi
}
opti_appid="${SteamAppId:-${SteamGameId:-0}}"
opti_ov="$log_dir/opti-overrides/$opti_appid.tsv"
keep_dir="$log_dir/helix-keep"
rm -f "$keep_dir/$opti_appid.list" 2>/dev/null
case "${MORPHEUS_UPSCALER:-}" in
  helixsr|optiscaler)
    game_dir=${STEAM_COMPAT_INSTALL_PATH:-}
    if [ -z "$game_dir" ]; then
      for a in "$@"; do case "$a" in *.exe|*.EXE) [ -f "$a" ] && game_dir=$(dirname "$a") ;; esac; done
    fi
    if [ -n "$game_dir" ] && [ -d "$game_dir" ]; then
      n=0
      while IFS= read -r f; do
        mkdir -p "$keep_dir" 2>/dev/null
        saved="$keep_dir/$opti_appid.$n.ini"
        cp -f "$f" "$saved" 2>/dev/null || continue
        printf '%s\t%s\n' "$saved" "$f" >>"$keep_dir/$opti_appid.list"
        n=$((n + 1))
      done < <(find "$game_dir" -maxdepth 5 -iname helixsr.ini 2>/dev/null)
    fi ;;
esac
if [ -s "$opti_ov" ] || [ -s "$keep_dir/$opti_appid.list" ]; then
  [ -f "$opti_ov" ] || opti_ov=/dev/null
  opti_watch "$opti_ov" "$$" "$opti_appid" >/dev/null 2>&1 </dev/null &
  disown 2>/dev/null
fi

log "start: dll=${MORPHEUS_DLL:-keep} fps=${MORPHEUS_FPS:-none} vsync=${MORPHEUS_VSYNC:-keep} hudgraph=${MORPHEUS_HUDGRAPH:-keep} upscaler=${MORPHEUS_UPSCALER:-keep} reshade=${MORPHEUS_RESHADE:-keep} via $bgmod"
exec "$bgmod" "$@"
