# Desain Arsitektur — Dolphin HUD `v0.2.0` (100% Pure Rust `#![no_std]` Single-Process Engine)

- **Tanggal:** 2026-12-09
- **Topik:** `pure-rust-nostd-v2`
- **Repositori:** `/home/budicuy/Dokumen/PROJEK/PROJEK/dolphin-hud` (`github.com/budicuy/dolphin-hud`)
- **Versi Target:** `0.2.0` *(usulan agen: mengikuti skema pre-1.0 ekosistem `dolphin-*`; user dapat mengubah ke `2.0.0` jika menginginkan major bump)*
- **Skala Pekerjaan:** Proyek perombakan arsitektur penuh (*full architectural rewrite*)

---

## 1. Tujuan, Latar Belakang, & Batasan

### Intent & Why
Pada `v0.1.0`, `dolphin-hud` memakai arsitektur 2 proses (`libdolphin_hud.so` + daemon `dolphin-hud-ui` + IPC Unix socket/`memfd` + `zwlr_layer_shell_v1` Wayland overlay + bundled `dolphin-hud-ffmpeg`). Dalam pemakaian nyata ditemukan dua masalah utama:
1. **Terasa lebih berat dari MangoHud** karena rasterisasi bitmap penuh di CPU (`swash` + `cpu_canvas`), salinan memori berlapis (`memfd` → `Arc<[u8]>` → Vulkan staging buffer), polling sensor yang mengalokasikan `String`/`Vec` tiap 500 ms, serta proses daemon terpisah.
2. **Overlay Wayland menimpa jendela aplikasi lain** saat Alt+Tab karena `zwlr_layer_shell_v1` hidup di lapisan global compositor, bukan di dalam *swapchain* game.

Perombakan ini bertujuan membangun ulang `dolphin-hud` menjadi **engine single-process seringan MangoHud** yang **100% Pure Rust + `#![no_std]` tanpa kompromi** (nol file `.c`/`.h`, nol `libstd` di artefak rilis, nol *heap allocator* pada hot-path), menggambar **HUD overlay sekaligus menu konfigurator penuh langsung di dalam swapchain Vulkan & OpenGL**, menulis ulang subsistem sensor agar super efisien, menggunakan **`ffmpeg` host secara langsung** (tanpa bundling FFmpeg), serta menyediakan perintah **`dolphin-hud doctor`** untuk diagnosis kompatibilitas hardware dan lingkungan user.

### Goals
1. **100% Pure Rust + `#![no_std]` tanpa `alloc` di artefak rilis:** Seluruh crate library, `libdolphin_hud.so`, dan binary CLI `dolphin-hud` dikompilasi tanpa `libstd` dan tanpa `#[global_allocator]` (`#![cfg_attr(not(test), no_std)]`). Seluruh interop C-ABI (Vulkan loader, OpenGL GLX/EGL, `dlopen` NVML/X11, syscall Linux) ditulis murni dalam Rust menggunakan wrapper `extern "C"` / `extern "system"` dan `rustix` (`linux_raw`). **0 file `.c`/`.cc`/`.cpp`/`.h`/`.hpp` di seluruh repo.**
2. **Arsitektur Single-Process In-Swapchain (Vulkan + OpenGL sejak awal):**
   - Menghapus total daemon `dolphin-hud-ui`, `dolphin-hud-ipc`, `wayland_overlay.rs`, *in-game video player*, dan *CSV benchmark*.
   - Merender HUD dan **Full In-Game Configurator Menu (`F12`)** langsung di dalam swapchain game memakai **1 pre-baked R8 font atlas + 1 vertex/index buffer GPU** (1–4 draw call per frame), sehingga otomatis tertutup saat ada jendela lain di depan game.
3. **Perbaikan 3 Bug Kritis Vulkan Layer `v0.1.0`:**
   - Validasi `p_queue_create_infos` pada `vkCreateDevice` sebelum `vkGetDeviceQueue` (aman bagi compute/transfer-only device).
   - Hook `vkQueueSubmit`, `vkQueueSubmit2`, dan `vkQueueSubmit2KHR` dengan kunci `FutexMutex` per queue agar tidak melanggar *external synchronization* pada game multithreaded DX12/VKD3D-Proton.
   - *Scoped cleanup* pada `vkDestroyInstance` & `vkDestroyDevice` agar hanya menghapus resource milik instance/device tersebut; recorder hanya dihentikan bila swapchain aktif terakhir dihancurkan.
4. **Subsistem Sensor Ditulis Ulang Total (`dolphin-hud-sensors`):**
   - Mempertahankan **31 metrik** penuh dengan *persistent file descriptor* (`RawFd`) + `pread` ke stack buffer (0 `open`/`close` & 0 heap alloc per tick 500 ms) dan publikasi `Copy` snapshot melalui **lock-free `Seqlock`** (< 100 ns read di jalur Present).
   - Mempertahankan proteksi **NVIDIA D3cold suspend guard** sebelum mengakses NVML.
5. **Host Recorder (Opsi A) + Screenshot PNG:**
   - Menghapus bundling `dolphin-hud-ffmpeg` dan `scripts/build_bundled_ffmpeg.sh`.
   - *Lazy GPU capture ring* (0 VRAM & 0 RAM saat idle; baru dialokasikan saat Record/Screenshot dipicu) yang men-pipe frame mentah langsung ke binary `ffmpeg` host dengan sanitasi environment dan penangkapan `stderr` (4 KB terakhir) untuk diagnostik error in-game.
   - Mendukung mode **Clean-Game vs With-HUD**, auto-split segmen saat resolusi berubah, dan encoder PNG `#![no_std]` murni untuk Screenshot.
6. **Perintah Diagnostik `dolphin-hud doctor`:**
   - CLI mandiri (mendukung output manusia & `--json` untuk integrasi `dolphin-launcher`) yang menguji langsung instalasi Vulkan/OpenGL layer, GPU & 31 sensor nyata, sesi Wayland/X11 + izin `evdev`, ketersediaan host `ffmpeg` + hardware encoder + audio monitor, serta memberi saran perbaikan konkret.
7. **Kompatibilitas Ekosistem & ABI Tetap Terjaga:**
   - Mempertahankan tepat **8 simbol ekspor C-ABI** di `manifest/libdolphin_hud.version`, **0 banned `DT_NEEDED`**, floor **GLIBC `<= 2.35`**, jalur instalasi `~/.local/share/dolphin-hud/`, manifest Vulkan `~/.local/share/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json`, env `DOLPHIN_HUD=1` / `DISABLE_DOLPHIN_HUD=1`, dan format `~/.config/dolphin-hud/config.ini`.
   - Menambahkan output **`latest.json`** pada pipeline rilis agar siap dipakai auto-updater `dolphin-launcher`.

