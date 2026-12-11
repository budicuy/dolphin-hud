# Dolphin HUD v0.2.0 — 100% Pure-Rust `#![no_std]` In-Swapchain Overlay for Linux (Vulkan & OpenGL)

Dolphin HUD is a **100% Pure-Rust**, **strict `#![no_std]` (zero `alloc`, zero `libstd`)**, **zero-`sudo`**, single-process in-swapchain performance overlay, full 5-tab in-game configurator, screenshotter, and host-FFmpeg gameplay recorder for Linux Vulkan and OpenGL games (including Steam Proton / DXVK / VKD3D).

## Architecture (8 Workspace Crates, Zero `.c`/`.h`)

- **`libdolphin_hud.so` (`dolphin-hud-layer` + `dolphin-hud-engine`)**: Single-process `#![no_std]` `cdylib` Vulkan Implicit Layer (`VK_LAYER_DOLPHIN_HUD_overlay`), OpenGL (`glX`/`egl` via `dlsym(RTLD_NEXT)`), and input-isolation interceptor exporting only the exact **24 C-ABI symbols** (`manifest/libdolphin_hud.version`), with **0 banned `DT_NEEDED` dependencies** and **0 heap allocations on the render hot path**.
- **In-Swapchain HUD & Full 5-Tab Menu (`dolphin-hud-ui`)**: Renders directly inside the game's Vulkan/OpenGL swapchain using a compile-time pre-baked `R8_UNORM` font atlas (`JetBrainsMono`, `Poppins`, `FiraCode`) and a single vertex/index pipeline — automatically occluded by other windows on Alt+Tab. Includes **HDR10 PQ (`ST.2084` / BT.2020) & scRGB** color calibration (`paper_white_nits` 80–500) plus a **GPU HDR→SDR tone-mapping pass** for screenshots and recordings.
- **31 Sudo-Free Sensors (`dolphin-hud-sensors`)**: Persistent `RawFd` + `pread` stack buffers (zero `open`/`close` and zero allocations per 500 ms tick) published over a lock-free `Seqlock<TelemetrySnapshot>`, with passive **NVIDIA D3cold suspend guard**, DRM sysfs (AMD/Intel), hwmon/RAPL/DVFS CPU power estimation, RAM/Swap/PSI, Disk/NVMe, Battery, and Network speed.
- **Host `ffmpeg` Recorder & `#![no_std]` PNG Screenshots (`dolphin-hud-media`)**: Zero VRAM/RAM overhead while idle; lazy capture ring pipes raw frames directly to host `ffmpeg` (`h264_nvenc`, `hevc_nvenc`, `h264_vaapi`, `h264_vulkan`, `libx264`) with Clean-Game vs With-HUD modes, PulseAudio/PipeWire-Pulse audio capture with automatic video-only fallback, and pure `#![no_std]` PNG encoding.
- **Universal CLI Wrapper & Diagnostics (`dolphin-hud`)**: `#![no_std]` + `#![no_main]` binary providing the 1-word universal launcher `dolphin-hud <cmd> [args...]` (with `DOLPHIN_HUD=0` zero-injection passthrough and `--` / `run` escape hatches), plus `dolphin-hud doctor [--json]`, `dolphin-hud version`, and `dolphin-hud config [--path|--reset]`.

## Zero-Sudo Quick Start

### Install Latest Release

```bash
curl -fsSL https://raw.githubusercontent.com/budicuy/dolphin-hud/main/install.sh | bash
```

### Build & Install From Source (Rust Edition 2024)

```bash
./scripts/package_release.sh --install
```

### Verify Hardware & System Readiness

```bash
dolphin-hud doctor
dolphin-hud doctor --json
```

### Game Launch Options

- **Universal (Steam / Proton / Lutris / Heroic — Vulkan & OpenGL + full input isolation):**
  ```text
  dolphin-hud %command%
  ```
- **Disable HUD (Zero-Injection Passthrough):**
  ```text
  DOLPHIN_HUD=0 dolphin-hud %command%
  ```
- **Vulkan Implicit Layer (Passive Fallback, no wrapper):**
  ```text
  DOLPHIN_HUD=1 %command%
  ```
- **Note if `~/.local/bin` is not in your `$PATH`:**
  ```text
  $HOME/.local/bin/dolphin-hud %command%
  ```

### Default Hotkeys (4 Customizable Keybinds)

| Key | Action |
|---|---|
| `F12` | Toggle 5-Tab In-Game Configurator Menu |
| `F11` | Toggle HUD Visibility |
| `Print` (`SYSRQ`) | Capture PNG Screenshot (Clean Game or With HUD) |
| `Shift + F9` | Start / Stop Host FFmpeg Video Recording |

### Uninstall

```bash
~/.local/share/dolphin-hud/uninstall.sh
```

## Verification & Quality Gates

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
./scripts/package_release.sh
./scripts/verify_rust_abi.sh target/release/libdolphin_hud.so target/release/dolphin-hud
env -u WAYLAND_DISPLAY -u DISPLAY ./scripts/test_vulkan_headless.sh
```
