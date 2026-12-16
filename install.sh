#!/usr/bin/env bash
set -euo pipefail

REPO_OWNER="budicuy"
REPO_NAME="dolphin-hud"
RELEASE_URL="${DOLPHIN_HUD_RELEASE_URL:-https://github.com/${REPO_OWNER}/${REPO_NAME}/releases/latest/download/dolphin-hud-linux-x86_64.tar.gz}"
RELEASE_SHA_URL="${DOLPHIN_HUD_RELEASE_SHA_URL:-${RELEASE_URL}.sha256}"

LIB_DIR="$HOME/.local/lib/dolphin-hud"
BIN_DIR="$HOME/.local/bin"
VULKAN_LAYER_DIR="$HOME/.local/share/vulkan/implicit_layer.d"
FONT_DIR="$HOME/.local/share/dolphin-hud/fonts"

echo "=================================================================="
echo "  Dolphin HUD — 1-Command Installer for Linux (Vulkan & OpenGL)"
echo "=================================================================="

# Verify required core host utilities
for tool in curl tar; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "[!] ERROR: Required utility '$tool' is not installed." >&2
        exit 1
    fi
done
if ! command -v sha256sum >/dev/null 2>&1 && ! command -v shasum >/dev/null 2>&1; then
    echo "[!] ERROR: Neither 'sha256sum' nor 'shasum' is available for checksum verification." >&2
    exit 1
fi

FORCE_OPT=0
for arg in "$@"; do
    case "$arg" in
        --yes|-y) FORCE_OPT=1 ;;
    esac
done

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
    elif command -v shasum >/dev/null 2>&1; then
        actual_hash="$(shasum -a 256 "$target_file" | awk '{print $1}')"
    fi
    if [ "$expected_hash" != "$actual_hash" ]; then
        echo "[!] Security Error: Cryptographic SHA256 checksum verification failed!" >&2
        echo "    File    : $target_file" >&2
        echo "    Expected: $expected_hash" >&2
        echo "    Actual  : $actual_hash" >&2
        return 1
    fi
    echo "[✓] Cryptographic SHA256 integrity verified ($expected_hash)."
    return 0
}

# 1. Download prebuilt release archive and SHA256 checksum strictly from GitHub Releases
echo "[*] Downloading portable prebuilt Dolphin HUD package from GitHub Releases..."
if ! curl -fL "$RELEASE_URL" -o "$TMP_DIR/dolphin-hud.tar.gz" 2>/dev/null; then
    echo "[!] ERROR: Failed to download release archive from:" >&2
    echo "    $RELEASE_URL" >&2
    echo "    Please check your network connection or repository releases." >&2
    exit 1
fi

if ! curl -fL "$RELEASE_SHA_URL" -o "$TMP_DIR/dolphin-hud.tar.gz.sha256" 2>/dev/null; then
    echo "[!] ERROR: Failed to download SHA256 checksum from:" >&2
    echo "    $RELEASE_SHA_URL" >&2
    exit 1
fi

verify_sha256 "$TMP_DIR/dolphin-hud.tar.gz" "$TMP_DIR/dolphin-hud.tar.gz.sha256"

mkdir -p "$LIB_DIR" "$BIN_DIR" "$VULKAN_LAYER_DIR" "$FONT_DIR"
rm -f "$BIN_DIR/dolphin_hud_test"

# 2. Extract portable binaries
echo "[*] Extracting portable binaries..."
tar -xzf "$TMP_DIR/dolphin-hud.tar.gz" -C "$TMP_DIR"
if [ ! -f "$TMP_DIR/libdolphin_hud.so" ]; then
    echo "[!] ERROR: Downloaded archive is corrupted or missing libdolphin_hud.so." >&2
    exit 1
fi

cp -f "$TMP_DIR/libdolphin_hud.so" "$LIB_DIR/libdolphin_hud.so"
chmod 755 "$LIB_DIR/libdolphin_hud.so"

