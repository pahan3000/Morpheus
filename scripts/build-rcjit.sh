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

# Sandy/Ivy Bridge: common AVX2 operations translated with AVX1 only (no AVX/SSE state switches,
# no spills through legacy SSE). FastVex=0 under [rcjit] in rcjit.ini turns it off.
cat > src/RuntimeCompatJIT/fastvex.h <<'FASTVEX'
// Pure-VEX translations for Sandy/Ivy Bridge: no legacy SSE, so no AVX<->SSE state switches.
#pragma once
namespace fastvex {
using namespace asmjit;
using x86::Xmm; using x86::Ymm;

inline int VecId(const ZydisDecodedOperand& o) {
    if (o.type != ZYDIS_OPERAND_TYPE_REGISTER) return -1;
    if (o.reg.value >= ZYDIS_REGISTER_XMM0 && o.reg.value <= ZYDIS_REGISTER_XMM15) return int(o.reg.value - ZYDIS_REGISTER_XMM0);
    if (o.reg.value >= ZYDIS_REGISTER_YMM0 && o.reg.value <= ZYDIS_REGISTER_YMM15) return int(o.reg.value - ZYDIS_REGISTER_YMM0);
    return -1;
}
inline int Gpr64(ZydisRegister r) { return r >= ZYDIS_REGISTER_RAX && r <= ZYDIS_REGISTER_R15 ? int(r - ZYDIS_REGISTER_RAX) : -1; }

inline bool MakeMem(const ZydisDecodedInstruction& in, const ZydisDecodedOperand& o, uint64_t rip, int pushed, x86::Mem& out) {
    const auto& m = o.mem;
    if (o.type != ZYDIS_OPERAND_TYPE_MEMORY || in.address_width != 64 ||
        m.segment == ZYDIS_REGISTER_FS || m.segment == ZYDIS_REGISTER_GS) return false;
    const int64_t disp = m.disp.value;
    if (m.base == ZYDIS_REGISTER_RIP) {
        out = x86::ptr(uint64_t(rip + in.length + disp));
        out.setRel();
        return true;
    }
    const int b = Gpr64(m.base), i = Gpr64(m.index);
    if ((m.base != ZYDIS_REGISTER_NONE && b < 0) || (m.index != ZYDIS_REGISTER_NONE && i < 0) || b < 0) return false;
    const int64_t d = disp + (b == 4 ? pushed : 0);
    if (d < INT32_MIN || d > INT32_MAX) return false;
    uint32_t shift = m.scale == 8 ? 3 : m.scale == 4 ? 2 : m.scale == 2 ? 1 : 0;
    out = i < 0 ? x86::ptr(x86::gpq(b), int32_t(d)) : x86::ptr(x86::gpq(b), x86::gpq(i), shift, int32_t(d));
    return true;
}

struct Scratch {   // up to three vector registers, saved as full YMM on the stack
    int r[3]{}; int n = 0;
    Scratch(x86::Assembler& a, int count, int u0, int u1, int u2) : n(count) {
        for (int c = 0, k = 0; k < n; ++c) if (c != u0 && c != u1 && c != u2) r[k++] = c;
        if (!n) return;
        a.lea(x86::rsp, x86::ptr(x86::rsp, -32 * n));
        for (int k = 0; k < n; ++k) a.vmovdqu(x86::ptr(x86::rsp, 32 * k), x86::ymm(r[k]));
    }
    void restore(x86::Assembler& a) {
        if (!n) return;
        for (int k = 0; k < n; ++k) a.vmovdqu(x86::ymm(r[k]), x86::ptr(x86::rsp, 32 * k));
        a.lea(x86::rsp, x86::ptr(x86::rsp, 32 * n));
    }
};

inline x86::Inst::Id Id(const char* name) { return x86::Inst::Id(InstAPI::stringToInstId(Arch::kX64, name, strlen(name))); }

inline bool Emit(x86::Assembler& a, const ZydisDecodedInstruction& in, const ZydisDecodedOperand* ops,
                 uint64_t rip, bool fastPs, bool fastPd, bool experimental = false) {
    if (in.encoding != ZYDIS_INSTRUCTION_ENCODING_VEX) return false;
    const char* name = ZydisMnemonicGetString(in.mnemonic);
    if (!name) return false;
    const bool wide = in.avx.vector_length == 256;
    const int d = VecId(ops[0]);

    // ---- logic: AVX1 already has the 256-bit float forms ----
    const char* logic = !strcmp(name, "vpand") ? "vandps" : !strcmp(name, "vpor") ? "vorps" :
                        !strcmp(name, "vpxor") ? "vxorps" : !strcmp(name, "vpandn") ? "vandnps" : nullptr;
    if (logic && wide) {
        const int s1 = VecId(ops[1]), s2 = VecId(ops[2]);
        if (d < 0 || s1 < 0) return false;
        if (s2 >= 0) { a.emit(Id(logic), x86::ymm(d), x86::ymm(s1), x86::ymm(s2)); return true; }
        x86::Mem m;
        if (!MakeMem(in, ops[2], rip, 0, m)) return false;
        m.setSize(32);
        a.emit(Id(logic), x86::ymm(d), x86::ymm(s1), m);
        return true;
    }

    // ---- integer operations: two 128-bit halves ----
    static const char* const split[] = {
        "vpaddb","vpaddw","vpaddd","vpaddq","vpsubb","vpsubw","vpsubd","vpsubq",
        "vpcmpeqb","vpcmpeqw","vpcmpeqd","vpcmpeqq","vpcmpgtb","vpcmpgtw","vpcmpgtd","vpcmpgtq",
        "vpminsb","vpminsw","vpminsd","vpminub","vpminuw","vpminud",
        "vpmaxsb","vpmaxsw","vpmaxsd","vpmaxub","vpmaxuw","vpmaxud","vpmullw","vpmulld","vpshufb" };
    for (const char* s : split) {
        if (strcmp(name, s)) continue;
        const int s1 = VecId(ops[1]), s2 = VecId(ops[2]);
        if (!wide || d < 0 || s1 < 0) return false;
        x86::Mem m;
        if (s2 < 0 && !MakeMem(in, ops[2], rip, 96, m)) return false;
        Scratch t(a, 3, d, s1, s2);
        const Xmm hi = x86::xmm(t.r[0]), other = x86::xmm(t.r[1]);
        int src2 = s2;
        if (s2 < 0) { src2 = t.r[2]; m.setSize(32); a.vmovdqu(x86::ymm(src2), m); }
        a.vextractf128(hi, x86::ymm(s1), 1);
        a.vextractf128(other, x86::ymm(src2), 1);
        a.emit(Id(s), hi, hi, other);
        a.emit(Id(s), x86::xmm(d), x86::xmm(s1), x86::xmm(src2));
        a.vinsertf128(x86::ymm(d), x86::ymm(d), hi, 1);
        t.restore(a);
        return true;
    }

    // ---- broadcasts ----
    const int bits = !strcmp(name, "vpbroadcastb") ? 8 : !strcmp(name, "vpbroadcastw") ? 16 :
                     (!strcmp(name, "vpbroadcastd") || !strcmp(name, "vbroadcastss")) ? 32 :
                     (!strcmp(name, "vpbroadcastq") || !strcmp(name, "vbroadcastsd")) ? 64 : 0;
    if (bits) {
        if (d < 0) return false;
        const Xmm x = x86::xmm(d);
        int s = VecId(ops[1]);
        if (s < 0) {
            x86::Mem m;
            if (!MakeMem(in, ops[1], rip, 0, m)) return false;
            m.setSize(bits / 8);
            if (bits == 8) a.vpinsrb(x, x, m, 0);
            else if (bits == 16) a.vpinsrw(x, x, m, 0);
            else if (bits == 32) a.vmovd(x, m);
            else a.vmovq(x, m);
            s = d;
        }
        const Xmm sx = x86::xmm(s);
        if (bits == 8) { a.vpunpcklbw(x, sx, sx); a.vpshuflw(x, x, 0); a.vpunpcklqdq(x, x, x); }
        else if (bits == 16) { a.vpshuflw(x, sx, 0); a.vpunpcklqdq(x, x, x); }
        else if (bits == 32) a.vpshufd(x, sx, 0);
        else a.vpunpcklqdq(x, sx, sx);
        if (wide) a.vinsertf128(x86::ymm(d), x86::ymm(d), x, 1);
        return true;
    }

    if (!strcmp(name, "vpmovmskb") && wide) {
        const int s = VecId(ops[1]);
        const int g = ops[0].reg.value >= ZYDIS_REGISTER_EAX && ops[0].reg.value <= ZYDIS_REGISTER_R15D
                          ? int(ops[0].reg.value - ZYDIS_REGISTER_EAX)
                          : Gpr64(ops[0].reg.value);
        if (s < 0 || g < 0 || g == 4) return false;
        const x86::Gp tmp = x86::gpd(g == 0 ? 1 : 0);
        Scratch t(a, 1, s, -1, -1);
        a.pushfq(); a.push(tmp.r64());
        a.vextractf128(x86::xmm(t.r[0]), x86::ymm(s), 1);
        a.vpmovmskb(tmp, x86::xmm(t.r[0]));
        a.vpmovmskb(x86::gpd(g), x86::xmm(s));
        a.shl(tmp, 16);
        a.or_(x86::gpd(g), tmp);
        a.pop(tmp.r64()); a.popfq();
        t.restore(a);
        return true;
    }

    // ---- dword permute by index (Experimental): d[i] = src[idx[i] & 7] ----
    if (experimental && wide && (!strcmp(name, "vpermd") || !strcmp(name, "vpermps"))) {
        const int idx = VecId(ops[1]), s2 = VecId(ops[2]);
        if (d < 0 || idx < 0) return false;
        x86::Mem m;
        if (s2 < 0 && !MakeMem(in, ops[2], rip, 96, m)) return false;
        Scratch t(a, 3, d, idx, s2);
        const x86::Ymm lo = x86::ymm(t.r[0]), hi = x86::ymm(t.r[1]), mask = x86::ymm(t.r[2]);
        int src = s2;
        if (s2 < 0) { src = t.r[1]; m.setSize(32); a.vmovups(hi, m); }
        a.vperm2f128(lo, x86::ymm(src), x86::ymm(src), 0x00);   // low four in both lanes
        a.vperm2f128(hi, x86::ymm(src), x86::ymm(src), 0x11);   // high four in both lanes
        a.vpermilps(lo, lo, x86::ymm(idx));
        a.vpermilps(hi, hi, x86::ymm(idx));
        a.vextractf128(x86::xmm(t.r[2]), x86::ymm(idx), 1);     // index bit 2 picks lo or hi
        a.vpslld(x86::xmm(t.r[2]), x86::xmm(t.r[2]), 29);
        a.vpslld(x86::xmm(d), x86::xmm(idx), 29);
        a.vinsertf128(mask, x86::ymm(d), x86::xmm(t.r[2]), 1);
        a.vblendvps(x86::ymm(d), lo, hi, mask);
        t.restore(a);
        return true;
    }

    // ---- 64-bit permute: spill the source, pick the four quadwords ----
    if (!strcmp(name, "vpermq") || !strcmp(name, "vpermpd")) {
        const int s1 = VecId(ops[1]);
        if (!wide || d < 0 || ops[2].type != ZYDIS_OPERAND_TYPE_IMMEDIATE) return false;
        x86::Mem m;
        if (s1 < 0 && !MakeMem(in, ops[1], rip, 64, m)) return false;
        const int im = int(ops[2].imm.value.u);
        Scratch t(a, 2, d, s1, -1);
        a.lea(x86::rsp, x86::ptr(x86::rsp, -32));
        if (s1 >= 0) a.vmovdqu(x86::ptr(x86::rsp), x86::ymm(s1));
        else {
            if (ops[1].mem.base == ZYDIS_REGISTER_RSP) m.addOffset(32);
            m.setSize(32); a.vmovdqu(x86::ymm(t.r[1]), m); a.vmovdqu(x86::ptr(x86::rsp), x86::ymm(t.r[1]));
        }
        auto q = [&](int k) { return x86::qword_ptr(x86::rsp, 8 * ((im >> (2 * k)) & 3)); };
        const Xmm hi = x86::xmm(t.r[0]);
        a.vmovq(x86::xmm(d), q(0)); a.vpinsrq(x86::xmm(d), x86::xmm(d), q(1), 1);
        a.vmovq(hi, q(2)); a.vpinsrq(hi, hi, q(3), 1);
        a.vinsertf128(x86::ymm(d), x86::ymm(d), hi, 1);
        a.lea(x86::rsp, x86::ptr(x86::rsp, 32));
        t.restore(a);
        return true;
    }

    // ---- widening moves ----
    if (wide && (!strncmp(name, "vpmovsx", 7) || !strncmp(name, "vpmovzx", 7)) && strlen(name) == 9) {
        const char from = name[7], to = name[8];
        const int fw = from == 'b' ? 1 : from == 'w' ? 2 : 4, tw = to == 'w' ? 2 : to == 'd' ? 4 : 8;
        const int bytes = 32 / tw * fw, s1 = VecId(ops[1]);
        if (d < 0) return false;
        x86::Mem m;
        if (s1 < 0 && !MakeMem(in, ops[1], rip, 64, m)) return false;
        Scratch t(a, 2, d, s1, -1);
        int src = s1;
        if (s1 < 0) {
            src = t.r[1]; m.setSize(bytes);
            if (bytes == 16) a.vmovdqu(x86::xmm(src), m); else if (bytes == 8) a.vmovq(x86::xmm(src), m); else a.vmovd(x86::xmm(src), m);
        }
        const Xmm hi = x86::xmm(t.r[0]);
        a.vpsrldq(hi, x86::xmm(src), bytes / 2);
        a.emit(Id(name), hi, hi);
        a.emit(Id(name), x86::xmm(d), x86::xmm(src));
        a.vinsertf128(x86::ymm(d), x86::ymm(d), hi, 1);
        t.restore(a);
        return true;
    }

    // ---- shifts and in-lane shuffles: same operation on each half ----
    static const char* const lanes[] = { "vpsllw","vpslld","vpsllq","vpsrlw","vpsrld","vpsrlq","vpsraw","vpsrad",
                                         "vpslldq","vpsrldq","vpshufd","vpshuflw","vpshufhw" };
    for (const char* sh : lanes) {
        if (strcmp(name, sh)) continue;
        const int s1 = VecId(ops[1]), cnt = VecId(ops[2]);
        const bool imm = ops[2].type == ZYDIS_OPERAND_TYPE_IMMEDIATE;
        if (!wide || d < 0 || s1 < 0 || (!imm && cnt < 0)) return false;   // memory forms stay with the translator
        const Imm k(imm ? int(ops[2].imm.value.u) : 0);
        Scratch t(a, 1, d, s1, cnt);
        const Xmm hi = x86::xmm(t.r[0]);
        a.vextractf128(hi, x86::ymm(s1), 1);
        if (imm) { a.emit(Id(sh), hi, hi, k); a.emit(Id(sh), x86::xmm(d), x86::xmm(s1), k); }
        else { a.emit(Id(sh), hi, hi, x86::xmm(cnt)); a.emit(Id(sh), x86::xmm(d), x86::xmm(s1), x86::xmm(cnt)); }
        a.vinsertf128(x86::ymm(d), x86::ymm(d), hi, 1);
        t.restore(a);
        return true;
    }

    // ---- FMA: only the cases the translator already does as non-fused mul+add ----
    const bool dbl = !strcmp(name, "vfmadd132pd") || !strcmp(name, "vfmadd213pd") || !strcmp(name, "vfmadd231pd");
    const bool sgl = !strcmp(name, "vfmadd132ps") || !strcmp(name, "vfmadd213ps") || !strcmp(name, "vfmadd231ps");
    if (!((sgl && fastPs) || (dbl && fastPd))) {
        const bool neg = !strncmp(name, "vfnm", 4);
        if (!fastPd || (strncmp(name, "vfm", 3) && !neg)) return false;
        const char* q = name + (neg ? 4 : 3);                  // "add132ps"
        const bool sub = !strncmp(q, "sub", 3);
        if ((!sub && strncmp(q, "add", 3)) || strlen(q) != 8) return false;
        q += 3;
        const bool packed = q[3] == 'p', d64 = q[4] == 'd';
        if ((!packed && q[3] != 's') || (!d64 && q[4] != 's')) return false;
        const int r2 = VecId(ops[1]), r3 = VecId(ops[2]);
        if (d < 0 || r2 < 0) return false;
        x86::Mem m;
        if (r3 < 0 && !MakeMem(in, ops[2], rip, 96, m)) return false;
        const bool w = packed && wide;
        Scratch t(a, 3, d, r2, r3);
        int third = r3;
        if (r3 < 0) {
            third = t.r[1];
            if (w) { m.setSize(32); a.vmovups(x86::ymm(third), m); }
            else if (packed) { m.setSize(16); a.vmovups(x86::xmm(third), m); }
            else if (d64) { m.setSize(8); a.vmovsd(x86::xmm(third), m); }
            else { m.setSize(4); a.vmovss(x86::xmm(third), m); }
        }
        const bool f132 = !strncmp(q, "132", 3), f213 = !strncmp(q, "213", 3);
        const int ma = f132 ? d : r2, mb = f132 ? third : f213 ? d : third, c = f132 ? r2 : f213 ? third : d;
        char mul[] = "vmul??", add[] = "vadd??", minus[] = "vsub??", flip[] = "vxorp?";
        for (char* n : { mul, add, minus }) { n[4] = q[3]; n[5] = q[4]; }
        flip[5] = q[4];
        auto op3 = [&](const char* n, int o, int x, int y) {
            if (w) a.emit(Id(n), x86::ymm(o), x86::ymm(x), x86::ymm(y));
            else a.emit(Id(n), x86::xmm(o), x86::xmm(x), x86::xmm(y));
        };
        const int r = t.r[0];
        op3(mul, r, ma, mb);
        if (neg) {
            const Xmm k = x86::xmm(t.r[2]);
            a.vpcmpeqd(k, k, k);
            if (d64) a.vpsllq(k, k, 63); else a.vpslld(k, k, 31);
            if (w) a.vinsertf128(x86::ymm(t.r[2]), x86::ymm(t.r[2]), k, 1);
            op3(flip, r, r, t.r[2]);
        }
        op3(sub ? minus : add, r, r, c);
        if (w) a.vmovaps(x86::ymm(d), x86::ymm(r));
        else if (packed) a.vmovaps(x86::xmm(d), x86::xmm(r));
        else if (d64) a.vmovsd(x86::xmm(d), x86::xmm(d), x86::xmm(r));
        else a.vmovss(x86::xmm(d), x86::xmm(d), x86::xmm(r));
        t.restore(a);
        return true;
    }
    const char* p = name + 6;                          // "132ps"
    const int s2 = VecId(ops[1]), s3 = VecId(ops[2]);
    if (d < 0 || s2 < 0) return false;
    x86::Mem m;
    if (s3 < 0 && !MakeMem(in, ops[2], rip, 64, m)) return false;
    const bool w = wide;
    Scratch t(a, 2, d, s2, s3);
    int third = s3;
    if (s3 < 0) {
        third = t.r[1];
        if (w) { m.setSize(32); a.vmovups(x86::ymm(third), m); }
        else { m.setSize(16); a.vmovups(x86::xmm(third), m); }
    }
    const bool f132 = !strncmp(p, "132", 3), f213 = !strncmp(p, "213", 3);
    const int ma = f132 ? d : s2, mb = f132 ? third : f213 ? d : third, c = f132 ? s2 : f213 ? third : d;
    const int r = t.r[0];
    const char* mul = dbl ? "vmulpd" : "vmulps";
    const char* add = dbl ? "vaddpd" : "vaddps";
    if (w) {
        a.emit(Id(mul), x86::ymm(r), x86::ymm(ma), x86::ymm(mb));
        a.emit(Id(add), x86::ymm(r), x86::ymm(r), x86::ymm(c));
        a.vmovaps(x86::ymm(d), x86::ymm(r));
    } else {
        a.emit(Id(mul), x86::xmm(r), x86::xmm(ma), x86::xmm(mb));
        a.emit(Id(add), x86::xmm(r), x86::xmm(r), x86::xmm(c));
        a.vmovaps(x86::xmm(d), x86::xmm(r));
    }
    t.restore(a);
    return true;
}
}
FASTVEX
(cd src/RuntimeCompatJIT && python3 - <<'PY'
s = open('RuntimeCompatJIT.cpp', 'rb').read()
nl = b'\r\n' if b'\r\n' in s else b'\n'
def rep(a, b):
    global s
    a = a.encode().replace(b'\n', nl); b = b.encode().replace(b'\n', nl)
    assert s.count(a) == 1, (a, s.count(a)); s = s.replace(a, b)
rep("class RuntimeEmitter {", "static int g_fastVex = 1;\nstatic int g_experimental = 0;\nstatic volatile LONG g_fastVexSnippets = 0;\n#include \"fastvex.h\"\n\nclass RuntimeEmitter {")
rep("        m_traceAux = -1;\n        int yd = -1;\n", "        m_traceAux = -1;\n        if (g_hostAvx && g_fastVex && ops.size() >= 2 &&\n            fastvex::Emit(a, inst, ops.data(), origRIP, g_fmaMode == 1, g_fastFmaDouble != 0, g_experimental != 0)) {\n            InterlockedIncrement(&g_fastVexSnippets);\n            return true;\n        }\n        int yd = -1;\n")
rep('    g_fastFmaDouble = static_cast<int>(GetPrivateProfileIntW(L"rcjit", L"FastFmaDouble", 0, ini));\n', '    g_fastFmaDouble = static_cast<int>(GetPrivateProfileIntW(L"rcjit", L"FastFmaDouble", 0, ini));\n    g_fastVex = static_cast<int>(GetPrivateProfileIntW(L"rcjit", L"FastVex", 1, ini));\n    g_experimental = static_cast<int>(GetPrivateProfileIntW(L"rcjit", L"Experimental", 0, ini));\n')
rep("static void DumpDiagnosticEmulationStats() noexcept {\n", "static void DumpDiagnosticEmulationStats() noexcept {\n    Log(\"FASTVEX snippets=%ld enabled=%d experimental=%d\\r\\n\", static_cast<long>(g_fastVexSnippets), g_fastVex, g_experimental);\n")
rep("        if (wait == WAIT_OBJECT_0 || wait == WAIT_TIMEOUT) {\n            for (;;) {\n                PromoteHotSites();", "        if (wait == WAIT_OBJECT_0 || wait == WAIT_TIMEOUT) {\n            // Experimental: let sites pile up briefly so one stop-and-sync patches many of them\n            if (g_experimental && wait == WAIT_OBJECT_0) Sleep(10);\n            for (;;) {\n                PromoteHotSites();")
open('RuntimeCompatJIT.cpp', 'wb').write(s)
PY
) || echo "WARNING: the AVX1 fast translations no longer fit the translator's source; building without them"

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