### Non-Goals
- Tidak membangun *in-game video player* (rekaman diputar lewat media player desktop user).
- Tidak menyertakan fitur *CSV benchmark* (`F9` benchmark lama dihapus total; `config.ini` lama yang masih memiliki kunci benchmark akan mengabaikannya dengan aman tanpa error).
- Tidak mendukung jembatan *sandbox escape* untuk host `ffmpeg` di dalam **Steam Pressure Vessel (`bwrap`) / Flatpak** (`steam-runtime-launch-client` / `flatpak-spawn --host`) pada `v0.2.0` (keputusan user `2A`: target eksekusi host langsung seperti `dolphin-launcher`, Proton non-container, dan game native; user sandbox diarahkan menyetel `DOLPHIN_HUD_FFMPEG_PATH`).
- Tidak memperluas simbol ABI ekspor di luar 8 simbol Vulkan/GLX/EGL untuk intersepsi input tingkat game (keputusan user `1A`).
- Tidak mengubah kode proyek saudara (`dolphin-launcher`, `dolphin-proton`, `dolphin-web`, `dolphin-gamescope`).
- Tidak mendukung arsitektur selain `x86_64-unknown-linux-gnu` maupun sistem operasi non-Linux pada fase ini.
- Tidak menyediakan dukungan multi-language UI in-game (UI in-game tetap berbahasa Inggris ringkas agar konsisten dengan label hardware internasional; CLI `doctor` & dokumen teknis mengikuti kebutuhan).

### Anti-Goals (Definisi Kegagalan)
- Memasukkan satu pun file `.c`/`.cpp`/`.h`/`.hpp` atau dependensi `cc`/C-compiler di build utama.
- Melink `libstd`, `libstdc++`, `libGL`, `libGLX`, `libEGL`, `libX11`, `libxcb`, `libwayland-client`, `libfontconfig`, `libfreetype`, `libxkbcommon`, atau `libnvidia-ml` sebagai `DT_NEEDED` pada `libdolphin_hud.so` atau `dolphin-hud`.
- Melakukan alokasi heap (`malloc`/`Vec`/`String`) pada jalur render per-frame (`vkQueuePresentKHR`, `glXSwapBuffers`, `eglSwapBuffers`) atau tick sensor 500 ms.
- Membuat jendela overlay terpisah di level compositor yang mengambang di atas aplikasi lain saat Alt+Tab.
- Menjatuhkan FPS game atau menyebabkan crash / `VK_ERROR_DEVICE_LOST` saat layer aktif maupun saat menu dibuka/ditutup.

### Batasan Teknis (*Constraints*)
- **Toolchain:** Rust Stable `1.95+`, Edition `2024`, tanpa `#![feature(...)]` nightly.
- **Zero `std` + Zero `alloc` pada artefak rilis:** Seluruh crate pustaka menggunakan `#![cfg_attr(not(test), no_std)]` sehingga `cargo test --workspace` tetap berjalan normal menggunakan test harness standar, sementara build rilis `libdolphin_hud.so` dan `dolphin-hud` bebas `libstd` 100%.
- **Pemisahan `#[panic_handler]`:** Crate `rlib` **tidak boleh** mendefinisikan `#[panic_handler]` (agar tidak bentrok dengan `std` saat `cargo test`). Hanya dua crate ujung (*leaf artifacts*) — `dolphin-hud-layer` (`crate-type = ["cdylib"]` saja) dan `dolphin-hud-cli` (`[[bin]]` dengan `#![no_main]`) — yang mendefinisikan `#[panic_handler]` dengan `panic = "abort"`.
- **Target Portabilitas:** Kompilasi CI pada Ubuntu 22.04 dengan batas keras simbol **`<= GLIBC_2.35`** dan lulus uji kontainer 5 distro (Arch, Fedora, Debian 12, Ubuntu 22.04, Ubuntu 24.04).

---

## 2. Pendekatan yang Dipertimbangkan (*Approaches*)

| Pendekatan | Ringkasan | Trade-off | Status |
|---|---|---|---|
| **Pendekatan 1: Thin C Wrapper (~400 LOC `.c`) + `#![no_std]` Core/UI + `std` Rust GPU/Services** | Memakai file `.c` tipis via crate `cc` untuk trampoline `vk_layer.h` dan `RTLD_NEXT` OpenGL; Rust `#![no_std]` hanya di core/UI. | Membutuhkan toolchain C saat build, melanggar gerbang 0 file `.c` yang sudah ada di `verify_rust_abi.sh`, dan tetap menautkan `libstd` di layer. | Ditolak |
| **Pendekatan 2: Heavy C GPU Backend + `#![no_std]` Rust Core** | Seluruh pipeline Vulkan/OpenGL & capture ring ditulis di C (~3.500 LOC); Rust hanya menghitung layout/vertex. | Risiko *use-after-free* dan *data race* tinggi di kode GPU C; bertentangan dengan tujuan *memory safety* dan sulit diuji. | Ditolak |
| **Pendekatan 3 (Dipilih & Diperketat): 100% Pure Rust + `#![no_std]` Tanpa Kompromi** | Seluruh workspace (termasuk GPU backend, sensor, media, input, layer `cdylib`, dan CLI `doctor`) ditulis dalam Pure Rust `#![no_std]` tanpa `alloc`. Semua batas C-ABI (Vulkan, OpenGL, NVML, X11, POSIX) dibungkus sebagai thin Rust `extern "C"`/`"system"` FFI wrapper + `rustix` (`linux_raw`) + lazy `dlopen`. | Memerlukan penulisan wrapper FFI Rust tipis untuk ~30 simbol GL, ~10 simbol NVML, ~14 simbol X11, dan encoder PNG `#![no_std]`. Sebagai gantinya: nol file `.c`, nol `libstd`, nol contention dengan allocator game, ukuran `.so` sangat kecil (~300–600 KB), dan *memory safety* maksimal. | **DIPILIH USER** |

**Keputusan User vs Usulan Agen:**
- **Keputusan User:**
  - Arsitektur single-process ala MangoHud in-swapchain; Vulkan + OpenGL sekaligus (Opsi 2); full in-game menu terintegrasi.
  - Hapus daemon UI, IPC, Wayland overlay, video player, bundled FFmpeg, dan CSV benchmark.
  - Host recorder Opsi A (in-layer lazy capture → pipe host `ffmpeg`); sensor ditulis ulang total; fitur `doctor`.
  - **100% Pure Rust + `#![no_std]` tanpa kompromi** dengan seluruh C-interop dibungkus di Rust.
  - **1A:** Pertahankan tepat 8 simbol C-ABI murni; coba `XGrabPointer`/`XGrabKeyboard` pada X11/XWayland dengan fallback aman jika `AlreadyGrabbed`, serta terima & dokumentasikan batasan fokus global `evdev` pada pure Wayland.
  - **2A:** Fokus eksekusi `ffmpeg` host langsung (`fork`/`execve`) tanpa jembatan sandbox Steam Pressure Vessel/Flatpak di `v0.2.0`.
  - **3B:** Sertakan dukungan penuh **HDR10 PQ (`VK_COLOR_SPACE_HDR10_ST2084_EXT`) & scRGB (`EXTENDED_SRGB_LINEAR_EXT`)** lengkap dengan kalibrasi *paper-white nits* di shader dan **GPU HDR→SDR tone-mapping pass** untuk screenshot & host recorder.
