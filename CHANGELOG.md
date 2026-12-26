# Changelog

All notable changes to Dolphin HUD are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.1] - 2026-12-26

### Added
- **3-tier NVIDIA GPU power fallback:** `NvidiaGpuProvider` now falls back from `nvmlDeviceGetPowerUsage` to `nvmlDeviceGetFieldValues` (`POWER_AVERAGE`/`POWER_INSTANT`) and `nvmlDeviceGetTotalEnergyConsumption` deltas, with one-shot warning logs and an `NvmlDispatch` mock interface for unit testing.
- **3 MB FIFO rolling log files:** Custom log files set via `DOLPHIN_HUD_LOG` now trim the oldest ~512 KB (newline-aligned) when exceeding 3 MB so logging keeps running with the newest entries intact.
- **Debug & Logging docs:** Added `DOLPHIN_HUD_LOG` usage and Release/Debug build notes to `README.md` and `README.id.md`.

### Changed
- **Sensor probe diagnostics:** Reports the active NVIDIA power source or hints (`nvidia-smi` / `nvidia-powerd.service` / missing `libnvidia-ml.so.1`) when GPU power reads `0.0 W`.

### Fixed
- **NVIDIA DRM fallback & D3cold recovery:** Added `GpuBackendType::NvidiaSysfs` (previously labeled `AmdSysfs`), expanded `libnvidia-ml.so.1` discovery paths for Arch/CachyOS/SteamOS and Debian/Ubuntu, and added bounded NVML retries (up to 5 attempts, 3s cooldown) after falling back to DRM.

## [0.2.0] - 2026-12-20

### Added
- **Native Wayland input isolation:** Added sudo-free in-process `LD_PRELOAD` hooks (`src/input/wayland_input_hooks.cpp`) covering `wl_pointer` (up to v11 `warp`), `wl_keyboard`, `zwp_relative_pointer_v1`, `zwp_locked_pointer_v1`, `zwp_confined_pointer_v1`, `wp_cursor_shape_device_v1`, and `wp_pointer_warp_v1`. Keeps clicks, scrolling, camera motion, and keyboard input inside the HUD menu without leaking into games.
- **Proton Wayland & SDL/GLFW coverage:** Added selective `dlsym` interposition for the 10 `wl_proxy_*` symbols with a zero-TLS pre-constructor bootstrap, `endbr64`/CFI-annotated `RTLD_NEXT` fast-path, and lossless x86-64 variadic passthrough for non-intercepted opcodes — supporting both `PROTON_ENABLE_WAYLAND=1` (`winewayland.so`) and `dlopen`/`dlsym` clients (`SDL2`/`SDL3`/`GLFW`).
- **Thread-safe event queue & shared suppression:** Extracted `game_input_state` (atomic + `/dev/shm` sync, `real_dlsym()` bypass for internal `WaylandBackend`, and a 256-slot `WaylandHookEventQueue` drained on the render thread), plus a multi-layer `LD_PRELOAD` smoke test (`scripts/test_wayland_preload_smoke.sh`).

### Changed
- **Exported ABI surface (`22` → `33` symbols):** Added controlled Wayland and `dlsym` hook exports while keeping zero `DT_NEEDED` on `libwayland-client`/GL/GLX/EGL, `glibc <= 2.35`, and `wl_display_connect` unexported.
- **`dolphin-hud --doctor` status:** Updated input isolation reporting to include Wayland.

### Fixed
- **Stuck `LeftAlt` on Wayland focus loss:** Cleared tracked keys and modifiers on `wl_keyboard.leave`, keyboard destruction, and `mods_depressed == 0` so `Alt+Tab` no longer causes bare `Insert` to misfire as `Alt+Insert` (hiding the HUD instead of opening the menu).
- **Pointer, cursor, and `dlsym` edge cases:** Fixed `dlsym(RTLD_DEFAULT, "wl_proxy_*")` self-poisoning recursion, double-cursor state after `leave`/`enter`, stuck button releases after closing the menu, constraint latch leaks on destroy, `wl_pointer` back-reference UAF on `set_shape`, and rapid touchpad scroll events dropped by `WheelDedup`.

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