if [ -f "$TMP_DIR/dolphin_hud_test" ]; then
    cp -f "$TMP_DIR/dolphin_hud_test" "$LIB_DIR/dolphin_hud_test"
    chmod 755 "$LIB_DIR/dolphin_hud_test"
fi

if [ -f "$TMP_DIR/dolphin_hud_recorder" ]; then
    cp -f "$TMP_DIR/dolphin_hud_recorder" "$BIN_DIR/dolphin_hud_recorder"
    cp -f "$TMP_DIR/dolphin_hud_recorder" "$LIB_DIR/dolphin_hud_recorder"
    chmod 755 "$BIN_DIR/dolphin_hud_recorder" "$LIB_DIR/dolphin_hud_recorder"
fi

if [ -f "$TMP_DIR/dolphin_hud_recorder_bin" ]; then
    cp -f "$TMP_DIR/dolphin_hud_recorder_bin" "$LIB_DIR/dolphin_hud_recorder_bin"
    cp -f "$TMP_DIR/dolphin_hud_recorder_bin" "$BIN_DIR/dolphin_hud_recorder_bin"
    chmod 755 "$BIN_DIR/dolphin_hud_recorder_bin" "$LIB_DIR/dolphin_hud_recorder_bin"
    echo "[✓] Installed single universal screen recorder daemon: $LIB_DIR/dolphin_hud_recorder_bin"
elif [ -f "./build/dolphin_hud_recorder_bin" ]; then
    cp -f "./build/dolphin_hud_recorder_bin" "$LIB_DIR/dolphin_hud_recorder_bin"
    cp -f "./build/dolphin_hud_recorder_bin" "$BIN_DIR/dolphin_hud_recorder_bin"
    chmod 755 "$BIN_DIR/dolphin_hud_recorder_bin" "$LIB_DIR/dolphin_hud_recorder_bin"
    echo "[✓] Installed local build of screen recorder daemon: $LIB_DIR/dolphin_hud_recorder_bin"
fi

if [ -f "$TMP_DIR/uninstall.sh" ]; then
    cp -f "$TMP_DIR/uninstall.sh" "$LIB_DIR/uninstall.sh"
    chmod 755 "$LIB_DIR/uninstall.sh"
fi

# 3. Install CLI wrapper script
if [ ! -f "$TMP_DIR/dolphin-hud" ]; then
    echo "[!] ERROR: Downloaded archive is corrupted or missing dolphin-hud wrapper." >&2
    exit 1
fi
cp -f "$TMP_DIR/dolphin-hud" "$BIN_DIR/dolphin-hud"
chmod 755 "$BIN_DIR/dolphin-hud"

# 4. Copy optional system fonts if available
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

# 5. Generate Vulkan Implicit Layer JSON manifest pointing to ~/.local/lib/dolphin-hud/libdolphin_hud.so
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

# 6. Hardware Telemetry Permissions (Optional RAPL CPU Wattage)
echo ""
echo "=================================================================="
echo "  Hardware Telemetry & Sensor Permissions Setup"
echo "=================================================================="
echo "Dolphin HUD works out-of-the-box (sudo-free) for FPS, Frametimes, GPU"
echo "sensors, CPU power estimation (TDP fallback), RAM usage/swap/PSI,"
echo "and in-game GUI/hotkeys on Wayland & X11."
echo "Only direct hardware RAPL energy counters require an optional udev rule."
echo ""
echo "Security Notice:"
echo "  Granting read access to RAPL CPU Wattage (GROUP=\"render\", MODE=\"0440\")"
echo "  allows local render-group apps to read exact CPU power counters"
echo "  (side-channel CVE-2020-8694 Platypus trade-off)."
echo "  What sudo does: creates /etc/udev/rules.d/99-dolphin-hud-rapl.rules (0440)"
echo "  and reloads udevadm rules. Without sudo, CPU Wattage automatically"
echo "  uses safe TDP + frequency estimation (never stuck at 0W)."
echo "=================================================================="

