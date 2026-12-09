# Rencana Implementasi — Dolphin HUD `v0.2.0` (100% Pure Rust `#![no_std]`)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task di worktree terisolasi (`.worktree/pure-rust-nostd-v2` via `superpowers:using-git-worktrees`). Steps use checkbox (`- [ ]`) syntax for tracking. Jangan auto-merge ke `main` atau `git push` tanpa persetujuan eksplisit user.

**Goal:** Membangun ulang `dolphin-hud` menjadi engine single-process ala MangoHud yang 100% Pure Rust `#![no_std]` tanpa `alloc` di artefak rilis, menggambar HUD overlay dan Full 5-Tab In-Game Menu langsung di dalam swapchain Vulkan & OpenGL (termasuk HDR10 PQ/scRGB + GPU tone-mapping), menulis ulang 31 sensor berbasis persistent-FD + `Seqlock`, memindahkan recorder ke host `ffmpeg`, dan menyediakan CLI `dolphin-hud doctor [--json]`.

**Architecture:** Workspace dirombak dari 10 crate `std` menjadi 8 crate acyclic DAG: 6 `rlib` (`dolphin-hud-sys`, `dolphin-hud-core`, `dolphin-hud-sensors`, `dolphin-hud-ui`, `dolphin-hud-media`, `dolphin-hud-engine`) yang seluruhnya `#![cfg_attr(not(test), no_std)]` tanpa `#[panic_handler]`, plus 2 leaf crate (`dolphin-hud-layer` `cdylib` dan `dolphin-hud-cli` `bin` `#![no_main]`) yang masing-masing mendefinisikan `#[panic_handler]` abort. Seluruh interop OS/GPU/NVML/X11 ditulis sebagai wrapper FFI Rust tipis (`rustix` `linux_raw` + lazy `dlopen`) tanpa satu pun file `.c`/`.h`.

**Tech Stack:** Rust Stable `1.95+` (Edition `2024`), `rustix` (`no_std`, `linux_raw`), `ash` (`default-features = false`), `libc` (tipe C & `dlopen`/`dlsym`/`pthread` saja), `swash` (`build-dependency` di `dolphin-hud-ui/build.rs` saja), GLSL/SPIR-V (`glslc`), `tempfile` (`dev-dependency` di `#[cfg(test)]` saja).

**Spec:** [2026-12-09-pure-rust-nostd-v2-design.md](../design/2026-12-09-pure-rust-nostd-v2-design.md)

## Global Constraints

- **Pure Rust 100%:** `0` file `.c`, `.cc`, `.cxx`, `.cpp`, `.h`, `.hpp` di seluruh repo; tanpa dependensi crate `cc`.
- **Strict `#![no_std]` tanpa `alloc` di artefak rilis:** `libdolphin_hud.so` dan `dolphin-hud` tidak menautkan `libstd`, tidak memakai `extern crate alloc`, dan tidak memiliki simbol `rust_begin_unwind` / `std::`.
- **Tepat 8 simbol ekspor C-ABI pada `libdolphin_hud.so`:** `vkNegotiateLoaderLayerInterfaceVersion`, `vkGetInstanceProcAddr`, `vkGetDeviceProcAddr`, `glXSwapBuffers`, `glXGetProcAddress`, `glXGetProcAddressARB`, `eglSwapBuffers`, `eglGetProcAddress` (`manifest/libdolphin_hud.version`).
- **0 Banned `DT_NEEDED` pada `libdolphin_hud.so` & `dolphin-hud`:** Dilarang menautkan `libGL`, `libGLX`, `libEGL`, `libOpenGL`, `libX11`, `libxcb`, `libwayland-client`, `libfontconfig`, `libfreetype`, `libxkbcommon`, `libnvidia-ml`, `libze_loader`, `libstdc++`.
- **Portabilitas GLIBC:** Floor keras `<= GLIBC_2.35` (CI Ubuntu 22.04 + 5 distro kontainer: Arch, Fedora, Debian 12, Ubuntu 22.04, Ubuntu 24.04).
- **Target Versi & Jalur Instalasi:** Versi `0.2.0`, lokasi `~/.local/share/dolphin-hud/` (`libdolphin_hud.so`, `dolphin-hud`, `uninstall.sh`), symlink `~/.local/bin/dolphin-hud`, manifest `~/.local/share/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json`, env `DOLPHIN_HUD=1` / `DISABLE_DOLPHIN_HUD=1`, config `~/.config/dolphin-hud/config.ini`.
- **Zero-Alloc Hot Path:** Tidak ada alokasi heap atau `open`/`close` di jalur `vkQueuePresentKHR`, `glXSwapBuffers`, `eglSwapBuffers`, maupun tick sensor 500 ms.
- **Keputusan Terkunci:** `1A` (8 simbol ABI murni; X11 grab + fallback keyboard saat `AlreadyGrabbed`; pure Wayland `evdev` global didokumentasikan di `doctor`), `2A` (host `ffmpeg` langsung tanpa jembatan sandbox Pressure Vessel/Flatpak), `3B` (full HDR10 PQ + scRGB + `paper_white_nits` 80–500 + GPU HDR→SDR tone-mapping pass untuk screenshot & recorder).

## Review Focus

1. **dGPU NVIDIA D3cold sedang `suspended`:** `dolphin-hud-sensors` tidak boleh memanggil `dlopen("libnvidia-ml.so.1")` yang membangunkan GPU laptop hybrid; harus melaporkan `gpu_available = false` secara pasif (*diuji di Task 3: `test_d3cold_suspended_skips_nvml`*).
2. **Compute-only `VkDevice` atau `VkInstance` enumerasi sementara dihancurkan saat rekaman aktif:** `vkCreateDevice` tidak memanggil `vkGetDeviceQueue` pada queue family yang tidak diminta, dan `vkDestroyInstance` tidak menghapus surface milik instance lain atau memutus rekaman aktif (*diuji di Task 6: `test_compute_only_device_skips_graphics_queue` & `test_scoped_destroy_instance_preserves_active_recorder`*).
3. **Game mengunci pointer (`AlreadyGrabbed`) saat menu `F12` dibuka, atau user menutup menu sambil menahan tombol mouse:** `InputController` tetap melayani navigasi keyboard tanpa crash, dan menunda `ungrab` sampai semua tombol mouse dilepas agar klik tidak bocor ke game (*diuji di Task 7: `test_x11_already_grabbed_falls_back_to_keyboard` & `test_ungrab_waits_for_mouse_release`*).
4. **Host `ffmpeg` tanpa demuxer `pulse` atau PipeWire-Pulse mati saat rekaman ber-audio dimulai:** `RecorderSession` menangkap 4 KB `stderr`, mengulang 1 kali dalam mode *video-only*, dan mengeluarkan toast peringatan non-fatal alih-alih menggagalkan seluruh rekaman (*diuji di Task 5: `test_recorder_audio_failure_retries_video_only_with_stderr`*).
5. **Upgrade dari `v0.1.0` dengan `config.ini` lama (kunci benchmark usang + nilai di luar batas) & binary lama di `~/.local/share/dolphin-hud/`:** Parser `config.ini` `#![no_std]` mengabaikan kunci usang dan men-clamp nilai ekstrem, sementara `install.sh` menghapus `dolphin-hud-ui` & `dolphin-hud-ffmpeg` lama tanpa menyentuh direktori media user (*diuji di Task 2: `test_v010_config_compat_and_clamp` & Task 9: `scripts/test_e2e_install.sh`*).

---

## Peta Struktur File

