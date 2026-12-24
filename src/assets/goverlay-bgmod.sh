# Makes GOverlay's bgmod folder from the files its package installed, as GOverlay does on first start.
# In: GOV (GOverlay's data folder).
[ -f "$GOV/bgmod/bgmod" ] && exit 0
# prefix of the goverlay program (covers /usr, /usr/local, Nix and custom prefixes), then the usual places
pre=
g=$(command -v goverlay) && pre=$(dirname "$(dirname "$(readlink -f "$g")")")
fp=io.github.benjamimgois.goverlay/current/active/files
bin=
for d in ${pre:+"$pre/libexec" "$pre/libexec/goverlay" "$pre/lib/goverlay" "$pre/lib64/goverlay" "$pre/lib/bgmod"} \
  /usr/libexec /usr/libexec/goverlay /usr/lib/goverlay /usr/lib64/goverlay /usr/lib/bgmod /usr/local/libexec /usr/local/libexec/goverlay \
  /run/current-system/sw/libexec "$HOME/.nix-profile/libexec" \
  "/var/lib/flatpak/app/$fp/bin" "/var/lib/flatpak/app/$fp/libexec/goverlay" "$HOME/.local/share/flatpak/app/$fp/bin" "$HOME/.local/share/flatpak/app/$fp/libexec/goverlay"; do
  [ -f "$d/bgmod" ] && { bin=$d; break; }
done
[ -n "$bin" ] || { echo "GOverlay's bgmod was not found: is GOverlay installed?"; exit 1; }
mkdir -p "$GOV/bgmod"
for d in ${pre:+"$pre/share/goverlay/bgmod"} "$bin/../share/goverlay/bgmod" "$bin/../../share/goverlay/bgmod" /usr/share/goverlay/bgmod /usr/local/share/goverlay/bgmod; do
  [ -d "$d" ] && { cp -rf "$d"/. "$GOV/bgmod/"; chmod -R u+w "$GOV/bgmod"; break; }
done
for f in bgmod bgmod-uninstaller bgmod-splash; do
  [ -f "$bin/$f" ] && cp -f "$bin/$f" "$GOV/bgmod/$f" && chmod 755 "$GOV/bgmod/$f"
done
ln -sfn bgmod "$GOV/bgmod/fgmod"
echo "Set up $GOV/bgmod"
