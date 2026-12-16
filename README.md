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

Dolphin HUD is a Linux performance overlay and in-game configurator written in C++26. It works with Vulkan, OpenGL, and Wine/Proton games, letting you monitor 31 hardware sensors and adjust the HUD directly on screen without editing config files.

| Performance Overlay | In-Game Configuration | Advance 31-Sensor Stack |
| :---: | :---: | :---: |
| ![Overlay Preview](preview/preview.png) | ![GUI Menu](preview/menu-ui.png) | ![Advance HUD](preview/advance-hud.png) |

## Installation

### System Requirements

- 64-bit (`x86_64`) Linux with `glibc >= 2.35` (Arch, Ubuntu 22.04+, Debian 12+, Fedora, SteamOS)
- Wayland (with XWayland) or X11 desktop session
- Vulkan 1.3 or OpenGL on NVIDIA, AMD, or Intel GPUs

### Quick Install

```sh
curl -fsSL https://raw.githubusercontent.com/budicuy/dolphin-hud/main/install.sh | bash
```

For a manual install, grab `dolphin-hud-linux-x86_64.tar.gz` and its `.sha256` checksum from [GitHub Releases](https://github.com/budicuy/dolphin-hud/releases).

### Diagnostics & Uninstall

```sh
~/.local/bin/dolphin-hud --doctor     # Check library, Vulkan layer, and sensor readiness
~/.local/bin/dolphin-hud --setup      # Optional: enable direct RAPL CPU power readings (udev 0440)
~/.local/bin/dolphin-hud --uninstall  # Remove Dolphin HUD
```

## Usage

In Steam, right-click a game, open Properties, and set Launch Options to:

```sh
~/.local/bin/dolphin-hud %command%
```

To launch from a terminal:

```sh
~/.local/bin/dolphin-hud ./your_game
```

In Lutris, Heroic, or other launchers, set `DOLPHIN_HUD=1` (and `LD_PRELOAD=$HOME/.local/lib/dolphin-hud/libdolphin_hud.so` to isolate mouse, camera, and keyboard input while the menu is open). Set `DOLPHIN_HUD=0` to disable the overlay for a specific game.

## Shortcuts & Features

| Default Shortcut | Action |
| :--- | :--- |
| `Insert` | Open or close the in-game configuration menu |
| `Alt + Insert` | Show or hide the HUD without opening the menu |
| `ESC` | Close the menu, or cancel text editing and keybind capture |

Dolphin HUD tracks 31 sensors out of the box without root access: FPS, average FPS, P99 `1% Low`, P99.9 `0.1% Low`, frametime and mini graph, NVIDIA (NVML with Optimus `D3cold` protection), AMD (`amdgpu`/DRM and Ryzen `Tdie`), Intel (Level Zero and DRM), per-core CPU load and clock, CPU power, RAM, game VmRSS, swap, memory PSI, disk I/O, NVMe temperature, network speed, active render API (`VULKAN`, `DX12`, `DX11`, `DX9`, `OPENGL`), and battery.

From the in-game menu you can switch between four presets (`Minimal`, `Standard`, `Advance`, `Custom`), pick from five embedded fonts (`Open Sans`, `JetBrains Mono`, `Fira Code`, `Poppins`, `Quicksand`), and customize background color, corner rounding (`0%–100%`), border color and thickness, and color alerts across 14 metrics. While the menu is open, mouse clicks, 3D camera motion, and keyboard input stay inside the GUI and your native OS cursor remains visible. Changes are saved automatically to `~/.config/dolphin-hud/config.ini`.

## Build from Source

Building requires Clang 19+ (Clang 23 recommended), CMake 3.25+, Ninja, LLD, Python 3.8+, and development headers for Vulkan, OpenGL, X11, and Wayland.

```sh
git clone https://github.com/budicuy/dolphin-hud.git
cd dolphin-hud

./scripts/build_clang.sh      # Build with Clang, LLD, and ThinLTO (-O3)
./build/dolphin_hud_test      # Run unit and ABI tests
./scripts/install.sh          # Install local build to ~/.local
./scripts/package_release.sh  # Build portable tarball in dist/
```

## Credits & License

Built with [Dear ImGui](https://github.com/ocornut/imgui), Khronos Vulkan and OpenGL headers, and open-source fonts (Open Sans, JetBrains Mono, Fira Code, Poppins, Quicksand).

Released under the [MIT License](LICENSE).
