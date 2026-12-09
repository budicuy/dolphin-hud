#!/usr/bin/env bash
# scripts/verify_rust_abi.sh — Pure-Rust #![no_std] ELF ABI, DT_NEEDED, and GLIBC floor verification gate
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(dirname "$SCRIPT_DIR")"
LIB_SO="${1:-${PROJECT_DIR}/target/release/libdolphin_hud.so}"
CLI_BIN="${2:-${PROJECT_DIR}/target/release/dolphin-hud}"

for artifact in "$LIB_SO" "$CLI_BIN"; do
    if [ ! -f "$artifact" ]; then
        echo "[!] ERROR: Release artifact not found: $artifact" >&2
        exit 1
    fi
done

echo "=================================================================="
echo "  Dolphin HUD Pure-Rust #![no_std] ELF ABI & Portability Gate"
echo "=================================================================="

# 0. Zero repository C/C++ source files gate
C_FILES="$(find "${PROJECT_DIR}" -path "${PROJECT_DIR}/target" -prune -o -path "${PROJECT_DIR}/.git" -prune -o \
    \( -name '*.c' -o -name '*.cc' -o -name '*.cxx' -o -name '*.cpp' -o -name '*.h' -o -name '*.hpp' \) -print)"
if [ -n "$C_FILES" ]; then
    echo "[!] ERROR: Unexpected C/C++ source files remain in Pure-Rust workspace:" >&2
    printf '%s\n' "$C_FILES" >&2
    exit 1
fi
echo "[✓] Pure-Rust source gate PASSED: 0 .c/.cc/.cxx/.cpp/.h/.hpp files in repository."

# 1. Exact 24 exported C-ABI symbols matching manifest/libdolphin_hud.version
EXPECTED_EXPORTS=(
    "XCheckIfEvent"
    "XCheckMaskEvent"
    "XCheckTypedWindowEvent"
    "XCheckWindowEvent"
    "XDefineCursor"
    "XGrabPointer"
    "XNextEvent"
    "XPeekEvent"
    "XQueryKeymap"
    "XQueryPointer"
    "XUndefineCursor"
    "XUngrabPointer"
    "XWarpPointer"
    "XWindowEvent"
    "eglGetProcAddress"
    "eglSwapBuffers"
    "glXGetProcAddress"
    "glXGetProcAddressARB"
    "glXSwapBuffers"
    "vkGetDeviceProcAddr"
    "vkGetInstanceProcAddr"
    "vkNegotiateLoaderLayerInterfaceVersion"
    "wl_proxy_add_listener"
    "wl_proxy_destroy"
)

ACTUAL_EXPORTS="$(nm -D --defined-only "$LIB_SO" | awk '$2 == "T" || $2 == "W" { print $3 }' | LC_ALL=C sort)"
EXPECTED_SORTED="$(printf '%s\n' "${EXPECTED_EXPORTS[@]}" | LC_ALL=C sort)"

if [ "$ACTUAL_EXPORTS" != "$EXPECTED_SORTED" ]; then
    echo "[!] ERROR: Exported ABI symbol mismatch on $LIB_SO!" >&2
    echo "Expected:" >&2
    printf '%s\n' "$EXPECTED_SORTED" >&2
    echo "Actual:" >&2
    printf '%s\n' "$ACTUAL_EXPORTS" >&2
    exit 1
fi
echo "[✓] ABI symbol gate PASSED: exactly 24 expected Vulkan/GLX/EGL + X11/Wayland entrypoints exported."

# 2. Zero banned DT_NEEDED graphics/X11/Wayland/font/vendor/C++ runtime libraries
BANNED_NEEDED='lib(GL|GLX|EGL|OpenGL|X11|xcb|wayland-client|fontconfig|freetype|xkbcommon|nvidia-ml|ze_loader|stdc\+\+)(\.|$)'
for artifact in "$LIB_SO" "$CLI_BIN"; do
    HITS="$(LC_ALL=C readelf -d "$artifact" | grep 'NEEDED' | grep -E "$BANNED_NEEDED" || true)"
    if [ -n "$HITS" ]; then
        echo "[!] ERROR: Banned DT_NEEDED dependencies found in $(basename "$artifact"):" >&2
        printf '%s\n' "$HITS" >&2
        exit 1
    fi
