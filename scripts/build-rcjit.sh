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

// A CC run with one spare byte on each side of the `want` bytes we take.
static bool FreeSlot(uintptr_t c, int want, const MEMORY_BASIC_INFORMATION& home, MEMORY_BASIC_INFORMATION& mbi) noexcept {
    const uintptr_t lo = reinterpret_cast<uintptr_t>(mbi.BaseAddress);
    if (mbi.RegionSize == 0 || c - 1 < lo || c + want + 1 > lo + mbi.RegionSize) {
        if (!VirtualQuery(reinterpret_cast<const void*>(c - 1), &mbi, sizeof(mbi))) return false;
        if (c + want + 1 > reinterpret_cast<uintptr_t>(mbi.BaseAddress) + mbi.RegionSize) return false;
    }
    if (mbi.State != MEM_COMMIT || mbi.AllocationBase != home.AllocationBase ||
        (mbi.Protect & 0xF0u) == 0 || (mbi.Protect & PAGE_GUARD) != 0) return false;
    const uint8_t* p = reinterpret_cast<const uint8_t*>(c - 1);
    for (int i = 0; i < want + 2; ++i) if (p[i] != 0xCC) return false;
    DWORD64 base = 0;
    return !RtlLookupFunctionEntry(c, &base, nullptr) && !RtlLookupFunctionEntry(c + want - 1, &base, nullptr);
}