```text
Cargo.toml                                  # Workspace 8 crate, version = "0.2.0"
install.sh                                  # Portable 1-command installer (tanpa ui-bin & bundled ffmpeg)
manifest/
  libdolphin_hud.version                    # Tetap: tepat 8 simbol C-ABI
  VkLayer_dolphin_hud_overlay.json.in       # Tetap: VK_LAYER_DOLPHIN_HUD_overlay
shaders/
  hud.vert / hud.vert.spv                   # Vertex shader tunggal (pos, uv, packed RGBA8 + push constants)
  hud.frag / hud.frag.spv                   # Fragment shader R8 atlas + SDR/HDR10 PQ/scRGB color transform
  tonemap.vert / tonemap.vert.spv           # Fullscreen triangle HDR->SDR tone-mapping pass
  tonemap.frag / tonemap.frag.spv           # ST.2084 PQ / scRGB -> Rec.709 -> ACES/Reinhard -> sRGB
crates/
  dolphin-hud-sys/                          # Tier 0: syscall, FutexMutex, Seqlock, Stack*, MmapBuf, FFI wrappers
  dolphin-hud-core/                         # Tier 1: HudConfig, 31 MetricType, INI parser/writer, FrametimeRing, Paths, f32 math
  dolphin-hud-sensors/                      # Tier 2: 31 sensor persistent-FD + pread + Seqlock + D3cold + diagnostics
  dolphin-hud-ui/                           # Tier 2: build.rs R8 font baker, DrawList, HUD + 5-Tab Menu
  dolphin-hud-media/                        # Tier 2: PNG #![no_std], host ffmpeg discovery/probe, RecorderSession
  dolphin-hud-engine/                       # Tier 3: Vulkan backend, OpenGL backend, InputController, RuntimeHub
  dolphin-hud-layer/                        # Tier 4: cdylib 8 C-ABI symbols + #[panic_handler] -> libdolphin_hud.so
  dolphin-hud-cli/                          # Tier 4: #![no_main] CLI binary -> dolphin-hud (doctor/version/config)
scripts/
  build_rust_release.sh                     # Compile 4 shaders + build layer & cli
  verify_rust_abi.sh                        # 0 .c/.h, 8 ABI symbols, 0 banned DT_NEEDED, no_std gate, GLIBC <= 2.35
  install.sh / uninstall.sh                 # Pasang/hapus + symlink ~/.local/bin/dolphin-hud + cleanup v0.1.0
  package_release.sh                        # Tarball < 1 MB + .sha256 + latest.json
  test_vulkan_headless.sh                   # Lavapipe 120 frames + dolphin-hud doctor --json
  test_e2e_install.sh                       # E2E install/upgrade/tamper/uninstall
```

---

### Task 1: Restrukturisasi Workspace & Fondasi `dolphin-hud-sys`

**Files:**
- Delete: `crates/dolphin-hud-analytics/`, `crates/dolphin-hud-input/`, `crates/dolphin-hud-ipc/`, `crates/dolphin-hud-recorder/`, `crates/dolphin-hud-screenshot/`, `crates/dolphin-hud-telemetry/`, `crates/dolphin-hud-ui-bin/` (sisa konten `core`, `ui`, `layer` diganti pada task masing-masing; buat stub minimal dulu di Task 1 agar workspace compile bersih)
- Modify: `Cargo.toml`
- Create: `crates/dolphin-hud-sys/Cargo.toml`
- Create: `crates/dolphin-hud-sys/src/lib.rs`, `os.rs`, `sync.rs`, `stack.rs`, `mmap.rs`, `thread.rs`, `proc.rs`, `dl.rs`, `evdev.rs`
- Create: `crates/dolphin-hud-sys/src/ffi/mod.rs`, `ffi/vulkan_abi.rs`, `ffi/gl.rs`, `ffi/nvml.rs`, `ffi/x11.rs`
- Test: `crates/dolphin-hud-sys/tests/sys_tests.rs`

**Interfaces:**
- Consumes: `rustix` (`default-features = false`, `linux_raw`), `ash::vk` (`default-features = false`), `libc` (types & `dlopen`/`dlsym`/`pthread_create`/`abort` only).
- Produces:
  - `pub struct FutexMutex<T>` (`const fn new(T) -> Self`, `fn lock(&self) -> FutexGuard<'_, T>`)
  - `pub struct Seqlock<T: Copy>` (`const fn new(T) -> Self`, `fn write(&self, val: T)`, `fn read(&self) -> T`)
  - `pub struct StackString<const N: usize>` (`const fn new()`, `fn from_str_trunc(&str)`, `fn as_str(&self) -> &str`, `fn as_bytes(&self) -> &[u8]`, `fn as_c_str(&self) -> *const u8`, impl `core::fmt::Write`)
  - `pub struct StackVec<T, const N: usize>` (`const fn new()`, `fn push(&mut self, val: T) -> bool`, `fn as_slice(&self) -> &[T]`, `fn clear(&mut self)`)
  - `pub struct FixedPool<T, const N: usize>` (`const fn new()`, `fn insert(&mut self, key: u64, val: T) -> Option<usize>`, `fn get(&self, key: u64) -> Option<&T>`, `fn get_mut(&mut self, key: u64) -> Option<&mut T>`, `fn remove(&mut self, key: u64) -> Option<T>`, `fn retain<F: FnMut(u64, &mut T) -> bool>(&mut self, f: F)`)
  - `pub struct MmapBuf` (`fn alloc_zeroed(len: usize) -> Option<Self>`, `fn as_slice(&self) -> &[u8]`, `fn as_mut_slice(&mut self) -> &mut [u8]`, `Drop` calls `munmap`)
  - `pub struct DynLib` (`unsafe fn open(soname: &core::ffi::CStr) -> Option<Self>`, `unsafe fn symbol<T: Copy>(&self, name: &core::ffi::CStr) -> Option<T>`)
  - `pub mod os`: `open_ro`, `open_create_trunc`, `pread_at`, `pwrite_all`, `write_fd`, `close_fd`, `stat_is_exec`, `stat_is_dir`, `mkdir_p`, `rename_path`, `unlink_path`, `monotonic_ns() -> u64`, `realtime_sec() -> i64`, `get_env(key: &[u8]) -> Option<&'static [u8]>`, `getpid() -> i32`, `abort() -> !`
  - `pub mod thread`: `spawn_named(name_15: &[u8], entry: extern "C" fn(*mut c_void) -> *mut c_void, arg: *mut c_void) -> Option<ThreadHandle>`, `sleep_ms(u32)`
  - `pub mod proc`: `spawn_piped(argv: &[*const u8], envp: &[*const u8], stdin_pipe: bool, stdout_pipe: bool, stderr_pipe: bool) -> Option<ChildProcess>` (with `set_pipe_capacity(fd, 1_048_576)` & `try_wait` / `kill_wait`)
  - `pub mod evdev`: `EvdevHub` (`fn scan_open() -> Self`, `fn poll_events(&mut self, out: &mut [EvdevEvent]) -> usize`, `fn probe_readable_count() -> usize`)
  - `pub mod ffi::{vulkan_abi, gl, nvml, x11}`: exact `#[repr(C)]` structs & lazy loaders (`VkNegotiateLayerInterface`, `VkLayerInstanceCreateInfo`, `VkLayerDeviceCreateInfo`, `GlFns`, `NvmlApi`, `X11Api`).

- [ ] **Step 1: Perbarui root `Cargo.toml` ke `0.2.0` (8 crate) & hapus 7 crate lama**
  - Hapus 7 direktori crate legacy (`analytics`, `input`, `ipc`, `recorder`, `screenshot`, `telemetry`, `ui-bin`).
  - Perbarui root `Cargo.toml` dengan `version = "0.2.0"`, members 8 crate baru, dependensi workspace minimal (`ash = { version = "0.38", default-features = false }`, `libc = { version = "0.2", default-features = false }`, `rustix = { version = "1.1", default-features = false, features = ["fs", "mm", "pipe", "process", "thread", "time", "param", "net"] }`, `swash = "0.2"`, `tempfile = "3"`).
  - Buat stub `Cargo.toml` + `src/lib.rs` / `src/main.rs` kosong sementara untuk 7 crate lain agar `cargo test -p dolphin-hud-sys` berjalan bersih.

