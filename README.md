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

## Shortcuts

| Default Shortcut | Action |
| :--- | :--- |
| `Insert` | Open or close the in-game configuration menu |
| `Alt + Insert` | Show or hide the HUD without opening the menu |
| `ESC` | Close the menu, or cancel text editing and keybind capture |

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

## Debug & Logging

By default, Dolphin HUD logs `WARN` and `ERROR` messages to `stderr` without writing anything to disk. Control logging at runtime with `DOLPHIN_HUD_LOG`:

```sh
# Log warnings and errors to a file (recommended: /tmp is usually tmpfs in RAM)
DOLPHIN_HUD_LOG=warn:/tmp/dolphin-hud.log ~/.local/bin/dolphin-hud ./your_game

# Steam Launch Options example
DOLPHIN_HUD_LOG=warn:/tmp/dolphin-hud.log ~/.local/bin/dolphin-hud %command%

# Set level only (output to stderr): off | error | warn | info | debug | trace
DOLPHIN_HUD_LOG=error ~/.local/bin/dolphin-hud ./your_game
```

- **Log limits & SSD safety:** Each line is capped at 4096 bytes. Custom log files use a **3 MB** FIFO rolling cap — when a new line would exceed 3 MB, the oldest ~512 KB of lines (newline-aligned) are trimmed so logging keeps running with the newest entries intact while minimizing disk rewrites.
- **Release vs Debug builds:** `TRACE`, `DEBUG`, and `INFO` macros are compiled out in `Release` builds for zero overhead. To capture verbose debug logs, build with `cmake --preset debug` (or `-DDOLPHIN_HUD_ENABLE_DEBUG_LOGGING=ON`) and set `DOLPHIN_HUD_LOG=debug:/tmp/dolphin-hud.log`.

## Credits & License

Built with [Dear ImGui](https://github.com/ocornut/imgui), Khronos Vulkan and OpenGL headers, and open-source fonts (Open Sans, JetBrains Mono, Fira Code, Poppins, Quicksand).

Released under the [MIT License](LICENSE).
