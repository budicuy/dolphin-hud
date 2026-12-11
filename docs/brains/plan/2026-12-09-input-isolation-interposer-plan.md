# Rencana Implementasi: Isolasi Input In-Game Ala OptiScaler (`dolphin-hud` Opsi 1)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Mengimplementasikan isolasi input in-game bergaya OptiScaler (`OptiInput`) secara 100% mandiri di dalam `dolphin-hud` melalui 1 `.so` terpadu (`libdolphin_hud.so` + wrapper CLI `dolphin-hud run`/`--`), sehingga input mouse/keyboard/scroll saat menu `F12` terbuka tidak pernah bocor ke game maupun memicu *hang* fokus Wine/Proton.

**Architecture:** `libdolphin_hud.so` mengekspor tepat **22 simbol C-ABI** (8 grafis Vulkan/GLX/EGL + 12 interposer X11/XI2 + 2 interposer Wayland) dengan seluruh state tersimpan statis di `.bss` (`#![no_std]` + `NoAlloc`). Saat menu tertutup, interposer berjalan di *fast-path* 1 *atomic load* menuju fungsi asli (`RTLD_NEXT`); saat menu terbuka, event input disadap ke `InterposedEventRing` untuk UI HUD dan ditelan dari game dengan pelacakan *owed release* terpisah (core X11 vs XI2 raw vs Wayland), pelepasan sementara `XGrabPointer` game yang aman per-thread, serta *fallback* otomatis ke mode pasif bila dijalankan tanpa `LD_PRELOAD`.

**Tech Stack:** Pure Rust `#![no_std]` (Edition 2024), `rustix` (`linux_raw`), `libc` (minimal `dlsym`/`execvp`/`setenv`), `ash`, X11/XInput2 FFI murni Rust, Wayland client FFI murni Rust.

**Spec:** [2026-12-09-input-isolation-interposer-design.md](../design/2026-12-09-input-isolation-interposer-design.md)

## Global Constraints

- **100% Mandiri di `dolphin-hud`:** Dilarang memodifikasi atau menambah ketergantungan ke `dolphin-launcher`, `dolphin-proton`, atau repository lain di luar `dolphin-hud/.worktree/pure-rust-nostd-v2`.
- **Strict `#![no_std]` + `NoAlloc`:** 0 alokasi heap, 0 file `.c`/`.cc`/`.cpp`/`.h`/`.hpp`, 0 simbol `std::` / `rust_begin_unwind` di kedua artefak rilis (`libdolphin_hud.so` & `dolphin-hud`).
- **Zero Banned `DT_NEEDED`:** `libdolphin_hud.so` & `dolphin-hud` hanya menautkan `libc.so.6` (`GLIBC <= 2.35`); dilarang menautkan `libX11`, `libXi`, `libwayland-client`, `libGL`, dll. Semua target asli di-resolve via `dlsym(RTLD_NEXT, ...)` dan di-cache dalam `AtomicUsize`.
- **Kontrak ABI Terkunci Ketat:** `manifest/libdolphin_hud.version` dan `scripts/verify_rust_abi.sh` mengunci tepat **22 simbol C-ABI** pada `libdolphin_hud.so`.
- **Zero Focus-Steal:** Jangan pernah mengaktifkan `XGrabKeyboard` atau `XGrabPointer` secara default saat menu dibuka.
- **Worktree & Git Hygiene:** Semua pengerjaan dan commit dilakukan hanya di branch `feat/pure-rust-nostd-v2` (`.worktree/pure-rust-nostd-v2`); **jangan** merge ke `main` atau `git push` tanpa persetujuan eksplisit pengguna.

## Review Focus

Lima kelas input / mode kegagalan kritis yang wajib dikunci dengan test otomatis pada task pemiliknya:

1. **Anti *Double-Click* Core X11 vs XInput2 Raw (Task 2 & Task 3):** Game Wine (`winex11.so`) menerima `ButtonPress` core sekaligus `GenericEvent(XI_RawButtonPress)` untuk 1 klik fisik. Keduanya harus ditelan dari game, tetapi hanya event core X11 yang masuk `InterposedEventRing` menuju UI HUD agar tombol/toggle menu tidak terklik ganda.
2. **Pemisahan *Owed Release* Core vs XI2 Raw (Task 2 & Task 3):** Saat tombol/klik sudah ditahan sebelum `F12` dibuka lalu dilepas saat menu terbuka, kedatangan `XI_RawButtonRelease` lebih dulu tidak boleh menghapus bit *owed* milik `ButtonRelease` core (dan sebaliknya), agar game menerima pelepasan di kedua jalur dan tidak nyangkut.
3. **Keselamatan Thread & Anti *Stale `Display*`* pada `SavedGameGrab` (Task 2 & Task 3):** `real_XUngrabPointer` / `real_XGrabPointer` pemulihan hanya boleh dijalankan saat panggilan X11 game pada `dpy == saved.display` (bukan lintas-thread dari `Present`, dan bukan pada `Display*` yang sudah ditutup).
4. **Anti-Deadlock `XNextEvent`/`XWindowEvent`/`XPeekEvent` saat Antrean Hanya Berisi Event Input (Task 3):** Loop `while (XPending(dpy)) { XNextEvent(dpy, &ev); }` tidak boleh tidur selamanya jika semua event di antrean ditelan; ketika antrean kosong setelah penelanan, harus mengembalikan event sintetis aman `NoExpose` (`type = 14`).
5. **Wayland `user_data` Utuh & Version-Gated `wl_pointer_listener` (Task 3):** `wl_proxy_add_listener` dilarang mengubah argumen `data` (agar `wl_proxy_get_user_data(proxy)` di `winewayland.so` tetap valid), dan callback wrapper hanya boleh membaca slot fungsi `wl_pointer_listener` hingga batas `wl_proxy_get_version(proxy)` (v1..v9) agar tidak terjadi *out-of-bounds read*.