- [ ] **Step 2: Tulis failing tests di `crates/dolphin-hud-sys/tests/sys_tests.rs`**
```rust
#[test]
fn test_stack_string_utf8_truncation_and_nul() {
    let mut s = StackString::<8>::new();
    s.push_str("68°C_extra");
    assert!(s.as_str().len() <= 7); // reserve 1 byte for NUL
    assert!(core::str::from_utf8(s.as_bytes()).is_ok());
    assert_eq!(unsafe { *s.as_c_str().add(s.len()) }, 0);
}

#[test]
fn test_seqlock_concurrent_no_torn_reads() {
    // 1 writer thread writes (i, i * 3, i ^ 0xA5A5) 50_000 times; 2 readers assert invariant every read.
}

#[test]
fn test_futex_mutex_mutual_exclusion() {
    // 4 threads increment counter 10_000 times each under FutexMutex; final == 40_000.
}

#[test]
fn test_fixed_pool_capacity_and_retain() {
    // Insert up to N=4, 5th returns None; retain drops matching keys only; re-insert succeeds.
}

#[test]
fn test_mmap_buf_zeroed_and_rw() {
    let mut buf = MmapBuf::alloc_zeroed(65536).expect("mmap");
    assert!(buf.as_slice().iter().all(|&b| b == 0));
    buf.as_mut_slice()[65535] = 0xAB;
    assert_eq!(buf.as_slice()[65535], 0xAB);
}

#[test]
fn test_dynlib_missing_library_returns_none() {
    assert!(unsafe { DynLib::open(c"libnonexistent_dolphin_999.so.0") }.is_none());
}
```

- [ ] **Step 3: Jalankan test untuk memastikan gagal**
  - Run: `cargo test -p dolphin-hud-sys`
  - Expected: FAIL (simbol `dolphin_hud_sys` belum diimplementasikan).

- [ ] **Step 4: Implementasikan `dolphin-hud-sys` (`#![cfg_attr(not(test), no_std)]`)**
  - Implementasikan `stack.rs`, `sync.rs` (3-state futex mutex + acquire/release seqlock), `mmap.rs`, `os.rs`, `thread.rs` (`pthread_create` + `prctl(PR_SET_NAME)`), `proc.rs` (`pipe2`, `fcntl(F_SETPIPE_SZ)`, `fork`/`execve`/`waitpid`), `dl.rs` (`dlopen(RTLD_NOW | RTLD_LOCAL)` + `dlsym`), `evdev.rs` (`openat` non-blocking `/dev/input/event0..31` + `EVIOCGBIT` filter keyboard/mouse), dan `ffi/{vulkan_abi,gl,nvml,x11}.rs`.

- [ ] **Step 5: Verifikasi test & clippy lulus**
  - Run: `cargo test -p dolphin-hud-sys && cargo clippy -p dolphin-hud-sys --all-targets -- -D warnings`
  - Expected: PASS (0 warnings, semua test lulus).

- [ ] **Step 6: Commit**
  - `git add Cargo.toml crates/ && git commit -m "refactor(sys): restructure workspace to v0.2.0 and add no_std dolphin-hud-sys"`

---

### Task 2: `dolphin-hud-core` (`HudConfig`, 31 Metrik, INI `#![no_std]`, `FrametimeRing`, Paths, Math)

**Files:**
- Modify/Replace: `crates/dolphin-hud-core/Cargo.toml`
- Create/Replace: `crates/dolphin-hud-core/src/lib.rs`, `config.rs`, `ini.rs`, `keybind.rs`, `frametime.rs`, `paths.rs`, `math.rs`, `format.rs`
- Test: `crates/dolphin-hud-core/tests/core_tests.rs`

**Interfaces:**
- Consumes: `dolphin_hud_sys::{StackString, StackVec, os}`.
- Produces:
  - `pub enum MetricType` (31 varian identik `v0.1.0`, `ALL: &'static [MetricType]`, `id_key()`, `from_id_key(&str)` termasuk alias `cpuhybrid`, `display_name()`)
  - `pub enum HudPosition { TopLeft, TopRight, BottomLeft, BottomRight }`, `pub enum HudOrientation { Vertical, Horizontal }`, `pub enum FontChoice { JetBrainsMono, Poppins, FiraCode }`
  - `pub enum RecordAudioMode { Off, GameAudio, MicOnly, GameAndMic }`, `pub enum RecordEncoderPref { Auto, H264Nvenc, HevcNvenc, H264Vaapi, H264Vulkan, Libx264 }`, `pub enum RecordCaptureMode { CleanGame, WithHud }`
  - `pub struct Keybind { pub mod_mask: u8, pub evdev_code: u16 }` (default: Menu `F12`, HUD `F11`, Screenshot `SYSRQ/Print`, Record `Shift+F9`)
  - `pub struct HudConfig` (`Copy`: `hud_visible`, `gui_open`, `position`, `orientation`, `offset_x`, `offset_y`, `font`, `font_scale`, `bg_alpha`, `rounding`, `paper_white_nits: f32` default `200.0` clamped `80.0..=500.0`, `enabled_metrics: [bool; 31]`, `colors: HudColors`, 4 `Keybind`, `recorder: RecorderConfig`, `screenshot_quality`) + `apply_preset(HudPreset)` (`Minimal`, `Compact`, `Full`)
  - `pub fn parse_config_ini(bytes: &[u8]) -> HudConfig`, `pub fn serialize_config_ini(cfg: &HudConfig, out: &mut StackString<8192>)`
  - `pub fn load_config_from_disk() -> HudConfig`, `pub fn save_config_to_disk(cfg: &HudConfig) -> bool` (tulis atomik via `.tmp` + `rename_path`)
  - `pub struct FrametimeRing` (`const fn new()`, `fn push_frame_ns(&mut self, now_ns: u64)`, `fn stats(&self) -> FrameStats { fps, fps_avg, fps_1pct_low, fps_01pct_low, frametime_ms }`, `fn history(&self, out: &mut [f32; 128]) -> usize`)
  - `pub fn config_file_path() -> StackString<256>`, `pub fn pictures_dir() -> StackString<256>`, `pub fn videos_dir() -> StackString<256>` (mendukung `XDG_*` + fallback locale ID `~/Gambar/DolphinHUD` & `~/Video/DolphinHUD`)
  - `pub mod math`: `floor_f32`, `ceil_f32`, `round_f32`, `trunc_f32`, `powf_approx` (atau `exp2`/`log2` untuk kurva PQ/gamma di unit test).

- [ ] **Step 1: Tulis failing tests di `crates/dolphin-hud-core/tests/core_tests.rs`**
```rust
#[test]
fn test_v010_config_compat_and_clamp() {
    let legacy = b"# Dolphin HUD Configuration\nfps=1\ncpuhybrid=1\nkey_benchmark=67\nbenchmark_duration=30\npaper_white_nits=9999\nfont_scale=0.1\n";
    let cfg = parse_config_ini(legacy);
    assert!(cfg.is_metric_enabled(MetricType::Fps));
    assert!(cfg.is_metric_enabled(MetricType::CpuAllCoreLoad));
    assert_eq!(cfg.paper_white_nits, 500.0);
    assert!((cfg.font_scale - 0.75).abs() < 0.001);
}

#[test]
fn test_config_roundtrip_zero_alloc() {
    let mut cfg = HudConfig::default();
    cfg.paper_white_nits = 260.0;
    cfg.recorder.audio_mode = RecordAudioMode::GameAndMic;
    let mut buf = StackString::<8192>::new();
    serialize_config_ini(&cfg, &mut buf);
    assert_eq!(parse_config_ini(buf.as_bytes()), cfg);
}

#[test]
fn test_frametime_ring_percentiles_and_zero_delta_guard() {
    let mut ring = FrametimeRing::new();
    ring.push_frame_ns(1_000_000_000);
    ring.push_frame_ns(1_000_000_000); // zero delta must not produce NaN/Inf
    for i in 1..=100 {
        ring.push_frame_ns(1_000_000_000 + i * 16_666_667);
    }
    let st = ring.stats();
    assert!(st.fps.is_finite() && (st.fps - 60.0).abs() < 1.5);
    assert!(st.fps_1pct_low.is_finite() && st.fps_01pct_low.is_finite());
}

#[test]
fn test_indonesian_locale_media_dir_fallback() {
    // With temp HOME containing ~/Gambar and ~/Video (no ~/Pictures or ~/Videos),
    // resolver picks ~/Gambar/DolphinHUD and ~/Video/DolphinHUD.
}
```