- **Usulan Agen (ditandai jelas agar mudah dikoreksi user saat review):**
  1. Target versi **`0.2.0`** (bukan `2.0.0`) agar selaras dengan semver pre-1.0 ekosistem `dolphin-*`.
  2. Menggunakan **strict `#![no_std]` tanpa `alloc`** (fixed-capacity static pools + lazy `mmap`/`munmap` untuk buffer capture/screenshot) demi *zero heap contention* di dalam proses game.
  3. **Pre-baked compile-time R8 font atlas** (`build.rs` memakai `swash` sebagai `build-dependency` saja) untuk 3 font (`JetBrainsMono-Bold`, `Poppins-Bold`, `FiraCode-Bold`) pada 2 skala tajam (`18px` & `28px`) sehingga 0 TTF parsing saat runtime.
  4. **Audio Host Recorder:** Mempertahankan pola `v0.1.0` yaitu delegasi langsung ke host `ffmpeg -f pulse -sample_rate 48000 -channels 2 -i @DEFAULT_MONITOR@` / `@DEFAULT_SOURCE@` (0 `dlopen(libpulse)` & 0 `pactl` saat merekam) dengan fallback otomatis ke *video-only* + toast peringatan jika `pulse` tidak tersedia.
  5. **Skema `doctor --json` v1 baru** & pembersihan binary `v0.1.0` (`dolphin-hud-ui`, `dolphin-hud-ffmpeg`) di `install.sh` (aman karena `dolphin-launcher` saat ini hanya menyetel `DOLPHIN_HUD=1`).
  6. Menambahkan manifest **`latest.json`** pada rilis GitHub agar siap langsung untuk auto-updater `dolphin-launcher`.

---

## 3. Arsitektur Workspace & Alur Data

### Diagram Arsitektur Proses (Single-Process)

```mermaid
flowchart TB
    Game["Game Process (Vulkan / OpenGL)<br/>DOLPHIN_HUD=1"] -->|"8 C-ABI Symbols<br/>(vk*, glX*, egl*)"| Layer["libdolphin_hud.so<br/>(dolphin-hud-layer: cdylib, #![no_std])"]

    subgraph InProcess["Di Dalam Proses Game (Zero std, Zero Heap Alloc)"]
        Layer --> Engine["dolphin-hud-engine<br/>Vulkan (ash::vk) + OpenGL (GL3.3 FFI)<br/>Single Pipeline + R8 Atlas + Vertex Ring"]
        Engine --> UI["dolphin-hud-ui<br/>Immediate-Mode HUD + 5-Tab Menu<br/>Pre-baked R8 Font Atlas (~384 KB)"]
        Engine <-->|"Seqlock Read (<100ns)"| Sensors["dolphin-hud-sensors<br/>1 Thread (dhud_sensors, 500ms)<br/>Persistent FDs + pread + dlopen(NVML)"]
        Engine <--> Input["Input Handler<br/>dlopen(libX11) + raw evdev"]
        Engine -->|"Lazy Only When Active"| Media["dolphin-hud-media<br/>Staging Ring / PBO (mmap)"]
    end

    Media -->|"PNG #![no_std]"| Pictures["~/Pictures/DolphinHUD/*.png"]
    Media -->|"Pipe 1MiB + Sanitized Env"| FFmpeg["Host ffmpeg (/usr/bin/ffmpeg)<br/>NVENC / VA-API / Vulkan / x264"]
    FFmpeg --> Videos["~/Videos/DolphinHUD/*.mp4"]

    CLI["dolphin-hud CLI (#![no_std] bin)<br/>doctor / version / config"] --> Sensors
    CLI --> Media
    CLI --> Core["dolphin-hud-core<br/>Config INI + FrametimeRing + Paths"]
```

### Struktur 7 Workspace Crates (Acyclic DAG)

Dari 10 crate `v0.1.0`, dirombak menjadi **7 crate bersih** (semua library crate `rlib` memakai `#![cfg_attr(not(test), no_std)]` tanpa `#[panic_handler]`; hanya 2 crate leaf `cdylib` dan `bin` yang memiliki `#[panic_handler]`):

| Tier | Crate | Jenis | Tanggung Jawab Utama |
|---|---|---|---|
| **0 (Leaf)** | `dolphin-hud-sys` | `rlib` (`no_std`) | Syscall Linux (`rustix` `linux_raw`), `FutexMutex`, `Seqlock<T>`, `StackString<N>`, `StackVec<T, N>`, `MmapBuf` (RAII `mmap`/`munmap`), thread wrapper (`pthread_create` + `prctl` nama `dhud_*`), subprocess `fork`/`execve`/`pipe2`, lazy `dlopen`/`dlsym` loader (Vulkan ABI structs, OpenGL 3.3/GLX/EGL FFI, NVML FFI, X11 FFI), raw `evdev` reader. |
| **1** | `dolphin-hud-core` | `rlib` (`no_std`) | `HudConfig` (`Copy`, fixed-size), 31 `MetricType`, `Keybind` (4 hotkey: Menu, HUD, Screenshot, Record), parser & writer `config.ini` zero-alloc (kompatibel `v0.1.0`), `FrametimeRing` (256 frame statis: FPS, Avg, 1% Low, 0.1% Low), XDG/locale path resolver, formatter angka `core::fmt::Write` + helper matematika `f32` (`floor`/`round`/`ceil`). |
| **2** | `dolphin-hud-sensors` | `rlib` (`no_std`) | Polling 31 sensor berbasis persistent `RawFd` + `pread` ke stack buffer, `TelemetrySnapshot` (`Copy`, fixed-size, 64 core max), `Seqlock` publisher thread (`dhud_sensors`), NVIDIA D3cold guard + lazy NVML, DRM sysfs (AMD/Intel), hwmon/RAPL/DVFS CPU, serta `SensorDiagnosticReport` untuk `doctor`. |
| **2** | `dolphin-hud-ui` | `rlib` (`no_std`) | `build.rs` font baker (`swash` build-dep → R8 atlas + glyph table di `OUT_DIR`), Immediate-Mode HUD layout engine (Vertical/Horizontal, 4 sudut, sparkline graph, REC badge, toasts), **Full 5-Tab In-Game Menu**, emitter `DrawList` ke static vertex/index pool (`MAX_VERTICES=16384`, `MAX_INDICES=24576`). |
| **2** | `dolphin-hud-media` | `rlib` (`no_std`) | Encoder PNG `#![no_std]` murni (BGRA/RGBA→RGB24 + Sub filter + fixed-Huffman LZ77 DEFLATE via temporary `MmapBuf`), host `ffmpeg` discovery (`DOLPHIN_HUD_FFMPEG_PATH` → `$PATH` → `/usr/bin/ffmpeg`), sanitasi child env, encoder probe (`h264_nvenc`, `hevc_nvenc`, `h264_vaapi`, `h264_vulkan`, `libx264`), session recorder thread (`dhud_recorder`) + ring buffer frame zero-copy + penangkapan 4 KB `stderr` FFmpeg. |
| **3** | `dolphin-hud-engine` | `rlib` (`no_std`) | Seluruh runtime layer: Vulkan hook & renderer (`ash::vk` raw dispatch, validasi queue family `vkCreateDevice`, lock `vkQueueSubmit`/`Submit2`/`Submit2KHR`, scoped `vkDestroyInstance`/`Device`, single-pipeline vertex/atlas pass, lazy `HOST_CACHED` staging ring), OpenGL GLX/EGL hook & renderer (save/restore GL state ketat, shader GLSL 330 core, lazy PBO readback), in-process `InputController` (X11 grab + `evdev`), dan `RuntimeHub`. |
| **4 (Artifacts)** | `dolphin-hud-layer` | `cdylib` (`no_std`) | Crate tipis (~120 LOC): mendefinisikan `#[panic_handler]` (`abort`), menautkan `manifest/libdolphin_hud.version`, dan mengekspor tepat **8 simbol C-ABI** yang meneruskan ke `dolphin-hud-engine`. Menghasilkan **`libdolphin_hud.so`**. |
| **4 (Artifacts)** | `dolphin-hud-cli` | `bin` (`no_std` + `no_main`) | Binary CLI **`dolphin-hud`** (`extern "C" fn main` + `#[panic_handler]`): subcommand `doctor [--json]`, `version`, `config [--path|--reset]`. |

