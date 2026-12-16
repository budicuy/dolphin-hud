<p align="center">
  <strong>🇺🇸 English</strong> · <a href="README.id.md">🇮🇩 Bahasa Indonesia</a>
</p>

<p align="center">
  <a href="https://github.com/budicuy/dolphin-hud/actions/workflows/ci.yml"><img src="https://github.com/budicuy/dolphin-hud/actions/workflows/ci.yml/badge.svg" alt="CI Build & Release" /></a>
  <a href="https://github.com/budicuy/dolphin-hud/releases"><img src="https://img.shields.io/github/v/release/budicuy/dolphin-hud?include_prereleases&label=release&color=f33ce9" alt="Latest Release" /></a>
  <a href="CMakeLists.txt"><img src="https://img.shields.io/badge/C%2B%2B-26-7c3aed?logo=c%2B%2B&logoColor=white" alt="C++26" /></a>
  <a href="src/"><img src="https://img.shields.io/badge/API-Vulkan%20%7C%20OpenGL-2563eb" alt="Vulkan & OpenGL" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/budicuy/dolphin-hud?color=22c55e" alt="MIT License" /></a>
</p>

# Dolphin HUD

Dolphin HUD is a lightweight, zero-sudo Linux gaming performance overlay and live in-game configurator written in ISO C++26. Built for Vulkan, OpenGL, and Wine/Proton games, it lets you monitor 31 hardware sensors and customize the HUD directly in-game without editing config files.

| Performance Overlay | In-Game Configuration | Advance 31-Sensor Stack |
| :---: | :---: | :---: |
| ![Overlay Preview](preview/preview.png) | ![GUI Menu](preview/menu-ui.png) | ![Advance HUD](preview/advance-hud.png) |

## Installation

### System Requirements

- 64-bit (`x86_64`) Linux with `glibc >= 2.35` (Arch, Ubuntu 22.04+, Debian 12+, Fedora, SteamOS)
- Wayland (with XWayland) or X11 desktop session
- Vulkan 1.3 or OpenGL (NVIDIA, AMD, Intel)

### Quick Install

```sh
curl -fsSL https://raw.githubusercontent.com/budicuy/dolphin-hud/main/install.sh | bash
```

Prefer a manual install? Download `dolphin-hud-linux-x86_64.tar.gz` (~973 KB) and its `.sha256` checksum from [GitHub Releases](https://github.com/budicuy/dolphin-hud/releases).

### Diagnostics & Uninstall

```sh
~/.local/bin/dolphin-hud --doctor     # Verify library, Vulkan layer & sensors
~/.local/bin/dolphin-hud --setup      # Optional: enable direct RAPL CPU Wattage (udev 0440)
~/.local/bin/dolphin-hud --uninstall  # Remove Dolphin HUD cleanly
```

## Usage

- **Steam (Proton & Native — Recommended):** Right-click game → **Properties** → **Launch Options**:
  ```sh
  ~/.local/bin/dolphin-hud %command%
  ```
- **Terminal / Native / Wine:**
  ```sh
  ~/.local/bin/dolphin-hud ./your_game
  ```
- **Lutris / Heroic / Custom Launchers:** Set `DOLPHIN_HUD=1` (and `LD_PRELOAD=$HOME/.local/lib/dolphin-hud/libdolphin_hud.so` for full in-game mouse/keyboard isolation).
- **Disable per game:** `DOLPHIN_HUD=0`

## Shortcuts & Features

| Default Shortcut | Action |
| :--- | :--- |
| **`Insert`** | Open / close the in-game configuration menu |
| **`Alt + Insert`** | Toggle HUD visibility without opening the menu |
| **`ESC`** | Close menu (or cancel active text input / keybind capture) |

- **31 Live Hardware Sensors:** FPS, AVG, P99 `1% Low`, P99.9 `0.1% Low`, Frametime + Mini Graph, NVIDIA (NVML + Optimus `D3cold`-safe), AMD (`amdgpu`/DRM + Ryzen `Tdie`), Intel (Level Zero + DRM), All-Core CPU Load/Clock, 3-Tier Sudo-Free CPU Wattage, RAM/Game VmRSS/Swap/PSI, Disk I/O & NVMe Temp, Network Speed, Render API (`VULKAN`/`DX12`/`DX11`/`DX9`/`OPENGL`), and Battery.
- **Live Customization:** 4 presets (`Minimal`, `Standard`, `Advance`, `Custom`), 5 embedded fonts (`Open Sans`, `JetBrains Mono`, `Fira Code`, `Poppins`, `Quicksand`), custom HUD background color, `0%–100%` capsule rounding, custom border color & thickness, and 14-metric Smart Color Alerts.
- **Zero-Sudo Input Isolation:** In-process `LD_PRELOAD` X11/XI2 + cross-process `WINEPREFIX` SHM filter keeps mouse clicks, 3D camera movement, and keyboard typing isolated inside the GUI while showing your native OS cursor.
- **Auto-Saved Config:** Saved automatically to `~/.config/dolphin-hud/config.ini`.

> **Anti-Cheat Note:** Like MangoHud or ReShade, disable Dolphin HUD (`DOLPHIN_HUD=0`) in competitive multiplayer titles using kernel/process anti-cheat (EAC, BattlEye, VAC, Ricochet).

## Build from Source

Requires **Clang 19+** (Clang 23 recommended), **CMake >= 3.25**, **Ninja**, **LLD**, Vulkan/OpenGL/X11/Wayland headers, and **Python 3.8+**.

```sh
git clone https://github.com/budicuy/dolphin-hud.git
cd dolphin-hud

./scripts/build_clang.sh      # Build with Clang + LLD + ThinLTO (-O3)
./build/dolphin_hud_test      # Run unit & ABI test suite
./scripts/install.sh          # Install local build to ~/.local
./scripts/package_release.sh  # Build portable tarball in dist/
```

## Credits & License

Built with [Dear ImGui](https://github.com/ocornut/imgui), Khronos Vulkan/OpenGL headers, and embedded open-source fonts (Open Sans, JetBrains Mono, Fira Code, Poppins, Quicksand).

Released under the [MIT License](LICENSE).
