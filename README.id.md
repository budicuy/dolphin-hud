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

Dolphin HUD adalah overlay performa dan menu konfigurasi in-game untuk Linux yang ditulis dalam C++26. Berjalan di game Vulkan, OpenGL, dan Wine/Proton, aplikasi ini memungkinkan Anda memantau 31 sensor hardware dan mengatur tampilan HUD langsung di layar tanpa mengedit file konfigurasi.

| Tampilan Overlay | Menu Pengaturan In-Game | Preset Advance (31 Sensor) |
| :---: | :---: | :---: |
| ![Pratinjau Overlay](preview/preview.png) | ![Menu GUI](preview/menu-ui.png) | ![Advance HUD](preview/advance-hud.png) |

## Instalasi

### Persyaratan Sistem

- Linux 64-bit (`x86_64`) dengan `glibc >= 2.35` (Arch, Ubuntu 22.04+, Debian 12+, Fedora, SteamOS)
- Sesi desktop Wayland (dengan XWayland) atau X11
- Vulkan 1.3 atau OpenGL pada GPU NVIDIA, AMD, atau Intel

### Instalasi Cepat

```sh
curl -fsSL https://raw.githubusercontent.com/budicuy/dolphin-hud/main/install.sh | bash
```

Untuk instalasi manual, unduh `dolphin-hud-linux-x86_64.tar.gz` beserta checksum `.sha256` dari [GitHub Releases](https://github.com/budicuy/dolphin-hud/releases).

### Diagnostik & Uninstall

```sh
~/.local/bin/dolphin-hud --doctor     # Cek library, Vulkan layer, dan kesiapan sensor
~/.local/bin/dolphin-hud --setup      # Opsional: aktifkan pembacaan RAPL daya CPU langsung (udev 0440)
~/.local/bin/dolphin-hud --uninstall  # Hapus Dolphin HUD
```

## Cara Pakai

Di Steam, klik kanan game, buka Properties, lalu isi Launch Options dengan:

```sh
~/.local/bin/dolphin-hud %command%
```

Untuk menjalankan dari terminal:

```sh
~/.local/bin/dolphin-hud ./game_anda
```

Di Lutris, Heroic, atau launcher lain, tambahkan `DOLPHIN_HUD=1` (dan `LD_PRELOAD=$HOME/.local/lib/dolphin-hud/libdolphin_hud.so` agar klik mouse, kamera 3D, dan ketikan keyboard tetap terisolasi saat menu terbuka). Setel `DOLPHIN_HUD=0` untuk mematikan overlay pada game tertentu.

## Shortcut

| Shortcut Default | Fungsi |
| :--- | :--- |
| `Insert` | Buka atau tutup menu konfigurasi in-game |
| `Alt + Insert` | Tampilkan atau sembunyikan HUD tanpa membuka menu |
| `ESC` | Tutup menu, atau batalkan edit teks dan perekaman shortcut |

## Build dari Source

Membutuhkan Clang 19+ (disarankan Clang 23), CMake 3.25+, Ninja, LLD, Python 3.8+, serta header pengembangan Vulkan, OpenGL, X11, dan Wayland.

```sh
git clone https://github.com/budicuy/dolphin-hud.git
cd dolphin-hud

./scripts/build_clang.sh      # Build dengan Clang, LLD, dan ThinLTO (-O3)
./build/dolphin_hud_test      # Jalankan unit test dan verifikasi ABI
./scripts/install.sh          # Instal build lokal ke ~/.local
./scripts/package_release.sh  # Kemas tarball portabel di dist/
```

## Debug & Logging

Secara default, Dolphin HUD hanya menulis log `WARN` dan `ERROR` ke `stderr` tanpa menulis file apa pun ke disk. Anda dapat mengaturnya saat runtime melalui variabel environment `DOLPHIN_HUD_LOG`:

```sh
# Simpan warning & error ke file (disarankan /tmp karena umumnya tmpfs di RAM)
DOLPHIN_HUD_LOG=warn:/tmp/dolphin-hud.log ~/.local/bin/dolphin-hud ./game_anda

# Contoh di Launch Options Steam
DOLPHIN_HUD_LOG=warn:/tmp/dolphin-hud.log ~/.local/bin/dolphin-hud %command%

# Atur level saja (output ke stderr): off | error | warn | info | debug | trace
DOLPHIN_HUD_LOG=error ~/.local/bin/dolphin-hud ./game_anda
```

- **Batas ukuran & keamanan SSD:** Setiap baris dibatasi maksimal 4096 byte. File log custom menggunakan mekanisme **FIFO rolling 3 MB** — saat baris baru akan melewati 3 MB, sekitar ~512 KB baris paling lama (dipotong rapi per baris baru) dihapus sehingga logging tetap berjalan dengan entri terbaru tersimpan utuh dan penulisan ulang ke SSD tetap minim.
- **Build Release vs Debug:** Macro `TRACE`, `DEBUG`, dan `INFO` dinonaktifkan saat compile di build `Release` (nol overhead). Untuk log debug lengkap, build dengan `cmake --preset debug` (atau `-DDOLPHIN_HUD_ENABLE_DEBUG_LOGGING=ON`) lalu jalankan dengan `DOLPHIN_HUD_LOG=debug:/tmp/dolphin-hud.log`.

## Kredit & Lisensi

Dibangun dengan [Dear ImGui](https://github.com/ocornut/imgui), header Khronos Vulkan dan OpenGL, serta font open-source (Open Sans, JetBrains Mono, Fira Code, Poppins, Quicksand).

Dirilis di bawah [Lisensi MIT](LICENSE).
