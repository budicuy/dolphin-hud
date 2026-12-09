#!/usr/bin/env bash
# scripts/uninstall.sh — Zero-sudo clean uninstaller
set -euo pipefail

INSTALL_DIR="${DOLPHIN_HUD_INSTALL_DIR:-${HOME}/.local/share/dolphin-hud}"
BIN_LINK="${HOME}/.local/bin/dolphin-hud"

echo "=================================================================="
echo "  Uninstalling Dolphin HUD (Zero-Sudo Clean Removal)..."
echo "=================================================================="

rm -rf "${INSTALL_DIR}"
rm -f "${HOME}/.local/share/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json"
rm -f "${HOME}/.var/app/com.valvesoftware.Steam/data/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json"
rm -rf "${XDG_CONFIG_HOME:-${HOME}/.config}/dolphin-hud"
rm -rf "${HOME}/.config/dolphin-hud"

# Remove ~/.local/bin/dolphin-hud only if it points to dolphin-hud
if [ -L "${BIN_LINK}" ]; then
    LINK_TARGET="$(readlink "${BIN_LINK}" || true)"
    case "${LINK_TARGET}" in
        *dolphin-hud*)
            rm -f "${BIN_LINK}"
            ;;
    esac
fi
rm -f "${HOME}/.local/bin/dolphin-hud-ui"

if command -v flatpak >/dev/null 2>&1; then
    flatpak override --user --nofilesystem="${INSTALL_DIR}" com.valvesoftware.Steam 2>/dev/null || true
fi

echo "[✓] Dolphin HUD removed cleanly from user space."
