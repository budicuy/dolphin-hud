#!/usr/bin/env bash
# install.sh — 1-Command Zero-Sudo Portable Installer for Dolphin HUD (Pure-Rust)
set -euo pipefail

REPO_OWNER="budicuy"
REPO_NAME="dolphin-hud"
RELEASE_URL="${DOLPHIN_HUD_RELEASE_URL:-https://github.com/${REPO_OWNER}/${REPO_NAME}/releases/latest/download/dolphin-hud-linux-x86_64.tar.gz}"
RELEASE_SHA_URL="${DOLPHIN_HUD_RELEASE_SHA_URL:-${RELEASE_URL}.sha256}"

INSTALL_DIR="${HOME}/.local/share/dolphin-hud"
VULKAN_LAYER_DIR="${HOME}/.local/share/vulkan/implicit_layer.d"

echo "=================================================================="
echo "  Dolphin HUD — 1-Command Zero-Sudo Installer (Vulkan & OpenGL)"
echo "=================================================================="

for tool in curl tar; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "[!] ERROR: Required utility '$tool' is not installed." >&2
        exit 1
    fi
done
if ! command -v sha256sum >/dev/null 2>&1 && ! command -v shasum >/dev/null 2>&1; then
    echo "[!] ERROR: Neither 'sha256sum' nor 'shasum' is available." >&2
    exit 1
fi

TMP_DIR="$(mktemp -d /tmp/dolphin-hud-install.XXXXXX)"
trap 'rm -rf "$TMP_DIR"' EXIT

verify_sha256() {
    local target_file="$1"
    local sha_file="$2"
    local expected_hash actual_hash
    expected_hash="$(grep -oE '[a-fA-F0-9]{64}' "$sha_file" 2>/dev/null | head -n 1 | tr '[:upper:]' '[:lower:]' || true)"
    if [ -z "$expected_hash" ]; then
        echo "[!] ERROR: Checksum hash not found in $sha_file" >&2
        return 1
    fi
    if command -v sha256sum >/dev/null 2>&1; then
        actual_hash="$(sha256sum "$target_file" | awk '{print $1}')"
    else
        actual_hash="$(shasum -a 256 "$target_file" | awk '{print $1}')"
    fi
    if [ "$expected_hash" != "$actual_hash" ]; then
        echo "[!] Security Error: Cryptographic SHA256 checksum verification failed!" >&2
        return 1
    fi
    echo "[✓] Cryptographic SHA256 integrity verified ($expected_hash)."
}

echo "[*] Downloading portable prebuilt Dolphin HUD package..."
curl -fL "$RELEASE_URL" -o "${TMP_DIR}/dolphin-hud.tar.gz"
curl -fL "$RELEASE_SHA_URL" -o "${TMP_DIR}/dolphin-hud.tar.gz.sha256"
verify_sha256 "${TMP_DIR}/dolphin-hud.tar.gz" "${TMP_DIR}/dolphin-hud.tar.gz.sha256"

tar -xzf "${TMP_DIR}/dolphin-hud.tar.gz" -C "$TMP_DIR"
for required in libdolphin_hud.so dolphin-hud-ui dolphin-hud-ffmpeg VkLayer_dolphin_hud_overlay.json.in; do
    if [ ! -f "${TMP_DIR}/${required}" ]; then
        echo "[!] ERROR: Release archive missing ${required}." >&2
        exit 1
    fi
done

mkdir -p "$INSTALL_DIR" "$VULKAN_LAYER_DIR"
cp -f "${TMP_DIR}/libdolphin_hud.so" "${INSTALL_DIR}/libdolphin_hud.so"
cp -f "${TMP_DIR}/dolphin-hud-ui" "${INSTALL_DIR}/dolphin-hud-ui"
cp -f "${TMP_DIR}/dolphin-hud-ffmpeg" "${INSTALL_DIR}/dolphin-hud-ffmpeg"
chmod 755 "${INSTALL_DIR}/libdolphin_hud.so" "${INSTALL_DIR}/dolphin-hud-ui" "${INSTALL_DIR}/dolphin-hud-ffmpeg"

if [ -f "${TMP_DIR}/LICENSE.ffmpeg-gpl" ]; then
    cp -f "${TMP_DIR}/LICENSE.ffmpeg-gpl" "${INSTALL_DIR}/LICENSE.ffmpeg-gpl"
fi

if [ -f "${TMP_DIR}/uninstall.sh" ]; then
    cp -f "${TMP_DIR}/uninstall.sh" "${INSTALL_DIR}/uninstall.sh"
    chmod 755 "${INSTALL_DIR}/uninstall.sh"
fi

sed "s|@DOLPHIN_HUD_LIB_PATH@|${INSTALL_DIR}/libdolphin_hud.so|g" \
    "${TMP_DIR}/VkLayer_dolphin_hud_overlay.json.in" \
    > "${VULKAN_LAYER_DIR}/VkLayer_dolphin_hud_overlay.json"

echo ""
echo "=================================================================="
echo "  Dolphin HUD Installed Cleanly (Zero-Sudo)"
echo "=================================================================="
echo "  - Overlay Library       : ${INSTALL_DIR}/libdolphin_hud.so"
echo "  - CPU UI Daemon         : ${INSTALL_DIR}/dolphin-hud-ui"
echo "  - Bundled FFmpeg        : ${INSTALL_DIR}/dolphin-hud-ffmpeg"
echo "  - Vulkan Implicit Layer : ${VULKAN_LAYER_DIR}/VkLayer_dolphin_hud_overlay.json"
echo "  - Uninstall             : ${INSTALL_DIR}/uninstall.sh"
echo ""
echo "  Quick Start:"
echo "  - Steam Launch Options  : DOLPHIN_HUD=1 %command%"
echo "  - OpenGL (LD_PRELOAD)   : DOLPHIN_HUD=1 LD_PRELOAD=${INSTALL_DIR}/libdolphin_hud.so ./your_game"
echo "=================================================================="