// Returns where the site's 2-byte jump should land: a 5-byte JMP to target, or the first of a
// chain of 2-byte jumps through small gaps that ends at one.
static uint8_t* InstallCave(uintptr_t site, const void* target) noexcept {
    MEMORY_BASIC_INFORMATION home{};
    if (!VirtualQuery(reinterpret_cast<const void*>(site), &home, sizeof(home))) return nullptr;
    for (int dir = -1; dir <= 1; dir += 2) {
        uintptr_t hop[24]; int hops = 0;
        uintptr_t cur = site;
        MEMORY_BASIC_INFORMATION mbi{};
        for (;;) {
            const uintptr_t next = cur + 2;
            uintptr_t cave = 0;
            for (uintptr_t c = next - 128; c <= next + 127 && !cave; ++c)
                if (FreeSlot(c, 5, home, mbi)) cave = c;
            if (cave) {
                const intptr_t rel = reinterpret_cast<intptr_t>(target) - static_cast<intptr_t>(cave + 5);
                if (rel < INT32_MIN || rel > INT32_MAX || !EnsureWritable(cave, 5)) break;
                for (int i = 0; i < hops; ++i) if (!EnsureWritable(hop[i], 2)) return nullptr;
                uint8_t* p = reinterpret_cast<uint8_t*>(cave);
                const int32_t r32 = static_cast<int32_t>(rel);
                std::memcpy(p + 1, &r32, 4);
                p[0] = 0xE9;
                FlushInstructionCache(GetCurrentProcess(), p, 5);
                uintptr_t to = cave;
                for (int i = hops - 1; i >= 0; --i) {
                    uint8_t* h = reinterpret_cast<uint8_t*>(hop[i]);
                    h[1] = static_cast<uint8_t>(to - (hop[i] + 2));
                    h[0] = 0xEB;
                    FlushInstructionCache(GetCurrentProcess(), h, 2);
                    to = hop[i];
                }
                return reinterpret_cast<uint8_t*>(to);
            }
            if (hops == 24) break;
            uintptr_t step = 0;   // the farthest small gap in this direction
            for (int d = dir < 0 ? 128 : 127; d > 0 && !step; --d) {
                const uintptr_t c = dir < 0 ? next - d : next + d;
                if (c != cur && FreeSlot(c, 2, home, mbi)) step = c;
            }
            if (!step) break;
            hop[hops++] = step;
            cur = step;
        }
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
# report the sites that still raise exceptions, so they can be fixed one by one
rep("    uint8_t flags{};\n};\n\nstruct FastInt3Hit {", "    uint8_t flags{};\n    mutable std::atomic<uint32_t> hits{ 0 };\n    mutable bool dumped{};\n};\n\nstruct FastInt3Hit {")
rep("            hit.flags = entry.flags;\n", "            hit.flags = entry.flags;\n            entry.hits.fetch_add(1, std::memory_order_relaxed);\n")
rep("static void DumpDiagnosticEmulationStats() noexcept {\n", r"""static void LogBytes(const char* tag, uintptr_t from, uintptr_t to) noexcept {
    for (uintptr_t a = from; a < to; a += 32) {
        uint8_t b[32]{}; SIZE_T got = 0;
        const SIZE_T want = to - a < 32 ? to - a : 32;
        if (!ReadProcessMemory(GetCurrentProcess(), reinterpret_cast<const void*>(a), b, want, &got) || !got) return;
        char hex[65]{};
        for (SIZE_T i = 0; i < got; ++i) {
            hex[i * 2] = "0123456789ABCDEF"[b[i] >> 4];
            hex[i * 2 + 1] = "0123456789ABCDEF"[b[i] & 15];
        }
        Log("%s %p %s\r\n", tag, reinterpret_cast<void*>(a), hex);
    }
}

static void ReportHotInt3Sites() noexcept {
    for (int rank = 0; rank < 10; ++rank) {
        const FastInt3Entry* best = nullptr; uint32_t most = 0;
        for (const FastInt3Entry& e : g_fastInt3Sites) {
            const uint32_t n = e.hits.load(std::memory_order_relaxed);
            if (n > most) { most = n; best = &e; }
        }
        if (!best || most < 1000) break;
        const uintptr_t site = best->site.load(std::memory_order_acquire);
        best->hits.store(0, std::memory_order_relaxed);
        HMODULE mod = nullptr; wchar_t name[MAX_PATH]{};
        if (GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                reinterpret_cast<LPCWSTR>(site), &mod)) GetModuleFileNameW(mod, name, MAX_PATH);
        const wchar_t* leaf = wcsrchr(name, L'\\');
        Log("HOT-INT3 hits=%u site=%p rva=0x%llX len=%u module=%ls\r\n", most, reinterpret_cast<void*>(site),
            static_cast<unsigned long long>(site - reinterpret_cast<uintptr_t>(mod)),
            static_cast<unsigned>(best->instructionLength), leaf ? leaf + 1 : name);
        if (rank < 6 && !best->dumped) {
            best->dumped = true;
            DWORD64 base = 0;
            const RUNTIME_FUNCTION* f = RtlLookupFunctionEntry(site, &base, nullptr);
            if (f && f->EndAddress - f->BeginAddress <= 4096) LogBytes("HOT-FUNC", base + f->BeginAddress, base + f->EndAddress);
            else LogBytes("HOT-NEAR", site - 192, site + 192);
        }
    }
    for (const FastInt3Entry& e : g_fastInt3Sites) e.hits.store(0, std::memory_order_relaxed);
}

static void DumpDiagnosticEmulationStats() noexcept {
    ReportHotInt3Sites();
""")
# one very hot lookup routine ends in a table tail-call, which made the safety check refuse it.
# Nothing branches into these exact bytes (vpand; vpmovmskb; tzcnt; mov; shr; vzeroupper; jmp).
rep("static void PromoteHotSites() noexcept {\n", r"""static bool KnownSafePadded(uintptr_t addr, unsigned len) noexcept {
    // byte 0 is skipped: it may already hold a trap
    static const uint8_t tail[] = { 0xF5,0xDB,0xD2, 0xC5,0xFD,0xD7,0xC2, 0xF3,0x0F,0xBC,0xC0,
        0x8B,0xC0, 0x48,0xC1,0xE8,0x03, 0xC5,0xF8,0x77, 0x48,0xFF,0xA4,0xC1 };
    if (len != 8 || std::memcmp(reinterpret_cast<const void*>(addr + 1), tail, sizeof(tail)) != 0) return false;
    Log("KNOWN-SAFE jump allowed at %p\r\n", reinterpret_cast<void*>(addr));
    return true;
}

static void PromoteHotSites() noexcept {
""")
rep("            !PaddedPatchSafe(addr, item.si->length)) {", "            !KnownSafePadded(addr, item.si->length) && !PaddedPatchSafe(addr, item.si->length)) {")
# Sandy/Ivy Bridge: drop upper-half writes that are immediately redone (each one costs two
# AVX<->SSE switches). DropDeadInserts=0 under [rcjit] in rcjit.ini turns it off.
helper = r"""static int g_dropDeadInserts = 1;
// A YMM-high write followed, with only plain loads/zero stores in between, by the identical
// write is dead. On Sandy Bridge it also costs two AVX<->SSE state switches, so blank it.
static size_t ModLen(const uint8_t* p) noexcept {   // modrm + displacement for [r10/rdx+disp]
    if ((*p & 7) != 2) return 0;
    const int mod = *p >> 6;
    return mod == 0 ? 1 : mod == 1 ? 2 : mod == 2 ? 5 : 0;
}
static unsigned DropDeadYmmInserts(uint8_t* b, size_t size) noexcept {
    unsigned dropped = 0;
    for (size_t i = 0; i + 16 < size; ++i) {
        if (b[i] != 0xC4 || (b[i + 1] & 0x1F) != 3 || (b[i + 2] & 7) != 5 || b[i + 3] != 0x18) continue;
        const size_t n = ModLen(b + i + 4), len = 4 + n + 1;
        if (!n || i + len > size || b[i + len - 1] != 1) continue;
        for (size_t j = i + len; j + len <= size && j < i + 96; ) {
            if (std::memcmp(b + j, b + i, len) == 0) {
                std::memset(b + i, 0x90, len);
                ++dropped;
                break;
            }
            if ((b[j] == 0x41 || b[j] == 0x45) && b[j + 1] == 0x0F && b[j + 2] == 0x10 && ModLen(b + j + 3))
                j += 3 + ModLen(b + j + 3);                 // movups xmm, [r10+disp]
            else if (b[j] == 0x49 && b[j + 1] == 0xC7 && !(b[j + 2] & 0x38) && ModLen(b + j + 2))
                j += 2 + ModLen(b + j + 2) + 4;             // mov qword [r10+disp], imm32
            else break;
        }
    }
    return dropped;
}

"""
i = s.index(b"static void PromoteHotSites() noexcept {")
d = s.index(b"std::memcpy(trampoline, buffer.data(), buffer.size());")
import re
heads = [m.start() for m in re.finditer(rb"(?m)^static [^\r\n=;]*\([^;]*?$", s[:d])]
h = heads[-1]
s = s[:h] + helper.encode().replace(b"\n", nl) + s[h:]
rep("    std::memcpy(trampoline, buffer.data(), buffer.size());\n", "    std::memcpy(trampoline, buffer.data(), buffer.size());\n    if (g_dropDeadInserts) DropDeadYmmInserts(static_cast<uint8_t*>(static_cast<void*>(trampoline)), buffer.size());\n")
rep('    g_shortJmp = static_cast<int>(GetPrivateProfileIntW(L"rcjit", L"ShortJmp", 1, ini));\n', '    g_shortJmp = static_cast<int>(GetPrivateProfileIntW(L"rcjit", L"ShortJmp", 1, ini));\n    g_dropDeadInserts = static_cast<int>(GetPrivateProfileIntW(L"rcjit", L"DropDeadInserts", 1, ini));\n')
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
