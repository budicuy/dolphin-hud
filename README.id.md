# Dolphin HUD

**Overlay Performa In-Game Ringan & Menu Pengaturan Interaktif untuk Gaming di Linux (Vulkan & OpenGL)**

[![CI Build & Release](https://github.com/budicuy/dolphin-hud/actions/workflows/ci.yml/badge.svg)](https://github.com/budicuy/dolphin-hud/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Language: C++26](https://img.shields.io/badge/C%2B%2B-26-00599C.svg?logo=c%2B%2B)](CMakeLists.txt)
[![Graphics API: Vulkan & OpenGL](https://img.shields.io/badge/Graphics-Vulkan%20%7C%20OpenGL-orange.svg)](src/)
[![GPU Support: NVIDIA | AMD | Intel](https://img.shields.io/badge/GPU-NVIDIA%20%7C%20AMD%20%7C%20Intel-success.svg)](src/telemetry/telemetry.cpp)

> **Bahasa Dokumentasi / Language:** **[English](README.md)** | **[Bahasa Indonesia (Aktif)](README.id.md)**

---

## Instalasi Cepat (Binary Portabel)

Instal **Dolphin HUD** dalam hitungan detik di distro Linux apa pun (Arch, Ubuntu, Debian, Fedora, Linux Mint, Pop!_OS, Nobara, Bazzite, maupun SteamOS) tanpa perlu menginstal paket compiler atau build tambahan:

```bash
curl -fsSL https://raw.githubusercontent.com/budicuy/dolphin-hud/main/install.sh | bash
```

Untuk menghapus instalasi (uninstall) kapan saja:
```bash
~/.local/bin/dolphin-hud --uninstall
```

---

## Pratinjau & Demo Tampilan

<p align="center">
  <b>Tampilan In-Game Performance Overlay</b><br>
  <img src="preview/preview.png" alt="Dolphin HUD Overlay Preview" width="100%" />
</p>

<p align="center">
  <b>Menu Pengaturan In-Game Interaktif</b><br>
  <img src="preview/menu-ui.png" alt="Dolphin HUD In-Game GUI Menu" width="100%" />
</p>

### Demo Gameplay

<p align="center">
  <img src="preview/preview.gif" alt="Dolphin HUD Gameplay Demo" width="100%" />
</p>

---

## Gambaran Umum (Overview)

### Tujuan
Saat bermain game di Linux melalui Steam Proton, Lutris, Heroic, maupun port native, pemain sering perlu memantau frame rate, kelancaran frame pacing (1% low), serta memonitor suhu, frekuensi clock, konsumsi daya (Watt), dan pemakaian memori GPU/CPU.

Overlay Linux konvensional mengharuskan pemain keluar dari game untuk menyunting berkas konfigurasi teks secara manual. Dolphin HUD menyediakan menu konfigurasi interaktif langsung di dalam game. Aktifkan dengan `DOLPHIN_HUD=1`, lalu tekan `Insert` atau `F12` selama permainan untuk mengatur posisi, memilih sensor, dan mengubah tata letak langsung di layar.

### Arsitektur & Teknologi
Dolphin HUD ditulis dalam ISO C++26 menggunakan penyimpanan inline tetap (`std::inplace_vector`), pack indexing, dan analitik frametime SIMD untuk meniadakan alokasi heap selama gameplay. Dear ImGui menangani rendering overlay dan menu konfigurasi, dengan hook langsung ke Vulkan (implicit layer) dan OpenGL (`LD_PRELOAD`). Font ditanamkan langsung di dalam binary pustaka agar tipografi tetap tajam di lingkungan native maupun container seperti Proton dan Steam Linux Runtime.

### Fitur Utama
- **Dashboard 2-Column Balanced In-Game (`Insert` / `F12`)**: Menu pengaturan modular 2 kolom yang rapi dan responsif (Kiri: Posisi, Kotak Preview Monitor Interaktif, Tata Letak, Font, Warna, Skala Render GUI `50%–200%` yang di-apply setelah slider dilepas & Shortcut 1/2 Tombol | Kanan: 31 Sensor Hardware & Filter Preset Cepat).
- **4 Preset Siap Pakai (1-Klik)**: Bebas berganti tampilan antara **Minimal** (hanya FPS & Frametime), **Standard** (FPS, GPU, CPU, RAM utama), **Advance** (lengkap 31 sensor), atau menyimpan racikanmu sendiri ke tombol **Custom**.
- **Mendukung Semua Merek Perangkat Keras (NVIDIA, AMD, Intel)**: Otomatis mendeteksi dan membaca sensor pada **GPU NVIDIA** (dengan proteksi sleep Optimus `D3cold`), **GPU & APU AMD Radeon**, **GPU Intel Arc & Iris**, serta **CPU Intel Core & AMD Ryzen**—termasuk laptop gaming *dual-GPU* (otomatis memilih kartu grafis gaming diskrit) dan handheld seperti Steam Deck.
- **Tampilan *Two-Tone* yang Mudah Dibaca & Smart Color Alerts (14 Metrik)**: Angka ditampilkan dengan warna putih terang sedangkan satuan (`MHz`, `GB`, `°C`, `W`) dibuat sedikit redup dengan pemisah titik (`·`) agar tidak membingungkan mata, ditambah warna peringatan otomatis (Kuning/Merah) pada 14 metrik (FPS, 1%/0.1% Low, Frametime, Beban & Suhu GPU/CPU, VRAM, Kipas, RAM, Swap, Memory PSI, Suhu & I/O Disk, serta Baterai).
- **1% & 0.1% Low FPS Akurat + Grafik Mini Frametime**: Menghitung rata-rata frame terendah secara akurat (otomatis mengabaikan jeda saat layar *loading*) disertai opsi grafik gelombang frametime langsung di HUD.

### Alur Kerja
1. **Instalasi**: Pasang biner portabel ke `~/.local/lib/dolphin-hud/` melalui skrip `curl` atau ekstraksi tarball manual.
2. **Aktivasi**: Tambahkan `DOLPHIN_HUD=1 %command%` pada Launch Options game di Steam, Lutris, atau Heroic (atau gunakan terminal).
3. **Overhead render rendah**: Dolphin HUD menggambar overlay sebelum presentasi frame dalam waktu di bawah 8 mikrodetik. Pengambilan telemetri hardware dijalankan pada thread terpisah setiap 0,5 detik sehingga tidak membebani thread render game.

---

## Daftar Isi

- [Pratinjau & Demo Tampilan](#pratinjau--demo-tampilan)
1. [Fitur Utama](#1-fitur-utama)
2. [Instalasi & Izin Akses Sensor](#2-instalasi--izin-akses-sensor)
3. [Cara Pakai di Steam, Lutris, Heroic & Terminal](#3-cara-pakai-di-steam-lutris-heroic--terminal)
4. [Panduan Menu In-Game GUI & Tombol Shortcut](#4-panduan-menu-in-game-gui--tombol-shortcut)
5. [Dukungan Perangkat Keras & Daftar 31 Sensor](#5-dukungan-perangkat-keras--daftar-31-sensor)
6. [Tech Stack & Arsitektur Sistem](#6-tech-stack--arsitektur-sistem)
7. [Panduan Pengembang (Build dari Source, Sanitizers & Pengujian)](#7-panduan-pengembang-build-dari-source-sanitizers--pengujian)
8. [Troubleshooting & Tanya Jawab (FAQ)](#8-troubleshooting--tanya-jawab-faq)
9. [Kontribusi, Kredit & Lisensi](#9-kontribusi-kredit--lisensi)

---

## 1. Fitur Utama

- **Aktivasi Simpel (`DOLPHIN_HUD=1` / `DOLPHIN_HUD=0`)**:
  - `DOLPHIN_HUD=1`: Menyalakan HUD Overlay dan menu In-Game GUI Configurator.
  - `DOLPHIN_HUD=0` (atau dikosongkan/dihapus dari launch options): Mematikan overlay sepenuhnya tanpa beban di latar belakang.
- **Dashboard In-Game GUI 2-Column Balanced (`Dolphin HUD Configuration`)**:
  - Tekan **`Insert`** atau **`F12`** di dalam game untuk membuka antarmuka 2 kolom yang rapi (Kiri: Posisi, Kotak Preview Monitor Interaktif + Input Manual X/Y & Tombol Reset Layout, Susunan, Font, Warna, Skala GUI `50%–200%` yang di-apply setelah slider dilepas, Shortcut 1/2 Tombol | Kanan: 31 Sensor Hardware & Tombol Filter Preset).
  - Otomatis menangkap kursor mouse saat menu dibuka, dan langsung mengembalikan kursor ke dalam game saat menu ditutup.
  - Setiap perubahan tersimpan ke satu file konfigurasi di `~/.config/dolphin-hud/config.ini`.
- **Dukungan Universal Multi-Vendor & Pengerasan Sensor (NVIDIA, AMD, Intel & APU)**:
  - **NVIDIA (`NVML` + Proteksi Optimus `D3cold` + Prioritas dGPU)**: Membaca sensor melalui `libnvidia-ml.so.1` secara dinamis, memeriksa `/sys/bus/pci/devices/*/power/runtime_status` sebelum memanggil NVML agar dGPU laptop yang sedang tidur (`suspended` / `D3cold`) tidak terbangun saat hemat baterai, dan memindai seluruh adapter NVIDIA (`nvmlDeviceGetCount_v2`) untuk memprioritaskan GPU gaming diskrit (`dGPU`) melalui pencocokan PCI Device ID aktif atau kapasitas VRAM terbesar.
  - **AMD Radeon & APU (`amdgpu` + Estimasi Bandwidth VRAM 5-Lapis)**: Membaca sensor DRM & `hwmon` Linux, fallback clock `pp_dpm_sclk` / `pp_dpm_mclk`, menggabungkan memori *Shared GTT* pada APU/Steam Deck, serta mengestimasi lebar bus dan bandwidth VRAM melalui `gpu_metrics` `vram_max_bandwidth` atau **hierarki 5 lapis kapasitas VRAM** (`>=19.5 GB` -> 384-bit, `>=14.5 GB` -> 256-bit, `>=10.5 GB` -> 192-bit, `>=5.5 GB` -> 128-bit, `<5.5 GB` -> 64-bit).
  - **Suhu Asli Silikon AMD Ryzen (`Tdie` vs `Tctl`)**: Memprioritaskan sensor `Tdie` di atas `Tctl` pada driver `k10temp` / `zenpower` sehingga prosesor AMD Ryzen menampilkan suhu asli silikon tanpa offset +10°C/+20°C bawaan kontrol kipas.
  - **Intel Arc & Integrated Graphics (Level Zero + `drm_sysfs` Hibrida)**: Backend dinamis Intel Level Zero Sysman (`libze_loader.so.1` via runtime `dlopen`) yang membaca suhu GPU (`ZES_TEMP_SENSORS_GPU`), clock core & memori, beban engine 3D/Compute, counter energi, status VRAM, dan kecepatan kipas, dilengkapi **fallback hibrida per-metrik** ke `drm_sysfs` & `hwmon` Linux (`gt_act_freq_mhz`, `freq1_input`, `energy1_input`) untuk metrik apa pun yang tidak didukung oleh Level Zero.
  - **Pelacakan VRAM Vulkan `VK_EXT_memory_budget`**: Membaca penggunaan dan anggaran memori heap GPU secara real-time langsung dari perangkat fisik Vulkan aktif ketika sensor sysfs kernel tidak tersedia (seperti pada Intel iGPU atau container).
  - **Arsitektur Daya CPU 3-Lapis (100% Berfungsi Tanpa Sudo)**:
    1. *Lapis 1 (Sensor Daya Hardware)*: Membaca sensor `hwmon` bebas sudo (`k10temp`, `zenpower`, `amd_energy`, `zenergy`) atau counter RAPL (`/sys/class/powercap/*rapl*/energy_uj`).
    2. *Lapis 2 (Estimasi Dinamis Berbasis TDP & Frekuensi)*: Jika counter RAPL dikunci root (`0400`) dan pengguna melewati `sudo`, Dolphin HUD otomatis menghitung estimasi Watt CPU secara real-time dari `constraint_0_max_power_uw` (batas TDP PL1 yang selalu dapat dibaca tanpa root di Intel/AMD) atau baseline TDP model CPU yang diskalakan dengan beban kerja dan rasio frekuensi boost—**tidak pernah tertahan di `0 W`**.
    3. *Lapis 3 (Aturan udev `0440` Grup `render` Opsional)*: Opsi `dolphin-hud --setup` membuka akses baca counter RAPL khusus untuk anggota grup `GROUP="render", MODE="0440"` (jauh lebih aman daripada `0444`).
  - **Beban & Clock CPU Per-Core (`All-Core`)**: Pemantauan persentase beban kerja dan frekuensi (MHz) setiap thread CPU hingga 64 thread secara real-time tanpa alokasi heap dinamis.
  - **Kecepatan Disk I/O, Suhu NVMe & Kecepatan Jaringan (100% Bebas Sudo)**: Kecepatan baca/tulis disk fisik real-time (`/proc/diskstats`), suhu NVMe/SATA (`nvme` / `drivetemp` `hwmon`), serta kecepatan unduh/unggah jaringan aktif (`/proc/net/dev` dengan skala otomatis `KB/s` <-> `MB/s`).
  - **Deteksi Layer Translasi Render API (`VULKAN`, `DX12`, `DX11`, `DX9`, `OPENGL`)**: Memindai `/proc/self/maps` untuk mendeteksi secara otomatis apakah game berjalan melalui `vkd3d-proton` (`DX12`), `dxvk` (`DX11` / `DX9`), `VULKAN` murni, atau `OPENGL`.
  - **Status Baterai Laptop & Handheld (`/sys/class/power_supply`)**: Persentase kapasitas baterai, daya listrik Watt (discharge/charge), dan indikator charging dengan deteksi otomatis Desktop PC (otomatis di-disabled dan digelapkan pada komputer desktop tanpa baterai).
  - **Laptop Gaming Hybrid Dual-GPU (Seleksi dGPU Vulkan & DRM)**: Otomatis memprioritaskan GPU gaming diskrit dibanding kartu grafis terintegrasi (iGPU) dengan mengevaluasi `VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU` pada Vulkan, ID vendor PCI (`0x10de` NVIDIA / `0x1002` AMD diskrit di atas `0x8086` Intel iGPU), dan atribut `boot_vga` daripada nomor urut `cardN` statis, disertai resolusi nama model GPU akurat lewat `/usr/share/hwdata/pci.ids`.
- **Keterbacaan Kontras Tinggi & Smart Color Alerts (14 Metrik)**:
  - Badge warna kategori (`FPS` Emas, `GPU` Hijau, `CPU` Cyan, `RAM` Ungu, `SYS` Perak), opsi peredup label satuan (`Dim Unit & Sub-Labels`), pemisah titik tengah (`·`), dan **Smart Color Alerts (Kuning/Merah)** pada 14 metrik (termasuk Suhu GPU/CPU **Kuning saat `>= 72°C`**, **Merah saat `>= 82°C`**, Beban GPU/CPU, FPS/1% Low, Frametime, VRAM, Kipas, RAM, Swap, PSI, Suhu/IO Disk, dan Baterai).
- **Grafik Mini Frametime**:
  - Tersedia opsi grafik gelombang frametime langsung di HUD untuk memantau kestabilan frame pacing dan micro-stutter secara visual.
- **Optimasi Toolchain LLVM/Clang & Keamanan Memori**:
  - Dikompilasi menggunakan modern Clang, linker LLD, ThinLTO (`-flto=thin`), dan `-O3` menghasilkan biner shared library super ramping tanpa dependensi media eksternal, dengan keamanan memori yang diverifikasi melalui AddressSanitizer & UndefinedBehaviorSanitizer.

### Komparasi dengan MangoHud

| Aspek | **MangoHud** | **Dolphin HUD** |
| :--- | :--- | :--- |
| **Filosofi Utama** | Overlay standar industri Linux dengan opsi konfigurasi berbasis berkas teks yang sangat mendalam. | Overlay performa modern yang ringan dengan konfigurasi visual langsung (*live*) di dalam game. |
| **Alur Konfigurasi** | Memerlukan keluar dari game dan mengedit berkas teks konfigurasi (`~/.config/MangoHud/MangoHud.conf`) atau memanfaatkan aplikasi GUI eksternal seperti GOverlay. | **In-game 2-Column GUI (`Insert` / `F12`)**: ubah posisi, tata letak, 31 sensor, font, warna, skala GUI, dan tombol pintas 1/2 tombol langsung di layar tanpa keluar dari permainan. |
| **Maturitas & Ekosistem** | Sangat matang, diadopsi luas di berbagai distro Linux, menjadi overlay standar di SteamOS GameScope. | Alternatif modern dan ramping bagi gamer yang menginginkan kustomisasi visual instan tanpa dependensi tambahan. |

---

## 2. Instalasi & Izin Akses Sensor

### Instalasi 1 Perintah (Instalasi Cepat Otomatis)
Penginstal mengunduh paket rilis biner portabel siap pakai langsung dari GitHub Releases dan memverifikasi integritas hash SHA256 secara kriptografis sebelum ekstraksi (tanpa perlu kompilasi atau toolchain apa pun):
```bash
curl -fsSL https://raw.githubusercontent.com/budicuy/dolphin-hud/main/install.sh | bash
```

### Opsi B: Instalasi Manual dengan Verifikasi Checksum SHA256
Bagi Anda yang memilih tidak menggunakan perintah pipe remote script ke `bash`, Anda dapat mengunduh dan memverifikasi arsip biner rilis secara manual:
```bash
# 1. Unduh arsip rilis portabel dan berkas hash checksum dari GitHub Releases:
curl -LO https://github.com/budicuy/dolphin-hud/releases/latest/download/dolphin-hud-linux-x86_64.tar.gz
curl -LO https://github.com/budicuy/dolphin-hud/releases/latest/download/dolphin-hud-linux-x86_64.tar.gz.sha256

# 2. Verifikasi integritas arsip secara kriptografis:
sha256sum -c dolphin-hud-linux-x86_64.tar.gz.sha256

# 3. Ekstrak pustaka dan biner ke folder pengguna (~/.local):
mkdir -p ~/.local/lib/dolphin-hud ~/.local/bin ~/.local/share/vulkan/implicit_layer.d
tar -xzf dolphin-hud-linux-x86_64.tar.gz -C ~/.local/lib/dolphin-hud/
cp -f ~/.local/lib/dolphin-hud/dolphin-hud ~/.local/bin/dolphin-hud
chmod 755 ~/.local/bin/dolphin-hud ~/.local/lib/dolphin-hud/libdolphin_hud.so

# 4. Hasilkan berkas manifes Vulkan implicit layer:
cat > ~/.local/share/vulkan/implicit_layer.d/VkLayer_DOLPHIN_HUD_overlay.json << EOF
{
    "file_format_version": "1.2.1",
    "layer": {
        "name": "VK_LAYER_DOLPHIN_HUD_overlay",
        "type": "GLOBAL",
        "library_path": "$HOME/.local/lib/dolphin-hud/libdolphin_hud.so",
        "api_version": "1.3.0",
        "implementation_version": "1",
        "description": "Dolphin HUD Minimalist Performance Overlay Layer",
        "functions": {
            "vkNegotiateLoaderLayerInterfaceVersion": "vkNegotiateLoaderLayerInterfaceVersion",
            "vkGetInstanceProcAddr": "vkGetInstanceProcAddr",
            "vkGetDeviceProcAddr": "vkGetDeviceProcAddr"
        },
        "enable_environment": {
            "DOLPHIN_HUD": "1"
        },
        "disable_environment": {
            "DISABLE_DOLPHIN_HUD": "1"
        }
    }
}
EOF
```

### Izin Akses Perangkat Keras, Transparansi `sudo` & Model Keamanan
> [!NOTE]
> **Arsitektur Bebas Sudo**
> Dolphin HUD beroperasi tanpa hak root untuk seluruh fitur, termasuk metrik daya CPU:
> - **Shortcut Keyboard & Navigasi GUI In-Game**: Ditangani langsung secara in-process melalui hooked event queue Wayland display (`wl_keyboard` / `wl_pointer`) dan X11 tanpa memerlukan grup `input` atau akses root `/dev/input/event*`.
> - **Metrik RAM**: Kapasitas memori dinamis, konsumsi game resident (`VmRSS`), Swap/ZRAM, dan memory stall pressure (PSI) dibaca secara aman langsung dari `/proc/meminfo`, `/proc/self/status`, dan `/proc/pressure/memory` (100% world-readable).
> - **Telemetri Grafis**: FPS, frametimes, dan sensor GPU (NVIDIA NVML, AMD sysfs, Intel Level Zero + DRM hibrida) beroperasi penuh tanpa hak root.
> - **Daya CPU 3-Lapis (Tidak Pernah `0 W` Meski Tanpa Sudo)**:
>   1. **Lapis 1 (Sensor Hardware Langsung)**: Membaca sensor daya `hwmon` bebas sudo (`amd_energy`, `zenergy`, `zenpower`, `k10temp`) atau counter RAPL `/sys/class/powercap/*rapl*/energy_uj` jika sudah dapat dibaca.
>   2. **Lapis 2 (Estimasi Dinamis TDP Bebas Sudo)**: Jika counter RAPL dikunci ke root (`0400`), Dolphin HUD otomatis membaca batas daya paket (`constraint_0_max_power_uw` PL1 pada Intel/AMD yang berizin `0444`) atau nilai TDP model CPU lalu menghitung daya secara dinamis berdasarkan beban kerja CPU dan rasio frekuensi boost.
>   3. **Lapis 3 (Aturan udev `0440` Terbatas Opsional)**: Bagi pengguna yang menginginkan pembacaan counter energi hardware RAPL secara langsung, `dolphin-hud --setup` menyediakan aturan udev terbatas untuk grup `render`.

> [!IMPORTANT]
> **Tindakan Sudo dan Mitigasi Platypus (CVE-2020-8694)**
> Game dan hook overlay tidak pernah dijalankan sebagai root. Akses sudo bersifat opsional dan hanya diminta jika pengguna menyetujui pemasangan aturan udev RAPL saat instalasi atau memilih pembersihan sistem saat uninstalasi:
> 1. **Saat menjalankan `dolphin-hud --setup` (atau menyetujui prompt di `install.sh`)**:
>    - Membuat satu berkas aturan udev di `/etc/udev/rules.d/99-dolphin-hud-rapl.rules` yang berisi:
>      ```udev
>      SUBSYSTEM=="powercap", ACTION=="add|change", KERNEL=="*rapl*", ATTR{energy_uj}!="", GROUP="render", MODE="0440"
>      SUBSYSTEM=="powercap", ACTION=="add|change", KERNEL=="*rapl:*", ATTR{energy_uj}!="", GROUP="render", MODE="0440"
>      ```
>    - Mengapa menggunakan `GROUP="render", MODE="0440"` dan bukan `0444`? Kernel Linux membatasi file `energy_uj` (`0400`) untuk memitigasi serangan side-channel **Platypus** (`CVE-2020-8694`). Alih-alih membuka izin baca ke semua akun di sistem (`0444`), Dolphin HUD membatasi izin baca (`0440`) hanya untuk grup `render` (pengguna lokal desktop/GPU gaming Anda), sehingga layanan latar belakang atau proses asing tanpa grup `render` tetap terblokir.
>    - Memuat ulang aturan udev dengan perintah `sudo udevadm control --reload-rules` dan `sudo udevadm trigger --subsystem-match=powercap`.
>    - Jika terdeteksi instalasi Flatpak Steam (`~/.var/app/com.valvesoftware.Steam`), memastikan kepemilikan folder manifes Vulkan Implicit Layer tetap milik akun pengguna biasa Anda (`chown -R $USER`).
> 2. **Saat menjalankan `dolphin-hud --uninstall`**:
>    - Seluruh file utama di ruang pengguna (`~/.local/lib/dolphin-hud`, `~/.local/bin/dolphin-hud`, manifes layer Vulkan, dan `~/.config/dolphin-hud`) dihapus **terlebih dahulu tanpa `sudo`**.
>    - Jika Anda tidak pernah mengaktifkan `sudo` saat instalasi, maka `dolphin-hud --uninstall` langsung selesai secara instan tanpa menanyakan `sudo` sama sekali.
>    - Hanya jika file `/etc/udev/rules.d/99-dolphin-hud-*.rules` terdeteksi di sistem, skrip akan menanyakan konfirmasi opsional `[y/N]` apakah Anda ingin sekalian menghapus file aturan udev tersebut dengan `sudo` (Anda bebas menekan `N`/`Enter` untuk melewati `sudo`).

> [!NOTE]
> **Verifikasi Izin Sensor**
> Izin sensor RAPL opsional dapat dikonfigurasi atau diperiksa kapan saja:
> ```bash
> ~/.local/bin/dolphin-hud --setup
> ```
> Untuk memeriksa status keterbacaan sensor hardware pada akun Anda:
> ```bash
> ~/.local/bin/dolphin-hud --status
> ```

> [!TIP]
> **Batasan Hak Akses**
> Seluruh proses game dan overlay berjalan murni dengan hak akses pengguna biasa. Hak akses root tidak pernah diminta saat gameplay berlangsung.

### Uninstall 1 Perintah (Hapus Bersih Secara Lokal)
```bash
~/.local/bin/dolphin-hud --uninstall
```

---

## 3. Cara Pakai di Steam, Lutris, Heroic & Terminal

### 1. Steam (Game Proton & Native — Sangat Direkomendasikan)
Klik kanan game di Steam -> **Properties** -> **General** -> **Launch Options**:
```bash
~/.local/bin/dolphin-hud %command%
```
*(Atau injeksi murni Vulkan layer tanpa LD_PRELOAD: `DOLPHIN_HUD=1 %command%`. Penggunaan `~/.local/bin/dolphin-hud %command%` sangat direkomendasikan pada game Steam Proton agar isolasi mouse, rotasi kamera, dan tombol klik terisolasi sempurna saat menu GUI overlay dibuka).*

> [!NOTE]
> Seluruh game Windows yang berjalan melalui Proton, DXVK, serta game native Linux (Vulkan & OpenGL) bekerja langsung dengan `~/.local/bin/dolphin-hud %command%`.

### 2. Peluncuran Terminal (Executable Native & Wine/Proton)
Jalankan game apa saja langsung dari terminal:
```bash
~/.local/bin/dolphin-hud ./game_anda
```

### 3. Lutris & Heroic Games Launcher
Buka **Game Settings / Configuration** -> **System / Environment Variables** -> Tambahkan:
- **Key**: `DOLPHIN_HUD`
- **Value**: `1`

### 4. Terminal / Command Line
```bash
# Menjalankan game atau aplikasi berbasis Vulkan:
DOLPHIN_HUD=1 ./nama_game

# Menjalankan game atau aplikasi berbasis OpenGL:
~/.local/bin/dolphin-hud ./nama_game
```

### Peringatan Terkait Anti-Cheat (EAC, BattlEye, VAC, Ricochet)
> [!WARNING]
> **Game Online Multiplayer dan Anti-Cheat (EAC, BattlEye, VAC, Ricochet)**
> Serupa dengan MangoHud, OBS Game Capture, dan ReShade, Dolphin HUD bekerja dengan menyisipkan hook ke pipeline rendering grafis via Vulkan implicit layer atau `LD_PRELOAD`.
> Kendati overlay hanya memantau performa, perangkat lunak anti-cheat pada game multiplayer kompetitif (seperti Easy Anti-Cheat, BattlEye, Valve Anti-Cheat, atau Ricochet) dapat mendeteksi injeksi pustaka pihak ketiga sebagai pelanggaran integritas, yang berisiko menggagalkan peluncuran game atau memicu sanksi akun.
>
> **Rekomendasi:** Saat memainkan game online kompetitif dengan anti-cheat, nonaktifkan overlay dengan menyetel `DOLPHIN_HUD=0 %command%` atau hapus variabel `DOLPHIN_HUD` dari launch options.

### Kompatibilitas Game 32-Bit
> [!NOTE]
> Dolphin HUD dibangun sebagai pustaka 64-bit (`x86_64`) untuk game Linux dan Proton modern. Saat menjalankan game 32-bit lawas, loader sistem mengabaikan layer 64-bit ini tanpa menimbulkan kesalahan sistem, dan tampilan HUD tidak muncul.

---

## 4. Panduan Menu In-Game GUI & Tombol Shortcut

Saat game berjalan dengan `DOLPHIN_HUD=1`, gunakan tombol shortcut berikut. Kedua pintasan mendukung **perekaman interaktif 1 tombol atau kombinasi 2 tombol (`Modifier + Tombol`, misal `Alt + F` atau `Ctrl + Shift`)** langsung di Kolom 1 GUI:

| Tombol Default | Fungsi |
| :--- | :--- |
| **`Insert` / `F12`** | Membuka atau Menutup menu **`Dolphin HUD Configuration`** |
| **`F11`** | Menyembunyikan atau Menampilkan HUD dengan cepat tanpa membuka menu |
| **`ESC`** | Menutup menu GUI (atau membatalkan perekaman tombol pintas) dan mengembalikan kursor ke game |

> [!TIP]
> **Steam Deck dan Perangkat Handheld**
> Untuk membuka menu pada perangkat handheld tanpa keyboard fisik, petakan tombol grip belakang (seperti `L4` atau `R4`) ke `F12` atau `Insert` melalui **Steam Controller Settings -> Edit Layout**. Slider **GUI Scale (50%–200%)** di Kolom 1 menyesuaikan ukuran antarmuka untuk layar beresolusi tinggi atau layar kecil.

### 4 Pilihan Preset di Dalam GUI
- **`Minimal`**: Hanya menampilkan `FPS` dan `Frametime (ms)`.
- **`Standard`**: Menampilkan `FPS`, `Frametime`, `GPU (Load, Clock, Temp)`, `CPU (Load, Clock, Temp)`, dan `RAM`.
- **`Advance`**: Menampilkan lengkap **31 sensor** (`FPS`, `AVG`, `1% Low`, `0.1% Low`, `Frametime`, 8 sensor `GPU` termasuk `VRAM Clock`, 6 sensor `CPU` termasuk `All-Core Load` & `All-Core Clock`, 4 sensor `RAM/Memori`, `Disk I/O & Suhu NVMe`, `Kecepatan Jaringan`, `Render API`, `Model GPU/CPU`, `Local Clock`, dan `Battery & Power`).
- **`Custom`**: Kustomisasi kombinasi sensor dan tata letak favoritmu lalu simpan langsung ke `~/.config/dolphin-hud/config.ini`.

### Smart Color Alerts (14 Metrik) & Ambang Batas
Saat opsi **Smart Color Alerts (Yellow/Red)** diaktifkan di GUI, Dolphin HUD memberikan peringatan warna dinamis pada 14 metrik performa dan perangkat keras:
- **Suhu GPU & CPU**: **Kuning** saat **`>= 72°C`**, **Merah** saat **`>= 82°C`**
- **Suhu NVMe / SSD**: **Kuning** saat **`>= 65°C`**, **Merah** saat **`>= 75°C`**
- **Beban Kerja GPU, CPU & Per-Core**: **Kuning** saat **`>= 80%`**, **Merah** saat **`>= 95%`**
- **Pemakaian VRAM GPU**: **Kuning** saat **`>= 80%`**, **Merah** saat **`>= 92%`**
- **Kecepatan Kipas GPU**: **Kuning** saat **`>= 75%`**, **Merah** saat **`>= 90%`**
- **Memori RAM Sistem & Game**: **Kuning** saat **`>= 80%`**, **Merah** saat **`>= 90%`**
- **Swap / ZRAM**: **Kuning** saat **`>= 50%`** (atau `>= 2 GB`), **Merah** saat **`>= 80%`** (atau `>= 4 GB`)
- **Memory Pressure (PSI)**: **Kuning** saat **`>= 5%`**, **Merah** saat **`>= 20%`**
- **Kecepatan Disk I/O**: **Kuning** saat **`>= 500 MB/s`**, **Merah** saat **`>= 1500 MB/s`**
- **FPS, 1% Low, 0.1% Low & Frametime**: **Kuning** saat FPS `< 45` (atau Frametime `> 22.2 ms`), **Merah** saat FPS `< 30` (atau Frametime `> 33.3 ms`)
- **Baterai (Discharging)**: **Kuning** saat **`<= 25%`**, **Merah** saat **`<= 12%`**

---

## 5. Dukungan Perangkat Keras & Daftar 31 Sensor

### Matriks Kompatibilitas Perangkat Keras

| Komponen | Vendor & Driver yang Didukung | Sumber Data Linux & Hierarki Fallback |
| :--- | :--- | :--- |
| **GPU NVIDIA** | Driver NVIDIA Proprietary / Open (`nvidia`) | `libnvidia-ml.so.1` (NVML runtime `dlopen`) dengan prioritas GPU diskrit (`dGPU`) multi-GPU via PCI ID & ukuran VRAM |
| **GPU & APU AMD** | AMD Radeon Discrete & APU (`amdgpu`) | `/sys/class/drm/card*/device` + `hwmon` + `gpu_metrics` + estimasi lebar bus & bandwidth VRAM 5-lapis + `mem_info_gtt_*` + `pci.ids` |
| **GPU Intel** | Intel Arc Discrete & Iris/UHD (`xe`, `i915`) | Intel Level Zero Sysman (`libze_loader.so.1` runtime `dlopen`) dengan fallback hibrida per-metrik ke `/sys/class/drm/card*` + `hwmon` + `intel-rapl` |
| **CPU Intel** | Intel Core & Core Ultra | `/proc/cpuinfo`, `/proc/stat` (Total & All-Core), `cpufreq`, `coretemp`, `intel-rapl` (`0440` grup `render`) + fallback estimasi dinamis TDP PL1 |
| **CPU AMD** | AMD Ryzen / Threadripper / Custom APU | `/proc/cpuinfo`, `/proc/stat` (Total & All-Core), `cpufreq`, `k10temp`/`zenpower` (prioritas `Tdie` di atas `Tctl`), `amd_energy`/`zenergy`/`amd-rapl` + fallback estimasi dinamis TDP |
| **Memori RAM** | DDR3, DDR4, DDR5, LPDDR4, LPDDR5 | `/proc/meminfo`, `/proc/self/status`, `/proc/pressure/memory` (100% bebas sudo) |
| **Storage & Jaringan** | NVMe, SATA SSD/HDD & Ethernet/Wi-Fi | `/proc/diskstats`, `/sys/class/hwmon` (`nvme`/`drivetemp`), `/proc/net/dev` (100% bebas sudo) |
| **Baterai & Daya** | Standar ACPI / Linux Power Supply (`BAT0`, `BAT1`) | `/sys/class/power_supply/BAT*/{capacity,power_now,status}` (otomatis disabled di Desktop PC) |

### Daftar Lengkap 31 Sensor

| # | Nama Sensor | Grup | Informasi yang Ditampilkan | Contoh di HUD |
| :--- | :--- | :--- | :--- | :--- |
| `01` | **FPS Counter** | `FPS` | Jumlah frame per detik saat ini | `144` |
| `02` | **FPS Average** | `FPS` | Rata-rata FPS selama 3,5 detik terakhir | `AVG: 138` |
| `03` | **FPS 1% Low** | `FPS` | Rata-rata 1% frame paling lambat (indikator kelancaran) | `1%: 112` |
| `04` | **FPS 0.1% Low** | `FPS` | Rata-rata 0,1% frame paling lambat (*micro-stutter*) | `0.1%: 95` |
| `05` | **Frame Time** | `FPS` | Waktu yang dibutuhkan untuk merender 1 frame (milidetik) | `6.9 ms` |
| `06` | **GPU Load** | `GPU` | Persentase beban kerja core GPU | `98%` |
| `07` | **GPU Core Clock** | `GPU` | Kecepatan frekuensi core GPU saat ini | `2430 MHz` |
| `08` | **GPU VRAM Clock** | `GPU` | Kecepatan frekuensi memori VRAM GPU saat ini | `VCLK: 2200 MHz` |
| `09` | **GPU VRAM** | `GPU` | Pemakaian memori VRAM GPU dalam GB (termasuk GTT di APU & `VK_EXT_memory_budget`) | `6.4 GB` |
| `10` | **GPU Bandwidth** | `GPU` | Kecepatan transfer bandwidth memori VRAM + PCIe aktif | `165.4 GB/s` |
| `11` | **GPU Temp** | `GPU` | Suhu GPU dalam derajat Celcius | `65 °C` |
| `12` | **GPU Fan** | `GPU` | Persentase kecepatan putaran kipas GPU | `FAN: 55%` |
| `13` | **GPU Power** | `GPU` | Konsumsi daya listrik GPU dalam Watt | `185 W` |
| `14` | **CPU Load** | `CPU` | Persentase pemakaian total seluruh thread CPU | `42%` |
| `15` | **CPU All-Core Load** | `CPU` | Persentase beban kerja setiap thread CPU secara individual | `C0:45% C1:38%` |
| `16` | **CPU Clock** | `CPU` | Kecepatan frekuensi core CPU tertinggi yang sedang aktif | `5050 MHz` |
| `17` | **CPU All-Core Clock** | `CPU` | Kecepatan frekuensi masing-masing core CPU dalam MHz | `C0:5050MHz` |
| `18` | **CPU Power** | `CPU` | Konsumsi daya listrik CPU dalam Watt (RAPL/hwmon atau estimasi TDP) | `58 W` |
| `19` | **CPU Temp** | `CPU` | Suhu prosesor CPU (`Tdie`) dalam derajat Celcius | `62 °C` |
| `20` | **System RAM** | `RAM` | Pemakaian RAM sistem dalam GB & persen dengan peringatan warna | `9.2 GB 60%` |
| `21` | **Game RAM** | `RAM` | Memori fisik (VmRSS) khusus yang dipakai oleh game ini saja | `GAME: 4.8 GB` |
| `22` | **Swap / ZRAM** | `RAM` | Pemakaian swap / zram aktif dalam GB | `SWAP: 1.2 GB` |
| `23` | **Memory Pressure** | `RAM` | Metrik Linux PSI (persentase stall memori 10 detik terakhir) | `PSI: 2.1%` |
| `24` | **Disk I/O Speed** | `SYS` | Kecepatan baca / tulis penyimpanan fisik (Read / Write) | `DSK: 120.0R 45.0W MB/s` |
| `25` | **Disk / NVMe Temp** | `SYS` | Suhu perangkat penyimpanan NVMe / SSD dalam Celcius | `NVME: 46 °C` |
| `26` | **Network Speed** | `SYS` | Kecepatan unduh / unggah jaringan aktif (Download / Upload) | `NET: 12.4D 1.2U MB/s` |
| `27` | **Render API** | `SYS` | Engine grafis yang digunakan game (`VULKAN`, `DX12`, `DX11`, `DX9`, `OPENGL`) | `VULKAN` |
| `28` | **GPU Model** | `SYS` | Nama model kartu grafis GPU diskrit / terintegrasi | `GTX 1660 SUPER` |
| `29` | **CPU Model** | `SYS` | Nama model prosesor CPU yang terdeteksi | `Ryzen 7 7800X3D` |
| `30` | **Local Clock** | `SYS` | Jam lokal sistem saat ini (`HH:MM`) | `21:45` |
| `31` | **Battery & Power** | `SYS` | Persentase baterai, daya Watt, dan status cas (otomatis disabled di PC Desktop) | `BAT: 82% (16.5W+)` |

---

## 6. Tech Stack & Arsitektur Sistem

| Bagian | Teknologi | Keunggulan Utama |
| :--- | :--- | :--- |
| **Bahasa & Build** | **C++26**, **Clang/LLVM 23 + LLD**, **ThinLTO (`-O3`)** | Arsitektur ISO C++26 zero-heap inline storage (`std::inplace_vector`), Pack Indexing, analitik frametime SIMD, ThinLTO, `-fno-plt`, stack canaries, deteksi bug ASan/UBSan & static libstdc++. |
| **Intersepsi Grafis** | **Vulkan Layer (`1.3`)** + **GLX/EGL Hook** | Menangkap fungsi `vkQueuePresentKHR`, `glXSwapBuffers`, dan `eglSwapBuffers`. |
| **Antarmuka UI** | **Dear ImGui (`v1.91.6`)** | Renderer teks dua warna dengan *outline/shadow* & dashboard 2-Column Balanced tanpa tab. |
| **Penangkap Input** | **In-Process Wayland & X11 Hooks + `evdev`** | Zero-sudo in-process Wayland `wl_keyboard`/`wl_pointer` hooking & pembacaan `evdev` non-blocking dengan `EVIOCGRAB`. |
| **Mesin Sensor** | **Thread Pekerja Asinkron (500ms)** | Nol alokasi memori per frame; pembacaan data ke layar bebas hambatan (*lock-free*). |

```mermaid
flowchart TD
    Env["Launch Option: DOLPHIN_HUD=1"] --> Init["Manajer Konfigurasi (~/.config/dolphin-hud/config.ini)"]
    subgraph GameProcess["Proses Game (Vulkan / Proton / DXVK / vkd3d / OpenGL)"]
        VK["Vulkan Loader (VkLayer_DOLPHIN_HUD_overlay)"] --> HUD["Dashboard 2-Column Balanced & In-Game GUI"]
        GL["OpenGL Wrapper (glXSwapBuffers / eglSwapBuffers)"] --> HUD
        Input["In-Process Wayland + X11 + evdev Input Manager"] --> HUD
        HUD <--> Init
        subgraph Worker["Thread Sensor Latar Belakang (Setiap 500ms)"]
            NV["NVIDIA: libnvidia-ml.so.1 (D3cold Safe)"]
            DRM["AMD & Intel: Level Zero + /sys/class/drm + hwmon + pci.ids"]
            CPU["CPU, RAM, Storage & Net: /proc + cpufreq + RAPL + hwmon"]
        end
        Worker -->|Snapshot Bebas Hambatan| HUD
    end
```

### Tolok Ukur Performa Riil & Pemakaian Sumber Daya (Data Empiris)

Untuk transparansi penuh tanpa spekulasi, beban overhead Dolphin HUD diuji secara terisolasi langsung pada perangkat keras fisik (**Intel Core i3-12100F @ 4.10 GHz, NVIDIA GeForce GTX 1660 SUPER, Linux 6.x Wayland**) selama **10.000 frame berturut-turut** dan **500 siklus telemetri hardware** menggunakan glibc `mallinfo2()` dan `std::chrono::high_resolution_clock`:

| Metrik / Skenario | Hasil Ukur Riil | Dampak Performa & Sumber Daya |
| :--- | :---: | :--- |
| **Render HUD (Minimal: 2 Sensor)** | **1,97 μs** (0,002 ms) / frame | **0,01%** dari 1 core CPU @ 60 FPS (0,03% @ 144 FPS) |
| **Render HUD (Standard: 9 Sensor)** | **4,43 μs** (0,004 ms) / frame | **0,03%** dari 1 core CPU @ 60 FPS (0,06% @ 144 FPS) |
| **Render HUD (Advance: 31 Sensor)** | **7,67 μs** (0,008 ms) / frame | **0,05%** dari 1 core CPU @ 60 FPS (0,11% @ 144 FPS) |
| **Menu GUI In-Game (3-Kolom)** | **64,71 μs** (0,065 ms) / frame | **0,39%** dari 1 core CPU @ 60 FPS (0,93% @ 144 FPS) |
| **Thread Telemetri Latar Belakang** | **226,77 μs** (0,22 ms) / poll | **0,045%** dari 1 core CPU (membaca NVML, RAPL, procfs tiap 500ms) |
| **Struktur Data Core C++** | **8,66 KB** (8.864 byte) | Total gabungan `TelemetryCollector`, `HudConfig`, & state core |
| **Alokasi Heap Runtime** | **~372 KB** (0,36 MB) | State Dear ImGui, metadata glyph font, dan buffer format teks |
| **Texture Atlas Font (Bitmap)** | **4,00 MB** (1024x1024 RGBA32) | Glyph font resolusi tinggi OpenSans-Bold & VeraMono-Bold |
| **Geometri Draw per Frame** | **11,34 KB** total | Vertex buffer 9,69 KB + Index buffer 1,65 KB |
| **Kestabilan Heap per Frame** | **0 byte / frame** | Terverifikasi **zero-heap allocation** sepanjang 10.000 frame |

> [!NOTE]
> **Ringkasan Konsumsi Sumber Daya**
> - **Rentang Penggunaan CPU:** **0,01% – 0,05% dari 1 core CPU** saat bermain game pada 60 FPS (**0,03% – 0,11% @ 144 FPS**); thread telemetri hardware menambah **~0,045% dari 1 core**. Beban terhadap total prosesor multi-core adalah **< 0,01% dari total kapasitas CPU**.
> - **Rentang Pemakaian Memori (RAM):** **~4,5 MB** memori internal & font atlas (**~17 MB** total VmRSS proses terisolasi), dengan **0 byte/frame** alokasi heap saat gameplay berjalan.
> - **Transparansi Perangkat Uji:** Tolok ukur empiris langsung di atas diukur pada sistem uji referensi Linux kami (**Intel Core i3-12100F @ 4.10 GHz, NVIDIA GeForce GTX 1660 SUPER, Linux 6.x Wayland**). Implementasi telemetri AMD Radeon (`amdgpu`/`hwmon`) dan Intel Arc (`i915`/`xe`/Level Zero) divalidasi menggunakan suite modular pengujian otomatis doctest (`./build/dolphin_hud_test`). Kontribusi hasil pengujian pada perangkat keras AMD dan Intel Arc dapat dikirimkan melalui issues atau pull requests.

---

## 7. Panduan Pengembang (Build dari Source, Sanitizers & Pengujian)

Bagi pengembang (*developer*) yang ingin memodifikasi kode sumber atau melakukan kompilasi manual:

### 1. Persyaratan Sistem & Toolchain (Requirements)

Untuk mengompilasi Dolphin HUD dari kode sumber, pastikan lingkungan Anda memenuhi spesifikasi berikut:

| Kebutuhan | Versi Minimum / Spesifikasi | Fungsi |
| :--- | :--- | :--- |
| **Kompiler C++** | **Clang 19+** (Direkomendasikan Clang 23) | Implementasi murni native ISO C++26 (`-std=c++26`) |
| **Sistem Build** | **CMake >= 3.25** & **Ninja** | Orkestrasi kompilasi multi-threaded cepat |
| **Linker** | **LLD (`lld`)** | Fast linking dengan optimasi ThinLTO (`-flto=thin`) |
| **API Grafis** | **Vulkan Headers & Loader (>= 1.3)** & **libglvnd (OpenGL / EGL)** | Intersepsi swapchain presentasi frame |
| **Windowing & Input** | **libX11**, **Header klien Wayland**, **Linux evdev** (`linux-api-headers`) | Penangkapan input in-game & kontrol kursor |
| **Database Hardware** | **hwdata** atau **pci.ids** | Identifikasi nama kartu grafis GPU diskrit/terintegrasi |
| **Peralatan Asset** | **Python 3.8+** | Menghasilkan header C++ font tertanam dari berkas TTF |

> [!NOTE]
> **Arsitektur ISO C++26**
> - **Dukungan Standar Library Native:** Menggunakan murni native ISO C++26 `<inplace_vector>` (`std::inplace_vector`) dan Pack Indexing bahasa (`Types...[N]` dan `args...[N]`), membutuhkan Clang 19+ (Direkomendasikan Clang 23).
> - **Nol Polyfill & Shim:** Bebas dari polyfill atau fallback standar lama. Ditegakkan melalui gerbang `FATAL_ERROR` CMake untuk menjamin standar bahasa modern dan verifikasi waktu kompilasi yang ketat.
> - **Mengapa C++26?** Menjamin nol alokasi heap (*zero-heap churn*) di loop render per frame melalui penyimpanan vektor inline dan ekspansi pack saat kompilasi.

### 2. Clone, Compile & Jalankan Pengujian Simulasi 5 Perangkat
```bash
git clone https://github.com/budicuy/dolphin-hud.git
cd dolphin-hud

# 1. Kompilasi Performa Ekstrem dengan Clang 23 + LLD + ThinLTO (-O3 Extreme)
./scripts/build_clang.sh

# 2. Jalankan rangkaian pengujian otomatis modular doctest pada profil perangkat, verifikasi ABI, dan ketahanan memori:
./build/dolphin_hud_test

# 3. (Opsional) Instal build lokal langsung ke ~/.local (offline / tanpa download):
./scripts/install.sh

# 4. (Opsional) Jalankan pendeteksi bug AddressSanitizer + LeakSanitizer + UBSan:
./scripts/run_sanitizers.sh

# 5. (Opsional) Jalankan analisis kode statis otomatis Clang-Tidy:
ninja -C build clang-tidy
```

### Struktur Proyek
```text
dolphin-hud/
├── .github/workflows/ci.yml             # Otomatisasi CI build, pengujian 5 perangkat, matriks multi-distro & rilis GitHub
├── .clang-tidy                          # Aturan analisis statis memori & keamanan kode C++
├── CMakeLists.txt                       # Konfigurasi build C++26 dengan ThinLTO, LLD, ASan/UBSan & static libstdc++
├── install.sh                           # Skrip instalasi instan curl
├── manifest/
│   ├── libdolphin_hud.version                # Peta ekspor simbol (menyembunyikan simbol internal dari game)
│   └── VkLayer_DOLPHIN_HUD_overlay.json.in   # Templat manifes Vulkan Implicit Layer
├── README.md / README.id.md             # Dokumentasi lengkap Bahasa Inggris & Bahasa Indonesia
├── scripts/
│   ├── build_clang.sh                   # Skrip kompilasi Clang 23 + LLD + ThinLTO
│   ├── dolphin-hud.in                        # Skrip pembungkus CLI manajemen & LD_PRELOAD OpenGL
│   ├── gen_embedded_fonts.py            # Konversi file font TTF menjadi C++ byte array
│   ├── install.sh / uninstall.sh        # Skrip instalasi & uninstalasi build lokal pengembang
│   ├── package_release.sh               # Pembuat paket rilis standalone untuk distribusi portabel
│   ├── run_sanitizers.sh                # Skrip pengujian AddressSanitizer, LeakSanitizer & UBSan
│   ├── test_e2e_install.sh              # Pengujian end-to-end siklus hidup instalasi & uninstalasi sandbox
│   └── test_vulkan_headless.sh          # Pengujian rendering Vulkan headless & swapchain Mesa Lavapipe
├── src/
│   ├── core/                            # Pengelola konfigurasi, parser INI, pack_indexing native C++26
│   ├── input/                           # Hook Wayland + X11 in-process & pengunci mouse Linux evdev
│   ├── layer/                           # Vulkan Implicit Layer, hook OpenGL GLX/EGL & glibc_compat.cpp
│   ├── telemetry/                       # Telemetri GPU/CPU/Storage/Net multi-vendor & analitik frametime
│   └── ui/                              # Menu GUI 2-kolom Dear ImGui, HUD two-tone & font embedded
└── tests/
    ├── test_main.cpp                    # Entrypoint doctest, CLI filter & dispatcher flag probe
    ├── test_common.hpp                  # RAII ScopedTempDir, binary locator & shim doctest
    ├── suites/                          # Suite pengujian modular (core, telemetri, layer ABI, input)
    └── tools/                           # Tool CLI diagnostik sensor probe hardware
```

---

## 8. Troubleshooting & Tanya Jawab (FAQ)

1. **Penanganan input, isolasi kursor mouse, dan tombol shortcut:**
   - **Mencegah klik mouse tembus ke game (Steam Proton & Native)**: Pada game Steam Proton, gunakan launch options `~/.local/bin/dolphin-hud %command%`. Dolphin HUD menangkap kursor mouse secara in-process dengan `EVIOCGRAB` non-blocking sehingga klik mouse saat menavigasi menu GUI tidak akan bocor ke game, kamera tidak berputar sendiri, dan tidak ada kursor ganda (*double cursor*).
   - **Menutup menu GUI**: Menekan `ESC` (atau tombol pintas Toggle Menu, `Insert` / `F12`) langsung menutup menu konfigurasi GUI dan mengembalikan kendali mouse ke game.
2. **Mekanisme `sudo` dan pembacaan daya CPU:**
   - **100% Bebas Sudo secara Default**: Dolphin HUD diinstal dan dijalankan sepenuhnya di ruang pengguna (`~/.local/`). Seluruh metrik (FPS, frametime, sensor GPU NVIDIA/AMD/Intel, RAM, Swap, PSI, Disk I/O, NVMe, Jaringan, dan shortcut input) beroperasi tanpa memerlukan hak root maupun grup khusus.
   - **Daya CPU Tanpa Sudo**: Jika counter RAPL dikunci root (`0400`), Dolphin HUD secara otomatis menggunakan Lapis 2 (estimasi dinamis Watt berbasis batas daya PL1 `constraint_0_max_power_uw` dan rasio frekuensi boost)—angka Watt tetap akurat dan tidak pernah bernilai `0 W`.
   - **Kapan Sudo Dibutuhkan?**: Akses `sudo` hanya opsional saat Anda menjalankan `~/.local/bin/dolphin-hud --setup` jika Anda secara spesifik ingin membaca counter energi hardware RAPL langsung. Perintah ini membuat aturan udev berizin terbatas `GROUP="render", MODE="0440"` untuk memitigasi serangan side-channel Platypus (`CVE-2020-8694`).
3. **Mengembalikan pengaturan ke default:**
   - Pada menu in-game GUI (`Insert` / `F12`), pilih **File -> Reset to Standard Default** di bilah menu atas, atau hapus berkas `~/.config/dolphin-hud/config.ini`.
4. **Kompatibilitas anti-cheat di game online:**
   - Lihat [Peringatan Terkait Anti-Cheat](#peringatan-terkait-anti-cheat-eac-battleye-vac-ricochet). Untuk game kompetitif online dengan proteksi EAC, BattlEye, VAC, atau Ricochet, nonaktifkan overlay dengan `DOLPHIN_HUD=0 %command%` atau hapus variabel `DOLPHIN_HUD` dari launch options.
5. **Dukungan game 32-bit:**
   - Dolphin HUD menargetkan game 64-bit (`x86_64`). Saat game 32-bit dijalankan, loader sistem melewati layer 64-bit secara otomatis dan overlay tidak akan ditampilkan.

---

## 9. Kontribusi, Kredit & Lisensi

### Kontribusi
Kontribusi kode, laporan kendala (*Issues*), maupun masukan pengujian di berbagai perangkat sangat disambut! Sebelum mengirimkan *Pull Request*, pastikan seluruh rangkaian pengujian modular doctest dan pengujian ketahanan memori lulus (`PASS`) dengan menjalankan `./build/dolphin_hud_test`.

### Kredit & Penghargaan
- **[Dear ImGui](https://github.com/ocornut/imgui)** oleh Omar Cornut — Pustaka antarmuka grafis *Immediate Mode* yang menjadi fondasi tampilan HUD dan menu interaktif.
- **Khronos Group** — Spesifikasi standar Vulkan Implicit Layer dan OpenGL.
- **Komunitas Kernel Linux** — Pengembang subsistem `drm`, `amdgpu`, `i915`/`xe`, `hwmon`, dan `powercap`.
- **Open Sans & Bitstream Vera** — Font TrueType open-source yang ditanamkan di dalam program.

### Lisensi
Didistribusikan di bawah lisensi **[MIT License](LICENSE)**.
