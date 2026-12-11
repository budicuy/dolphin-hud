#!/usr/bin/env bash
# install.sh — 1-Command Zero-Sudo Portable Installer for Dolphin HUD v0.2.0 (Pure-Rust #![no_std])
set -euo pipefail

REPO_OWNER="budicuy"
REPO_NAME="dolphin-hud"
RELEASE_URL="${DOLPHIN_HUD_RELEASE_URL:-https://github.com/${REPO_OWNER}/${REPO_NAME}/releases/latest/download/dolphin-hud-linux-x86_64.tar.gz}"
RELEASE_SHA_URL="${DOLPHIN_HUD_RELEASE_SHA_URL:-${RELEASE_URL}.sha256}"

INSTALL_DIR="${DOLPHIN_HUD_INSTALL_DIR:-${HOME}/.local/share/dolphin-hud}"
BIN_DIR="${HOME}/.local/bin"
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
for required in libdolphin_hud.so dolphin-hud VkLayer_dolphin_hud_overlay.json.in; do
    if [ ! -f "${TMP_DIR}/${required}" ]; then
        echo "[!] ERROR: Release archive missing ${required}." >&2
        exit 1
    fi
done

mkdir -p "$INSTALL_DIR" "$BIN_DIR" "$VULKAN_LAYER_DIR"
cp -f "${TMP_DIR}/libdolphin_hud.so" "${INSTALL_DIR}/libdolphin_hud.so"
cp -f "${TMP_DIR}/dolphin-hud" "${INSTALL_DIR}/dolphin-hud"
chmod 755 "${INSTALL_DIR}/libdolphin_hud.so" "${INSTALL_DIR}/dolphin-hud"

if [ -f "${TMP_DIR}/uninstall.sh" ]; then
    cp -f "${TMP_DIR}/uninstall.sh" "${INSTALL_DIR}/uninstall.sh"
    chmod 755 "${INSTALL_DIR}/uninstall.sh"
fi

# Clean up legacy v0.1.0 artifacts on upgrade without touching user media directories
for legacy in dolphin-hud-ui dolphin-hud-ffmpeg LICENSE.ffmpeg-gpl; do
    if [ -e "${INSTALL_DIR}/${legacy}" ]; then
        echo "[*] Cleaning up legacy v0.1.0 artifact: ${INSTALL_DIR}/${legacy}"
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
    "${TMP_DIR}/VkLayer_dolphin_hud_overlay.json.in" \
    > "${VULKAN_LAYER_DIR}/VkLayer_dolphin_hud_overlay.json"

if ! path_contains_dir "$BIN_DIR"; then
    echo "[!] Note: ${BIN_DIR} is not currently in your PATH."
    echo "[!]       Add it to PATH or launch games with: ${BIN_DIR}/dolphin-hud %command%"
fi

echo ""
echo "=================================================================="
echo "  Dolphin HUD Installed Cleanly (Zero-Sudo)"
echo "=================================================================="
echo "  - Overlay Library       : ${INSTALL_DIR}/libdolphin_hud.so"
echo "  - CLI & Doctor          : ${INSTALL_DIR}/dolphin-hud"
echo "  - CLI Symlink           : ${BIN_DIR}/dolphin-hud"
echo "  - Vulkan Implicit Layer : ${VULKAN_LAYER_DIR}/VkLayer_dolphin_hud_overlay.json"
echo "  - Uninstall             : ${INSTALL_DIR}/uninstall.sh"
echo ""
echo "  Quick Start:"
echo "  - System Diagnostics    : dolphin-hud doctor"
echo "  - Launch (Universal)    : dolphin-hud %command%   (Vulkan/OpenGL + full input isolation)"
echo "  - Launch (Disable/Off)  : DOLPHIN_HUD=0 dolphin-hud %command%   (zero-injection passthrough)"
echo "  - Launch (Vulkan Layer) : DOLPHIN_HUD=1 %command%   (Vulkan implicit layer, passive fallback)"
echo "=================================================================="