- [ ] **Step 2: Jalankan test untuk memastikan gagal**
  - Run: `cargo test -p dolphin-hud-core`
  - Expected: FAIL.

- [ ] **Step 3: Implementasikan `dolphin-hud-core` (`#![cfg_attr(not(test), no_std)]`)**
  - Implementasikan seluruh modul tanpa `serde`, tanpa `String`, tanpa `Vec`. Gunakan insertion sort in-place pada buffer stack `[f32; 256]` untuk perhitungan 1% Low dan 0.1% Low di `FrametimeRing`.

- [ ] **Step 4: Verifikasi test & clippy lulus**
  - Run: `cargo test -p dolphin-hud-core && cargo clippy -p dolphin-hud-core --all-targets -- -D warnings`
  - Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/dolphin-hud-core && git commit -m "feat(core): implement no_std HudConfig, INI parser, FrametimeRing, and paths"`

---

### Task 3: `dolphin-hud-sensors` (31 Sensor Persistent-FD + `pread` + `Seqlock` + D3cold + Diagnostics)

**Files:**
- Create: `crates/dolphin-hud-sensors/Cargo.toml`
- Create: `crates/dolphin-hud-sensors/src/lib.rs`, `snapshot.rs`, `parse.rs`, `cpu.rs`, `memory.rs`, `gpu.rs`, `system.rs`, `hub.rs`, `diag.rs`
- Test: `crates/dolphin-hud-sensors/tests/sensors_tests.rs`

**Interfaces:**
- Consumes: `dolphin_hud_sys::{Seqlock, StackString, StackVec, DynLib, os, thread, ffi::nvml}`, `dolphin_hud_core::{MetricType, math}`.
- Produces:
  - `pub const MAX_CPU_CORES: usize = 64;`
  - `pub struct TelemetrySnapshot` (`Copy`, fixed-size mencakup seluruh 31 metrik: GPU load/clock/vram_clock/vram/bw/temp/fan/power/model/backend, CPU load/clock/temp/power/source/model/`core_loads: [f32; 64]`/`core_clocks: [u16; 64]`/`core_count: u8`, RAM/GameRAM/Swap/MemPSI, Battery, DiskIO/NvmeTemp, NetRx/Tx, `system_time: StackString<8>`, `render_api: StackString<16>`)
  - `impl TelemetrySnapshot { pub fn format_metric(&self, m: MetricType, out: &mut StackString<64>) }` (menandai `EstimatedDvfs` dengan awalan `~`)
  - `pub struct SensorPoller` (`fn init_with_roots(proc_root: &str, sys_root: &str) -> Self`, `fn tick_once(&mut self, now_ns: u64) -> TelemetrySnapshot`, `fn diagnostics(&self) -> SensorDiagnosticReport`)
  - `pub struct SensorHub` (`fn start() -> &'static Self`, `fn read_snapshot(&self) -> TelemetrySnapshot` via `Seqlock` < 100 ns, `fn set_render_api(&self, api: &str)`, `fn stop(&self)`)
  - `pub struct SensorDiagnosticReport` (status `Ok`/`Warn`/`Fail` + detail & hint untuk GPU/NVML/DRM, CPU temp/power/RAPL, RAM/PSI, Disk/NVMe, Net, Battery).

- [ ] **Step 1: Tulis failing tests di `crates/dolphin-hud-sensors/tests/sensors_tests.rs`**
```rust
#[test]
fn test_d3cold_suspended_skips_nvml() {
    // Mock sysfs PCI device vendor=0x10de with power/runtime_status="suspended".
    // Assert probe reports gpu_available=false and nvml_dlopen_attempted == false.
}

#[test]
fn test_persistent_fd_pread_reflects_updated_proc_meminfo_and_stat() {
    // Create mock /proc/meminfo & /proc/stat in tempfile, init SensorPoller,
    // overwrite files in-place, call tick_once() twice; assert updated RAM/CPU deltas
    // without re-opening FDs.
}

#[test]
fn test_rapl_unreadable_falls_back_to_estimated_dvfs() {
    // Mock sysfs without readable energy_uj; assert cpu_power_source == EstimatedDvfs
    // and format_metric(MetricType::CpuPower) starts with "~".
}

#[test]
fn test_missing_mem_psi_reports_negative_one_and_na() {
    // Mock procfs without pressure/memory; assert mem_psi_some_pct == -1.0
    // and format_metric(MetricType::MemPressure) == "N/A".
}
```

- [ ] **Step 2: Jalankan test untuk memastikan gagal**
  - Run: `cargo test -p dolphin-hud-sensors`
  - Expected: FAIL.

- [ ] **Step 3: Implementasikan `dolphin-hud-sensors` (`#![cfg_attr(not(test), no_std)]`)**
  - Semua pembacaan tick memakai `pread_at(fd, &mut [0u8; 4096], 0)` + parser byte-slice murni (`parse.rs`).
  - `gpu.rs`: cek `runtime_status` sebelum `NvmlApi::load()` (lazy `dlopen("libnvidia-ml.so.1")`), plus fallback DRM sysfs AMD/Intel.
  - `hub.rs`: jalankan 1 thread `dhud_sensors` (500 ms interval) menulis ke `Seqlock<TelemetrySnapshot>`.

- [ ] **Step 4: Verifikasi test & clippy lulus**
  - Run: `cargo test -p dolphin-hud-sensors && cargo clippy -p dolphin-hud-sensors --all-targets -- -D warnings`
  - Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/dolphin-hud-sensors && git commit -m "feat(sensors): rewrite 31 telemetry sensors with persistent FDs, Seqlock, and D3cold guard"`

---

### Task 4: `dolphin-hud-ui` (Pre-Baked R8 Font Atlas + Immediate-Mode HUD & Full 5-Tab In-Game Menu)

**Files:**
- Modify/Replace: `crates/dolphin-hud-ui/Cargo.toml` (`swash` di `[build-dependencies]` saja!)
- Create: `crates/dolphin-hud-ui/build.rs`
- Create/Replace: `crates/dolphin-hud-ui/src/lib.rs`, `atlas.rs`, `draw.rs`, `hud.rs`, `menu.rs`, `widgets.rs`, `toast.rs`
- Test: `crates/dolphin-hud-ui/tests/ui_tests.rs`

**Interfaces:**
- Consumes: `dolphin_hud_sys::{StackString, StackVec}`, `dolphin_hud_core::{HudConfig, MetricType, FrameStats, FontChoice, HudPreset, Keybind, math}`, `dolphin_hud_sensors::{TelemetrySnapshot, SensorDiagnosticReport}`.
- Produces:
  - `pub const MAX_VERTICES: usize = 16_384;`, `pub const MAX_INDICES: usize = 24_576;`, `pub const MAX_DRAW_CMDS: usize = 32;`
  - `#[repr(C)] pub struct HudVertex { pub pos: [f32; 2], pub uv: [f32; 2], pub color: u32 }`
  - `pub struct DrawCmd { pub index_offset: u32, pub index_count: u32, pub scissor: [i32; 4] }`
  - `pub struct DrawList` (`fn clear()`, `fn vertices(&self) -> &[HudVertex]`, `fn indices(&self) -> &[u32]`, `fn cmds(&self) -> &[DrawCmd]`)
  - `pub fn font_atlas_r8(font: FontChoice) -> FontAtlasView` (`width: u32`, `height: u32`, `pixels_r8: &'static [u8]`, `fn lookup(&self, ch: char, px: u16) -> Option<GlyphMetric>` — atlas 1-channel `R8_UNORM` dengan `4×4` solid white texel di `(0,0)`)
  - `pub enum UiAction { None, SaveConfig, ResetConfig, ToggleRecord, TakeScreenshot, StartKeybindCapture(KeybindSlot), CancelKeybindCapture, CloseMenu }`
  - `pub struct UiInputFrame` (mouse x/y, left_down/pressed/released, scroll_y, nav_key: `Option<NavKey>` (`Tab`, `Up`, `Down`, `Left`, `Right`, `Enter`, `Esc`))
  - `pub struct UiState` (`fn build_frame(&mut self, cfg: &mut HudConfig, snap: &TelemetrySnapshot, frame_stats: &FrameStats, ft_hist: &[f32], diag: &SensorDiagnosticReport, rec_status: &RecorderUiStatus, viewport: [f32; 2], input: &UiInputFrame, draw_soft_cursor: bool, out: &mut DrawList) -> UiAction`)

