#!/usr/bin/env bash
# scripts/package_release.sh — Builds, verifies ABI gates, and packages zero-sudo release tarball
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(dirname "$SCRIPT_DIR")"
RELEASE_DIR="${PROJECT_DIR}/target/release"
DIST_DIR="${PROJECT_DIR}/dist"
STAGE_DIR="${PROJECT_DIR}/target/package_stage"

"${SCRIPT_DIR}/build_rust_release.sh"
DOLPHIN_HUD_PACKAGE_FFMPEG_SOURCES=1 "${SCRIPT_DIR}/build_bundled_ffmpeg.sh"

STRIP_BIN="$(command -v llvm-strip || command -v strip || true)"
if [ -n "$STRIP_BIN" ]; then
    "$STRIP_BIN" --strip-unneeded "${RELEASE_DIR}/libdolphin_hud.so" "${RELEASE_DIR}/dolphin-hud-ui"
fi

DOLPHIN_HUD_REQUIRE_FFMPEG=1 "${SCRIPT_DIR}/verify_rust_abi.sh" \
    "${RELEASE_DIR}/libdolphin_hud.so" \
    "${RELEASE_DIR}/dolphin-hud-ui" \
    "${RELEASE_DIR}/dolphin-hud-ffmpeg"

rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR" "$DIST_DIR"

cp -f "${RELEASE_DIR}/libdolphin_hud.so" "${STAGE_DIR}/libdolphin_hud.so"
cp -f "${RELEASE_DIR}/dolphin-hud-ui" "${STAGE_DIR}/dolphin-hud-ui"
cp -f "${RELEASE_DIR}/dolphin-hud-ffmpeg" "${STAGE_DIR}/dolphin-hud-ffmpeg"
cp -f "${RELEASE_DIR}/LICENSE.ffmpeg-gpl" "${STAGE_DIR}/LICENSE.ffmpeg-gpl"
cp -f "${PROJECT_DIR}/manifest/VkLayer_dolphin_hud_overlay.json.in" "${STAGE_DIR}/VkLayer_dolphin_hud_overlay.json.in"
cp -f "${SCRIPT_DIR}/uninstall.sh" "${STAGE_DIR}/uninstall.sh"
chmod 755 "${STAGE_DIR}/libdolphin_hud.so" "${STAGE_DIR}/dolphin-hud-ui" "${STAGE_DIR}/dolphin-hud-ffmpeg" "${STAGE_DIR}/uninstall.sh"

tar -czf "${DIST_DIR}/dolphin-hud-linux-x86_64.tar.gz" -C "$STAGE_DIR" \
    libdolphin_hud.so dolphin-hud-ui dolphin-hud-ffmpeg LICENSE.ffmpeg-gpl VkLayer_dolphin_hud_overlay.json.in uninstall.sh
(
    cd "$DIST_DIR"
    sha256sum "dolphin-hud-linux-x86_64.tar.gz" > "dolphin-hud-linux-x86_64.tar.gz.sha256"
)

echo "[✓] Packaged portable release archive: ${DIST_DIR}/dolphin-hud-linux-x86_64.tar.gz"
echo "[✓] Generated SHA-256 checksum      : ${DIST_DIR}/dolphin-hud-linux-x86_64.tar.gz.sha256"

if [ "${1:-}" = "--install" ] || [ "${DOLPHIN_HUD_INSTALL_AFTER_PACKAGE:-0}" = "1" ]; then
    bash "${SCRIPT_DIR}/install.sh"
fi
