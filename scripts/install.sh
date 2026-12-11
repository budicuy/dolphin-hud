#!/usr/bin/env bash
# scripts/install.sh — Zero-sudo Local Developer Installer (Pure-Rust #![no_std] v0.2.0)
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(dirname "$SCRIPT_DIR")"
RELEASE_DIR="${PROJECT_DIR}/target/release"

INSTALL_DIR="${DOLPHIN_HUD_INSTALL_DIR:-${HOME}/.local/share/dolphin-hud}"
BIN_DIR="${HOME}/.local/bin"
VULKAN_LAYER_DIR="${HOME}/.local/share/vulkan/implicit_layer.d"

echo "=================================================================="
echo "  Dolphin HUD v0.2.0 — Zero-Sudo Local Developer Installer"
echo "=================================================================="

if [ ! -f "${RELEASE_DIR}/libdolphin_hud.so" ] || [ ! -f "${RELEASE_DIR}/dolphin-hud" ]; then
    echo "[*] Release binaries not found; building via scripts/build_rust_release.sh..."
    "${SCRIPT_DIR}/build_rust_release.sh"
fi

mkdir -p "$INSTALL_DIR" "$BIN_DIR" "$VULKAN_LAYER_DIR"

echo "[*] Installing Pure-Rust #![no_std] overlay library & CLI..."
cp -f "${RELEASE_DIR}/libdolphin_hud.so" "${INSTALL_DIR}/libdolphin_hud.so"
cp -f "${RELEASE_DIR}/dolphin-hud" "${INSTALL_DIR}/dolphin-hud"
cp -f "${SCRIPT_DIR}/uninstall.sh" "${INSTALL_DIR}/uninstall.sh"
chmod 755 "${INSTALL_DIR}/libdolphin_hud.so" "${INSTALL_DIR}/dolphin-hud" "${INSTALL_DIR}/uninstall.sh"

# Clean up legacy v0.1.0 artifacts without touching user media directories
for legacy in dolphin-hud-ui dolphin-hud-ffmpeg LICENSE.ffmpeg-gpl; do
    if [ -e "${INSTALL_DIR}/${legacy}" ]; then
        echo "[*] Removing legacy v0.1.0 artifact: ${INSTALL_DIR}/${legacy}"
        rm -f "${INSTALL_DIR}/${legacy}"
    fi
done
rm -f "${BIN_DIR}/dolphin-hud-ui"

path_contains_dir() {
    local target="${1%/}"
    [ -n "$target" ] || return 1
    local -a entries=()
    local entry
    IFS=':' read -r -a entries <<< "${PATH:-}"
    for entry in "${entries[@]}"; do
        if [ "${entry%/}" = "${target}" ]; then
            return 0
        fi
    done
    return 1
}

ln -sfn "${INSTALL_DIR}/dolphin-hud" "${BIN_DIR}/dolphin-hud"

sed "s|@DOLPHIN_HUD_LIB_PATH@|${INSTALL_DIR}/libdolphin_hud.so|g" \
    "${PROJECT_DIR}/manifest/VkLayer_dolphin_hud_overlay.json.in" \
    > "${VULKAN_LAYER_DIR}/VkLayer_dolphin_hud_overlay.json"

if ! path_contains_dir "$BIN_DIR"; then
    echo "[!] Note: ${BIN_DIR} is not currently in your PATH."
    echo "[!]       Add it to PATH or launch games with: ${BIN_DIR}/dolphin-hud %command%"
fi

echo "[✓] Installed cleanly (zero sudo, zero root daemons):"
echo "    - Layer Library   : ${INSTALL_DIR}/libdolphin_hud.so"
echo "    - CLI & Doctor    : ${INSTALL_DIR}/dolphin-hud (symlinked at ${BIN_DIR}/dolphin-hud)"
echo "    - Vulkan Manifest : ${VULKAN_LAYER_DIR}/VkLayer_dolphin_hud_overlay.json"
echo "    - Diagnostics     : dolphin-hud doctor"
echo "    - Launch (Full)   : dolphin-hud %command%   (Vulkan/OpenGL + full input isolation)"
echo "    - Launch (Off)    : DOLPHIN_HUD=0 dolphin-hud %command%   (zero-injection passthrough)"
echo "    - Launch (Layer)  : DOLPHIN_HUD=1 %command%    (Vulkan implicit layer, passive fallback)"
echo "    - Uninstall       : ${INSTALL_DIR}/uninstall.sh"
