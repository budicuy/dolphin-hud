#!/usr/bin/env bash
# scripts/package_release.sh — Builds, verifies #![no_std] ABI gates, and packages portable release tarball + latest.json
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(dirname "$SCRIPT_DIR")"
RELEASE_DIR="${PROJECT_DIR}/target/release"
DIST_DIR="${PROJECT_DIR}/dist"
STAGE_DIR="${PROJECT_DIR}/target/package_stage"
REPO_OWNER="budicuy"
REPO_NAME="dolphin-hud"
TARBALL_NAME="dolphin-hud-linux-x86_64.tar.gz"

VERSION="$(awk -F'"' '/^version = "/ { print $2; exit }' "${PROJECT_DIR}/Cargo.toml")"
if [ -z "$VERSION" ]; then
    echo "[!] ERROR: Could not read workspace version from Cargo.toml" >&2
    exit 1
fi

"${SCRIPT_DIR}/build_rust_release.sh"

STRIP_BIN="$(command -v llvm-strip || command -v strip || true)"
if [ -n "$STRIP_BIN" ]; then
    "$STRIP_BIN" --strip-unneeded "${RELEASE_DIR}/libdolphin_hud.so" "${RELEASE_DIR}/dolphin-hud"
fi

"${SCRIPT_DIR}/verify_rust_abi.sh" \
    "${RELEASE_DIR}/libdolphin_hud.so" \
    "${RELEASE_DIR}/dolphin-hud"

rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR" "$DIST_DIR"

cp -f "${RELEASE_DIR}/libdolphin_hud.so" "${STAGE_DIR}/libdolphin_hud.so"
cp -f "${RELEASE_DIR}/dolphin-hud" "${STAGE_DIR}/dolphin-hud"
cp -f "${PROJECT_DIR}/manifest/VkLayer_dolphin_hud_overlay.json.in" "${STAGE_DIR}/VkLayer_dolphin_hud_overlay.json.in"
cp -f "${SCRIPT_DIR}/uninstall.sh" "${STAGE_DIR}/uninstall.sh"
chmod 755 "${STAGE_DIR}/libdolphin_hud.so" "${STAGE_DIR}/dolphin-hud" "${STAGE_DIR}/uninstall.sh"

TARBALL_PATH="${DIST_DIR}/${TARBALL_NAME}"
tar -czf "${TARBALL_PATH}" -C "$STAGE_DIR" \
    libdolphin_hud.so dolphin-hud VkLayer_dolphin_hud_overlay.json.in uninstall.sh
(
    cd "$DIST_DIR"
    sha256sum "${TARBALL_NAME}" > "${TARBALL_NAME}.sha256"
)

SHA256_HASH="$(awk '{print $1}' "${TARBALL_PATH}.sha256")"
SIZE_BYTES="$(wc -c < "${TARBALL_PATH}" | tr -d '[:space:]')"
DOWNLOAD_URL="https://github.com/${REPO_OWNER}/${REPO_NAME}/releases/download/v${VERSION}/${TARBALL_NAME}"

cat > "${DIST_DIR}/latest.json" <<EOF
{
  "version": "${VERSION}",
  "download_url": "${DOWNLOAD_URL}",
  "sha256": "${SHA256_HASH}",
  "size_bytes": ${SIZE_BYTES}
}
EOF

echo "[✓] Packaged portable release archive : ${TARBALL_PATH} (${SIZE_BYTES} bytes)"
echo "[✓] Generated SHA-256 checksum       : ${TARBALL_PATH}.sha256"
echo "[✓] Generated auto-updater manifest  : ${DIST_DIR}/latest.json (v${VERSION})"

if [ "${1:-}" = "--install" ] || [ "${DOLPHIN_HUD_INSTALL_AFTER_PACKAGE:-0}" = "1" ]; then
    bash "${SCRIPT_DIR}/install.sh"
fi
