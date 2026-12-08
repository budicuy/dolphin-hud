#!/usr/bin/env bash
# scripts/install.sh — Zero-sudo Local Developer Installer (Pure-Rust)
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(dirname "$SCRIPT_DIR")"
RELEASE_DIR="${PROJECT_DIR}/target/release"

INSTALL_DIR="${HOME}/.local/share/dolphin-hud"
VULKAN_LAYER_DIR="${HOME}/.local/share/vulkan/implicit_layer.d"

echo "=================================================================="
echo "  Dolphin HUD — Zero-Sudo Local Developer Installer (Pure-Rust)"
echo "=================================================================="

if [ ! -f "${RELEASE_DIR}/libdolphin_hud.so" ] || [ ! -f "${RELEASE_DIR}/dolphin-hud-ui" ]; then
    echo "[*] Release binaries not found; building via scripts/build_rust_release.sh..."
    "${SCRIPT_DIR}/build_rust_release.sh"
fi

if [ ! -x "${RELEASE_DIR}/dolphin-hud-ffmpeg" ]; then
    echo "[*] Bundled dolphin-hud-ffmpeg not found; building via scripts/build_bundled_ffmpeg.sh..."
    "${SCRIPT_DIR}/build_bundled_ffmpeg.sh"
fi

mkdir -p "$INSTALL_DIR" "$VULKAN_LAYER_DIR"

echo "[*] Installing Pure-Rust overlay library, CPU UI daemon, and bundled dolphin-hud-ffmpeg..."
cp -f "${RELEASE_DIR}/libdolphin_hud.so" "${INSTALL_DIR}/libdolphin_hud.so"
cp -f "${RELEASE_DIR}/dolphin-hud-ui" "${INSTALL_DIR}/dolphin-hud-ui"
cp -f "${RELEASE_DIR}/dolphin-hud-ffmpeg" "${INSTALL_DIR}/dolphin-hud-ffmpeg"
if [ -f "${RELEASE_DIR}/LICENSE.ffmpeg-gpl" ]; then
    cp -f "${RELEASE_DIR}/LICENSE.ffmpeg-gpl" "${INSTALL_DIR}/LICENSE.ffmpeg-gpl"
fi
cp -f "${SCRIPT_DIR}/uninstall.sh" "${INSTALL_DIR}/uninstall.sh"
chmod 755 "${INSTALL_DIR}/libdolphin_hud.so" "${INSTALL_DIR}/dolphin-hud-ui" "${INSTALL_DIR}/dolphin-hud-ffmpeg" "${INSTALL_DIR}/uninstall.sh"

sed "s|@DOLPHIN_HUD_LIB_PATH@|${INSTALL_DIR}/libdolphin_hud.so|g" \
    "${PROJECT_DIR}/manifest/VkLayer_dolphin_hud_overlay.json.in" \
    > "${VULKAN_LAYER_DIR}/VkLayer_dolphin_hud_overlay.json"

echo "[✓] Installed cleanly (zero sudo, zero root daemons):"
echo "    - Layer Library   : ${INSTALL_DIR}/libdolphin_hud.so"
echo "    - CPU UI Daemon   : ${INSTALL_DIR}/dolphin-hud-ui"
echo "    - Bundled FFmpeg  : ${INSTALL_DIR}/dolphin-hud-ffmpeg"
echo "    - Vulkan Manifest : ${VULKAN_LAYER_DIR}/VkLayer_dolphin_hud_overlay.json"
echo "    - Launch (Vulkan) : DOLPHIN_HUD=1 %command%"
echo "    - Launch (OpenGL) : DOLPHIN_HUD=1 LD_PRELOAD=${INSTALL_DIR}/libdolphin_hud.so %command%"
echo "    - Uninstall       : ${INSTALL_DIR}/uninstall.sh"