---

## Peta Struktur File

- **Modify:** `crates/dolphin-hud-sys/src/ffi/x11.rs` — Tambah tipe/konstanta XInput2 (`XGenericEventCookie`, `XIDeviceEvent`, `XIRawEvent`, `XI_*`, `GENERIC_EVENT`, `NO_EXPOSE`, `FOCUS_IN`, `FOCUS_OUT`).
- **Create:** `crates/dolphin-hud-sys/src/ffi/wayland.rs` — FFI murni Rust untuk `wl_proxy`, `wl_interface`, `wl_pointer_listener` (11 fn), `wl_keyboard_listener` (6 fn), `zwp_relative_pointer_v1_listener` (1 fn), `wl_fixed_to_f32`.
- **Modify:** `crates/dolphin-hud-sys/src/ffi/mod.rs` — Ekspor modul `wayland`.
- **Modify:** `crates/dolphin-hud-sys/src/os.rs` — Tambah `gettid()`, `set_env_c()`, `execvp_c()` untuk re-entrancy guard & CLI wrapper `#![no_std]`.
- **Create:** `crates/dolphin-hud-engine/src/input_filter/mod.rs` — State `.bss` (`MENU_BLOCKING`, `INTERPOSER_SEEN_GAME`, `HUD_X11_DISPLAY`, `TidBypassGuard`, `InterposedEventRing`, `OwedReleaseState`, `CursorBlockState`).
- **Create:** `crates/dolphin-hud-engine/src/input_filter/x11_hooks.rs` — 12 interposer X11 + dekoder XI2 `GenericEvent` + anti-deadlock `NoExpose` + `Saved/DeferredGameGrab`.
- **Create:** `crates/dolphin-hud-engine/src/input_filter/wl_hooks.rs` — 2 interposer Wayland (`wl_proxy_add_listener`, `wl_proxy_destroy`) + 16-slot proxy table + version-gated dispatch.
- **Modify:** `crates/dolphin-hud-engine/src/lib.rs` — Ekspor `pub mod input_filter` & re-export 14 fungsi hook C-ABI untuk `dolphin-hud-layer`.
- **Modify:** `crates/dolphin-hud-engine/src/input.rs` — Daftarkan `HUD_X11_DISPLAY`, kuras `InterposedEventRing` saat interposer aktif, pertahankan fallback pasif otomatis.
- **Modify:** `crates/dolphin-hud-engine/src/runtime.rs` — Sinkronisasi `input_filter::set_menu_blocking(...)` saat `gui_open` berubah dan `reset_on_shutdown()` di `shutdown_all()`.
- **Modify:** `crates/dolphin-hud-layer/src/lib.rs` — Ekspor tepat 22 simbol C-ABI (`#[unsafe(no_mangle)] extern "C"`).
- **Modify:** `manifest/libdolphin_hud.version` & `scripts/verify_rust_abi.sh` — Kunci allowlist tepat 22 simbol C-ABI.
- **Modify:** `crates/dolphin-hud-cli/src/args.rs`, `lib.rs`, `main.rs`, `doctor.rs` — Tambah `dolphin-hud run [--] <cmd>` & `dolphin-hud -- <cmd>`, naikkan `MAX_ARGS = 128`, prepend `LD_PRELOAD` idempoten, perbarui teks `doctor`.
- **Modify:** `scripts/install.sh` & `scripts/test_e2e_install.sh` — Petunjuk wrapper baru & uji E2E `dolphin-hud -- vkcube --c 60`.

---

### Task 1: FFI X11/XI2 + Wayland & Syscall Helpers di `dolphin-hud-sys`

**Files:**
- Modify: `crates/dolphin-hud-sys/src/ffi/x11.rs`
- Create: `crates/dolphin-hud-sys/src/ffi/wayland.rs`
- Modify: `crates/dolphin-hud-sys/src/ffi/mod.rs`
- Modify: `crates/dolphin-hud-sys/src/os.rs`
- Test: `crates/dolphin-hud-sys/tests/input_ffi_tests.rs`

