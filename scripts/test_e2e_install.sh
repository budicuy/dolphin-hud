#!/usr/bin/env bash
# scripts/test_e2e_install.sh — Zero-Sudo Install, v0.1.0 Upgrade Cleanup, latest.json & Uninstall Lifecycle Test
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

echo "=========================================================="
echo "  Dolphin HUD v0.2.0 Zero-Sudo Install & Upgrade E2E Test"
echo "=========================================================="

TEST_HOME="$(mktemp -d /tmp/dolphin_hud_e2e_home.XXXXXX)"
export HOME="${TEST_HOME}"
export CI=1

cleanup() {
    rm -rf "${TEST_HOME}"
}
trap cleanup EXIT

# Seed dummy legacy v0.1.0 artifacts and user media directory before upgrade
mkdir -p "${TEST_HOME}/.local/share/dolphin-hud" "${TEST_HOME}/Videos/DolphinHUD"
touch "${TEST_HOME}/.local/share/dolphin-hud/dolphin-hud-ui"
touch "${TEST_HOME}/.local/share/dolphin-hud/dolphin-hud-ffmpeg"
touch "${TEST_HOME}/.local/share/dolphin-hud/LICENSE.ffmpeg-gpl"
touch "${TEST_HOME}/Videos/DolphinHUD/keep_me.mp4"

echo "[1/5] Testing root install.sh upgrade over v0.1.0 (tarball + SHA256 + legacy cleanup)..."
(cd "${ROOT_DIR}" && ./install.sh < /dev/null)

test -x "${TEST_HOME}/.local/share/dolphin-hud/libdolphin_hud.so" || { echo "FAIL: libdolphin_hud.so missing"; exit 1; }
test -x "${TEST_HOME}/.local/share/dolphin-hud/dolphin-hud" || { echo "FAIL: dolphin-hud missing"; exit 1; }
test -x "${TEST_HOME}/.local/share/dolphin-hud/uninstall.sh" || { echo "FAIL: uninstall.sh missing"; exit 1; }
test -L "${TEST_HOME}/.local/bin/dolphin-hud" || { echo "FAIL: ~/.local/bin/dolphin-hud symlink missing"; exit 1; }
test -f "${TEST_HOME}/.local/share/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json" || { echo "FAIL: Vulkan manifest missing"; exit 1; }
grep -q "${TEST_HOME}/.local/share/dolphin-hud/libdolphin_hud.so" "${TEST_HOME}/.local/share/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json"

# Verify legacy v0.1.0 binaries were cleaned up while user media stayed intact
test ! -e "${TEST_HOME}/.local/share/dolphin-hud/dolphin-hud-ui" || { echo "FAIL: legacy dolphin-hud-ui not removed"; exit 1; }
test ! -e "${TEST_HOME}/.local/share/dolphin-hud/dolphin-hud-ffmpeg" || { echo "FAIL: legacy dolphin-hud-ffmpeg not removed"; exit 1; }
test ! -e "${TEST_HOME}/.local/share/dolphin-hud/LICENSE.ffmpeg-gpl" || { echo "FAIL: legacy LICENSE.ffmpeg-gpl not removed"; exit 1; }
test -f "${TEST_HOME}/Videos/DolphinHUD/keep_me.mp4" || { echo "FAIL: user media directory was touched!"; exit 1; }

echo "[2/5] Verifying dist/latest.json manifest..."
LATEST_JSON="${ROOT_DIR}/dist/latest.json"
if [ -f "$LATEST_JSON" ]; then
    grep -q '"version":' "$LATEST_JSON" || { echo "FAIL: latest.json missing version"; exit 1; }
    grep -q '"download_url":' "$LATEST_JSON" || { echo "FAIL: latest.json missing download_url"; exit 1; }
    grep -q '"sha256":' "$LATEST_JSON" || { echo "FAIL: latest.json missing sha256"; exit 1; }
    grep -q '"size_bytes":' "$LATEST_JSON" || { echo "FAIL: latest.json missing size_bytes"; exit 1; }
    if command -v python3 >/dev/null 2>&1; then
        python3 -m json.tool "$LATEST_JSON" >/dev/null
    fi
fi

echo "[3/5] Verifying tampered SHA256 rejection..."
BAD_HASH_FILE="$(mktemp /tmp/dolphin_hud_bad_hash.XXXXXX)"
echo "0000000000000000000000000000000000000000000000000000000000000000  dolphin-hud.tar.gz" > "$BAD_HASH_FILE"
SECURITY_FAILED=0
(cd "${ROOT_DIR}" && DOLPHIN_HUD_RELEASE_SHA_URL="file://${BAD_HASH_FILE}" ./install.sh < /dev/null >/dev/null 2>&1) || SECURITY_FAILED=1
rm -f "$BAD_HASH_FILE"
if [ "$SECURITY_FAILED" -ne 1 ]; then
    echo "FAIL: install.sh did not abort on invalid SHA256 checksum!"
    exit 1
fi

echo "[4/5] Testing local developer installer (scripts/install.sh)..."
rm -rf "${TEST_HOME}/.local"
(cd "${ROOT_DIR}" && ./scripts/install.sh >/dev/null)
test -x "${TEST_HOME}/.local/share/dolphin-hud/libdolphin_hud.so" || { echo "FAIL: dev libdolphin_hud.so missing"; exit 1; }
test -x "${TEST_HOME}/.local/share/dolphin-hud/dolphin-hud" || { echo "FAIL: dev dolphin-hud missing"; exit 1; }
test -L "${TEST_HOME}/.local/bin/dolphin-hud" || { echo "FAIL: dev ~/.local/bin/dolphin-hud symlink missing"; exit 1; }
grep -q "${TEST_HOME}/.local/share/dolphin-hud/libdolphin_hud.so" "${TEST_HOME}/.local/share/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json"
if grep -q "/target/release/" "${TEST_HOME}/.local/share/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json"; then
    echo "FAIL: Vulkan manifest leaked build directory path!"
    exit 1
fi

WRAP_OUT="$("${TEST_HOME}/.local/bin/dolphin-hud" -- /bin/sh -c 'printf "%s|%s" "${DOLPHIN_HUD:-}" "${LD_PRELOAD:-}"')"
if [ "${WRAP_OUT}" != "1|${TEST_HOME}/.local/share/dolphin-hud/libdolphin_hud.so" ]; then
    echo "FAIL: dolphin-hud -- wrapper env mismatch: ${WRAP_OUT}"
    exit 1
fi

echo "[5/5] Running uninstall.sh and verifying zero residue..."
"${TEST_HOME}/.local/share/dolphin-hud/uninstall.sh" >/dev/null
test ! -d "${TEST_HOME}/.local/share/dolphin-hud" || { echo "FAIL: install dir residue remains"; exit 1; }
test ! -L "${TEST_HOME}/.local/bin/dolphin-hud" || { echo "FAIL: dolphin-hud symlink residue remains"; exit 1; }
test ! -f "${TEST_HOME}/.local/share/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json" || { echo "FAIL: layer manifest residue remains"; exit 1; }
test -f "${TEST_HOME}/Videos/DolphinHUD/keep_me.mp4" || { echo "FAIL: uninstall touched user media directory!"; exit 1; }

echo "=========================================================="
echo "  [✓] Zero-Sudo Install, Upgrade & Uninstall E2E PASSED!"
echo "=========================================================="
