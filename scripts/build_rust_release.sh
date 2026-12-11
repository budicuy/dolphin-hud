#!/usr/bin/env bash
# scripts/build_rust_release.sh — Pure-Rust #![no_std] release builder for libdolphin_hud.so & dolphin-hud
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(dirname "$SCRIPT_DIR")"
cd "$PROJECT_DIR"

if command -v glslc >/dev/null 2>&1; then
    for shader in shaders/hud.vert shaders/hud.frag shaders/tonemap.vert shaders/tonemap.frag; do
        if [ -f "$shader" ]; then
            spv="${shader}.spv"
            if [ ! -f "$spv" ] || [ "$shader" -nt "$spv" ]; then
                echo "[*] Compiling shader ${shader} -> ${spv}..."
                glslc -O "$shader" -o "$spv"
            fi
        fi
    done
fi

USE_ZIGBUILD=0
if [ "${DOLPHIN_HUD_ZIGBUILD:-0}" = "1" ]; then
    USE_ZIGBUILD=1
elif command -v cargo-zigbuild >/dev/null 2>&1 && command -v zig >/dev/null 2>&1; then
    HOST_GLIBC="$(ldd --version 2>/dev/null | head -n 1 | grep -oE '[0-9]+\.[0-9]+$' || true)"
    if [ -n "$HOST_GLIBC" ] && printf '%s\n2.36\n' "$HOST_GLIBC" | sort -VC 2>/dev/null; then
        USE_ZIGBUILD=0
    elif [ -n "$HOST_GLIBC" ]; then
        USE_ZIGBUILD=1
    fi
fi

if [ "$USE_ZIGBUILD" -eq 1 ]; then
    echo "[*] Building #![no_std] release artifacts via cargo-zigbuild (GLIBC 2.35 floor)..."
    cargo zigbuild --release --target x86_64-unknown-linux-gnu.2.35 -p dolphin-hud-layer -p dolphin-hud-cli
    mkdir -p target/release
    cp -f target/x86_64-unknown-linux-gnu/release/libdolphin_hud.so target/release/libdolphin_hud.so
    cp -f target/x86_64-unknown-linux-gnu/release/dolphin-hud target/release/dolphin-hud
else
    echo "[*] Building #![no_std] release artifacts via cargo build --release..."
    cargo build --release -p dolphin-hud-layer -p dolphin-hud-cli
fi

echo "[✓] Built target/release/libdolphin_hud.so and target/release/dolphin-hud"