- [ ] **Step 1: Tulis `build.rs` font baker & failing tests di `crates/dolphin-hud-ui/tests/ui_tests.rs`**
```rust
#[test]
fn test_atlas_has_solid_white_corner_and_hud_glyphs() {
    for font in [FontChoice::JetBrainsMono, FontChoice::Poppins, FontChoice::FiraCode] {
        let atlas = font_atlas_r8(font);
        assert!(atlas.width >= 256 && atlas.height >= 256);
        for y in 0..4 {
            for x in 0..4 {
                assert_eq!(atlas.pixels_r8[(y * atlas.width + x) as usize], 255);
            }
        }
        assert!(atlas.lookup('°', 18).is_some());
        assert!(atlas.lookup('●', 18).is_some());
    }
}

#[test]
fn test_draw_list_overflow_clips_safely_without_panic() {
    let mut dl = DrawList::new();
    for _ in 0..10_000 {
        dl.push_rect([0.0, 0.0, 10.0, 10.0], 0xFFFF_FFFF);
    }
    assert!(dl.vertices().len() <= MAX_VERTICES);
    assert!(dl.indices().len() <= MAX_INDICES);
}

#[test]
fn test_menu_five_tabs_keyboard_and_mouse_navigation() {
    // Open menu, cycle all 5 tabs via Tab key & mouse click, toggle FPS metric,
    // adjust paper_white_nits slider within 80..=500, verify non-empty DrawList & SaveConfig action.
}
```

- [ ] **Step 2: Jalankan test untuk memastikan gagal**
  - Run: `cargo test -p dolphin-hud-ui`
  - Expected: FAIL.

- [ ] **Step 3: Implementasikan `build.rs` & seluruh modul `dolphin-hud-ui` (`#![cfg_attr(not(test), no_std)]`)**
  - `build.rs`: rasterize `assets/fonts/{JetBrainsMono,Poppins,FiraCode}-Bold.ttf` di `18px` & `28px` (ASCII `0x20..=0x7E` + `°%µ–•▲▼◀▶✓✕●■`) ke `OUT_DIR/font_atlas.rs`.
  - `hud.rs`: layout Vertical & Horizontal, 4 sudut, sparkline frametime, REC badge berkedip, toasts.
  - `menu.rs`: 5 tab lengkap (`Metrics`, `Layout` + slider HDR Paper-White `80–500 nits`, `Hotkeys`, `Capture`, `System Health`), fokus keyboard penuh (`Tab`/`↑↓←→`/`Enter`/`Esc`) + mouse + software cursor.

- [ ] **Step 4: Verifikasi test & clippy lulus**
  - Run: `cargo test -p dolphin-hud-ui && cargo clippy -p dolphin-hud-ui --all-targets -- -D warnings`
  - Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/dolphin-hud-ui && git commit -m "feat(ui): implement compile-time R8 font atlas and no_std in-game HUD + 5-tab menu"`

---

### Task 5: `dolphin-hud-media` (`#![no_std]` PNG Encoder + Host `ffmpeg` Discovery, Probe, & Recorder)

**Files:**
- Create: `crates/dolphin-hud-media/Cargo.toml`
- Create: `crates/dolphin-hud-media/src/lib.rs`, `png.rs`, `locate.rs`, `probe.rs`, `recorder.rs`, `screenshot.rs`
- Test: `crates/dolphin-hud-media/tests/media_tests.rs`

**Interfaces:**
- Consumes: `dolphin_hud_sys::{MmapBuf, StackString, StackVec, FutexMutex, os, proc, thread}`, `dolphin_hud_core::{RecorderConfig, RecordAudioMode, RecordEncoderPref, ScreenshotQuality, paths}`.
- Produces:
  - `pub fn encode_png_rgb24(width: u32, height: u32, pixels: &[u8], is_bgra: bool, quality: ScreenshotQuality, out_path: &str) -> Result<(), MediaError>`
  - `pub fn locate_host_ffmpeg() -> Option<StackString<256>>` (urutan: `DOLPHIN_HUD_FFMPEG_PATH` → `$PATH` → `/usr/bin/ffmpeg` → `/usr/local/bin/ffmpeg`)
  - `pub fn is_sandboxed_env() -> bool` (`/run/host` atau `/.flatpak-info`)
  - `pub fn sanitize_child_env(out_env: &mut StackVec<StackString<512>, 128>)` (hapus `LD_PRELOAD`, `DOLPHIN_HUD`, `VK_LAYER_DOLPHIN_HUD_overlay`, Steam Runtime `LD_LIBRARY_PATH`; setel `DISABLE_DOLPHIN_HUD=1`)
  - `pub struct HostFfmpegReport { pub bin_path: Option<StackString<256>>, pub version: StackString<64>, pub encoders: EncoderCaps, pub has_pulse_demuxer: bool, pub pulse_socket_ready: bool, pub sandboxed: bool }`
  - `pub fn probe_host_ffmpeg() -> HostFfmpegReport` (dipakai bersama oleh `RecorderSession` & `dolphin-hud doctor`)
  - `pub struct RecorderSession` (`fn start(cfg: &RecorderConfig, width: u32, height: u32, flip_y: bool) -> Result<Self, StackString<128>>`, `fn push_frame(&self, bgra: &[u8], width: u32, height: u32)`, `fn stop_and_join(&mut self)`, `fn status(&self) -> RecorderUiStatus` termasuk 4 KB `last_error`)
  - `pub fn spawn_screenshot_save(buf: MmapBuf, width: u32, height: u32, is_bgra: bool, quality: ScreenshotQuality)` (background thread `dhud_shot`, `MmapBuf` otomatis di-`munmap` selesai tulis).

- [ ] **Step 1: Tulis failing tests di `crates/dolphin-hud-media/tests/media_tests.rs`**
```rust
#[test]
fn test_nostd_png_encoder_valid_chunks_and_crc() {
    // Encode 16x16 BGRA gradient with encode_png_rgb24 into tempfile,
    // verify 8-byte PNG signature, IHDR dimensions/color_type=2, valid CRC32 on every chunk,
    // valid zlib Adler32, and pixel roundtrip.
}

#[test]
fn test_locate_host_ffmpeg_priority_and_env_sanitization() {
    // Assert DOLPHIN_HUD_FFMPEG_PATH wins over PATH; sanitize_child_env removes LD_PRELOAD,
    // DOLPHIN_HUD, VK_LAYER_DOLPHIN_HUD_overlay, SteamLinuxRuntime LD_LIBRARY_PATH, and sets DISABLE_DOLPHIN_HUD=1.
}

#[test]
fn test_recorder_audio_failure_retries_video_only_with_stderr() {
    // Use a fake executable shell script as DOLPHIN_HUD_FFMPEG_PATH that prints
    // "pulse: Connection refused" to stderr and exits 1 when "-f pulse" is passed,
    // and exits 0 when audio is omitted. Assert RecorderSession retries once video-only,
    // succeeds, and captures the stderr warning text.
}
```

- [ ] **Step 2: Jalankan test untuk memastikan gagal**
  - Run: `cargo test -p dolphin-hud-media`
  - Expected: FAIL.

- [ ] **Step 3: Implementasikan `dolphin-hud-media` (`#![cfg_attr(not(test), no_std)]`)**
  - `png.rs`: konversi BGRA/RGBA→RGB24, PNG filter Sub, CRC-32, Adler-32, fixed-Huffman LZ77 DEFLATE memakai scratch `MmapBuf` 64 KB (atau stored blocks untuk `ExtraHigh`), tulis atomik via `.tmp` + `rename_path`.
  - `probe.rs`: deteksi socket `$XDG_RUNTIME_DIR/pulse/native` / `$PULSE_SERVER` + `ffmpeg -version`, `-encoders`, `-demuxers`.
  - `recorder.rs`: thread `dhud_recorder`, `fcntl(F_SETPIPE_SZ, 1 MiB)`, non-blocking 4 KB `stderr` ring, audio `-f pulse -sample_rate 48000 -channels 2 -i @DEFAULT_MONITOR@` / `@DEFAULT_SOURCE@`, retry 1× video-only saat gagal audio awal, auto-split segmen saat dimensi berubah.