*(Catatan: `dolphin-hud-layer` dan `dolphin-hud-cli` menjadi 2 crate leaf di Tier 4 sehingga total 8 member Cargo workspace — 6 `rlib` + 1 `cdylib` + 1 `bin` — tanpa duplikasi `#[panic_handler]` saat `cargo test --workspace`.)*

---

## 4. Rancangan Detail Tiap Subsistem

### 4.1 Lapisan Low-Level Pure Rust (`dolphin-hud-sys`)
- **Syscall & OS:** Memakai `rustix` (`default-features = false`, `use-explicitly-provided-auxv` / `linux_raw`, fitur `fs`, `mm`, `process`, `thread`, `time`, `pipe`, `param`, `io_uring` tidak dipakai).
- **Dynamic Library Loader (0 Banned `DT_NEEDED`):**
  - Wrapper aman `DynLib` di atas `libc::dlopen(RTLD_NOW | RTLD_LOCAL)` dan `libc::dlsym` (hanya memakai simbol standar `libc.so.6` / `libdl.so.2` yang sudah ada di setiap proses Linux).
  - Digunakan secara *lazy* hanya ketika fitur aktif:
    - `libnvidia-ml.so.1` (hanya jika PCI vendor `0x10de` terdeteksi dan GPU tidak D3cold).
    - `libX11.so.6` (hanya jika `DISPLAY` ada atau surface X11 terdeteksi).
    - `libvulkan.so.1` (hanya di `dolphin-hud doctor` untuk enumerasi layer).
    - `RTLD_NEXT` untuk intercept `glXSwapBuffers`, `glXGetProcAddress*`, `eglSwapBuffers`, `eglGetProcAddress`.
- **Sinkronisasi `#![no_std]`:**
  - `FutexMutex<T>`: 3-state atomic lock (`0=unlocked`, `1=locked`, `2=contended`) menggunakan `futex(FUTEX_WAIT_PRIVATE / FUTEX_WAKE_PRIVATE)` — zero spin waste dan aman di dalam hook Vulkan/OpenGL.
  - `Seqlock<T: Copy>`: writer menaikkan sequence counter ganjil → tulis payload → genap (`Release`); reader membaca sebelum & sesudah payload (`Acquire`) dan retry hanya bila ganjil/berubah. **Jaminan wait-free/lock-free bagi render thread.**
- **Kontainer Statis & Memori:**
  - `StackString<const N: usize>` (UTF-8 valid, implements `core::fmt::Write`, truncates cleanly pada batas char).
  - `StackVec<T, const N: usize>` (fixed capacity, zero heap).
  - `FixedPool<T, const N: usize>` (slot table untuk instance/device/swapchain/surface, mis. `MAX_INSTANCES=8`, `MAX_DEVICES=8`, `MAX_SWAPCHAINS=16`, `MAX_SURFACES=16`, `MAX_GL_CONTEXTS=8`).
  - `MmapBuf`: wrapper RAII atas `mmap(MAP_PRIVATE | MAP_ANONYMOUS)` / `munmap` — dipakai **eksklusif** untuk buffer sementara berukuran besar (capture screenshot, ring recorder saat merekam, scratch LZ77 PNG) sehingga memori benar-benar kembali ke OS begitu selesai.
- **Matematika `f32` `#![no_std]`:** Helper `floor_f32`, `ceil_f32`, `round_f32`, `trunc_f32` ditulis murni di `core` (tanpa bergantung `libm` eksternal maupun `libm.so.6` simbol glibc baru).

### 4.2 Rendering GPU Single-Pipeline (Vulkan & OpenGL)
- **Format Vertex Tunggal (20 byte, `#[repr(C)]`):**
  ```rust
  #[repr(C)]
  #[derive(Clone, Copy)]
  pub struct HudVertex {
      pub pos: [f32; 2],   // koordinat piksel layar (0..W, 0..H)
      pub uv: [f32; 2],    // koordinat atlas [0..1]; (0.001, 0.001) = texel putih solid
      pub color: u32,      // RGBA8 packed (little-endian: R | G<<8 | B<<16 | A<<24)
  }
  ```
- **Font Atlas R8 Pre-Baked (`build.rs`):**
  - `assets/fonts/JetBrainsMono-Bold.ttf`, `Poppins-Bold.ttf`, dan `FiraCode-Bold.ttf` di-bake saat kompilasi ke atlas 1-channel (`R8_UNORM`) berukuran efisien (mis. `512×512` per font = `256 KB`, atau atlas terkompresi RLE di binary yang di-unpack sekali ke staging upload saat init swapchain → **~256 KB VRAM aktif** untuk font terpilih).
  - Pojok kiri atas `4×4` piksel selalu berisi `0xFF` (putih solid) agar solid quad, panel background, border, slider, bar, sparkline frametime, dan kursor software dirender oleh **shader & pipeline yang sama persis** tanpa pindah descriptor set!
  - Cakupan glyph: ASCII `0x20..=0x7E` + simbol telemetri & UI (`°`, `%`, `µ`, `–`, `•`, `▲`, `▼`, `◀`, `▶`, `✓`, `✕`, `●`, `■`).
