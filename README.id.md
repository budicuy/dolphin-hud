<p align="center">
  <a href="README.md">🇺🇸 English</a> · <strong>🇮🇩 Bahasa Indonesia</strong>
</p>

<p align="center">
  <a href="https://github.com/budicuy/dolphin-hud/actions/workflows/ci.yml"><img src="https://github.com/budicuy/dolphin-hud/actions/workflows/ci.yml/badge.svg" alt="CI Build & Release" /></a>
  <a href="https://github.com/budicuy/dolphin-hud/releases"><img src="https://img.shields.io/github/v/release/budicuy/dolphin-hud?include_prereleases&label=release&color=f33ce9" alt="Latest Release" /></a>
  <a href="CMakeLists.txt"><img src="https://img.shields.io/badge/C%2B%2B-26-7c3aed?logo=c%2B%2B&logoColor=white" alt="C++26" /></a>
  <a href="src/"><img src="https://img.shields.io/badge/API-Vulkan%20%7C%20OpenGL-2563eb" alt="Vulkan & OpenGL" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/budicuy/dolphin-hud?color=22c55e" alt="MIT License" /></a>
</p>

# Dolphin HUD

Dolphin HUD adalah overlay performa gaming Linux yang ringan dan bebas sudo, ditulis dalam ISO C++26 dengan menu konfigurasi langsung di dalam game. Mendukung Vulkan, OpenGL, dan game Wine/Proton dengan 31 sensor hardware tanpa perlu mengedit file konfigurasi secara manual.

| Tampilan Overlay | Menu Pengaturan In-Game | Preset Advance (31 Sensor) |
| :---: | :---: | :---: |
| ![Pratinjau Overlay](preview/preview.png) | ![Menu GUI](preview/menu-ui.png) | ![Advance HUD](preview/advance-hud.png) |

## Instalasi

### Persyaratan Sistem

- Linux 64-bit (`x86_64`) dengan `glibc >= 2.35` (Arch, Ubuntu 22.04+, Debian 12+, Fedora, SteamOS)
- Sesi desktop Wayland (dengan XWayland) atau X11
- Vulkan 1.3 atau OpenGL (NVIDIA, AMD, Intel)

### Instalasi Cepat

```sh
curl -fsSL https://raw.githubusercontent.com/budicuy/dolphin-hud/main/install.sh | bash
```

Ingin instalasi manual? Unduh `dolphin-hud-linux-x86_64.tar.gz` (~973 KB) beserta checksum `.sha256` dari [GitHub Releases](https://github.com/budicuy/dolphin-hud/releases).

### Diagnostik & Uninstall

```sh
~/.local/bin/dolphin-hud --doctor     # Cek library, Vulkan layer & kesiapan sensor
~/.local/bin/dolphin-hud --setup      # Opsional: aktifkan pembacaan RAPL Watt CPU langsung (udev 0440)
~/.local/bin/dolphin-hud --uninstall  # Hapus Dolphin HUD secara bersih
```

## Cara Pakai

- **Steam (Proton & Native — Direkomendasikan):** Klik kanan game → **Properties** → **Launch Options**:
  ```sh
  ~/.local/bin/dolphin-hud %command%
  ```
- **Terminal / Native / Wine:**
  ```sh
  ~/.local/bin/dolphin-hud ./game_anda
  ```
- **Lutris / Heroic / Launcher Lain:** Tambahkan `DOLPHIN_HUD=1` (dan `LD_PRELOAD=$HOME/.local/lib/dolphin-hud/libdolphin_hud.so` untuk isolasi penuh kursor, kamera, dan keyboard di dalam menu).
- **Matikan per game:** `DOLPHIN_HUD=0`

## Shortcut & Fitur

| Shortcut Default | Fungsi |
| :--- | :--- |
| **`Insert`** | Buka / tutup menu konfigurasi in-game |
| **`Alt + Insert`** | Sembunyikan / tampilkan HUD tanpa membuka menu |
| **`ESC`** | Tutup menu (atau batalkan edit teks / perekaman shortcut) |

- **31 Sensor Hardware Live:** FPS, AVG, P99 `1% Low`, P99.9 `0.1% Low`, Frametime + Grafik Mini, NVIDIA (NVML + aman Optimus `D3cold`), AMD (`amdgpu`/DRM + Ryzen `Tdie`), Intel (Level Zero + DRM), Beban & Clock CPU All-Core, Daya CPU 3-Lapis Bebas Sudo, RAM/Game VmRSS/Swap/PSI, Disk I/O & Suhu NVMe, Kecepatan Jaringan, Render API (`VULKAN`/`DX12`/`DX11`/`DX9`/`OPENGL`), dan Baterai.
- **Kustomisasi Langsung:** 4 preset (`Minimal`, `Standard`, `Advance`, `Custom`), 5 font tertanam (`Open Sans`, `JetBrains Mono`, `Fira Code`, `Poppins`, `Quicksand`), warna latar HUD kustom, sudut membulat `0%–100%` (kapsul), warna & ketebalan border kustom, serta Smart Color Alerts pada 14 metrik.
- **Isolasi Input Bebas Sudo:** Filter `LD_PRELOAD` X11/XI2 + SHM lintas proses `WINEPREFIX` mencegah klik, kamera 3D, dan ketikan keyboard bocor ke game sekaligus menampilkan kursor bawaan OS.
- **Simpan Otomatis:** Pengaturan otomatis tersimpan di `~/.config/dolphin-hud/config.ini`.

> **Catatan Anti-Cheat:** Sama seperti MangoHud atau ReShade, nonaktifkan Dolphin HUD (`DOLPHIN_HUD=0`) pada game multiplayer kompetitif yang memakai anti-cheat (EAC, BattlEye, VAC, Ricochet).

## Build dari Source

Membutuhkan **Clang 19+** (disarankan Clang 23), **CMake >= 3.25**, **Ninja**, **LLD**, header Vulkan/OpenGL/X11/Wayland, dan **Python 3.8+**.

```sh
git clone https://github.com/budicuy/dolphin-hud.git
cd dolphin-hud

./scripts/build_clang.sh      # Build dengan Clang + LLD + ThinLTO (-O3)
./build/dolphin_hud_test      # Jalankan unit test & verifikasi ABI
./scripts/install.sh          # Instal build lokal ke ~/.local
./scripts/package_release.sh  # Kemas tarball portabel di dist/
```

## Kredit & Lisensi

Dibangun menggunakan [Dear ImGui](https://github.com/ocornut/imgui), header Khronos Vulkan/OpenGL, dan font open-source tertanam (Open Sans, JetBrains Mono, Fira Code, Poppins, Quicksand).

Dirilis di bawah [Lisensi MIT](LICENSE).
