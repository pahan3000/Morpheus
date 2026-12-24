#!/usr/bin/env bash
# build-rcjit.sh - build RuntimeCompatJIT.dll and RCJITInject.exe on Linux (no Windows needed).
#
# Cross-compiles the sources from https://github.com/Sekhems/RuntimeCompatJIT with
# Zig's bundled clang (target x86_64-windows-gnu). This is NOT the author's own
# build (they use Visual Studio/MSVC), so treat the result as unofficial and
# test it. If the game misbehaves, try the prebuilt DLL from the repo first.
#
# Needs: git, python3 (with the venv module), internet access on the first run.
# The first run is slow (Zig builds its C++ runtime once, AsmJit is ~60 files).
# Re-running is safe: finished objects are skipped.
#
# Usage:  ./build-rcjit.sh            # build everything
#         WORK=~/somewhere ./build-rcjit.sh
# Result: $WORK/out/RuntimeCompatJIT.dll and $WORK/out/RCJITInject.exe

set -euo pipefail

WORK="${WORK:-$HOME/rcjit-build}"
JOBS="${JOBS:-$(nproc)}"
REPO_URL="https://github.com/Sekhems/RuntimeCompatJIT"
ASMJIT_TAG="1da9e4d"   # versions pinned in the repo's CMakeLists.txt
ZYDIS_TAG="v4.1.1"
ZYCORE_TAG="v1.5.0"

die() { echo "error: $*" >&2; exit 1; }
step() { echo; echo "==> $*"; }

command -v git >/dev/null 2>&1 || die "git is not installed"
command -v python3 >/dev/null 2>&1 || die "python3 is not installed"

mkdir -p "$WORK"/{src,obj,out}
cd "$WORK"
# Settings -> Advanced -> Logs can switch the build log off.
BLOG=build.log
[ "${MORPHEUS_NO_LOG:-0}" = 1 ] && BLOG=/dev/null

# ---------------------------------------------------------------- toolchain
step "Zig toolchain (python venv)"
if [ ! -x venv/bin/python ]; then
  python3 -m venv venv || die "could not create a venv (install the python venv module)"
fi
if ! venv/bin/python -c 'import ziglang, py7zr' 2>/dev/null; then
  venv/bin/pip install -q ziglang py7zr
fi
ZIG=(venv/bin/python -m ziglang)
"${ZIG[@]}" version

# ---------------------------------------------------------------- sources
step "Sources"
if [ ! -d src/RuntimeCompatJIT/.git ]; then
  git clone -q --depth 1 "$REPO_URL" src/RuntimeCompatJIT
else
  git -C src/RuntimeCompatJIT pull -q --ff-only || true
fi
if [ ! -d src/asmjit/.git ]; then
  git clone -q https://github.com/asmjit/asmjit.git src/asmjit
  git -C src/asmjit checkout -q "$ASMJIT_TAG"
fi
[ -d src/zydis ]  || git clone -q --depth 1 --branch "$ZYDIS_TAG"  https://github.com/zyantific/zydis.git   src/zydis
[ -d src/zycore ] || git clone -q --depth 1 --branch "$ZYCORE_TAG" https://github.com/zyantific/zycore-c.git src/zycore

# injector source ships inside RCJITInject.7z
if [ ! -f src/injector/RCJITInject.cpp ]; then
  mkdir -p src/injector
  venv/bin/python - <<'PY'
import py7zr, sys
with py7zr.SevenZipFile("src/RuntimeCompatJIT/RCJITInject.7z") as z:
    z.extractall("src/injector")
PY
fi
[ -f src/injector/RCJITInject.cpp ] || die "RCJITInject.cpp not found after extracting RCJITInject.7z"

# The Windows headers are lower-case in the MinGW sdk, Linux paths are case-sensitive
mkdir -p shim
printf '#include <windows.h>\n'  > shim/Windows.h
printf '#include <tlhelp32.h>\n' > shim/TlHelp32.h

# ---------------------------------------------------------------- compile helpers
TARGET="-target x86_64-windows-gnu"
DEFS="-DASMJIT_STATIC -DZYDIS_STATIC_BUILD -DZYCORE_STATIC_BUILD -DZYDIS_DISABLE_ENCODER"
CXXF="$TARGET -std=c++17 -O2 -fms-extensions -w $DEFS"
CF="$TARGET -O2 -w $DEFS"
INC="-Ishim -Isrc/RuntimeCompatJIT -Isrc/asmjit/src -Isrc/zydis/include -Isrc/zydis/src -Isrc/zycore/include -Isrc/zycore/src"
export ZIGCMD="${ZIG[*]}" CXXF CF INC

compile_one() {   # compile_one <source file>
  local f=$1 o ext
  o="obj/$(echo "$f" | tr '/' '_').o"
  [ -s "$o" ] && return 0
  ext="${f##*.}"
  if [ "$ext" = c ]; then
    $ZIGCMD cc  $CF $INC -c "$f" -o "$o" >>"$BLOG" 2>&1 || { echo "FAILED: $f (see build.log)"; return 1; }
  else
    $ZIGCMD c++ $CXXF $INC -c "$f" -o "$o" >>"$BLOG" 2>&1 || { echo "FAILED: $f (see build.log)"; return 1; }
  fi
}
export -f compile_one

# ---------------------------------------------------------------- injector
step "RCJITInject.exe"
if [ ! -s out/RCJITInject.exe ]; then
  "${ZIG[@]}" c++ $TARGET -std=c++20 -O2 -DUNICODE -D_UNICODE -municode -fms-extensions -static -w \
      -Ishim src/injector/RCJITInject.cpp -o out/RCJITInject.exe -ladvapi32
fi
ls -la out/RCJITInject.exe

# ---------------------------------------------------------------- DLL
step "Zydis + Zycore + AsmJit objects ($JOBS parallel jobs)"
{
  ls src/zydis/src/*.c src/zycore/src/*.c | grep -vi encoder
  find src/asmjit/src/asmjit -name '*.cpp'
} > obj/files.txt
wc -l < obj/files.txt
xargs -a obj/files.txt -P "$JOBS" -I{} bash -c 'compile_one "$1"' _ {}

step "RuntimeCompatJIT.cpp (large, can take a minute or two)"
compile_one src/RuntimeCompatJIT/RuntimeCompatJIT.cpp

step "Linking RuntimeCompatJIT.dll"
"${ZIG[@]}" c++ $TARGET -shared -o out/RuntimeCompatJIT.dll obj/*.o -ladvapi32
rm -f out/*.lib out/*.pdb

step "Profiles (so out/ is a complete folder for Morpheus)"
if [ -f src/RuntimeCompatJIT/Profiles.zip ]; then
  rm -rf out/Profiles
  venv/bin/python -m zipfile -e src/RuntimeCompatJIT/Profiles.zip out/
fi
ls out/Profiles 2>/dev/null || echo "(no Profiles.zip in the repo)"

step "Done"
ls -la out/
echo
echo "out/ now holds RCJITInject.exe, RuntimeCompatJIT.dll and Profiles/."
echo "In Morpheus: Settings > AVX2 compatibility > pick this out/ folder. By hand: copy the exe, the dll"
echo "and the Profiles folder into the game folder next to the game's exe."
