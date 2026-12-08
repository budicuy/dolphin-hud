# Dolphin HUD — Overlay In-Game 100% Pure Rust untuk Linux (Vulkan & OpenGL)

Dolphin HUD adalah overlay performa, menu konfigurator in-game, dan perekam gameplay yang dibangun **100% dalam Pure Rust**, **bebas `sudo` sepenuhnya**, untuk game Vulkan dan OpenGL di Linux (termasuk Steam Proton / DXVK / VKD3D).

## Arsitektur (10 Workspace Crate)

- **`libdolphin_hud.so` (`dolphin-hud-layer`)**: Shared library Vulkan Implicit Layer (`ash`, `VK_LAYER_DOLPHIN_HUD_overlay`) dan interceptor OpenGL (`glX` / `egl` lewat `dlsym(RTLD_NEXT)`) yang hanya mengekspor tepat 8 simbol C-ABI (`manifest/libdolphin_hud.version`), tanpa dependensi `DT_NEEDED` ke `libGL*`, `libX11*`, `libwayland-client*`, `libfontconfig*`, `libfreetype*`, `libxkbcommon*`, `libnvidia-ml*`, `libze_loader*`, maupun `libstdc++`.
- **`dolphin-hud-ui` (`dolphin-hud-ui-bin` + `dolphin-hud-ui` + `dolphin-hud-ipc`)**: Daemon CPU UI Pure-Rust headless yang diluncurkan di namespace yang sama dengan game (`DISABLE_DOLPHIN_HUD=1`, `LD_PRELOAD` dibersihkan), merender UI memakai font TTF tertanam (`OpenSans-Bold.ttf` & `VeraMono-Bold.ttf` tanpa `fontconfig` sistem) ke cincin `memfd` atomik 2-slot (`Unix SEQPACKET` + `SO_PEERCRED`, protokol `DHUD`).
- **31 Sensor Telemetri Bebas `sudo` (`dolphin-hud-telemetry` + `dolphin-hud-core`)**: Membaca `/proc`, `/sys`, `hwmon`, DRM sysfs, baterai, disk I/O & suhu NVMe, tekanan memori PSI, dan daya CPU menggunakan `hwmon` world-readable serta model fisika Multi-Core DVFS + PL1/PL2 tanpa `udev` rule root apa pun.
- **Input, Screenshot, Analitik & Perekam Pure Rust (`dolphin-hud-input`, `dolphin-hud-screenshot`, `dolphin-hud-analytics`, `dolphin-hud-recorder`)**: Isolasi pointer & keyboard X11/XWayland lewat `x11rb`, dukungan opsional keyboard/mouse `evdev` non-root di Wayland (grup `input`), encoder PNG `png` + `miniz_oxide` (mode *Clean Game* vs *With HUD*), benchmark CSV aman terhadap symlink (`O_NOFOLLOW`), serta perekaman/pemutaran gameplay memakai `dolphin-hud-ffmpeg` bawaan.

## Instalasi & Pemakaian Cepat (Tanpa `sudo`)

### Instalasi Rilis Portabel

```bash
curl -fsSL https://raw.githubusercontent.com/budicuy/dolphin-hud/main/install.sh | bash
```

### Build & Install Lokal dari Source (Rust Edition 2024)

```bash
./scripts/package_release.sh --install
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
| `F12` / `Insert` | Buka / Tutup Dashboard Konfigurator In-Game |
| `F11` | Tampilkan / Sembunyikan HUD |
| `F9` | Mulai / Hentikan Rekaman Benchmark CSV |
| `F10` | Ambil Screenshot PNG (Clean Game atau With HUD) |

### Uninstall

```bash
~/.local/share/dolphin-hud/uninstall.sh
```

## Pengujian & Gate Kualitas

```bash
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
./scripts/package_release.sh
env -u WAYLAND_DISPLAY -u DISPLAY ./scripts/test_vulkan_headless.sh
```
