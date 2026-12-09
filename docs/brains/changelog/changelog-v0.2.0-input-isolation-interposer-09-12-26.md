# Changelog `v0.2.0` — Isolasi Input In-Game Ala OptiScaler (Single-SO ELF Interposer)

- **Tanggal:** 09-12-26
- **Branch:** `feat/pure-rust-nostd-v2`
- **Desain:** [2026-12-09-input-isolation-interposer-design.md](../design/2026-12-09-input-isolation-interposer-design.md)
- **Rencana:** [2026-12-09-input-isolation-interposer-plan.md](../plan/2026-12-09-input-isolation-interposer-plan.md)

## Ringkasan Perubahan

Menerapkan mesin isolasi input ala `OptiInput` milik OptiScaler secara 100% mandiri di dalam `dolphin-hud` (Pure Rust `#![no_std]` tanpa `alloc` dan tanpa tambahan `DT_NEEDED`), menyaring event input X11/XInput2 dan Wayland pada batas API ELF tanpa pernah mencuri fokus jendela (`0 XGrabKeyboard`), sekaligus menambahkan wrapper CLI mandiri `dolphin-hud -- <cmd>` / `dolphin-hud run <cmd>`.

## Perubahan Utama

1. **FFI XInput2, Wayland, & Syscall (`dolphin-hud-sys` — `818fd22`):**
   - Menambahkan layout C-ABI murni Rust untuk `XGenericEventCookie`, `XIDeviceEvent`, `XIRawEvent`, `NO_EXPOSE` (`14`), `FOCUS_IN`/`FOCUS_OUT`, serta `wl_pointer_listener` (v1–v9), `wl_keyboard_listener`, dan `zwp_relative_pointer_v1_listener`.
   - Menambahkan helper `gettid`, `set_env_c`, dan `execvp_c` tanpa ketergantungan `std`.
2. **Mesin State Isolasi Input `.bss` `#![no_std]` (`dolphin-hud-engine/src/input_filter/mod.rs` — `6d7fba3`):**
   - `TidBypassGuard` tanpa TLS untuk mencegah rekursi saat polling internal `dolphin-hud` memanggil X11.
   - `InterposedEventRing` 256-slot untuk meneruskan event tersaring langsung ke UI menu 5-tab tanpa *double-click* saat game mendaftar core X11 + XInput2 sekaligus.
   - `OwedReleaseState` terpisah (core X11 vs XI2 raw vs Wayland) agar tombol/klik yang sudah ditahan sebelum `F12` ditekan tetap meloloskan event `Release`-nya ke game (anti *stuck key/button*).
   - `CursorBlockState` (`Saved`/`DeferredGameGrab` per-`Display*`) untuk melepas sementara `XGrabPointer` milik game saat menu buka, memblokir `XWarpPointer` (anti kamera berputar/re-center), membekukan posisi `XQueryPointer`, lalu memulihkan grab saat menu tutup.
3. **14 Interposer ELF X11/XI2 & Wayland (`x11_hooks.rs`, `wl_hooks.rs` — `95de7a2`, `0b6c3cd`):**
   - **12 simbol X11:** `XCheckIfEvent`, `XNextEvent`, `XPeekEvent`, `XCheckMaskEvent`, `XCheckWindowEvent`, `XCheckTypedWindowEvent`, `XWindowEvent`, `XQueryPointer`, `XQueryKeymap`, `XWarpPointer`, `XGrabPointer`, `XUngrabPointer` (dengan sintetis `NoExpose` anti-deadlock dan *fallback* `dlopen(RTLD_NOLOAD)` untuk library yang dimuat `RTLD_LOCAL`).
   - **2 simbol Wayland:** `wl_proxy_add_listener` & `wl_proxy_destroy` (menjaga `user_data` asli untuk kompatibilitas `winewayland.so`, *version-gated* untuk `wl_pointer` v1–v9 termasuk v0 legacy).
4. **Integrasi Runtime & Kontrak 22 Simbol C-ABI (`dolphin-hud-layer` — `2ce056a`):**
   - Mengintegrasikan `input_filter` ke `InputController` & `RuntimeHub` dengan *fallback* otomatis ke mode pasif non-grab bila game diluncurkan hanya dengan `DOLPHIN_HUD=1` tanpa `LD_PRELOAD`.
   - Memperluas dan mengunci kontrak ABI di `manifest/libdolphin_hud.version` & `scripts/verify_rust_abi.sh` menjadi tepat **22 simbol C-ABI** (8 grafis Vulkan/GLX/EGL + 12 X11 + 2 Wayland).
5. **Wrapper CLI Mandiri & Installer (`dolphin-hud-cli`, `scripts/` — `6b15178`):**
   - Menambahkan `dolphin-hud run [--] <cmd>` dan `dolphin-hud -- <cmd>` (`MAX_ARGS = 128`, `DOLPHIN_HUD=1`, `LD_PRELOAD` idempoten tanpa duplikasi).
   - Memperbarui `dolphin-hud doctor`, `scripts/install.sh`, dan `scripts/test_e2e_install.sh`.

## Ukuran Artefak & Verifikasi

- **Ukuran Artefak:** `libdolphin_hud.so` **922 KB**, `dolphin-hud` CLI **166 KB**, tarball rilis `dist/dolphin-hud-linux-x86_64.tar.gz` **343 KB**.
- `cargo clippy --workspace --all-targets -- -D warnings`: **0 warning**.
- `cargo test --workspace`: **86/86 lulus** (termasuk seluruh unit test state machine `input_filter`, X11/XI2, Wayland, dan wrapper CLI).
- `./scripts/verify_rust_abi.sh`: **5/5 gerbang lulus** (`0` `.c/.h`, tepat **22 simbol C-ABI**, `0` banned `DT_NEEDED`, `0` `rust_begin_unwind`/`std::`, `GLIBC <= 2.35`).
- `./scripts/test_vulkan_headless.sh`: **120 frame lulus** (GTX 1660 SUPER).
- `./scripts/test_e2e_install.sh`: **5/5 tahap lulus** (termasuk verifikasi wrapper `dolphin-hud --`).
- `dolphin-hud doctor`: **17 OK, 2 WARN, 0 FAIL**.
- Uji live `dolphin-hud -- vkcube --c 60` (Wayland WSI & XWayland XCB): **exit 0**, 0 error.
- Uji live **Wuthering Waves** (`dolphin-hud -- "$PROTON" run Client-Win64-Shipping.exe -dx11 -krqlv=uhd`): `libdolphin_hud.so` ter-load via `LD_PRELOAD`, lolos `HotFixManager-SdkLogin` → `BindSdkFocusCallback [sdkGetFocus: True]` (46 ms) → `HotFixView ShowSdkLogOutState` (524 ms) tanpa *hang* `GameThread`, `0 VK_ERROR`, `0 segfault`.
