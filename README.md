# Dolphin HUD — Pure-Rust In-Game Overlay for Linux (Vulkan & OpenGL)

Dolphin HUD is a **100% Pure-Rust**, **zero-`sudo`**, lightweight in-game performance overlay, live configurator, and video recorder for Linux Vulkan and OpenGL games (including Steam Proton / DXVK / VKD3D).

## Architecture (10 Workspace Crates)

- **`libdolphin_hud.so` (`dolphin-hud-layer`)**: Thin `cdylib` Vulkan Implicit Layer (`ash`, `VK_LAYER_DOLPHIN_HUD_overlay`) and runtime-loaded OpenGL (`glX` / `egl` via `dlsym(RTLD_NEXT)`) interceptor exporting only the exact 8 Vulkan/GLX/EGL entrypoints (`manifest/libdolphin_hud.version`), with **0 banned `DT_NEEDED` dependencies** (`libGL*`, `libX11*`, `libwayland-client*`, `libfontconfig*`, `libfreetype*`, `libxkbcommon*`, `libnvidia-ml*`, `libze_loader*`, `libstdc++`).
- **`dolphin-hud-ui` (`dolphin-hud-ui-bin` + `dolphin-hud-ui` + `dolphin-hud-ipc`)**: Headless Pure-Rust CPU UI daemon lazily launched inside the game's namespace (`DISABLE_DOLPHIN_HUD=1`, `LD_PRELOAD` stripped), rendering with embedded TTF fonts (`OpenSans-Bold.ttf` & `VeraMono-Bold.ttf`, no system `fontconfig`) into a dual-slot atomic `memfd` shared-memory ring (`SO_PEERCRED` Unix `SEQPACKET`, `DHUD` protocol).
- **31 Sudo-Free Sensors (`dolphin-hud-telemetry` + `dolphin-hud-core`)**: Reads `/proc`, `/sys`, `hwmon`, DRM sysfs, PCI, battery, NVMe/disk I/O, PSI memory pressure, and CPU wattage via world-readable `hwmon` / passive counters plus a Multi-Core DVFS & PL1/PL2 power model — **zero root privileges or `/etc/udev/rules.d/` required**.
- **Pure-Rust Input, Screenshots, Analytics & Recording (`dolphin-hud-input`, `dolphin-hud-screenshot`, `dolphin-hud-analytics`, `dolphin-hud-recorder`)**: `x11rb` X11/XWayland pointer & keyboard isolation, optional non-privileged keyboard/mouse `evdev` support on Wayland (`input` group), `png` + `miniz_oxide` Clean-Game vs With-HUD screenshots, symlink-safe (`O_NOFOLLOW`) CSV benchmark recording, and bundled `dolphin-hud-ffmpeg` gameplay recording/playback.

## Zero-Sudo Quick Start

### Install Latest Release

```bash
curl -fsSL https://raw.githubusercontent.com/budicuy/dolphin-hud/main/install.sh | bash
```

### Build & Install From Source (Rust Edition 2024)

```bash
./scripts/package_release.sh --install
```

### Game Launch Options

- **Steam / Proton (Vulkan):**
  ```text
  DOLPHIN_HUD=1 %command%
  ```
- **OpenGL (`LD_PRELOAD`):**
  ```bash
  DOLPHIN_HUD=1 LD_PRELOAD="$HOME/.local/share/dolphin-hud/libdolphin_hud.so" ./your_game
  ```

### Default Hotkeys (4 Customizable Keybinds)

| Key | Action |
|---|---|
| `F12` / `Insert` | Toggle In-Game Configurator Dashboard |
| `F11` | Toggle Minimalist HUD Visibility |
| `F9` | Start / Stop CSV Frametime Benchmark |
| `F10` | Capture PNG Screenshot (Clean Game or With HUD) |

### Uninstall

```bash
~/.local/share/dolphin-hud/uninstall.sh
```

## Verification & Quality Gates

```bash
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
./scripts/package_release.sh
env -u WAYLAND_DISPLAY -u DISPLAY ./scripts/test_vulkan_headless.sh
```