**Interfaces:**
- Consumes: `dolphin_hud_sys::dl::DynLib`, `rustix::thread::gettid`, `libc::{setenv, execvp}`
- Produces:
  - `dolphin_hud_sys::ffi::x11::{FOCUS_IN, FOCUS_OUT, NO_EXPOSE, GENERIC_EVENT, XI_KEY_PRESS, XI_KEY_RELEASE, XI_BUTTON_PRESS, XI_BUTTON_RELEASE, XI_MOTION, XI_RAW_KEY_PRESS, XI_RAW_KEY_RELEASE, XI_RAW_BUTTON_PRESS, XI_RAW_BUTTON_RELEASE, XI_RAW_MOTION, XGenericEventCookie, XIDeviceEvent, XIRawEvent, XIValuatorState, XEvent::xcookie}`
  - `dolphin_hud_sys::ffi::wayland::{WlProxy, WlInterface, WlPointerListener, WlKeyboardListener, ZwpRelativePointerV1Listener, wl_fixed_to_f32, WL_POINTER_BUTTON_STATE_RELEASED, WL_POINTER_BUTTON_STATE_PRESSED, WL_KEYBOARD_KEY_STATE_RELEASED, WL_KEYBOARD_KEY_STATE_PRESSED, WL_POINTER_AXIS_VERTICAL_SCROLL}`
  - `dolphin_hud_sys::os::{gettid() -> i32, set_env_c(key: &CStr, val: &CStr) -> bool, execvp_c(file: &CStr, argv: &[*const c_char]) -> i32}`

- [ ] **Step 1: Tulis unit test yang gagal untuk ABI FFI X11/XI2, Wayland, dan `gettid`**

Buat `crates/dolphin-hud-sys/tests/input_ffi_tests.rs` yang memverifikasi:
- `size_of::<XEvent>() == 192` dan `size_of::<XGenericEventCookie>() <= 192`
- Nilai konstanta `FOCUS_IN == 9`, `FOCUS_OUT == 10`, `NO_EXPOSE == 14`, `GENERIC_EVENT == 35`, `XI_RAW_MOTION == 17`, `XI_RAW_BUTTON_PRESS == 15`, `XI_RAW_BUTTON_RELEASE == 16`, `XI_RAW_KEY_PRESS == 13`, `XI_RAW_KEY_RELEASE == 14`
- `size_of::<WlPointerListener>() == 11 * size_of::<usize>()`
- `size_of::<WlKeyboardListener>() == 6 * size_of::<usize>()`
- `size_of::<ZwpRelativePointerV1Listener>() == size_of::<usize>()`
- `wl_fixed_to_f32(256 * 120 + 128) == 120.5` dan `wl_fixed_to_f32(-256) == -1.0`
- `os::gettid() > 0`

- [ ] **Step 2: Jalankan test untuk memastikan gagal sebelum implementasi**

Run: `cargo test -p dolphin-hud-sys --test input_ffi_tests`
Expected: FAIL (simbol `wayland`, `XGenericEventCookie`, `gettid` belum ada).

- [ ] **Step 3: Implementasikan tambahan X11/XI2 FFI, `wayland.rs`, dan helper `os.rs`**

- Di `crates/dolphin-hud-sys/src/ffi/x11.rs`: tambah konstanta event (`FOCUS_IN = 9`, `FOCUS_OUT = 10`, `NO_EXPOSE = 14`, `GENERIC_EVENT = 35`), konstanta XI2 (`XI_KEY_PRESS = 2`, `XI_KEY_RELEASE = 3`, `XI_BUTTON_PRESS = 4`, `XI_BUTTON_RELEASE = 5`, `XI_MOTION = 6`, `XI_RAW_KEY_PRESS = 13`, `XI_RAW_KEY_RELEASE = 14`, `XI_RAW_BUTTON_PRESS = 15`, `XI_RAW_BUTTON_RELEASE = 16`, `XI_RAW_MOTION = 17`), struct `#[repr(C)] XGenericEventCookie`, `XIValuatorState`, `XIDeviceEvent` (prefix field sampai `event_x: f64, event_y: f64`), `XIRawEvent` (prefix field sampai `valuators: XIValuatorState, raw_values: *mut f64`), serta varian `pub xcookie: XGenericEventCookie` di `union XEvent`.
- Buat `crates/dolphin-hud-sys/src/ffi/wayland.rs`: definisikan `WlProxy`, `WlInterface`, `WlArray`, `WlPointerListener` (11 `Option<unsafe extern "C" fn(...)>` sesuai Wayland v1–v9), `WlKeyboardListener` (6 fn), `ZwpRelativePointerV1Listener` (1 fn), konstanta state/axis, dan `pub const fn wl_fixed_to_f32(fixed: i32) -> f32 { (fixed as f32) / 256.0 }`.
- Di `crates/dolphin-hud-sys/src/ffi/mod.rs`: tambah `pub mod wayland;`.
- Di `crates/dolphin-hud-sys/src/os.rs`: tambah `gettid() -> i32` via `rustix::thread::gettid().as_raw_nonzero().get()`, `set_env_c(key: &CStr, val: &CStr) -> bool` via `libc::setenv(key, val, 1) == 0`, dan `execvp_c(file: &CStr, argv: &[*const c_char]) -> i32` via `libc::execvp`.

- [ ] **Step 4: Verifikasi unit test & clippy `dolphin-hud-sys`**

Run: `cargo test -p dolphin-hud-sys && cargo clippy -p dolphin-hud-sys --all-targets -- -D warnings`
Expected: PASS, 0 warning.

- [ ] **Step 5: Commit Task 1**