- [ ] **Step 4: Verifikasi test & clippy lulus**
  - Run: `cargo test -p dolphin-hud-media && cargo clippy -p dolphin-hud-media --all-targets -- -D warnings`
  - Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/dolphin-hud-media && git commit -m "feat(media): implement no_std PNG encoder and host ffmpeg recorder with audio fallback"`

---

### Task 6: Shaders (SDR + HDR10 PQ + scRGB + Tone-Map) & Vulkan Backend di `dolphin-hud-engine`

**Files:**
- Delete: `shaders/quad.vert`, `shaders/quad.frag`, `shaders/quad.vert.spv`, `shaders/quad.frag.spv`, `shaders/yuv_to_bgra.vert`, `shaders/yuv_to_bgra.frag`, `shaders/yuv_to_bgra.vert.spv`, `shaders/yuv_to_bgra.frag.spv`
- Create: `shaders/hud.vert`, `shaders/hud.frag`, `shaders/hud.vert.spv`, `shaders/hud.frag.spv`, `shaders/tonemap.vert`, `shaders/tonemap.frag`, `shaders/tonemap.vert.spv`, `shaders/tonemap.frag.spv`
- Create: `crates/dolphin-hud-engine/Cargo.toml`, `crates/dolphin-hud-engine/build.rs`
- Create: `crates/dolphin-hud-engine/src/lib.rs`, `vulkan/mod.rs`, `vulkan/hooks.rs`, `vulkan/renderer.rs`, `vulkan/capture.rs`, `vulkan/color.rs`
- Test: `crates/dolphin-hud-engine/tests/vulkan_tests.rs`

**Interfaces:**
- Consumes: `dolphin_hud_sys::{FixedPool, FutexMutex, ffi::vulkan_abi}`, `ash::vk`, `dolphin_hud_core`, `dolphin_hud_ui::{DrawList, HudVertex, font_atlas_r8}`, `dolphin_hud_media`.
- Produces:
  - `pub enum SwapchainColorMode { SrgbSwapchain = 0, UnormSdr = 1, Hdr10PqBt2020 = 2, ScRgbLinear = 3 }`
  - `pub fn classify_swapchain_color_mode(format: vk::Format, color_space: vk::ColorSpaceKHR) -> SwapchainColorMode`
  - `pub unsafe fn negotiate_loader_layer_interface_version(p: *mut VkNegotiateLayerInterface) -> vk::Result`
  - `pub unsafe fn lookup_instance_proc(instance: vk::Instance, name: *const c_char) -> vk::PFN_vkVoidFunction`
  - `pub unsafe fn lookup_device_proc(device: vk::Device, name: *const c_char) -> vk::PFN_vkVoidFunction`
  - Vulkan device hooks mencakup: `vkCreateDevice`, `vkDestroyDevice`, `vkCreateSwapchainKHR`, `vkDestroySwapchainKHR`, `vkQueuePresentKHR`, **`vkQueueSubmit`**, **`vkQueueSubmit2`**, **`vkQueueSubmit2KHR`**.

- [ ] **Step 1: Buat 4 shader GLSL (`hud.vert/frag`, `tonemap.vert/frag`) & kompilasi SPIR-V**
  - `hud.vert`/`hud.frag`: push constant `vec2 inv_viewport; uint color_mode; float paper_white_nits;`, R8 atlas sampler, konversi warna penuh untuk `SRGB`, `UNORM_SDR`, `HDR10_PQ_BT2020` (sRGB→linear Rec.709→Rec.2020→`paper_white_nits/10000`→ST.2084 PQ inverse), dan `SCRGB_LINEAR` (sRGB→linear Rec.709→`paper_white_nits/80`).
  - `tonemap.vert`/`tonemap.frag`: fullscreen triangle mengubah `HDR10_PQ_BT2020` atau `SCRGB_LINEAR` swapchain image → Rec.709 linear → ACES/Reinhard-extended luminance rolloff → sRGB `B8G8R8A8_UNORM`.
  - Kompilasi dengan `glslc -O` dan hapus 8 file shader legacy (`quad.*`, `yuv_to_bgra.*`).

- [ ] **Step 2: Tulis failing tests di `crates/dolphin-hud-engine/tests/vulkan_tests.rs`**
```rust
#[test]
fn test_classify_swapchain_color_mode_sdr_and_hdr() {
    assert_eq!(classify_swapchain_color_mode(vk::Format::B8G8R8A8_SRGB, vk::ColorSpaceKHR::SRGB_NONLINEAR), SwapchainColorMode::SrgbSwapchain);
    assert_eq!(classify_swapchain_color_mode(vk::Format::B8G8R8A8_UNORM, vk::ColorSpaceKHR::SRGB_NONLINEAR), SwapchainColorMode::UnormSdr);
    assert_eq!(classify_swapchain_color_mode(vk::Format::A2B10G10R10_UNORM_PACK32, vk::ColorSpaceKHR::HDR10_ST2084_EXT), SwapchainColorMode::Hdr10PqBt2020);
    assert_eq!(classify_swapchain_color_mode(vk::Format::R16G16B16A16_SFLOAT, vk::ColorSpaceKHR::EXTENDED_SRGB_LINEAR_EXT), SwapchainColorMode::ScRgbLinear);
}

#[test]
fn test_compute_only_device_skips_graphics_queue() {
    // QueueCreateInfo requests family 1 (COMPUTE only) while physical device family 0 has GRAPHICS.
    // select_requested_graphics_family() must return None instead of family 0.
}

#[test]
fn test_scoped_destroy_instance_preserves_active_recorder() {
    // Register surfaces for instance A and instance B + active swapchain on A.
    // Destroying instance B clears only B's surfaces and returns should_stop_recorders == false;
    // destroying instance A's last swapchain returns should_stop_recorders == true.
}

#[test]
fn test_device_proc_lookup_exposes_queue_submit_hooks() {
    // lookup_device_proc resolves non-null pointers for vkQueueSubmit, vkQueueSubmit2,
    // vkQueueSubmit2KHR, vkQueuePresentKHR, vkCreateSwapchainKHR, vkDestroySwapchainKHR.
}
```

- [ ] **Step 3: Jalankan test untuk memastikan gagal**
  - Run: `cargo test -p dolphin-hud-engine --test vulkan_tests`
  - Expected: FAIL.

- [ ] **Step 4: Implementasikan modul Vulkan (`#![cfg_attr(not(test), no_std)]`)**
  - `hooks.rs`: validasi `p_queue_create_infos` di `vkCreateDevice`, lock `FutexMutex` per queue pada `vkQueueSubmit`/`Submit2`/`Submit2KHR` dan `vkQueuePresentKHR`, scoped cleanup `vkDestroyInstance`/`vkDestroyDevice` pada `FixedPool`.
  - `renderer.rs`: single pipeline + 1 tekstur R8 font atlas + persistent-mapped vertex/index ring per frame-in-flight.
  - `capture.rs`: lazy 3-slot `HOST_CACHED` staging ring (`vkCmdBlitImage` untuk SDR; GPU `tonemap` pass ke intermediate `B8G8R8A8_UNORM` untuk HDR10/scRGB; urutan Clean-Game vs With-HUD).

- [ ] **Step 5: Verifikasi test & clippy lulus**
  - Run: `cargo test -p dolphin-hud-engine --test vulkan_tests && cargo clippy -p dolphin-hud-engine --all-targets -- -D warnings`
  - Expected: PASS.

- [ ] **Step 6: Commit**
  - `git add shaders/ crates/dolphin-hud-engine && git commit -m "feat(engine): add HDR10/scRGB shaders and hardened no_std Vulkan layer backend"`

---

### Task 7: OpenGL Backend (GLX/EGL), Input Controller (`X11` + `evdev`), & `RuntimeHub` di `dolphin-hud-engine`

