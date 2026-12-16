#!/usr/bin/env bash
# scripts/install.sh - Developer Installer for Local Builds (Zero-Download / Offline)
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(dirname "$SCRIPT_DIR")"
BUILD_DIR="$PROJECT_DIR/build"

LIB_DIR="$HOME/.local/lib/dolphin-hud"
BIN_DIR="$HOME/.local/bin"
VULKAN_LAYER_DIR="$HOME/.local/share/vulkan/implicit_layer.d"
FONT_DIR="$HOME/.local/share/dolphin-hud/fonts"

echo "=================================================================="
echo "  Dolphin HUD — Local Developer Build Installer"
echo "=================================================================="

if [ ! -f "$BUILD_DIR/libdolphin_hud.so" ]; then
    echo "[!] ERROR: Local build not found at $BUILD_DIR/libdolphin_hud.so" >&2
    echo "    Please compile the project first via: ./scripts/build_clang.sh" >&2
    exit 1
fi

mkdir -p "$LIB_DIR" "$BIN_DIR" "$VULKAN_LAYER_DIR" "$FONT_DIR"
rm -f "$BIN_DIR/dolphin_hud_test"

echo "[*] Installing local build binaries..."
cp -f "$BUILD_DIR/libdolphin_hud.so" "$LIB_DIR/libdolphin_hud.so"
chmod 755 "$LIB_DIR/libdolphin_hud.so"

if [ -f "$BUILD_DIR/dolphin_hud_test" ]; then
    cp -f "$BUILD_DIR/dolphin_hud_test" "$LIB_DIR/dolphin_hud_test"
    chmod 755 "$LIB_DIR/dolphin_hud_test"
fi

if [ -f "$BUILD_DIR/dolphin_hud_recorder" ]; then
    cp -f "$BUILD_DIR/dolphin_hud_recorder" "$BIN_DIR/dolphin_hud_recorder"
    cp -f "$BUILD_DIR/dolphin_hud_recorder" "$LIB_DIR/dolphin_hud_recorder"
    chmod 755 "$BIN_DIR/dolphin_hud_recorder" "$LIB_DIR/dolphin_hud_recorder"
fi

if [ -f "$BUILD_DIR/dolphin_hud_recorder_bin" ]; then
    cp -f "$BUILD_DIR/dolphin_hud_recorder_bin" "$BIN_DIR/dolphin_hud_recorder_bin"
    cp -f "$BUILD_DIR/dolphin_hud_recorder_bin" "$LIB_DIR/dolphin_hud_recorder_bin"
    chmod 755 "$BIN_DIR/dolphin_hud_recorder_bin" "$LIB_DIR/dolphin_hud_recorder_bin"
fi

if [ -f "$SCRIPT_DIR/uninstall.sh" ]; then
    cp -f "$SCRIPT_DIR/uninstall.sh" "$LIB_DIR/uninstall.sh"
    chmod 755 "$LIB_DIR/uninstall.sh"
fi

sed "s|@DOLPHIN_HUD_LIB_PATH@|$LIB_DIR/libdolphin_hud.so|g" "$SCRIPT_DIR/dolphin-hud.in" > "$BIN_DIR/dolphin-hud"
chmod 755 "$BIN_DIR/dolphin-hud"

# Copy optional system fonts if available
for f in \
    /usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf \
    /usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf \
    /usr/share/fonts/dejavu-sans-mono-fonts/DejaVuSansMono-Bold.ttf \
    /usr/share/fonts/TTF/OpenSans-Bold.ttf \
    /usr/share/fonts/truetype/open-sans/OpenSans-Bold.ttf \
    /usr/share/fonts/Adwaita/AdwaitaMono-Bold.ttf \
    /usr/share/fonts/TTF/VeraMoBd.ttf \
    /usr/share/fonts/truetype/ttf-bitstream-vera/VeraMoBd.ttf; do
    if [ -f "$f" ]; then
        cp -f "$f" "$FONT_DIR/" 2>/dev/null || true
    fi
done

# Generate Vulkan Implicit Layer JSON manifest pointing to ~/.local/lib/dolphin-hud/libdolphin_hud.so
cat > "$VULKAN_LAYER_DIR/VkLayer_DOLPHIN_HUD_overlay.json" <<EOF
{
    "file_format_version": "1.2.1",
    "layer": {
        "name": "VK_LAYER_DOLPHIN_HUD_overlay",
        "type": "GLOBAL",
        "library_path": "$LIB_DIR/libdolphin_hud.so",
        "api_version": "1.3.0",
        "implementation_version": "1",
        "description": "Dolphin HUD Minimalist Performance Overlay Layer",
        "functions": {
            "vkNegotiateLoaderLayerInterfaceVersion": "vkNegotiateLoaderLayerInterfaceVersion",
            "vkGetInstanceProcAddr": "vkGetInstanceProcAddr",
            "vkGetDeviceProcAddr": "vkGetDeviceProcAddr"
        },
        "enable_environment": {
            "DOLPHIN_HUD": "1"
        },
        "disable_environment": {
            "DISABLE_DOLPHIN_HUD": "1"
        }
    }
}
EOF

echo "[✓] Local developer build installed successfully to $LIB_DIR and $BIN_DIR"
if [ -x "$BIN_DIR/dolphin-hud" ]; then
    "$BIN_DIR/dolphin-hud" --status || true
fi