```bash
git add crates/dolphin-hud-sys/src/ffi/x11.rs crates/dolphin-hud-sys/src/ffi/wayland.rs crates/dolphin-hud-sys/src/ffi/mod.rs crates/dolphin-hud-sys/src/os.rs crates/dolphin-hud-sys/tests/input_ffi_tests.rs
git commit -m "feat(sys): add XInput2/Wayland FFI layouts and gettid/execvp helpers"
```

---

### Task 2: Mesin State Isolasi Input Inti (`dolphin-hud-engine/src/input_filter/mod.rs`)

**Files:**
- Create: `crates/dolphin-hud-engine/src/input_filter/mod.rs`
- Modify: `crates/dolphin-hud-engine/src/lib.rs`
- Test: `crates/dolphin-hud-engine/tests/input_filter_tests.rs`

**Interfaces:**
- Consumes: `dolphin_hud_sys::{FutexMutex, os::gettid}`
- Produces:
  - `InterposedEvent` (`KeyPress`, `KeyRelease`, `ButtonPress`, `ButtonRelease`, `Motion`, `RelMotion`, `Scroll`, `FocusChanged`)
  - `OwedReleaseState` dengan 3 jalur terpisah (`core`, `raw`, `wl`): `snapshot_x11(&mut self, keymap: &[u8; 32], buttons: u8)`, `snapshot_wl(&mut self)`, `check_and_clear_core_key(kc: u8) -> bool`, `check_and_clear_raw_key(kc: u8) -> bool`, `check_and_clear_wl_key(evdev: u16) -> bool`, `check_and_clear_core_button(btn: u8) -> bool`, `check_and_clear_raw_button(btn: u8) -> bool`, `check_and_clear_wl_button(btn: u8) -> bool`, `clear_all()`
  - `SavedGameGrab` & `DeferredGameGrab` + `CursorBlockState` (`record_game_grab`, `record_game_ungrab`, `on_menu_open`, `on_menu_close`, `take_pending_ungrab_for_display(dpy: usize) -> bool`, `take_pending_regrab_for_display(dpy: usize) -> Option<SavedGameGrab>`, `frozen_cursor() -> (i32, i32, i32, i32)`)
  - `TidBypassGuard::enter() -> Self`, `is_current_thread_bypassed() -> bool`
  - API publik runtime: `register_hud_x11_display(dpy: usize)`, `mark_interposer_seen_game()`, `is_interposer_active() -> bool`, `is_menu_blocking() -> bool`, `set_menu_blocking(open: bool, keymap: Option<&[u8; 32]>, cursor: Option<(i32, i32, i32, i32, u8)>)`, `set_window_focused(focused: bool)`, `push_event(ev: InterposedEvent)`, `drain_events(out: &mut [InterposedEvent]) -> usize`, `reset_on_shutdown()`

- [ ] **Step 1: Tulis unit test yang gagal untuk state machine `input_filter`**

