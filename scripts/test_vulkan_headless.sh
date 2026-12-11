#!/usr/bin/env bash
# scripts/test_vulkan_headless.sh — Real Vulkan Swapchain Hook (Lavapipe 120 frames) & CLI Doctor JSON Check
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
RELEASE_DIR="${ROOT_DIR}/target/release"

echo "=========================================================="
echo "  Dolphin HUD v0.2.0 Vulkan Headless Verification (vkcube)"
echo "=========================================================="

if ! command -v vkcube >/dev/null 2>&1; then
    echo "[!] vkcube command not found. Please install vulkan-tools." >&2
    exit 1
fi

for bin in "${RELEASE_DIR}/libdolphin_hud.so" "${RELEASE_DIR}/dolphin-hud"; do
    if [ ! -f "$bin" ]; then
        echo "[!] Missing release binary: $bin (run ./scripts/build_rust_release.sh)" >&2
        exit 1
    fi
done

LVP_CANDIDATES=(
    "/usr/share/vulkan/icd.d/lvp_icd.x86_64.json"
    "/usr/share/vulkan/icd.d/lvp_icd.json"
    "/usr/local/share/vulkan/icd.d/lvp_icd.x86_64.json"
)
LVP_JSON=""
for cand in "${LVP_CANDIDATES[@]}"; do
    if [ -f "$cand" ]; then
        LVP_JSON="$cand"
        break
    fi
done

if [ -z "${VK_DRIVER_FILES:-}" ] && [ -n "$LVP_JSON" ] && [ -z "${WAYLAND_DISPLAY:-}" ] && [ -z "${DISPLAY:-}" ]; then
    echo "[*] Headless environment: using Mesa Lavapipe CPU rasterizer (${LVP_JSON})"
    export VK_DRIVER_FILES="$LVP_JSON"
fi

TMP_LAYER_DIR="$(mktemp -d /tmp/dolphin_hud_vk_layer.XXXXXX)"
trap 'rm -rf "$TMP_LAYER_DIR"' EXIT

sed "s|@DOLPHIN_HUD_LIB_PATH@|${RELEASE_DIR}/libdolphin_hud.so|g" \
    "${ROOT_DIR}/manifest/VkLayer_dolphin_hud_overlay.json.in" \
    > "${TMP_LAYER_DIR}/VkLayer_dolphin_hud_overlay.json"

export VK_LAYER_PATH="$TMP_LAYER_DIR"
export VK_INSTANCE_LAYERS="VK_LAYER_DOLPHIN_HUD_overlay"
export DOLPHIN_HUD=1

FRAME_COUNT=120
RUN_CMD=(vkcube --c "${FRAME_COUNT}")
if command -v timeout >/dev/null 2>&1; then
    RUN_CMD=(timeout --kill-after=5 30 vkcube --c "${FRAME_COUNT}")
fi

echo "[*] Running vkcube --c ${FRAME_COUNT} under #![no_std] libdolphin_hud.so..."
if [ -z "${WAYLAND_DISPLAY:-}" ] && [ -z "${DISPLAY:-}" ]; then
    if ! command -v xvfb-run >/dev/null 2>&1; then
        echo "[!] No DISPLAY / WAYLAND_DISPLAY and xvfb-run not found." >&2
        exit 1
    fi
    xvfb-run -a "${RUN_CMD[@]}"
else
    "${RUN_CMD[@]}"
fi

echo "[*] Running dolphin-hud doctor --json schema check..."
DOCTOR_JSON="$("${RELEASE_DIR}/dolphin-hud" doctor --json || true)"
if [ -z "$DOCTOR_JSON" ]; then
    echo "[!] ERROR: dolphin-hud doctor --json produced empty output" >&2
    exit 1
fi
printf '%s\n' "$DOCTOR_JSON" | grep -q '"schema_version":1' || { echo "[!] ERROR: Missing schema_version in doctor JSON" >&2; exit 1; }
printf '%s\n' "$DOCTOR_JSON" | grep -q '"summary":{' || { echo "[!] ERROR: Missing summary in doctor JSON" >&2; exit 1; }
printf '%s\n' "$DOCTOR_JSON" | grep -q '"checks":\[' || { echo "[!] ERROR: Missing checks array in doctor JSON" >&2; exit 1; }
if command -v python3 >/dev/null 2>&1; then
    printf '%s' "$DOCTOR_JSON" | python3 -m json.tool >/dev/null
fi

echo "=========================================================="
echo "  [✓] Headless Vulkan 120-frame hook & doctor --json OK!"
echo "=========================================================="