done
echo "[✓] Zero banned DT_NEEDED gate PASSED on libdolphin_hud.so & dolphin-hud."

# 3. Strict #![no_std] enforcement gate (no libstd / rust_begin_unwind symbols)
NOSTD_BANNED_RE='(rust_begin_unwind|_ZN3std[0-9]|std::)'
for artifact in "$LIB_SO" "$CLI_BIN"; do
    SYMS="$( (nm -D "$artifact" 2>/dev/null; nm "$artifact" 2>/dev/null; objdump -T "$artifact" 2>/dev/null) || true )"
    STD_HITS="$(printf '%s\n' "$SYMS" | grep -E "$NOSTD_BANNED_RE" || true)"
    if [ -n "$STD_HITS" ]; then
        echo "[!] ERROR: libstd / unwinding symbols found in #![no_std] artifact $(basename "$artifact"):" >&2
        printf '%s\n' "$STD_HITS" | head -n 20 >&2
        exit 1
    fi
done
echo "[✓] Strict #![no_std] gate PASSED: 0 rust_begin_unwind / std:: symbols in libdolphin_hud.so & dolphin-hud."

# 4. GLIBC version floor check (target baseline: <= GLIBC_2.35)
BAD_LIB_HARD="$(objdump -T "$LIB_SO" | grep -E 'GLIBC_2\.(3[6-9]|[4-9][0-9])' | grep -v '  w  ' || true)"
if [ -n "$BAD_LIB_HARD" ]; then
    echo "[!] ERROR: libdolphin_hud.so has non-weak GLIBC >= 2.36 symbol dependencies:" >&2
    printf '%s\n' "$BAD_LIB_HARD" >&2
    exit 1
fi

BAD_ANY="$(objdump -T "$LIB_SO" "$CLI_BIN" | grep -E 'GLIBC_2\.(3[6-9]|[4-9][0-9])' || true)"
BAD_CLI_HARD="$(objdump -T "$CLI_BIN" | grep -E 'GLIBC_2\.(3[6-9]|[4-9][0-9])' | grep -v '  w  ' || true)"

HOST_GLIBC="$(ldd --version 2>/dev/null | head -n 1 | awk '{print $NF}' || true)"
[ -n "$HOST_GLIBC" ] || HOST_GLIBC="0.0"

STRICT_GLIBC="${DOLPHIN_HUD_STRICT_GLIBC:-0}"
if [ -n "$HOST_GLIBC" ] && printf '%s\n2.35\n' "$HOST_GLIBC" | sort -VC 2>/dev/null; then
    STRICT_GLIBC=1
fi

if [ -n "$BAD_ANY" ]; then
    if [ "$STRICT_GLIBC" = "1" ] || [ -n "${CI:-}" ]; then
        echo "[!] ERROR: GLIBC >= 2.36 symbol versions found under strict GLIBC_2.35 gate:" >&2
        printf '%s\n' "$BAD_ANY" >&2
        exit 1
    fi
    echo "[i] Host glibc=$HOST_GLIBC linked newer weak/libc symbols (host non-strict mode):"
    if [ -n "$BAD_CLI_HARD" ]; then
        printf '%s\n' "$BAD_CLI_HARD" | sed 's/^/    /'
    fi
    echo "[i] Note: libdolphin_hud.so has 0 hard GLIBC >= 2.36 symbols; CI Ubuntu 22.04 / cargo-zigbuild enforces DOLPHIN_HUD_STRICT_GLIBC=1."
else
    echo "[✓] GLIBC <= 2.35 portability gate PASSED (0 symbols >= GLIBC_2.36)."
fi