Buat `crates/dolphin-hud-engine/tests/input_filter_tests.rs` yang mencakup:
- `test_owed_release_core_and_raw_are_independent` (**Review Focus #2**): snapshot `W` + LMB sebelum menu buka; `check_and_clear_raw_button(1)` mengembalikan `true`, lalu `check_and_clear_core_button(1)` **tetap** mengembalikan `true` (tidak saling menghapus); release kedua kali mengembalikan `false`; tombol yang ditekan setelah menu buka selalu mengembalikan `false`.
- `test_cursor_block_saves_releases_defers_and_restores_only_on_matching_display` (**Review Focus #3**): `record_game_grab(dpy_a, win, ...)`, `on_menu_open` → `take_pending_ungrab_for_display(dpy_b)` = `false`, `take_pending_ungrab_for_display(dpy_a)` = `true`; selama menu buka `record_game_grab(dpy_a, win2, ...)` tersimpan di `DeferredGameGrab`; `on_menu_close` → `take_pending_regrab_for_display(dpy_a)` mengembalikan `win2`; jika `record_game_ungrab` dipanggil saat menu buka, `take_pending_regrab_for_display` = `None`.
- `test_interposed_event_ring_fifo_and_overflow_safe`: dorong 300 event ke ring 256-slot, pastikan tidak panic dan `drain_events` mengembalikan urutan FIFO yang valid.
- `test_tid_bypass_guard_nested_and_cleanup`: nested `TidBypassGuard::enter()` menjaga `is_current_thread_bypassed() == true` sampai guard terluar di-drop.
- `test_focus_loss_pauses_menu_blocking_and_focus_gain_resumes`: saat `gui_open == true`, `set_window_focused(false)` menurunkan `is_menu_blocking() == false` lalu `set_window_focused(true)` mengembalikannya `true`.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-hud-engine --test input_filter_tests`
Expected: FAIL (`input_filter` belum ada).

- [ ] **Step 3: Implementasikan `crates/dolphin-hud-engine/src/input_filter/mod.rs`**

Implementasikan seluruh struktur `.bss` zero-alloc (`const fn new()` 100% all-zero agar tidak menambah `.data`), `TidBypassGuard` (16 slot `AtomicI32` + depth counter agar nested aman), `InterposedEventRing` (256 slot), `OwedReleaseState` (3 bitset terpisah + tracker `wl_held_keys`/`wl_held_buttons`), dan `CursorBlockState` (termasuk `frozen_cursor` dan `dpy`-matched pending ungrab/regrab). Daftarkan `pub mod input_filter;` di `crates/dolphin-hud-engine/src/lib.rs`.

- [ ] **Step 4: Verifikasi unit test & clippy**

Run: `cargo test -p dolphin-hud-engine --test input_filter_tests && cargo clippy -p dolphin-hud-engine --all-targets -- -D warnings`
Expected: PASS, 0 warning.

- [ ] **Step 5: Commit Task 2**

```bash
git add crates/dolphin-hud-engine/src/input_filter/mod.rs crates/dolphin-hud-engine/src/lib.rs crates/dolphin-hud-engine/tests/input_filter_tests.rs
git commit -m "feat(engine): add no_std OptiInput-style input_filter state machine"
```

---

### Task 3: 12 Interposer X11/XI2 (`x11_hooks.rs`) & 2 Interposer Wayland (`wl_hooks.rs`)

**Files:**
- Create: `crates/dolphin-hud-engine/src/input_filter/x11_hooks.rs`
- Create: `crates/dolphin-hud-engine/src/input_filter/wl_hooks.rs`
- Modify: `crates/dolphin-hud-engine/src/input_filter/mod.rs`
- Modify: `crates/dolphin-hud-engine/src/lib.rs`
- Test: `crates/dolphin-hud-engine/tests/input_filter_tests.rs`

**Interfaces:**
- Consumes: `dolphin_hud_sys::ffi::{x11, wayland}`, `dolphin_hud_sys::dl::dlsym_next`, `input_filter::*`
- Produces:
  - 12 fungsi `pub unsafe fn hook_x_*` di `x11_hooks.rs`: `hook_x_check_if_event`, `hook_x_next_event`, `hook_x_peek_event`, `hook_x_check_mask_event`, `hook_x_check_window_event`, `hook_x_check_typed_window_event`, `hook_x_window_event`, `hook_x_query_pointer`, `hook_x_query_keymap`, `hook_x_warp_pointer`, `hook_x_grab_pointer`, `hook_x_ungrab_pointer` + fungsi murni `classify_and_filter_x11_event(...)` & `make_no_expose_event(...)` untuk unit test deterministik.
  - 2 fungsi `pub unsafe fn hook_wl_proxy_add_listener` & `pub unsafe fn hook_wl_proxy_destroy` di `wl_hooks.rs` + fungsi murni `wl_pointer_version_allows(version: u32, min_version: u32) -> bool` & test harness mock proxy listener.

- [ ] **Step 1: Tambahkan unit test gagal untuk X11/XI2 & Wayland interposer di `input_filter_tests.rs`**

Tambahkan 5 test deterministik:
- `test_x11_core_vs_xi2_raw_no_double_click_to_ui` (**Review Focus #1**): saat blocking aktif, kirim `ButtonPress(button=1)` diikuti `XI_RawButtonPress(detail=1)` — pastikan **keduanya** di-swallow (`Swallow`), tetapi `drain_events` hanya berisi **1** `InterposedEvent::ButtonPress` (bukan 2!).
- `test_x11_non_input_events_always_pass_and_focus_out_pauses_blocking`: `ConfigureNotify` & `FocusOut` mengembalikan `Pass`; `FocusOut` mengubah `is_menu_blocking()` menjadi `false`, `FocusIn` mengembalikannya `true`.
- `test_x11_blocking_next_event_returns_no_expose_when_queue_drained` (**Review Focus #4**): simulasi antrean yang hanya punya 2 `MotionNotify` lalu kosong (`pending == 0`) → hasil helper mengembalikan event sintetis `ev.type_ == NO_EXPOSE (14)` tanpa infinite loop/block.
- `test_x11_query_pointer_and_keymap_masking`: saat blocking aktif, helper masking `XQueryPointer` menimpa `(root_x, root_y, win_x, win_y)` ke `frozen_cursor` dan menyisakan hanya bit `owed_buttons`; helper masking `XQueryKeymap` mengosongkan semua bit selain `core_owed_keys`.
- `test_wayland_listener_preserves_user_data_and_gates_pointer_version` (**Review Focus #5**): daftarkan mock `wl_pointer` versi `4` (hanya 4 field pertama valid, sisanya di luar struct) dan `wl_keyboard` versi `5` dengan `user_data = 0xDEAD_BEEF`; pastikan: (a) `user_data` yang diterima callback asli tetap `0xDEAD_BEEF`, (b) callback `axis_value120` (v8) pada proxy v4 **tidak** membaca field out-of-bounds, (c) saat `menu_blocking == true`, `motion`/`button press`/`relative_motion` ditelan & masuk `InterposedEventRing`, sementara owed `button release` lolos ke callback asli, (d) saat `menu_blocking == false`, `wl_keyboard::key` tetap mendorong event hotkey ke HUD dan meloloskan ke callback asli, (e) `wl_proxy_destroy` membersihkan slot.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-hud-engine --test input_filter_tests`
Expected: FAIL (fungsi `x11_hooks` & `wl_hooks` belum ada).

- [ ] **Step 3: Implementasikan `x11_hooks.rs` dan `wl_hooks.rs`**

- Di `x11_hooks.rs`:
  - Cache pointer `RTLD_NEXT` dalam `AtomicUsize` untuk ke-12 simbol + `XGetEventData`, `XFreeEventData`, `XPending`, `XFlush`.
  - Helper `service_pending_grab_ops(dpy)` dieksekusi di dalam `TidBypassGuard` hanya ketika `dpy == saved.display`.
  - `classify_x11_core_event` & `classify_xi2_cookie`: menerapkan aturan *owed release* terpisah (`core_owed_*` vs `raw_owed_*`), hanya mendorong core X11 (dan fallback `XI_RawMotion` saat belum ada `MotionNotify` absolut) ke `InterposedEventRing`, dan selalu memanggil `real_XFreeEventData` saat menelan `GenericEvent`.
  - Loop drain maks 64 iterasi untuk `XCheck*` (kembali `0` bila habis) dan `NoExpose` sintetis bila `real_XPending(dpy) == 0` untuk `XNextEvent`/`XWindowEvent`/`XPeekEvent`.
- Di `wl_hooks.rs`:
  - 3 tabel 16-slot statis (`WL_POINTER_SLOTS`, `WL_KEYBOARD_SLOTS`, `WL_REL_POINTER_SLOTS`) yang menyimpan `(proxy, orig_impl, version)`.
  - `hook_wl_proxy_add_listener`: **tidak pernah** mengubah `data`; mencegat `"wl_pointer"`, `"wl_keyboard"`, `"zwp_relative_pointer_v1"` dengan wrapper listener statis yang melakukan *version-gating* (`v5` untuk `frame`/`axis_source`/`axis_stop`/`axis_discrete`, `v8` untuk `axis_value120`, `v9` untuk `axis_relative_direction`).
  - `hook_wl_proxy_destroy`: hapus slot matching lalu panggil `real_wl_proxy_destroy`.
- Re-export ke-14 fungsi hook dari `crates/dolphin-hud-engine/src/lib.rs`.

- [ ] **Step 4: Verifikasi unit test & clippy**

Run: `cargo test -p dolphin-hud-engine && cargo clippy -p dolphin-hud-engine --all-targets -- -D warnings`
Expected: PASS, 0 warning.

- [ ] **Step 5: Commit Task 3**

```bash
git add crates/dolphin-hud-engine/src/input_filter/ crates/dolphin-hud-engine/src/lib.rs crates/dolphin-hud-engine/tests/input_filter_tests.rs
git commit -m "feat(engine): implement 12 X11/XI2 and 2 Wayland ELF input interposers"
```

---

### Task 4: Integrasi `InputController`/`RuntimeHub`, Ekspor 22 Simbol (`dolphin-hud-layer`), & Gerbang ABI

**Files:**
- Modify: `crates/dolphin-hud-engine/src/input.rs`
- Modify: `crates/dolphin-hud-engine/src/runtime.rs`
- Modify: `crates/dolphin-hud-layer/src/lib.rs`
- Modify: `manifest/libdolphin_hud.version`
- Modify: `scripts/verify_rust_abi.sh`
- Test: `crates/dolphin-hud-engine/tests/engine_runtime_tests.rs`

**Interfaces:**
- Consumes: `input_filter::{register_hud_x11_display, is_interposer_active, set_menu_blocking, drain_events, reset_on_shutdown}` dan 14 fungsi `hook_x_*` / `hook_wl_*`
- Produces:
  - `InputController::is_interposer_active(&self) -> bool`
  - `InputController::sync_blocking_state(&mut self, gui_open: bool)`
  - 22 simbol C-ABI diekspor oleh `libdolphin_hud.so` dan dikunci di `manifest/libdolphin_hud.version` + `scripts/verify_rust_abi.sh`

- [ ] **Step 1: Tambahkan unit test gagal di `engine_runtime_tests.rs`**

Tambahkan 2 test:
- `test_input_controller_consumes_interposed_events_when_interposer_active`: tandai interposer aktif, dorong `InterposedEvent::Motion`, `ButtonPress(1)`, `Scroll(1.0)`, `KeyPress(KEY_DOWN)` ke `input_filter::push_event`, panggil `poll_frame_at` dengan `cfg.gui_open = true`, verifikasi `UiInputFrame` menerima koordinat, klik kiri, `scroll_y`, `nav_key == Some(NavKey::Down)`, dan `draw_soft_cursor == true` tanpa perlu grab X11; lalu reset state.
- `test_input_controller_wayland_interposed_hotkey_toggles_menu_when_closed`: dengan `x11: None` dan `cfg.gui_open = false`, dorong `InterposedEvent::KeyPress { evdev_code: KEY_F12, mod_mask: 0 }` (simulasi `wl_keyboard`), verifikasi `actions.toggle_menu == true`.

- [ ] **Step 2: Jalankan test untuk memastikan gagal**

Run: `cargo test -p dolphin-hud-engine --test engine_runtime_tests`
Expected: FAIL.

- [ ] **Step 3: Integrasikan `input.rs`, `runtime.rs`, `dolphin-hud-layer/src/lib.rs`, version script, dan `verify_rust_abi.sh`**

- Di `crates/dolphin-hud-engine/src/input.rs`:
  - Pada `LiveX11Driver::try_open()`: daftarkan `input_filter::register_hud_x11_display(display as usize)` (dan bersihkan menjadi `0` pada `Drop`).
  - Tambah `sync_blocking_state(&mut self, gui_open: bool)`: saat `gui_open` bertransisi `false -> true`, potret `query_keymap` + `query_pointer` lewat `LiveX11Driver` (bila tersedia) lalu panggil `input_filter::set_menu_blocking(true, ...)`; saat `true -> false`, panggil `input_filter::set_menu_blocking(false, None, None)`.
  - Di `poll_frame_at`: selalu kuras `input_filter::drain_events(&mut buf)` terlebih dahulu. Bila `is_interposer_active()` && `cfg.gui_open`: proses event dari `InterposedEventRing` (termasuk `Scroll`, `RelMotion` fallback, `KeyPress`/`ButtonPress`) dan **lewati** polling `query_pointer` redundant bila sudah ada event absolut dari interposer di frame tersebut. Bila `!is_interposer_active()`: jalankan jalur pasif non-grab eksisting 100% utuh.
- Di `crates/dolphin-hud-engine/src/runtime.rs`:
  - Panggil `state.input.sync_blocking_state(state.cfg.gui_open)` setiap kali `gui_open` berubah (baik lewat hotkey `toggle_menu` maupun `UiAction::CloseMenu`).
  - Di `shutdown_all()`: panggil `input_filter::reset_on_shutdown()` sebelum menjatuhkan state.
- Di `crates/dolphin-hud-layer/src/lib.rs`: tambahkan 14 simbol `#[unsafe(no_mangle)] pub unsafe extern "C" fn ...` yang meneruskan langsung ke `dolphin_hud_engine::hook_x_*` dan `hook_wl_*`.
- Di `manifest/libdolphin_hud.version` & `scripts/verify_rust_abi.sh`: perbarui allowlist simbol eksak dari 8 menjadi **22 simbol** (8 grafis + 12 X11 + 2 Wayland).

- [ ] **Step 4: Verifikasi unit test, build release, & gerbang ABI**

Run: `cargo test --workspace && ./scripts/build_rust_release.sh && ./scripts/verify_rust_abi.sh`
Expected: Semua unit test lulus + `verify_rust_abi.sh` 5/5 gerbang lulus (tepat 22 simbol, 0 `.c`/`.h`, 0 banned `DT_NEEDED`, 0 `std::`, `GLIBC <= 2.35`).

- [ ] **Step 5: Commit Task 4**

```bash
git add crates/dolphin-hud-engine/src/input.rs crates/dolphin-hud-engine/src/runtime.rs crates/dolphin-hud-engine/tests/engine_runtime_tests.rs crates/dolphin-hud-layer/src/lib.rs manifest/libdolphin_hud.version scripts/verify_rust_abi.sh
git commit -m "feat(layer): wire input_filter into runtime and export 22 locked C-ABI symbols"
```

---

### Task 5: Wrapper CLI Mandiri `dolphin-hud run`/`--`, Update `doctor`, & Installer

**Files:**
- Modify: `crates/dolphin-hud-cli/src/args.rs`
- Modify: `crates/dolphin-hud-cli/src/lib.rs`
- Modify: `crates/dolphin-hud-cli/src/main.rs`
- Modify: `crates/dolphin-hud-cli/src/doctor.rs`
- Modify: `scripts/install.sh`
- Modify: `scripts/test_e2e_install.sh`
- Test: `crates/dolphin-hud-cli/tests/cli_tests.rs`

**Interfaces:**
- Consumes: `dolphin_hud_sys::os::{readlink_path, stat_is_file, get_env, set_env_c, execvp_c}`
- Produces:
  - `CliCmd::Run { cmd_start: usize }` di `args.rs` (mendukung `dolphin-hud run [--] <cmd> [args...]` dan `dolphin-hud -- <cmd> [args...]`)
  - `build_ld_preload(existing: Option<&str>, lib_path: &str, out: &mut StackString<1024>)` (idempoten, deduplikasi path sama persis)
  - `resolve_hud_lib_path() -> Option<StackString<256>>` (prioritas: `DOLPHIN_HUD_LIB_PATH` → sibling `/proc/self/exe` → `$XDG_DATA_HOME`/`$HOME/.local/share/dolphin-hud/libdolphin_hud.so`)

- [ ] **Step 1: Tambahkan unit test gagal di `crates/dolphin-hud-cli/tests/cli_tests.rs`**

Tambahkan test untuk:
- `parse_cli_args(&["dolphin-hud", "run", "vkcube", "--c", "60"]) == Ok(CliCmd::Run { cmd_start: 2 })`
- `parse_cli_args(&["dolphin-hud", "run", "--", "vkcube", "--c", "60"]) == Ok(CliCmd::Run { cmd_start: 3 })`
- `parse_cli_args(&["dolphin-hud", "--", "vkcube", "--c", "60"]) == Ok(CliCmd::Run { cmd_start: 2 })`
- `parse_cli_args(&["dolphin-hud", "run"])` & `parse_cli_args(&["dolphin-hud", "--"])` → `Err(ArgError::MissingRunCommand)`
- `build_ld_preload`: (a) `None` → `"/path/libdolphin_hud.so"`, (b) `Some("/other.so")` → `"/path/libdolphin_hud.so:/other.so"`, (c) `Some("/other.so:/path/libdolphin_hud.so")` → tidak menduplikasi.
- Semua test CLI lama (`--bad-arg`, `doctor`, `config`, `version`, `--help`) tetap lulus 100%.

- [ ] **Step 2: Jalankan test CLI untuk memastikan gagal**

Run: `cargo test -p dolphin-hud-cli`
Expected: FAIL (`CliCmd::Run`, `build_ld_preload` belum ada).

- [ ] **Step 3: Implementasikan wrapper CLI, `doctor`, `install.sh`, & `test_e2e_install.sh`**

- Di `args.rs`: tambah `CliCmd::Run { cmd_start: usize }` dan `ArgError::MissingRunCommand`.
- Di `main.rs`: naikkan `MAX_ARGS` dari `16` ke `128`.
- Di `lib.rs`: implementasikan `build_ld_preload`, `resolve_hud_lib_path`, dan handler `CliCmd::Run` (set `DOLPHIN_HUD=1` kecuali `DISABLE_DOLPHIN_HUD=1`, prepend `LD_PRELOAD`, panggil `os::execvp_c` dengan stack buffer `[*const c_char; 129]`, cetak error & exit `127` jika `execvp` gagal); perbarui `HELP_TEXT`.
- Di `doctor.rs`: perbarui teks label ABI dari `"8 ABI symbols"` → `"22 ABI symbols"` dan perbarui deskripsi `x11_input` / tambah info wrapper `dolphin-hud -- <command>` untuk isolasi input penuh (menjaga schema JSON v1 & `MAX_DOCTOR_CHECKS` tetap valid).
- Di `scripts/install.sh`: tampilkan cara launch utama `dolphin-hud -- %command%` (isolasi input penuh + Vulkan/OpenGL) serta `DOLPHIN_HUD=1 %command%` (Vulkan layer-only).
- Di `scripts/test_e2e_install.sh`: tambah tahap verifikasi wrapper `dolphin-hud -- /bin/sh -c 'echo "$DOLPHIN_HUD|$LD_PRELOAD"'` (memastikan `DOLPHIN_HUD=1` dan `libdolphin_hud.so` terpasang di `LD_PRELOAD`).

- [ ] **Step 4: Verifikasi seluruh test CLI, clippy, build release, & E2E**

Run: `cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && ./scripts/build_rust_release.sh && ./scripts/verify_rust_abi.sh && ./scripts/test_vulkan_headless.sh && ./scripts/test_e2e_install.sh`
Expected: 100% PASS, 0 warning.

- [ ] **Step 5: Commit Task 5**

```bash
git add crates/dolphin-hud-cli/ scripts/install.sh scripts/test_e2e_install.sh
git commit -m "feat(cli): add standalone 'dolphin-hud run/--' LD_PRELOAD wrapper and update doctor/E2E"
```

---

### Task 6: Instalasi Lokal, Uji Live Isolasi Input (X11 + Wuthering Waves), & Changelog

**Files:**
- Create: `docs/brains/changelog/changelog-v0.2.0-input-isolation-interposer-09-12-26.md`
- Modify: `docs/brains/changelog/INDEX.md`

**Interfaces:**
- Consumes: Artefak rilis `target/release/libdolphin_hud.so` & `target/release/dolphin-hud`
- Produces: Instalasi lokal aktif di `~/.local/share/dolphin-hud/` + bukti verifikasi live & changelog

- [ ] **Step 1: Install lokal via `./scripts/install.sh` & jalankan `dolphin-hud doctor`**

Run: `./scripts/install.sh && dolphin-hud doctor`
Expected: Instalasi bersih, 0 FAIL, menampilkan `22 ABI symbols` & `dolphin-hud -- <command>`.

- [ ] **Step 2: Jalankan uji live wrapper `dolphin-hud -- vkcube --c 60` & verifikasi `LD_PRELOAD` interposer aktif**

Run: `dolphin-hud -- vkcube --c 60`
Expected: Exit code `0`, 60 frame lancar tanpa error/crash.

- [ ] **Step 3: Jalankan uji live Wuthering Waves dengan `dolphin-hud -- ...` (termasuk membuka GUI `F12` pada `HotFixManager-SdkLogin`)**

Verifikasi secara empiris pada log game:
- `libdolphin_hud.so` terpasang di `LD_PRELOAD` dan Vulkan layer,
- Melewati `HotFixManager-SdkLogin` → `BindSdkFocusCallback [sdkGetFocus: True]` → `ShowSdkLogOutState` tanpa *hang* `GameThread`,
- Tidak ada `VK_ERROR` atau *segfault*.

- [ ] **Step 4: Tulis changelog & perbarui `docs/brains/changelog/INDEX.md`**

Catat ringkasan perubahan, daftar 22 simbol ABI, cara pakai `dolphin-hud -- <cmd>`, serta seluruh hasil verifikasi aktual.

- [ ] **Step 5: Commit dokumentasi & changelog (tanpa merge ke `main` / tanpa `git push`)**

```bash
git add docs/brains/design/2026-12-09-input-isolation-interposer-design.md docs/brains/plan/2026-12-09-input-isolation-interposer-plan.md docs/brains/changelog/
git commit -m "docs(brains): add design, plan, and changelog for OptiInput-style input isolation"
```
