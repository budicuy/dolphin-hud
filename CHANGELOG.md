# Changelog

All notable changes to Dolphin HUD are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-16

First public release of Dolphin HUD, a C++26 Linux performance overlay and in-game configurator for Vulkan, OpenGL, and Wine/Proton games.

### Added
- Vulkan 1.3 implicit layer (`VkLayer_DOLPHIN_HUD_overlay`) and OpenGL (`GLX`/`EGL`) swapchain hooks compiled with Clang, LLD, and ThinLTO (`-O3`), targeting `glibc >= 2.35` with static `libstdc++`.
- Two-column in-game configuration menu (`Insert`) styled with the Dolphin dark obsidian-violet and magenta-orchid theme, plus `Alt + Insert` to hide or show the HUD and `ESC` to close the menu.
- Zero-sudo input isolation via in-process `LD_PRELOAD` X11/XI2 hooks and cross-process `WINEPREFIX` shared memory, blocking clicks, 3D camera motion, and keyboard input from leaking to the game while keeping the native OS arrow cursor visible and scroll wheel active.
- 31 live hardware sensors polled asynchronously every 500 ms:
  - FPS, average FPS, P99 `1% Low`, P99.9 `0.1% Low`, frametime, and optional mini frametime graph.
  - NVIDIA GPU telemetry via dynamic NVML with Optimus `D3cold` sleep protection and multi-GPU discrete priority.
  - AMD GPU/APU telemetry via `amdgpu` DRM, `hwmon`, and `gpu_metrics`, plus Ryzen `Tdie` temperature priority.
  - Intel Arc and integrated graphics telemetry via dynamic Level Zero Sysman with per-metric DRM/`hwmon` fallback.
  - Per-core CPU load and clock (`All-Core`), plus 3-tier CPU package power (hardware `hwmon`/RAPL, sudo-free dynamic TDP estimation, and optional `0440` `render`-group udev rule via `dolphin-hud --setup`).
  - System RAM, game resident memory (`VmRSS`), swap/ZRAM, memory pressure (PSI), disk Read/Write I/O, NVMe temperature, network speed, active render API (`VULKAN`, `DX12`, `DX11`, `DX9`, `OPENGL`), GPU/CPU model names, local clock, and laptop/handheld battery status.
- Four built-in presets (`Minimal`, `Standard`, `Advance` with Top-Left stacked layout, and `Custom`) with automatic persistence to `~/.config/dolphin-hud/config.ini`.
- Live HUD appearance controls: five embedded fonts (`Open Sans`, `JetBrains Mono`, `Fira Code`, `Poppins`, `Quicksand`), deferred GUI scale (`50%–200%`), custom HUD background color, `0%–100%` capsule rounding (default `0%`), custom border color and thickness, and 14-metric Smart Color Alerts.
- Portable CLI wrapper (`dolphin-hud`) with `--doctor` readiness verification, `--setup`, and `--uninstall`.