- **Vulkan Backend (`dolphin-hud-engine/src/vulkan/`):**
  - Memakai `ash = { version = "0.38", default-features = false }` (hanya `ash::vk` raw types & function pointers) + struct ABI layer `#[repr(C)]` ditulis sendiri di `dolphin-hud-sys` (menghapus `ash-layer`).
  - **Fix Bug #1 (`vkCreateDevice`):** Iterasi `p_create_info.p_queue_create_infos`, cari queue family yang diminta aplikasi (`queue_count > 0`) dan memiliki flag `VK_QUEUE_GRAPHICS_BIT`. Jika device compute/transfer-only (tidak ada graphics queue), tandai `graphics_queue = null` dan biarkan device berjalan passthrough tanpa memanggil `vkGetDeviceQueue` ilegal.
  - **Fix Bug #2 (`vkQueueSubmit` / `vkQueueSubmit2` / `vkQueueSubmit2KHR`):** Semua fungsi submit di-hook dan mengambil `FutexMutex` milik queue yang bersangkutan. Saat `vkQueuePresentKHR` men-submit command buffer HUD pada queue yang sama, sinkronisasi eksternal terjaga 100% sesuai Vulkan spec (menghilangkan race pada DX12/VKD3D-Proton multithreaded). Jika present queue berbeda family dari graphics queue, lakukan *queue family ownership barrier* atau fallback aman tanpa korup.
  - **Fix Bug #3 (`vkDestroyInstance` / `vkDestroyDevice`):** Setiap entri di `FixedPool` surface/swapchain menyimpan `instance_key` / `device_key`. Destroy hanya membersihkan entri milik pemilik tersebut. Recorder hanya di-flush & stop jika `active_swapchain_count == 0`.
  - **Shader SPIR-V & Manajemen Warna Penuh (SDR + HDR10 PQ + scRGB — Keputusan `3B`):**
    - Melacak `VkFormat` dan `VkColorSpaceKHR` saat `vkCreateSwapchainKHR`:
      - Mode `0` (`SRGB_SWAPCHAIN`): `B8G8R8A8_SRGB` / `R8G8B8A8_SRGB` + `SRGB_NONLINEAR`.
      - Mode `1` (`UNORM_SDR`): `B8G8R8A8_UNORM` / `R8G8B8A8_UNORM` / `A2B10G10R10_UNORM_PACK32` + `SRGB_NONLINEAR`.
      - Mode `2` (`HDR10_PQ_BT2020`): `A2B10G10R10_UNORM_PACK32` (atau format 10/16-bit) + `VK_COLOR_SPACE_HDR10_ST2084_EXT`.
      - Mode `3` (`SCRGB_LINEAR`): `R16G16B16A16_SFLOAT` + `VK_COLOR_SPACE_EXTENDED_SRGB_LINEAR_EXT`.
    - `shaders/hud.vert` & `shaders/hud.frag` menerima push constant `{ inv_viewport: [f32; 2], color_mode: u32, paper_white_nits: f32 }` (default `paper_white_nits = 200.0`, dapat diatur `80.0..=500.0` di `config.ini` & Tab Layout).
    - Pada mode `HDR10_PQ_BT2020`, fragment shader mengonversi warna HUD sRGB → linear Rec.709 → matriks primer Rec.709→Rec.2020 → skala `paper_white_nits / 10000.0` → fungsi transfer invers ST.2084 PQ. Pada mode `SCRGB_LINEAR`, sRGB → linear Rec.709 → skala `paper_white_nits / 80.0`.
    - Buffer vertex/index persistent-mapped (`HOST_VISIBLE | HOST_COHERENT`, double/triple buffered sesuai `frames_in_flight`), 1 combined image sampler `R8_UNORM`, alpha blending `SRC_ALPHA / ONE_MINUS_SRC_ALPHA`, dynamic viewport & scissor.
- **OpenGL Backend (`dolphin-hud-engine/src/opengl/`):**
  - Interception `glXSwapBuffers`, `glXGetProcAddress`, `glXGetProcAddressARB`, `eglSwapBuffers`, `eglGetProcAddress` via `dlsym(RTLD_NEXT)`.
  - Memuat ~30 fungsi OpenGL 3.3 Core secara dinamis per konteks (`FixedPool<GlContextState, 8>`).
  - **Strict State Save/Restore:** Menyimpan dan mengembalikan penuh `CURRENT_PROGRAM`, `VERTEX_ARRAY_BINDING`, `ARRAY_BUFFER_BINDING`, `ELEMENT_ARRAY_BUFFER_BINDING`, `ACTIVE_TEXTURE`, `TEXTURE_BINDING_2D` (unit 0), `SAMPLER_BINDING`, `VIEWPORT`, `SCISSOR_BOX`, `BLEND` + `BLEND_SRC/DST_RGB/ALPHA` + `BLEND_EQUATION`, `SCISSOR_TEST`, `DEPTH_TEST`, `CULL_FACE`, `FRAMEBUFFER_SRGB`, `POLYGON_MODE` (jika non-core/desktop GL).
  - Mendukung push/uniform `color_mode` + `paper_white_nits` yang identik dengan Vulkan (termasuk deteksi EGL HDR10/scRGB bila permukaan menggunakan warna HDR, serta `GL_FRAMEBUFFER_SRGB`).
  - Mendukung fallback graceful jika konteks adalah GLES / OpenGL < 3.3 (passthrough tanpa crash).
  - Capture screenshot & recorder memakai **lazy PBO (`GL_PIXEL_PACK_BUFFER`)** double-buffered (plus fullscreen tone-mapping pass ke FBO `RGBA8` bila framebuffer aktif berformat float/HDR) agar tidak meng-stall pipeline GPU saat merekam.

### 4.3 Tampilan HUD Overlay & Full In-Game Menu (`dolphin-hud-ui`)
Semua UI digambar memakai `DrawList` GPU yang sama — **0 proses eksternal, otomatis tertutup saat Alt+Tab**.

#### Sketsa HUD Overlay (Mode Default — Ringan ala MangoHud)
```text
┌──────────────────────────────┐
│ GPU  68°C  94%  1860MHz 112W │
│ VRAM 4.2/6.0 GB              │
│ CPU  61°C  38%  4200MHz  48W │
│ RAM  11.4/16.0 GB            │
│ VULKAN   118 FPS   8.4 ms    │
│ ▁▂▁▁▃▁▁▂▁▁▁▂▁▁▁▁▂▁▁▁  1%: 96 │
│ [● REC 01:24]                │  <- hanya muncul saat merekam
└──────────────────────────────┘
```
*(Mendukung orientasi Vertical maupun Horizontal compact 1-baris, 4 posisi sudut + offset, kustomisasi warna, skala font, dan pilihan 31 metrik.)*