**Files:**
- Create: `crates/dolphin-hud-engine/src/opengl/mod.rs`, `opengl/glx.rs`, `opengl/egl.rs`, `opengl/renderer.rs`, `opengl/state.rs`, `opengl/capture.rs`
- Create: `crates/dolphin-hud-engine/src/input.rs`, `runtime.rs`
- Modify: `crates/dolphin-hud-engine/src/lib.rs`, `vulkan/hooks.rs` (sambungkan ke `RuntimeHub`)
- Test: `crates/dolphin-hud-engine/tests/engine_runtime_tests.rs`

**Interfaces:**
- Consumes: `dolphin_hud_sys::{ffi::{gl, x11}, evdev::EvdevHub, FutexMutex, FixedPool}`, `dolphin_hud_core`, `dolphin_hud_sensors::SensorHub`, `dolphin_hud_ui::UiState`, `dolphin_hud_media::{RecorderSession, spawn_screenshot_save}`.
- Produces:
  - `pub unsafe fn hook_glx_swap_buffers(dpy: *mut c_void, drawable: *mut c_void)`
  - `pub unsafe fn hook_glx_get_proc_address(name: *const u8, arb: bool) -> *const c_void`
  - `pub unsafe fn hook_egl_swap_buffers(dpy: *mut c_void, surface: *mut c_void) -> u32`
  - `pub unsafe fn hook_egl_get_proc_address(name: *const c_char) -> *const c_void`
  - `pub struct InputController` (`fn poll_frame(&mut self, cfg: &mut HudConfig, viewport: [f32; 2]) -> (InputActions, UiInputFrame, bool)`)
  - `pub struct RuntimeHub` (singleton statis aman di proses game, mengoordinasikan `HudConfig`, `FrametimeRing`, `SensorHub`, `UiState`, `InputController`, `RecorderSession`, dan `Screenshot`).

- [ ] **Step 1: Tulis failing tests di `crates/dolphin-hud-engine/tests/engine_runtime_tests.rs`**
```rust
#[test]
fn test_x11_already_grabbed_falls_back_to_keyboard() {
    // Simulate XGrabPointer returning AlreadyGrabbed while gui_open == true;
    // feed Tab + Down + Enter key events; assert menu still receives NavKey events without panic.
}

#[test]
fn test_ungrab_waits_for_mouse_release() {
    // Close gui_open while left mouse button is still held;
    // assert is_pending_ungrab() == true and grab stays active until button release event arrives.
}

#[test]
fn test_gl_state_snapshot_restores_all_bindings() {
    // Mock GL function table recording glUseProgram/glBindVertexArray/glActiveTexture/glBlendFunc/glScissor;
    // verify GlStateGuard::drop restores exact prior values.
}
```

- [ ] **Step 2: Jalankan test untuk memastikan gagal**
  - Run: `cargo test -p dolphin-hud-engine --test engine_runtime_tests`
  - Expected: FAIL.

- [ ] **Step 3: Implementasikan OpenGL Backend, `InputController`, & `RuntimeHub`**
  - `opengl/renderer.rs`: shader GLSL 330 core identik dengan `HudVertex` + `color_mode` + `paper_white_nits`, R8 texture atlas, passthrough aman pada GLES/<3.3.
  - `opengl/state.rs`: `GlStateGuard` save/restore lengkap (`PROGRAM`, `VAO`, `VBO`, `EBO`, `ACTIVE_TEXTURE`, `TEX_2D`, `SAMPLER`, `VIEWPORT`, `SCISSOR`, `BLEND*`, `DEPTH_TEST`, `CULL_FACE`, `FRAMEBUFFER_SRGB`, `POLYGON_MODE`).
  - `opengl/capture.rs`: lazy double-buffered PBO readback (+ HDR FBO tone-map pass saat float framebuffer aktif).
  - `input.rs`: lazy `dlopen("libX11.so.6")` (+ opsional `libXi.so.6`) dengan retry grab, fallback root window di EGL+X11, fallback navigasi keyboard saat `AlreadyGrabbed`, pending-ungrab, plus raw `EvdevHub` untuk pure Wayland.
  - `runtime.rs`: satukan alur per-frame Vulkan & OpenGL (0 alloc di hot path).

- [ ] **Step 4: Verifikasi test & clippy lulus**
  - Run: `cargo test -p dolphin-hud-engine && cargo clippy -p dolphin-hud-engine --all-targets -- -D warnings`
  - Expected: PASS.

- [ ] **Step 5: Commit**
  - `git add crates/dolphin-hud-engine && git commit -m "feat(engine): add no_std OpenGL backend, X11/evdev InputController, and RuntimeHub"`

---

### Task 8: `dolphin-hud-layer` (`cdylib` 8 C-ABI Symbols) & `dolphin-hud-cli` (`#![no_std]` `doctor [--json]`)

**Files:**
- Modify/Replace: `crates/dolphin-hud-layer/Cargo.toml`, `build.rs`, `src/lib.rs` (hapus semua modul lama di `crates/dolphin-hud-layer/src/`!)
- Create: `crates/dolphin-hud-cli/Cargo.toml`, `src/lib.rs`, `src/main.rs`, `src/doctor.rs`, `src/json.rs`, `src/args.rs`
- Test: `crates/dolphin-hud-cli/tests/cli_tests.rs`

**Interfaces:**
- Consumes: `dolphin_hud_engine` (oleh `layer`), `dolphin_hud_sys`, `dolphin_hud_core`, `dolphin_hud_sensors`, `dolphin_hud_media` (oleh `cli`).
- Produces:
  - `libdolphin_hud.so` (`cdylib` murni `#![no_std]`, `#[panic_handler]` abort, tepat 8 simbol `#[unsafe(no_mangle)]` sesuai `manifest/libdolphin_hud.version`).
  - Binary `dolphin-hud` (`#![cfg_attr(not(test), no_std)]`, `#![cfg_attr(not(test), no_main)]`, `extern "C" fn main(argc, argv) -> i32`, `#[panic_handler]` abort):
    - `dolphin-hud doctor [--json]` → 5 seksi diagnostik (Layer/Vulkan Loader via `dlopen(libvulkan.so.1)`, GPU & 31 Live Sensors, Display/X11/`evdev` grup `input` + catatan fokus global pure Wayland, Host `ffmpeg` + HW encoders + PipeWire-Pulse socket & `pulse` demuxer + direktori media writable, Config & Env), exit `0` jika `fail == 0`, `1` jika `fail > 0`.
    - `dolphin-hud version`
    - `dolphin-hud config --path` / `dolphin-hud config --reset`
  - Skema JSON v1 (`schema_version: 1`, `version: "0.2.0"`, `summary: { ok, warn, fail, ready }`, `features: { vulkan_overlay, opengl_overlay, sensors, input, screenshot, recorder }`, `checks: [{ id, category, status, label, detail, hint }]`).

- [ ] **Step 1: Tulis failing tests di `crates/dolphin-hud-cli/tests/cli_tests.rs`**
```rust
#[test]
fn test_doctor_json_v1_schema_and_escaping() {
    let report = DoctorReport::sample_with_quotes_and_newlines();
    let mut out = StackString::<8192>::new();
    format_doctor_json(&report, &mut out);
    let s = out.as_str();
    assert!(s.contains("\"schema_version\":1"));
    assert!(s.contains("\"version\":\"0.2.0\""));
    assert!(s.contains("\"summary\":{\"ok\":"));
    assert!(s.contains("\"features\":{\"vulkan_overlay\":"));
    assert!(s.contains("\"checks\":["));
    assert!(!s.contains('\n')); // escaped properly
}

#[test]
fn test_doctor_exit_code_reflects_fail_count() {
    assert_eq!(DoctorReport::ok_with_warns(2).exit_code(), 0);
    assert_eq!(DoctorReport::with_fail(1).exit_code(), 1);
}

#[test]
fn test_cli_arg_parser_rejects_unknown_flag() {
    assert!(parse_cli_args(&["dolphin-hud", "--bad-arg"]).is_err());
    assert_eq!(parse_cli_args(&["dolphin-hud", "doctor", "--json"]), Ok(CliCmd::Doctor { json: true }));
}
```