USER_CONFIRM=0
if [ "${FORCE_SETUP:-0}" = "1" ] || [ "$FORCE_OPT" -eq 1 ]; then
    USER_CONFIRM=1
elif [ -n "${CI:-}" ]; then
    USER_CONFIRM=0
elif [ -t 0 ]; then
    read -r -p "Proceed with optional sudo RAPL sensor setup? [y/N] " confirm || confirm="n"
    case "$confirm" in
        [yY][eE][sS]|[yY]) USER_CONFIRM=1 ;;
        *) echo "[*] Sudo hardware sensor setup skipped by user."; USER_CONFIRM=0 ;;
    esac
elif ( : < /dev/tty ) 2>/dev/null; then
    read -r -p "Proceed with optional sudo RAPL sensor setup? [y/N] " confirm < /dev/tty || confirm="n"
    case "$confirm" in
        [yY][eE][sS]|[yY]) USER_CONFIRM=1 ;;
        *) echo "[*] Sudo hardware sensor setup skipped by user."; USER_CONFIRM=0 ;;
    esac
else
    echo "[*] Non-interactive environment detected without TTY. Skipping sudo configuration."
    echo "    (Core overlay will install cleanly; to enable RAPL power sensor later, run: ~/.local/bin/dolphin-hud --setup)"
    USER_CONFIRM=0
fi

if [ "$USER_CONFIRM" -eq 1 ]; then
    if [ -x "$BIN_DIR/dolphin-hud" ]; then
        FORCE_SETUP=1 "$BIN_DIR/dolphin-hud" --setup || echo "[!] Sudo configuration incomplete. You can retry anytime via: ~/.local/bin/dolphin-hud --setup"
    fi
else
    echo ""
    echo "[!] Sudo configuration skipped."
    echo "    Core overlay, FPS, GPU sensors, RAM, and Hotkeys function 100% normally."
    echo "    To enable CPU Wattage later, run at any time:"
    echo "        ~/.local/bin/dolphin-hud --setup"
    echo ""
    if [ -x "$BIN_DIR/dolphin-hud" ]; then
        "$BIN_DIR/dolphin-hud" --status || true
    fi
fi

echo ""
echo "=================================================================="
echo "  Dolphin HUD Successfully Installed!"
echo "=================================================================="
echo "  - Overlay Library       : $LIB_DIR/libdolphin_hud.so"
echo "  - Vulkan Implicit Layer : $VULKAN_LAYER_DIR/VkLayer_DOLPHIN_HUD_overlay.json"
echo "  - OpenGL & CLI Wrapper  : $BIN_DIR/dolphin-hud"
if [ -f "$BIN_DIR/dolphin_hud_recorder" ]; then
echo "  - Screen Recorder Daemon: $BIN_DIR/dolphin_hud_recorder"
fi
echo ""
echo "  Quick Start:"
echo "  - Steam Launch Options  : DOLPHIN_HUD=1 %command%"
echo "  - Lutris / Heroic       : Add Environment Variable DOLPHIN_HUD=1"
echo "  - Terminal (Vulkan)     : DOLPHIN_HUD=1 ./your_game"
echo "  - Terminal (OpenGL)     : ~/.local/bin/dolphin-hud ./your_game"
echo "  - Open In-Game GUI      : Press [Insert] or [F12] in-game"
echo "  - Capture & Recording   : [F7] Record | [F8] Replay | [F10] Screenshot"
echo ""
echo "  Hardware Sensors & Permissions:"
echo "  - Check permission state: ~/.local/bin/dolphin-hud --status"
echo "  - Configure permissions : ~/.local/bin/dolphin-hud --setup"
echo "  - Uninstall Dolphin HUD      : ~/.local/bin/dolphin-hud --uninstall"
echo "=================================================================="