#### Sketsa Full In-Game Menu (`F12`, digambar di dalam Swapchain Game)
```text
┌─────────────────────────────────────────────────────────────┐
│  DOLPHIN HUD v0.2.0                         [F12 / ESC: X]  │
├──────────┬──────────┬──────────┬──────────┬─────────────────┤
│[Metrics] │  Layout  │ Hotkeys  │ Capture  │  System Health  │
├──────────┴──────────┴──────────┴──────────┴─────────────────┤
│  Presets:  [Minimal]  [Compact]  [Full]                     │
│                                                             │
│  Performance             GPU (GTX 1660 SUPER)               │
│  [x] FPS                 [x] GPU Temp      [x] GPU Load     │
│  [x] FPS Avg             [x] GPU Clock     [x] VRAM Usage   │
│  [x] 1% / 0.1% Low       [x] GPU Power     [ ] GPU Fan      │
│  [x] Frametime Graph     [ ] VRAM Clock    [ ] GPU BW       │
│                                                             │
│  CPU / Memory            System                             │
│  [x] CPU Temp & Load     [x] RAM / Game    [ ] Swap / PSI   │
│  [x] CPU Power & Clock   [ ] All-Core      [ ] Disk / Net   │
├─────────────────────────────────────────────────────────────┤
│  [Save Config]   [Reset Defaults]        Status: Saved ✓    │
└─────────────────────────────────────────────────────────────┘
```
- **5 Tab Lengkap:**
  1. **Metrics:** Toggle 31 metrik terkelompok + 3 preset instan (*Minimal*, *Compact*, *Full*).
  2. **Layout:** Posisi (Top-Left/Top-Right/Bottom-Left/Bottom-Right), Orientasi (Vertical/Horizontal), Skala Font (`0.75x–1.5x`), Font (`JetBrainsMono`/`Poppins`/`FiraCode`), Background Alpha, Rounding, palet warna kategori, serta slider **HDR Paper-White (80–500 nits, default 200 nits)** untuk swapchain HDR.
  3. **Hotkeys:** Rebind interaktif 4 hotkey (`Toggle Menu: F12`, `Toggle HUD: F11`, `Screenshot: Print`, `Record: Shift+F9`) — termasuk cancel via `Esc`.
  4. **Capture:** Pengaturan Host Recorder (Encoder `Auto/NVENC/VA-API/Vulkan/x264`, FPS `30/60`, Resolusi `Native/1080p/720p`, Kualitas, Mode `Clean-Game` vs `With-HUD`, Audio mode `Off / Game Audio / Mic / Game + Mic`) + tombol aksi langsung **`Start/Stop Record`** dan **`Take Screenshot`**, plus tampilan pesan error host `ffmpeg` jika gagal.
  5. **System Health:** Ringkasan langsung hasil probe sensor & host `ffmpeg` di dalam game (versi ringkas dari `dolphin-hud doctor`).
- **Kontrol & Fokus Input (Keputusan `1A` — 8 Simbol C-ABI Tetap Murni):**
  - **X11 / XWayland (semua game Proton/Wine & native X11):** Lazy `dlopen("libX11.so.6")` (dan opsional `libXi.so.6` untuk XInput2 grab) mencoba `XGrabPointer` + `XGrabKeyboard` pada target window (atau root window untuk EGL+X11) dengan retry periodik saat menu `F12` terbuka, lalu otomatis ungrab saat menu ditutup (menunggu tombol mouse dilepas agar tidak bocor klik). Jika game sedang mengunci pointer secara eksklusif sehingga X11 mengembalikan `AlreadyGrabbed`, menu tetap dapat dioperasikan lewat **navigasi keyboard** (`Tab`, `↑↓←→`, `Enter`/`Space`, `Esc`) atau setelah user membuka pause/kursor game. Software cursor digambar **hanya** jika game menyembunyikan kursor OS.
  - **Pure Native Wayland:** Raw Linux `evdev` non-blocking (`/dev/input/event*`, grup `input`) membaca hotkey dan navigasi keyboard/pointer relatif. Batasan fokus global (hotkey pada game yang tetap me-render di latar belakang saat Alt+Tab bisa ikut terpicu) diterima secara sadar untuk `v0.2.0` dan ditampilkan secara transparan di `dolphin-hud doctor`.

### 4.4 Sistem Sensor Baru (`dolphin-hud-sensors`)
Dirancang ulang total dari nol untuk **0 alokasi heap & 0 open/close per tick (500 ms)**:
- **Tahap Init (sekali saja):**
  - Memindai `/sys/class/hwmon/hwmon*`, `/sys/class/drm/card*`, `/sys/class/powercap/intel-rapl*`, `/sys/class/power_supply/BAT*`, `/proc/cpuinfo` (model CPU), dan PCI vendor/device ID.
  - Membuka `RawFd` persisten (`O_RDONLY | O_CLOEXEC`) untuk seluruh file sensor aktif: `/proc/stat`, `/proc/meminfo`, `/proc/self/statm`, `/proc/pressure/memory`, `/proc/diskstats`, `/proc/net/dev`, `temp*_input`, `power*_average`/`energy_uj`, `fan*_input`, `gpu_busy_percent`, `mem_info_vram_used`.
  - Memilih backend GPU otomatis:
    - **NVIDIA (`0x10de`):** cek `/sys/bus/pci/devices/<bdf>/power/runtime_status`; jika bukan `"suspended"`, buka lazy `libnvidia-ml.so.1` (9 simbol C-ABI via wrapper Rust).
    - **AMD (`0x1002`) / Intel (`0x8086`):** baca langsung persistent FD DRM sysfs + hwmon.
- **Tahap Tick (tiap 500 ms di thread `dhud_sensors`):**
  - Memanggil `pread(fd, &mut stack_buf[..4096], 0)` — nol alokasi, nol open/close.
  - Parsing integer/float langsung di atas slice `&[u8]` (tanpa `str::parse` ber-alokasi atau `Vec::collect`).
  - Memperbarui `TelemetrySnapshot` (`Copy`, seluruh array fixed-size seperti `[f32; 64]` untuk per-core load, `StackString<48>` untuk nama model) dan menerbitkannya lewat `Seqlock::write`.
- **Fallback Daya CPU Sudo-Free:** Prioritas `DirectHwmon` (mis. `k10temp`/`zenpower`/`coretemp`/`amdgpu`) → `DirectRapl` (jika `energy_uj` readable) → `EstimatedDvfs` (estimasi berbasis frekuensi & utilitas, ditandai `~` pada tampilan).

