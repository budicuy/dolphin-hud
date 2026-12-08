#!/usr/bin/env bash
# scripts/uninstall.sh — Zero-sudo clean uninstaller
set -euo pipefail

echo "=================================================================="
echo "  Uninstalling Dolphin HUD (Zero-Sudo Clean Removal)..."
echo "=================================================================="

rm -rf "${HOME}/.local/share/dolphin-hud"
rm -f "${HOME}/.local/share/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json"
rm -f "${HOME}/.var/app/com.valvesoftware.Steam/data/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json"
rm -rf "${XDG_CONFIG_HOME:-${HOME}/.config}/dolphin-hud"
rm -rf "${HOME}/.config/dolphin-hud"

# Clean any user-bin shims explicitly without wildcards
rm -f "${HOME}/.local/bin/dolphin-hud" "${HOME}/.local/bin/dolphin-hud-ui"

if command -v flatpak >/dev/null 2>&1; then
    flatpak override --user --nofilesystem="${HOME}/.local/share/dolphin-hud" com.valvesoftware.Steam 2>/dev/null || true
fi

echo "[✓] Dolphin HUD removed cleanly from user space."
