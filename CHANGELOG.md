# Changelog

All notable changes to Dolphin HUD are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-16

First public release of Dolphin HUD for Linux (`x86_64`, `glibc >= 2.35`).

### Added
- Vulkan, OpenGL, and Wine/Proton performance overlay.
- In-game settings menu (`Insert`), HUD visibility toggle (`Alt + Insert`), and `ESC` to close the menu.
- Menu input isolation without root access: mouse clicks, camera movement, and keyboard input stay inside the menu while your system cursor stays visible.
- 31 hardware sensors across NVIDIA, AMD, and Intel systems:
  - FPS, average FPS, `1% Low`, `0.1% Low`, frametime, and a mini frametime graph.
  - GPU load, clocks, VRAM, bandwidth, temperature, fan speed, and power.
  - CPU total and per-core load/clock, temperature, and power draw.
  - System RAM, game memory, swap, memory pressure, disk I/O, NVMe temperature, network speed, render API, GPU/CPU model, local clock, and battery.
- Four presets (`Minimal`, `Standard`, `Advance`, `Custom`) with automatic save to `~/.config/dolphin-hud/config.ini`.
- Live HUD appearance controls: five built-in fonts (`Open Sans`, `JetBrains Mono`, `Fira Code`, `Poppins`, `Quicksand`), UI scale, background color, corner rounding, border color and thickness, and color warnings for high load or temperature.
- `dolphin-hud` CLI wrapper with `--doctor`, `--setup`, and `--uninstall`.