### 4.5 Host Recorder & Screenshot (`dolphin-hud-media`)
- **Zero Overhead Saat Idle:** Tidak ada buffer VRAM maupun `mmap` yang dialokasikan sampai tombol Screenshot atau Record ditekan.
- **Discovery Host `ffmpeg` (Keputusan `2A` — Host Namespace Langsung):**
  1. `DOLPHIN_HUD_FFMPEG_PATH` (jika disetel & executable).
  2. Cari `ffmpeg` di setiap entri `$PATH`.
  3. Fallback path standar: `/usr/bin/ffmpeg`, `/usr/local/bin/ffmpeg`.
  - Target utama `v0.2.0`: eksekusi host langsung (`dolphin-launcher`, Proton/Wine non-container, game native). Jika berjalan di dalam sandbox (Steam Pressure Vessel `bwrap` / Flatpak) tanpa `ffmpeg` di namespace mount-nya, tampilkan toast informatif *"Host ffmpeg not found (sandbox detected — set DOLPHIN_HUD_FFMPEG_PATH or run `dolphin-hud doctor`)"* tanpa crash.
- **Sanitasi Environment Child Process:** Sebelum `execve`, bersihkan `LD_PRELOAD`, hapus `DOLPHIN_HUD`, setel `DISABLE_DOLPHIN_HUD=1`, hapus `VK_LAYER_DOLPHIN_HUD_overlay` dari `VK_INSTANCE_LAYERS`, dan saring path Steam Runtime dari `LD_LIBRARY_PATH`.
- **Audio Capture & Fallback (Usulan Agen, Pola Teruji `v0.1.0`):**
  - Delegasi langsung ke host `ffmpeg` menggunakan sumber simbolik PulseAudio/PipeWire-Pulse tanpa `dlopen(libpulse)` maupun `pactl`:
    - `GameAudio`: `-f pulse -sample_rate 48000 -channels 2 -i @DEFAULT_MONITOR@` + `-af aresample=async=1`.
    - `MicOnly`: `-f pulse -sample_rate 48000 -channels 2 -i @DEFAULT_SOURCE@` + `-af aresample=async=1`.
    - `GameAndMic`: kedua input digabung via `-filter_complex "...;[1:a][2:a]amix=inputs=2:duration=longest:dropout_transition=0,alimiter=limit=0.95,aresample=async=1[aout]"`.
  - **Fallback Otomatis:** Jika host `ffmpeg` keluar dini (non-zero exit dalam fase start) saat audio aktif (mis. build host `ffmpeg` tanpa demuxer `pulse` atau daemon PipeWire-Pulse tidak aktif), recorder otomatis mengulang 1 kali dalam mode **video-only** dan menampilkan toast peringatan non-fatal.
- **Pipeline Capture GPU (Opsi A + HDR→SDR Tone-Mapping `3B`):**
  - **Vulkan:** 3-slot `HOST_CACHED` staging ring.
    - Pada **swapchain SDR**: gunakan `vkCmdBlitImage` langsung (termasuk GPU downscale jika resolusi target < swapchain) ke `B8G8R8A8_UNORM`.
    - Pada **swapchain HDR (`HDR10_PQ_BT2020` / `SCRGB_LINEAR`)**: jalankan fullscreen **GPU HDR→SDR tone-mapping pass** (`shaders/tonemap.vert.spv` + `shaders/tonemap.frag.spv`: decode ST.2084 PQ / linear scRGB → Rec.2020→Rec.709 → ACES/Reinhard-extended luminance rolloff → encode sRGB `B8G8R8A8_UNORM`) ke intermediate SDR image (sekaligus downscale) sebelum copy ke staging ring!
    - Capture dieksekusi **sebelum** pass HUD untuk mode *Clean-Game*, atau **sesudah** pass HUD untuk mode *With-HUD*.
  - **OpenGL:** 3-slot PBO (`GL_PIXEL_PACK_BUFFER`) async readback (melalui FBO tone-mapping `RGBA8` bila framebuffer aktif HDR/float; langsung jika SDR; sebelum/sesudah draw HUD).
  - Frame diserahkan via lock-free ring index ke thread `dhud_recorder`, yang menulis ke pipe `stdin` `ffmpeg` (`fcntl(F_SETPIPE_SZ, 1 MiB)`).
  - Pipe `stderr` `ffmpeg` dibaca secara non-blocking ke ring buffer statis 4 KB; jika `ffmpeg` keluar dengan non-zero exit code, baris error terakhir ditampilkan ke toast in-game & tab Capture.
- **Screenshot PNG `#![no_std]`:**
  - Memakai jalur readback yang sama (otomatis ter-tone-map ke SDR sRGB bila game HDR!), mengambil 1 frame ke `MmapBuf`, lalu thread background `dhud_shot` mengonversi BGRA/RGBA → RGB24 + PNG Sub filter + kompresi fixed-Huffman LZ77 DEFLATE (memakai scratch window `MmapBuf` yang langsung di-`munmap` setelah selesai), lalu menulis atomik ke `~/Pictures/DolphinHUD/DolphinHUD_<timestamp>.png` (atau `~/Gambar/DolphinHUD/` untuk locale ID).

### 4.6 Perintah Diagnostik `dolphin-hud doctor` (`dolphin-hud-cli`)
Binary `dolphin-hud` dipasang di `~/.local/share/dolphin-hud/dolphin-hud` dan di-symlink ke `~/.local/bin/dolphin-hud` oleh `install.sh`.

