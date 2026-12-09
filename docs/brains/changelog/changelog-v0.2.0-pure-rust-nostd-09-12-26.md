# Changelog `v0.2.0` — Perombakan Arsitektur 100% Pure Rust `#![no_std]`

- **Tanggal:** 09-12-26
- **Branch:** `feat/pure-rust-nostd-v2`
- **Desain:** [2026-12-09-pure-rust-nostd-v2-design.md](../design/2026-12-09-pure-rust-nostd-v2-design.md)
- **Rencana:** [2026-12-09-pure-rust-nostd-v2-plan.md](../plan/2026-12-09-pure-rust-nostd-v2-plan.md)

## Ringkasan Perubahan

Merombak total `dolphin-hud` dari arsitektur 2-proses (`libdolphin_hud.so` + daemon `dolphin-hud-ui` + IPC `memfd`/socket + Wayland layer-shell + bundled FFmpeg) menjadi engine **single-process in-swapchain** ala MangoHud yang **100% Pure Rust `#![no_std]` tanpa `alloc`** pada kedua artefak rilis (`libdolphin_hud.so` 863 KB & `dolphin-hud` 161 KB; tarball portabel `318 KB`).

## Perubahan Utama per Subsistem

1. **Workspace 8-Crate Acyclic DAG & `dolphin-hud-sys`:**
   - Menghapus 7 crate legacy (`analytics`, `input`, `ipc`, `recorder`, `screenshot`, `telemetry`, `ui-bin`) dan menambahkan primitif `#![no_std]`: `FutexMutex`, `Seqlock` (word-wise atomic `AtomicU64`/`AtomicU8` anti torn-read UB), `StackString`, `StackVec`, `FixedPool`, `MmapBuf`, `os` (`rustix` `linux_raw`), `thread` (`spawn_named` + `block_sigpipe_current_thread`), `proc` (`spawn_piped` + `F_SETPIPE_SZ` 1 MiB + relokasi fd `0..=2`), `DynLib`, `EvdevHub`, serta FFI Vulkan ABI/OpenGL/NVML/X11.
2. **`dolphin-hud-core`:**
   - `HudConfig` `Copy` (31 metrik + preset `Minimal`/`Compact`/`Full` + `paper_white_nits` `80–500`), parser/writer `config.ini` `#![no_std]` kompatibel mundur penuh dengan `v0.1.0` (termasuk pemetaan legacy `record_fps`/`record_bitrate`/`record_codec`/`key_toggle_*` & pengabaian kunci benchmark usang), `FrametimeRing` 256 frame (FPS, Avg, 1% Low, 0.1% Low), resolver direktori XDG + fallback locale ID (`~/Gambar/DolphinHUD`, `~/Video/DolphinHUD`), dan `math`/`format` `#![no_std]`.
3. **`dolphin-hud-sensors`:**
   - Menulis ulang 31 sensor dengan persistent `RawFd` + `pread_at` (0 `open`/`close` per tick 500 ms) + publikasi lock-free `Seqlock<TelemetrySnapshot>`.
   - Proteksi NVIDIA D3cold hybrid laptop (filter kelas PCI display `0x03` sehingga fungsi sibling HDA audio/USB-C tidak membangunkan dGPU `suspended`), fallback `RAPL -> hwmon -> EstimatedDvfs (~W)`, serta `SensorDiagnosticReport`.
4. **`dolphin-hud-ui`:**
   - Pre-baked R8 font atlas saat kompilasi (`build.rs` + `swash` build-dep saja) untuk `JetBrainsMono-Bold`, `Poppins-Bold`, `FiraCode-Bold` (`18px` & `28px`) dengan `4x4` solid white texel corner.
   - `DrawList` statis anti-panic, HUD Vertical/Horizontal + sparkline frametime + badge REC, serta Full 5-Tab In-Game Menu (`Metrics`, `Layout` + slider HDR Paper-White, `Hotkeys`, `Capture`, `System Health`) dengan navigasi mouse & keyboard.
5. **`dolphin-hud-media`:**
   - Encoder PNG RGB24 `#![no_std]` murni (RFC 1950/1951 fixed-Huffman LZ77 DEFLATE, CRC-32, Adler-32, atomic `.tmp` + rename).
   - Recorder host `ffmpeg` langsung (tanpa bundling FFmpeg): prioritas `DOLPHIN_HUD_FFMPEG_PATH -> $PATH -> /usr/bin/ffmpeg`, sanitasi env Steam Runtime/LD_PRELOAD, deteksi `pulse` demuxer FFmpeg 6–9+, retry 1× otomatis ke mode *video-only* saat audio gagal dengan 4 KiB `stderr` ring, dan blokir `SIGPIPE` khusus thread `dhud_recorder`.
6. **`dolphin-hud-engine` & Shaders (`HDR10 PQ` / `scRGB` + Hardening Vulkan & OpenGL):**
   - 4 shader SPIR-V (`hud.vert/frag`, `tonemap.vert/frag`) dengan dukungan penuh SDR, HDR10 ST.2084 PQ BT.2020, scRGB Linear, dan GPU HDR→SDR ACES tone-mapping.
   - Perbaikan 3 bug Vulkan `v0.1.0`: validasi `p_queue_create_infos` di `vkCreateDevice`, sinkronisasi lock `vkQueueSubmit`/`vkQueueSubmit2`/`vkQueueSubmit2KHR`, dan scoped `vkDestroyInstance`/`vkDestroyDevice` yang tidak memutus rekaman aktif.
   - Backend OpenGL 3.3 Core (`GLX`/`EGL` `RTLD_NEXT` via trampolin `extern "C"`, `GlStateGuard`, lazy double-buffered PBO + HDR `RGBA16F` FBO tone-mapping + drain pending saat berhenti).
   - `InputController` (`1A`): X11/XWayland grab + fallback navigasi keyboard saat `AlreadyGrabbed` + pending-ungrab anti klik bocor + `EvdevHub` untuk pure Wayland.
7. **`dolphin-hud-layer`, `dolphin-hud-cli` (`doctor`), & Skrip Rilis:**
   - `libdolphin_hud.so` (`cdylib`, tepat 8 simbol C-ABI) dan binary `dolphin-hud` (`doctor [--json]` 5 seksi skema JSON v1, `version`, `config --path/--reset`).
   - Pembaruan skrip build/install/uninstall/CI/release dengan gerbang `#![no_std]`, pembersihan artefak `v0.1.0` otomatis saat upgrade, symlink `~/.local/bin/dolphin-hud`, serta manifest `dist/latest.json`.

## Verifikasi

- `cargo clippy --workspace --all-targets -- -D warnings`: **0 warning**
- `cargo test --workspace`: **65/65 lulus**
- `./scripts/verify_rust_abi.sh`: **5/5 gerbang lulus** (`0` `.c/.h`, tepat 8 simbol C-ABI, `0` banned `DT_NEEDED`, `0` `rust_begin_unwind`/`std::`, `GLIBC <= 2.34`)
- `./scripts/package_release.sh`: `dist/dolphin-hud-linux-x86_64.tar.gz` (**318 KB**) + `.sha256` + `dist/latest.json`
- `./scripts/test_vulkan_headless.sh`: **120 frame lulus** pada Wayland WSI & XWayland XCB (`GTX 1660 SUPER`) + smoke test OpenGL `glxgears` lulus
- `./scripts/test_e2e_install.sh`: **5/5 tahap lulus** (upgrade dari `v0.1.0`, `latest.json`, proteksi SHA256 tamper, install lokal, uninstall bersih)
- `./target/release/dolphin-hud doctor`: **17 OK, 2 WARN, 0 FAIL**
