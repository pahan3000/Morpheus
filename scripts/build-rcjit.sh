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
  git -C src/RuntimeCompatJIT checkout -q -- RuntimeCompatJIT.cpp   # drop our patch so the pull works
  git -C src/RuntimeCompatJIT pull -q --ff-only || true
fi
if [ ! -d src/asmjit/.git ]; then
  git clone -q https://github.com/asmjit/asmjit.git src/asmjit
  git -C src/asmjit checkout -q "$ASMJIT_TAG"
fi
[ -d src/zydis ]  || git clone -q --depth 1 --branch "$ZYDIS_TAG"  https://github.com/zyantific/zydis.git   src/zydis
[ -d src/zycore ] || git clone -q --depth 1 --branch "$ZYCORE_TAG" https://github.com/zyantific/zycore-c.git src/zycore

# Morpheus speed patch: sites too tight for a 5-byte jump get a 2-byte one instead of
# raising an exception on every visit. ShortJmp=0 under [rcjit] in rcjit.ini turns it off.
step "Morpheus short-jump patch"
(cd src/RuntimeCompatJIT && python3 - <<'PY'
s=open('RuntimeCompatJIT.cpp','rb').read()
nl=b'\r\n' if b'\r\n' in s else b'\n'
def rep(a,b):
    global s
    a=a.encode().replace(b'\n',nl); b=b.encode().replace(b'\n',nl)
    assert s.count(a)==1,(a,s.count(a)); s=s.replace(a,b)
rep("static void PromoteHotSites() noexcept {\n", r"""// ShortJmp: a site that cannot take a 5-byte JMP used to stay a one-byte INT3, raising an
// exception on every execution. A 2-byte JMP (EB rel8) fits inside the instruction itself and
// reaches a 5-byte JMP placed in nearby inter-function CC padding. No following byte is touched.
static int g_shortJmp = 1;

static uint8_t* InstallCave(uintptr_t site, const void* target) noexcept {
    MEMORY_BASIC_INFORMATION home{};
    if (!VirtualQuery(reinterpret_cast<const void*>(site), &home, sizeof(home))) return nullptr;
    const uintptr_t next = site + 2;
    for (uintptr_t c = next - 128; c <= next + 127; ++c) {
        MEMORY_BASIC_INFORMATION mbi{};
        if (!VirtualQuery(reinterpret_cast<const void*>(c - 1), &mbi, sizeof(mbi)) ||
            mbi.State != MEM_COMMIT || mbi.AllocationBase != home.AllocationBase ||
            (mbi.Protect & 0xF0u) == 0 || (mbi.Protect & PAGE_GUARD) != 0 ||
            reinterpret_cast<uintptr_t>(mbi.BaseAddress) + mbi.RegionSize < c + 6) continue;
        const uint8_t* b = reinterpret_cast<const uint8_t*>(c - 1);
        int n = 0;
        while (n < 7 && b[n] == 0xCC) ++n;     // 1 spare byte on each side of the 5 we use
        if (n < 7) continue;
        DWORD64 base = 0;
        if (RtlLookupFunctionEntry(c, &base, nullptr) || RtlLookupFunctionEntry(c + 4, &base, nullptr)) continue;
        const intptr_t rel = reinterpret_cast<intptr_t>(target) - static_cast<intptr_t>(c + 5);
        if (rel < INT32_MIN || rel > INT32_MAX) return nullptr;
        if (!EnsureWritable(c, 5)) continue;
        uint8_t* p = reinterpret_cast<uint8_t*>(c);
        const int32_t r32 = static_cast<int32_t>(rel);
        std::memcpy(p + 1, &r32, 4);
        p[0] = 0xE9;
        FlushInstructionCache(GetCurrentProcess(), p, 5);
        return p;
    }
    return nullptr;
}

static void PromoteHotSites() noexcept {
""")
rep("bool int3Only; bool retBoundaryElide; HMODULE modulePin{}; };","bool int3Only; bool retBoundaryElide; HMODULE modulePin{}; uint8_t* cave{}; };")
rep("""        items[kept++] = item;
""","""        if (g_shortJmp && item.int3Only && !item.si->zeroUpperFast &&
            item.si->instructionLength >= 2 && item.si->trampoline) {
            item.cave = InstallCave(addr, item.si->trampoline);
            Log("SHORT-JMP %s addr=%p cave=%p\\r\\n", item.cave ? "OK" : "NO-CAVE", item.site, item.cave);
        }

        items[kept++] = item;
""")
rep("""        if (it.int3Only) continue;
        volatile uint8_t* p = it.site;
""","""        volatile uint8_t* p = it.site;
        if (it.cave) p[1] = static_cast<uint8_t>(it.cave - (it.site + 2));
        if (it.int3Only) continue;
""")
rep("""        const size_t flushedBytes = it.int3Only ? 1 :""","""        if (it.cave) *reinterpret_cast<volatile uint8_t*>(it.site) = 0xEB;
        const size_t flushedBytes = it.int3Only ? 2 :""")
rep('    g_promoteHits = static_cast<uint32_t>(GetPrivateProfileIntW(L"rcjit", L"PromoteHits", 2, ini));\n','    g_promoteHits = static_cast<uint32_t>(GetPrivateProfileIntW(L"rcjit", L"PromoteHits", 2, ini));\n    g_shortJmp = static_cast<int>(GetPrivateProfileIntW(L"rcjit", L"ShortJmp", 1, ini));\n')
open('RuntimeCompatJIT.cpp','wb').write(s)
PY
) || echo "WARNING: the patch no longer fits the translator's source; building it unpatched"
rm -f obj/src_RuntimeCompatJIT_RuntimeCompatJIT.cpp.o   # always recompile after patching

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
export ZIGCMD="${ZIG[*]}" CXXF CF INC BLOG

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