#### Sketsa Output `dolphin-hud doctor`
```text
Dolphin HUD v0.2.0 — System & Hardware Doctor
============================================================

[1/5] Layer & Graphics ABI
  [OK]   Library       ~/.local/share/dolphin-hud/libdolphin_hud.so (no_std, 8 ABI symbols)
  [OK]   Vulkan JSON   ~/.local/share/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json
  [OK]   Vulkan Loader VK_LAYER_DOLPHIN_HUD_overlay detected via libvulkan.so.1
  [OK]   OpenGL Hooks  GLX/EGL entrypoints ready (use LD_PRELOAD for OpenGL apps)

[2/5] GPU & Hardware Sensors (Live Probe)
  [OK]   GPU           NVIDIA GeForce GTX 1660 SUPER (NVML active, 52°C, 0.8/6.0 GB VRAM)
  [OK]   CPU           12 cores detected (temp: 46°C via hwmon)
  [WARN] CPU Power     RAPL energy_uj unreadable → fallback EstimatedDvfs (~W)
         Hint:         Grant read access via udev rule if exact RAPL wattage is desired
  [OK]   RAM & PSI     5.4/16.0 GB, Memory PSI available
  [OK]   Storage/Net   Disk I/O, NVMe temp (38°C), Net speed active

[3/5] Display Server & In-Game Input
  [OK]   Session       Wayland (KDE Plasma) + XWayland DISPLAY=:0
  [OK]   X11/XWayland  libX11.so.6 loadable — full pointer/keyboard menu grab ready
  [WARN] Pure Wayland  /dev/input/event* permission denied (not in 'input' group)
         Hint:         Run: sudo usermod -aG input $USER && re-login (needed for native Wayland hotkeys)

[4/5] Host Recorder & Media Directories
  [OK]   Host FFmpeg   /usr/bin/ffmpeg (version 7.1)
  [OK]   HW Encoders   h264_nvenc [OK], hevc_nvenc [OK], libx264 [OK]
  [OK]   Audio Source  PipeWire-Pulse monitor detected
  [OK]   Media Dirs    ~/Video/DolphinHUD & ~/Gambar/DolphinHUD writable

[5/5] Config & Environment
  [OK]   Config File   ~/.config/dolphin-hud/config.ini (valid)
  [OK]   Env Clean     No conflicting DISABLE_DOLPHIN_HUD or legacy layer manifests

============================================================
Summary: 14 OK, 2 WARN, 0 FAIL — Ready for Vulkan/OpenGL Gaming!
```
- **Deteksi Audio di `doctor` (100% `#![no_std]`, 0 `pactl`):** Memeriksa keberadaan & konektivitas socket `$XDG_RUNTIME_DIR/pulse/native` (atau `$PULSE_SERVER`) serta memastikan output `ffmpeg -demuxers` host memuat demuxer `pulse`.
- **Mode `--json` (Skema v1 Baru — Serialisasi `#![no_std]` Tanpa `serde_json`):**
  Karena `dolphin-launcher` saat ini belum mengonsumsi `doctor` (hanya menyetel `DOLPHIN_HUD=1`), kita membekukan skema v1 bersih berikut sebagai kontrak stabil untuk integrasi `dolphin-launcher` selanjutnya:
  ```json
  {
    "schema_version": 1,
    "version": "0.2.0",
    "summary": { "ok": 14, "warn": 2, "fail": 0, "ready": true },
    "features": {
      "vulkan_overlay": "ok",
      "opengl_overlay": "ok",
      "sensors": "warn",
      "input": "warn",
      "screenshot": "ok",
      "recorder": "ok"
    },
    "checks": [
      {
        "id": "vulkan_loader",
        "category": "layer",
        "status": "ok",
        "label": "Vulkan Loader",
        "detail": "VK_LAYER_DOLPHIN_HUD_overlay detected via libvulkan.so.1",
        "hint": null
      }
    ]
  }
  ```
- **Kompatibilitas Upgrade dengan `dolphin-launcher`:** `dolphin-launcher` saat ini tidak memeriksa keberadaan `dolphin-hud-ui` maupun `dolphin-hud-ffmpeg` pada disk, sehingga `install.sh` aman menghapus kedua binary `v0.1.0` tersebut saat upgrade.
- **Exit Code:** `0` jika `FAIL == 0` (meski ada `WARN`), `1` jika ada `FAIL` kritis (mis. `libdolphin_hud.so` hilang, manifest Vulkan rusak, atau `libvulkan.so.1` tidak mengenali layer).

---

## 5. Kontrak Rilis, Skrip, & Verifikasi Ketat

### Perubahan Skrip & CI/CD
- **Dihapus:** `scripts/build_bundled_ffmpeg.sh`, `shaders/yuv_to_bgra.*`, crate `dolphin-hud-ui-bin`, `dolphin-hud-ipc`, `dolphin-hud-analytics`, `dolphin-hud-telemetry`, `dolphin-hud-input`, `dolphin-hud-screenshot`, `dolphin-hud-recorder`.
- **Diperbarui:**
  - `scripts/verify_rust_abi.sh`:
    1. Gerbang **0 file `.c`/`.cc`/`.cpp`/`.h`/`.hpp`** di seluruh repo.
    2. Gerbang **tepat 8 simbol ekspor C-ABI** pada `libdolphin_hud.so`.
    3. Gerbang **0 banned `DT_NEEDED`** pada `libdolphin_hud.so` dan `dolphin-hud`.
    4. **Gerbang BARU `#![no_std]` Enforcement:** memverifikasi `nm`/`objdump` pada `libdolphin_hud.so` dan `dolphin-hud` tidak memiliki simbol `rust_begin_unwind` maupun `core::panicking::panic_fmt` dari `std` / `libstd` (dan memverifikasi ukuran biner tetap ramping).
    5. Gerbang **GLIBC `<= 2.35`** pada kedua artefak.
  - `scripts/install.sh` & `scripts/uninstall.sh`: Memasang `libdolphin_hud.so` + `dolphin-hud` ke `~/.local/share/dolphin-hud/`, membuat symlink `~/.local/bin/dolphin-hud`, menulis `VkLayer_dolphin_hud_overlay.json`, dan menghapus sisa `dolphin-hud-ui` / `dolphin-hud-ffmpeg` lama dari `v0.1.0` saat upgrade!
  - `scripts/package_release.sh` & `.github/workflows/release.yml`: Mengemas `dolphin-hud-linux-x86_64.tar.gz` (hanya berisi `libdolphin_hud.so`, `dolphin-hud`, `VkLayer_dolphin_hud_overlay.json.in`, `uninstall.sh` — ukuran tarball turun dari puluhan MB menjadi **< 1 MB**!), menghasilkan `.sha256`, **dan menghasilkan `latest.json`** dengan skema identik `dolphin-proton` (`version`, `download_url`, `sha256`, `size_bytes`).
  - `scripts/test_vulkan_headless.sh`: Menjalankan `DOLPHIN_HUD=1 vkcube --c 120` di Lavapipe headless, memverifikasi HUD dirender (frame non-identik / log aktivasi bersih tanpa validation error), ditambah smoke test `dolphin-hud doctor`.
  - `.github/workflows/ci.yml`: Jauh lebih cepat tanpa kompilasi FFmpeg; tetap menjalankan `clippy -D warnings`, `cargo test --workspace`, build portable Ubuntu 22.04 (`GLIBC <= 2.35`), headless Vulkan test, E2E install/uninstall, dan smoke test 5 distro kontainer (Arch, Fedora, Debian 12, Ubuntu 22.04, Ubuntu 24.04) termasuk menjalankan `./dolphin-hud doctor`.

---

## 6. Ruang Lingkup yang Diserahkan ke Implementor (*Left to the Builder*)

Hal-hal berikut sengaja diserahkan ke tahap perencanaan implementasi & implementor untuk diputuskan secara pragmatis selama memenuhi seluruh kontrak di atas:
- Pengaturan detail piksel layout internal tiap tab menu (lebar kolom, padding, warna aksen default tema Dolphin biru-cyan).
- Pilihan algoritma packing glyph di `build.rs` (shelf packing vs guillotine packing) selama seluruh glyph muat dengan margin 1 px di atlas R8.
- Detil struktur modul internal di dalam masing-masing 8 crate dan pemecahan urutan wave/milestone implementasi pada dokumen Writing Plan.
- Pengaturan parameter kompresi optimal pada encoder LZ77 DEFLATE `#![no_std]` untuk keseimbangan kecepatan (< 30 ms untuk 1080p) vs ukuran file PNG.
- Strategi pengujian unit & mock filesystem untuk `dolphin-hud-sensors` dan `dolphin-hud-cli` (menggunakan `tempfile` di `#[cfg(test)]`).
