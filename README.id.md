# Dolphin HUD v0.2.0 — Overlay In-Swapchain 100% Pure Rust `#![no_std]` untuk Linux (Vulkan & OpenGL)

Dolphin HUD adalah overlay performa single-process, menu konfigurator 5-tab in-game, pengambil screenshot PNG, dan perekam gameplay berbasis `ffmpeg` host yang dibangun **100% dalam Pure Rust `#![no_std]`** (nol `alloc`, nol `libstd`, nol file `.c`/`.h`), **bebas `sudo` sepenuhnya**, untuk game Vulkan dan OpenGL di Linux (termasuk Steam Proton / DXVK / VKD3D).

## Arsitektur (8 Workspace Crate, 0 File `.c`/`.h`)

- **`libdolphin_hud.so` (`dolphin-hud-layer` + `dolphin-hud-engine`)**: Shared library `#![no_std]` single-process Vulkan Implicit Layer (`VK_LAYER_DOLPHIN_HUD_overlay`) dan interceptor OpenGL (`glX`/`egl` via `dlsym(RTLD_NEXT)`) yang hanya mengekspor tepat **8 simbol C-ABI** (`manifest/libdolphin_hud.version`), **0 banned `DT_NEEDED`**, dan **0 alokasi heap di jalur render per-frame**.
- **HUD & Menu 5-Tab In-Swapchain (`dolphin-hud-ui`)**: Digambar langsung di dalam swapchain Vulkan/OpenGL game memakai atlas font `R8_UNORM` pre-baked (`JetBrainsMono`, `Poppins`, `FiraCode`) sehingga otomatis tertutup saat Alt+Tab. Mendukung **HDR10 PQ (`ST.2084` / BT.2020) & scRGB** (`paper_white_nits` 80–500) serta **GPU HDR→SDR tone-mapping pass** untuk screenshot dan rekaman.
- **31 Sensor Telemetri Bebas `sudo` (`dolphin-hud-sensors`)**: Menggunakan persistent `RawFd` + `pread` ke stack buffer (0 `open`/`close` & 0 alokasi per tick 500 ms) yang dipublikasikan lewat `Seqlock<TelemetrySnapshot>` lock-free, lengkap dengan proteksi **NVIDIA D3cold suspend guard**, DRM sysfs (AMD/Intel), hwmon/RAPL/DVFS daya CPU, RAM/Swap/PSI, Disk/NVMe, Baterai, dan kecepatan Jaringan.
- **Perekam Host `ffmpeg` & Screenshot PNG `#![no_std]` (`dolphin-hud-media`)**: Nol overhead VRAM/RAM saat idle; capture ring lazy langsung mem-pipe frame ke binary `ffmpeg` host (`h264_nvenc`, `hevc_nvenc`, `h264_vaapi`, `h264_vulkan`, `libx264`) dengan mode *Clean-Game* vs *With-HUD*, audio PulseAudio/PipeWire-Pulse + fallback otomatis *video-only*, serta encoder PNG `#![no_std]` murni.
- **CLI Diagnostik Mandiri (`dolphin-hud`)**: Binary `#![no_std]` + `#![no_main]` yang menyediakan `dolphin-hud doctor [--json]`, `dolphin-hud version`, dan `dolphin-hud config [--path|--reset]`.

## Instalasi & Pemakaian Cepat (Tanpa `sudo`)

### Instalasi Rilis Portabel

```bash
curl -fsSL https://raw.githubusercontent.com/budicuy/dolphin-hud/main/install.sh | bash
```

### Build & Install Lokal dari Source (Rust Edition 2024)

```bash
./scripts/package_release.sh --install
```

### Cek Kesiapan Hardware & Lingkungan

```bash
dolphin-hud doctor
dolphin-hud doctor --json
```

### Opsi Peluncuran Game

- **Steam / Proton (Vulkan):**
  ```text
  DOLPHIN_HUD=1 %command%
  ```
- **OpenGL (`LD_PRELOAD`):**
  ```bash
  DOLPHIN_HUD=1 LD_PRELOAD="$HOME/.local/share/dolphin-hud/libdolphin_hud.so" ./game_anda
  ```

### Pintasan Keyboard Bawaan (4 Keybind Kustom)

| Tombol | Fungsi |
|---|---|
| `F12` | Buka / Tutup Menu Konfigurator 5-Tab In-Game |
| `F11` | Tampilkan / Sembunyikan HUD |
| `Print` (`SYSRQ`) | Ambil Screenshot PNG (*Clean Game* atau *With HUD*) |
| `Shift + F9` | Mulai / Hentikan Rekaman Video Host FFmpeg |

### Uninstall

```bash
~/.local/share/dolphin-hud/uninstall.sh
```

## Pengujian & Gate Kualitas

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
./scripts/package_release.sh
./scripts/verify_rust_abi.sh target/release/libdolphin_hud.so target/release/dolphin-hud
env -u WAYLAND_DISPLAY -u DISPLAY ./scripts/test_vulkan_headless.sh
```
