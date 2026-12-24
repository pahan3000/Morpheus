# Downloads HelixSR into GOverlay's optiscaler-helixsr folder, the same layout GOverlay makes.
# In: URL, TAG, DEST (that folder), GOV (GOverlay's data folder).
set -e
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo "Downloading HelixSR $TAG"
curl -fL --no-progress-meter -o "$tmp/h.zip" "$URL"
mkdir "$tmp/x"
if command -v unzip >/dev/null; then unzip -q "$tmp/h.zip" -d "$tmp/x"
elif command -v 7z >/dev/null; then 7z x -y -o"$tmp/x" "$tmp/h.zip" >/dev/null
elif command -v bsdtar >/dev/null; then bsdtar -xf "$tmp/h.zip" -C "$tmp/x"
else python3 -m zipfile -e "$tmp/h.zip" "$tmp/x"; fi
root="$tmp/x"
for d in "$tmp"/x/HelixSR-*/; do [ -d "$d" ] && root="${d%/}"; done
[ -f "$root/helixsr-setup.sh" ] || { echo "No helixsr-setup.sh in the download"; exit 1; }
mkdir -p "$DEST/optiscaler"
[ -f "$DEST/helixsr.ini" ] && cp "$DEST/helixsr.ini" "$tmp/user.ini"
cp -rf "$root"/. "$DEST"/
[ -f "$tmp/user.ini" ] && cp -f "$tmp/user.ini" "$DEST/helixsr.ini"
cd "$DEST"
[ -f HelixSR-fsrfg/amd_fidelityfx_dx12.dll ] && cp -f HelixSR-fsrfg/amd_fidelityfx_dx12.dll .
[ -f HelixSR-fsrfg/helixsr.ini ] && [ ! -f helixsr.ini ] && cp HelixSR-fsrfg/helixsr.ini .
if [ -f helixsr-scaler/OptiScaler.dll ]; then cp -f helixsr-scaler/OptiScaler.dll optiscaler/; fi
for f in OptiScaler.dll fakenvapi.dll fakenvapi.ini; do
  [ -f "optiscaler/$f" ] || { [ -f "$GOV/optiscaler-stable/$f" ] && cp "$GOV/optiscaler-stable/$f" optiscaler/; } || true
  [ -f "$f" ] || { [ -f "optiscaler/$f" ] && cp "optiscaler/$f" .; } || true
done
for f in bgmod bgmod-uninstaller fgmod; do [ -f "$GOV/bgmod/$f" ] && cp -f "$GOV/bgmod/$f" . || true; done
printf 'OPTISCALER_HELIXSR_VERSION=%s\n' "$TAG" > goverlay.vars
chmod +x helixsr-setup.sh
[ -f optiscaler/OptiScaler.dll ] || { echo "OptiScaler.dll missing: install OptiScaler stable first"; exit 1; }
echo "Files are in place. Building (this can take a long time)"