- [ ] **Step 2: Jalankan test untuk memastikan gagal**
  - Run: `cargo test -p dolphin-hud-cli`
  - Expected: FAIL.

- [ ] **Step 3: Implementasikan `dolphin-hud-layer` (`cdylib` only) & `dolphin-hud-cli`**
  - Pastikan `crates/dolphin-hud-layer/Cargo.toml` menggunakan `crate-type = ["cdylib"]` saja (bukan `["cdylib", "rlib"]`) agar `#[panic_handler]` tidak pernah bentrok dengan `cargo test --workspace`.
  - Pastikan `crates/dolphin-hud-cli/src/lib.rs` (untuk unit test) terpisah dari `src/main.rs` (`#![cfg_attr(not(test), no_std)]` + `#![cfg_attr(not(test), no_main)]`), sehingga `cargo test -p dolphin-hud-cli` menguji seluruh fungsi `doctor`/`json`/`args` tanpa bentrok `#[panic_handler]`.

- [ ] **Step 4: Build release kedua artefak & jalankan test**
  - Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo build --release -p dolphin-hud-layer -p dolphin-hud-cli`
  - Expected: PASS, menghasilkan `target/release/libdolphin_hud.so` dan `target/release/dolphin-hud`.

- [ ] **Step 5: Commit**
  - `git add crates/dolphin-hud-layer crates/dolphin-hud-cli && git commit -m "feat(layer,cli): add no_std 8-symbol cdylib layer and dolphin-hud doctor CLI"`

---

### Task 9: Skrip Build/Install/Release, Gerbang ABI `#![no_std]`, CI/CD + `latest.json`, & Verifikasi End-to-End

**Files:**
- Delete: `scripts/build_bundled_ffmpeg.sh`
- Modify: `scripts/build_rust_release.sh`, `scripts/verify_rust_abi.sh`, `scripts/install.sh`, `install.sh`, `scripts/uninstall.sh`, `scripts/package_release.sh`, `scripts/test_vulkan_headless.sh`, `scripts/test_e2e_install.sh`, `.github/workflows/ci.yml`, `.github/workflows/release.yml`, `README.md`, `README.id.md`

**Interfaces:**
- Consumes: `target/release/libdolphin_hud.so`, `target/release/dolphin-hud`, `manifest/VkLayer_dolphin_hud_overlay.json.in`, `manifest/libdolphin_hud.version`.
- Produces:
  - `dist/dolphin-hud-linux-x86_64.tar.gz` (`libdolphin_hud.so`, `dolphin-hud`, `VkLayer_dolphin_hud_overlay.json.in`, `uninstall.sh` — `< 1 MB`)
  - `dist/dolphin-hud-linux-x86_64.tar.gz.sha256`
  - `dist/latest.json` (`{ "version": "0.2.0", "download_url": "...", "sha256": "...", "size_bytes": ... }`)
  - Symlink `~/.local/bin/dolphin-hud -> ~/.local/share/dolphin-hud/dolphin-hud` + pembersihan otomatis binary `v0.1.0` (`dolphin-hud-ui`, `dolphin-hud-ffmpeg`, `LICENSE.ffmpeg-gpl`) saat upgrade.

- [ ] **Step 1: Perbarui `scripts/build_rust_release.sh` & `scripts/verify_rust_abi.sh`**
  - `build_rust_release.sh`: compile 4 shader (`hud.vert/frag`, `tonemap.vert/frag`) jika `glslc` ada; build `-p dolphin-hud-layer -p dolphin-hud-cli`.
  - `verify_rust_abi.sh`:
    - Pertahankan gerbang 0 `.c/.cc/.cpp/.h/.hpp`, tepat 8 simbol ekspor C-ABI di `libdolphin_hud.so`, 0 banned `DT_NEEDED` pada `libdolphin_hud.so` & `dolphin-hud`, dan `GLIBC <= 2.35`.
    - **Tambahkan gerbang `#![no_std]`:** gagal jika `nm`/`objdump` pada `libdolphin_hud.so` atau `dolphin-hud` mengandung `rust_begin_unwind` atau simbol `std::`.
    - Hapus gerbang bundled `dolphin-hud-ffmpeg`.

- [ ] **Step 2: Perbarui `scripts/install.sh`, root `install.sh`, `scripts/uninstall.sh`, & `scripts/package_release.sh`**
  - `install.sh` (lokal & root): pasang `libdolphin_hud.so` + `dolphin-hud`, buat symlink `~/.local/bin/dolphin-hud`, hapus sisa `dolphin-hud-ui`, `dolphin-hud-ffmpeg`, `LICENSE.ffmpeg-gpl` dari instalasi `v0.1.0` tanpa menyentuh `~/Videos/DolphinHUD` / `~/Video/DolphinHUD`.
  - `package_release.sh`: hapus pemanggilan `build_bundled_ffmpeg.sh`, kemas 4 file (`libdolphin_hud.so`, `dolphin-hud`, `VkLayer_dolphin_hud_overlay.json.in`, `uninstall.sh`), tulis `.sha256` dan **`dist/latest.json`**.
  - Hapus `scripts/build_bundled_ffmpeg.sh`.

- [ ] **Step 3: Perbarui `scripts/test_vulkan_headless.sh`, `scripts/test_e2e_install.sh`, `.github/workflows/{ci,release}.yml`, & `README*.md`**
  - `test_vulkan_headless.sh`: verifikasi `libdolphin_hud.so` + `dolphin-hud`, jalankan 120 frame `DOLPHIN_HUD=1 vkcube --c 120` di Lavapipe headless, serta jalankan `./target/release/dolphin-hud doctor --json` dan pastikan valid.
  - `test_e2e_install.sh`: tambahkan verifikasi bahwa upgrade di atas dummy `dolphin-hud-ui` & `dolphin-hud-ffmpeg` lama membersihkannya dengan aman, serta memverifikasi symlink `~/.local/bin/dolphin-hud` dan validasi `dist/latest.json`.
  - `ci.yml` & `release.yml`: hapus langkah cache/build FFmpeg (`nasm`, `libva-dev`, dll.), sertakan `dist/latest.json` pada `action-gh-release`, dan jalankan `./dolphin-hud doctor --json` di 5 kontainer distro.
  - Perbarui `README.md` & `README.id.md` sesuai arsitektur `v0.2.0` (Pure Rust `#![no_std]`, in-swapchain HUD + Menu, HDR10/scRGB, host `ffmpeg`, `dolphin-hud doctor`, 3 font `JetBrainsMono`/`Poppins`/`FiraCode`, 4 hotkeys).

- [ ] **Step 4: Jalankan seluruh gerbang verifikasi lokal**
  - Run:
    ```bash
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace
    ./scripts/package_release.sh
    ./scripts/verify_rust_abi.sh target/release/libdolphin_hud.so target/release/dolphin-hud
    env -u WAYLAND_DISPLAY -u DISPLAY ./scripts/test_vulkan_headless.sh
    DOLPHIN_HUD_RELEASE_URL="file://${PWD}/dist/dolphin-hud-linux-x86_64.tar.gz" \
      DOLPHIN_HUD_RELEASE_SHA_URL="file://${PWD}/dist/dolphin-hud-linux-x86_64.tar.gz.sha256" \
      ./scripts/test_e2e_install.sh
    ./target/release/dolphin-hud doctor
    ```
  - Expected: Semua gerbang lulus 100%, `0` warning clippy, `0` `.c/.h` file, `0` `libstd` / `rust_begin_unwind` simbol, tarball `< 1 MB`, `latest.json` valid, 120 frame Vulkan headless lulus, E2E install/upgrade/uninstall lulus.

- [ ] **Step 5: Commit & catat changelog `v0.2.0`**
  - Buat `docs/brains/changelog/changelog-v0.2.0-pure-rust-nostd-09-12-26.md` dan perbarui `docs/brains/changelog/INDEX.md`.
  - `git add -A && git commit -m "build(release): update scripts, no_std ABI gate, CI/release with latest.json, and docs for v0.2.0"`
