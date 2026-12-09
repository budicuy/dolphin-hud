# Desain Arsitektur: Isolasi Input In-Game Ala OptiScaler untuk `dolphin-hud` (Opsi 1 — Single-SO ELF Interposer)

- **Tanggal:** 2026-12-09
- **Repository:** `dolphin-hud` (100% mandiri, tanpa ketergantungan proyek lain)
- **Branch / Worktree Aktif:** `feat/pure-rust-nostd-v2` (`.worktree/pure-rust-nostd-v2`)
- **Target Versi:** `v0.2.0` (Pure Rust `#![no_std]` single-process in-swapchain engine)
- **Status:** Draft — Menunggu persetujuan pengguna

---

## 1. Latar Belakang & Tujuan (*Intent & Why*)

Pada arsitektur `dolphin-hud v0.2.0` saat ini (commit `960f345`), menu in-game (`F12`) berjalan dalam mode **pasif non-grab** (`XQueryPointer` + `XQueryKeymap`) agar tidak memanggil `XGrabKeyboard`/`XGrabPointer` yang terbukti memicu `FocusOut` dan *deadlock* `GameThread` di Wine/Proton/KuroSDK (terkonfirmasi uji A/B pada Wuthering Waves).

Namun mode pasif non-grab memiliki satu keterbatasan besar: **klik mouse, gerakan kamera, scroll, dan tombol navigasi keyboard tetap bocor (*click-through* / terekspose) ke game di belakang menu**.

Analisa source code **OptiScaler (`OptiInput`)** membuktikan cara paling bersih untuk mengisolasi input GUI in-game tanpa pernah mencuri fokus jendela dari OS/Window Manager:
1. **Jangan pernah merebut fokus X11/Wayland** (`0 XGrabKeyboard`, `0 FocusOut`).
2. **Sadap & telan event input langsung di batas API** sebelum sampai ke loop game.
3. **Bebaskan sementara penguncian kursor game** (`XGrabPointer` / *pointer confinement*) & tahan *re-centering* kamera (`XWarpPointer`), lalu kembalikan saat menu ditutup.
4. **Bekukan posisi kursor yang dilihat game** (`XQueryPointer`) agar kamera/hover game tetap diam saat pemain menggerakkan kursor di menu.
5. **Pelacakan simetris *owed release* (`BlockedDown`)**: jika tombol keyboard atau mouse sudah ditahan *sebelum* menu dibuka lalu dilepas *saat* menu terbuka, event `Release`-nya **wajib tetap diloloskan** ke game agar karakter tidak nyangkut berjalan/menembak.

Dokumen ini merancang penerapan prinsip `OptiInput` versi khusus Linux untuk **`dolphin-hud`** — tetap **100% Pure Rust `#![no_std]`**, **0 file `.c`/`.h`**, **0 tambahan `DT_NEEDED`**, dan **100% mandiri** di dalam repo `dolphin-hud`.

---

## 2. Tujuan, Non-Tujuan, dan Anti-Tujuan

### Tujuan (*Goals*)
1. **Isolasi input penuh saat menu `F12` terbuka** pada game **Wine/Proton X11/XWayland (`winex11.so`)**, **Wine/Proton Wayland (`winewayland.so`)**, serta **game Linux native Xlib/Wayland** (Vulkan maupun OpenGL).
2. **Nol *hang* / *deadlock* fokus Wine/KuroSDK:** tidak pernah memanggil `XGrabKeyboard` maupun `XGrabPointer` terhadap window game untuk merebut fokus.
3. **Anti *stuck key / stuck button*:** tombol/klik yang ditekan sebelum menu dibuka dan dilepas saat menu terbuka tetap menerima event `Release` di game.
4. **Bebas *camera lock* & *cursor recentering*:** `XGrabPointer` milik game dilepas sementara saat `F12` terbuka lalu dikembalikan saat `F12` ditutup; `XWarpPointer` diabaikan saat menu terbuka; `XQueryPointer` mengembalikan posisi kursor beku saat menu dibuka.
5. **Hotkey native Wayland *focus-aware*:** penyadapan `wl_keyboard` otomatis mendeteksi hotkey (`F12`, `F11`, `Print`, `Shift+F9`) di pure Wayland tanpa perlu izin grup `input` (`/dev/input/event*`).
6. **Zero-overhead fast-path saat menu tertutup:** 1 *atomic load* (`Relaxed`) → langsung teruskan ke fungsi asli (`RTLD_NEXT`) tanpa mengunci mutex.
7. **Wrapper CLI mandiri `dolphin-hud run` / `dolphin-hud --`** agar user dapat menjalankan game apa pun dengan isolasi input penuh (`dolphin-hud run -- <cmd>` atau `dolphin-hud -- <cmd>`), plus **fallback pasif otomatis** jika game dijalankan hanya lewat `DOLPHIN_HUD=1` tanpa `LD_PRELOAD`.

### Non-Tujuan (*Non-Goals*)
- Tidak menyentuh atau bergantung pada `dolphin-launcher`, `dolphin-proton`, maupun proyek lain di luar `dolphin-hud`.
- Tidak melakukan hooking/patching DLL Windows PE (`user32.dll`, `dinput8.dll`, `xinput1_4.dll`) — seluruh penyadapan berada di sisi Linux Unix agar **0 risiko bentrok anti-cheat Windows**.
- Tidak meng-interpose `dlsym` glibc (sehingga game SDL2/SDL3 yang memanggil `dlopen("libX11.so.6") + dlsym` pada jalur X11 tidak menjadi target wajib tahap ini; jalur Wayland atau Xlib langsung tetap tertangkap, dan dukungan SDL dapat menjadi tindak lanjut terpisah bila dibutuhkan).
- Tidak memblokir gamepad (`evdev` joystick/HID) pada tahap ini — fokus pada keyboard, mouse, pointer confinement, dan scroll.
- Tidak mengubah arsitektur `#![no_std]` / allocator `NoAlloc` atau menambah dependensi C/C++.

### Anti-Tujuan (*Anti-Goals* — Dianggap Gagal Jika Terjadi)
- `XNextEvent` / `XWindowEvent` / `XPeekEvent` memblokir *game loop* selamanya ketika semua event yang ada di antrean adalah event input yang ditelan.
- Mengubah `user_data` pada `wl_proxy_add_listener` yang menyebabkan `wl_proxy_get_user_data(proxy)` di `winewayland.so` mengembalikan pointer salah / *segfault*.
- Memblokir event non-input X11 (`FocusIn`, `FocusOut`, `ConfigureNotify`, `ClientMessage`, `Expose`, `PropertyNotify`, `DestroyNotify`, `MapNotify`, `UnmapNotify`).
- Melakukan *heap allocation* (`alloc`), `dlopen` di hot-path, atau menautkan `libX11`/`libXi`/`libwayland-client` ke `DT_NEEDED`.
- Menimbulkan *hang* pada fase `HotFixManager-SdkLogin` Wuthering Waves saat `F12` dibuka/ditutup.

---

## 3. Batasan Teknis (*Constraints*)

1. **100% Pure Rust `#![no_std]` + `NoAlloc`:** seluruh struktur data interposer statis (`.bss`), zero heap allocation, 0 file `.c`/`.h`, 0 simbol `std::` / `rust_begin_unwind`.
2. **Zero Banned `DT_NEEDED`:** `libdolphin_hud.so` dan `dolphin-hud` tetap hanya menautkan `libc.so.6` (`GLIBC <= 2.35`). Semua target asli (`XCheckIfEvent`, `XGetEventData`, `wl_proxy_add_listener`, dll.) diselesaikan secara *lazy* via `dlsym(RTLD_NEXT, ...)` dan di-cache dalam `AtomicUsize`.
3. **Kontrak ABI Terkunci Ketat:** daftar simbol ekspor `libdolphin_hud.so` dikunci eksplisit di `manifest/libdolphin_hud.version` dan diverifikasi oleh `scripts/verify_rust_abi.sh` (tepat **22 simbol**: 8 grafis + 12 X11 + 2 Wayland).
4. **Kompatibilitas Multi-Thread Xlib & Wayland:** `winex11.so` dapat memanggil fungsi X11 dari beberapa thread; fungsi interposer tidak boleh pernah menahan lock melintasi panggilan Xlib yang *blocking* (seperti `real_XNextEvent`).
5. **Keamanan Proses Anak (`LD_PRELOAD` Inheritance):** proses anak yang tidak mengaktifkan HUD (`DISABLE_DOLPHIN_HUD=1` atau `DOLPHIN_HUD != 1` atau tidak pernah membuat swapchain) harus melewati *fast-path* 1 *atomic load* (`INPUT_BLOCKING_ACTIVE == false`) tanpa menyentuh state internal apa pun.

---

## 4. Pendekatan yang Dipertimbangkan & Keputusan Akhir

| Pendekatan | Mekanisme | Trade-off Utama | Status |
| :--- | :--- | :--- | :---: |
| **Opsi 1 — 1 `.so` Terpadu (`libdolphin_hud.so`) + Wrapper `dolphin-hud run`/`--`** | Ekspor 8 grafis + 14 input interposer di 1 `.so` `#![no_std]`; diaktifkan via `LD_PRELOAD` (otomatis via CLI wrapper), fallback pasif jika hanya `DOLPHIN_HUD=1` | (+) Standar ELF 100%, 0 *memory/GOT patching*, berbagi memori statis langsung antara Vulkan/GL layer & input filter, tetap `< 1 MB`. (-) Perlu `LD_PRELOAD` / wrapper untuk mode blokir penuh; allowlist ABI menjadi 22 simbol. | **DIPILIH** |
| **Opsi 2 — 2 `.so` Terpisah (`libdolphin_hud.so` + `libdolphin_hud_input.so`)** | Pisah layer grafis (8 simbol) & interposer input (`LD_PRELOAD`) | (+) Layer grafis tetap 8 simbol. (-) 2 artefak `.so` + butuh jembatan state lintas-SO; tetap butuh `LD_PRELOAD`. | Ditolak |
| **Opsi 3 — ELF GOT/PLT Patching Otomatis (`dl_iterate_phdr` + `mprotect`)** | Patch `.got.plt` modul `winex11.so`/`winewayland.so` saat Vulkan layer dimuat | (+) Cukup `DOLPHIN_HUD=1`. (-) Parser ELF64 + `mprotect` halaman `GNU_RELRO` di `#![no_std]` rapuh & sensitif saat `dlclose`. | Ditolak |

**Alasan Pemilihan Opsi 1:** Stabilitas maksimum dengan mekanisme ELF standar (identik dengan pola Steam Overlay `gameoverlayrenderer.so`), 0 kode *self-modifying/GOT patching*, berbagi state in-process langsung di `.bss` tanpa IPC, dan tetap 100% mandiri di dalam `dolphin-hud`.

---

## 5. Rancangan Detail Arsitektur

### 5.1 Peta Modul & Batas Crate (Tetap Acyclic DAG)

```
dolphin-hud-sys
  ├── ffi/x11.rs          (tambah XGenericEventCookie, XI2 constants/structs, NoExpose, FocusIn/Out)
  ├── ffi/wayland.rs      (BARU: FFI murni Rust untuk wl_proxy, wl_interface, wl_pointer/wl_keyboard/zwp_relative_pointer_v1)
  └── os.rs               (tambah gettid() untuk re-entrancy guard tanpa TLS, execvp/setenv helper untuk CLI wrapper)
        │
        ▼
dolphin-hud-engine
  ├── input_filter/       (BARU: subsistem isolasi input bergaya OptiInput)
  │     ├── mod.rs        (state global statis .bss, InterposedEventRing, OwedReleaseState, CursorBlockState, TidBypassGuard)
  │     ├── x11_hooks.rs  (12 implementasi interposer X11 + dekoder XInput2 GenericEvent + pengelola Saved/Deferred XGrabPointer)
  │     └── wl_hooks.rs   (2 implementasi interposer Wayland: wl_proxy_add_listener + wl_proxy_destroy + 16-slot proxy table)
  ├── input.rs            (konsumsi InterposedEventRing saat interposer aktif, sinkronisasi Begin/End blocking, fallback pasif bila tanpa LD_PRELOAD)
  └── runtime.rs          (panggil sync_blocking_state saat gui_open/focus/shutdown berubah; tampilkan status interposer)
        │
        ▼
dolphin-hud-layer
  └── lib.rs              (ekspor tepat 22 simbol C-ABI: 8 grafis + 12 X11 + 2 Wayland)
        │
        ▼
dolphin-hud-cli
  ├── args.rs             (tambah CliCmd::Run { cmd_start_idx } untuk `dolphin-hud run [--] <cmd>` dan `dolphin-hud -- <cmd>`)
  ├── lib.rs + main.rs    (naikkan MAX_ARGS ke 128; resolver path libdolphin_hud.so; prepend LD_PRELOAD + DOLPHIN_HUD=1 + execvp)
  └── doctor.rs           (cek wrapper & laporkan dukungan isolasi input ELF interposer)
```

---

### 5.2 State Global Statis (`input_filter/mod.rs`) — Zero-Alloc, Lock-Free Fast Path

Seluruh state hidup di `.bss` (0 byte `.data` bloat, 0 heap allocation):

1. **Fast-Path Atomics:**
   - `INTERPOSER_SEEN_GAME: AtomicBool` — di-set `true` pada panggilan interposer X11/Wayland pertama dari game (selain `HUD_X11_DISPLAY`), dipakai `InputController` untuk mengetahui apakah mode isolasi penuh aktif.
   - `HUD_X11_DISPLAY: AtomicUsize` — pointer `Display*` milik koneksi X11 internal `LiveX11Driver` agar panggilan internal HUD tidak pernah dicegat oleh interposer.
   - `MENU_BLOCKING: AtomicBool` — `true` **hanya jika** `DOLPHIN_HUD=1 && !DISABLE_DOLPHIN_HUD && gui_open && window_focused && !shutting_down`.
   - `BLOCK_GENERATION: AtomicU32` — dinaikkan setiap transisi buka/tutup menu untuk mendeteksi state basi.

2. **Re-Entrancy Guard Tanpa TLS (`TidBypassGuard`):**
   - Array statis `[AtomicI32; 16]` menyimpan `tid` (`rustix::thread::gettid`) yang sedang mengeksekusi panggilan `real_*` internal (misalnya `real_XUngrabPointer`, `real_XGrabPointer`, `real_XGetEventData`, atau jika implementasi internal Xlib memanggil simbol lain secara rekursif).
   - **Mengapa bukan `#[thread_local]`?** Menghindari kompleksitas relokasi TLS (`__tls_get_addr` / `R_X86_64_DTPMOD64`) pada `cdylib` `#![no_std]` yang dimuat via `LD_PRELOAD` dan `dlopen`.

3. **Lock-Free Event Ring (`InterposedEventRing`, 256 slot):**
   - Ring buffer SPSC/MPSC ringan berbasis `FutexMutex` singkat (hanya menulis 16-byte `InterposedEvent` tanpa syscall) yang dikuras oleh `InputController::poll_frame_at` sekali per frame di `Present`.
   - Varian `InterposedEvent`:
     - `KeyPress { evdev_code: u16, mod_mask: u8 }`
     - `KeyRelease { evdev_code: u16, mod_mask: u8 }`
     - `ButtonPress { button: u8, x: i32, y: i32, has_pos: bool }`
     - `ButtonRelease { button: u8, x: i32, y: i32, has_pos: bool }`
     - `Motion { x: i32, y: i32 }`
     - `RelMotion { dx: f32, dy: f32 }` (untuk fallback kursor virtual jika game/Wayland mengunci kursor relatif)
     - `Scroll { delta_y: f32 }`
     - `FocusChanged { focused: bool }`

4. **Pelacakan *Owed Release* (`OwedReleaseState` — Simetri `BlockedDown` ala OptiScaler):**
   - Menyimpan bitset terpisah antara jalur **core X11** dan jalur **XInput2 Raw** (persis pemisahan `ButtonState::BlockedDown` vs `RawKeyboardBlockedDown`/`RawMouseBlockedDown` milik OptiScaler di `input_system_messages.cpp:89-95`):
     - `core_owed_keys: [u8; 32]`, `core_owed_buttons: u8`
     - `raw_owed_keys: [u8; 32]`, `raw_owed_buttons: u8`
     - `wl_owed_keys: [u8; 32]`, `wl_owed_buttons: u8`
   - Pemisahan ini mencegah event `XI_RawButtonRelease` yang datang lebih dulu menghapus bit *owed* milik `ButtonRelease` core (atau sebaliknya).
   - **Saat `gui_open` bertransisi `false → true` (`begin_blocking`):**
     - Di X11: memotret `XQueryKeymap` ke `core_owed_keys` & `raw_owed_keys`, serta `XQueryPointer` ke `(blocked_root_x, blocked_root_y, blocked_win_x, blocked_win_y)` dan mask tombol ke `core_owed_buttons` & `raw_owed_buttons`.
     - Di Wayland: menyalin `wl_held_keys` & `wl_held_buttons` yang terpantau ringan dari callback `wl_keyboard::key` & `wl_pointer::button` ke `wl_owed_keys` / `wl_owed_buttons`.
   - **Aturan saat `MENU_BLOCKING == true`:**
     - **Press baru (`KeyPress` / `ButtonPress` / `XI_RawButtonPress` / `wl_keyboard pressed`):** selalu **ditelan**, *tidak* menambahkan bit ke `owed_*`.
     - **Release (`KeyRelease` / `ButtonRelease` / `XI_RawButtonRelease` / `wl_keyboard released`):**
       - Cek bit `owed_*` pada jalurnya masing-masing: jika `true` → hapus bit tersebut dan **loloskan event ke game** (agar game melepaskan tombol/aksi yang sempat ditahan sebelum menu buka).
       - Jika `false` (tombol ditekan saat menu sudah terbuka) → **telan event** agar tidak bocor ke game.
   - **Anti Double-Event (Core X11 vs XInput2 Raw) untuk UI Dolphin HUD:**
     - Baik event core X11 maupun `XI_Raw*` **sama-sama ditelan** dari game.
     - Namun untuk mengisi `InterposedEventRing` menuju UI menu Dolphin HUD, **event core X11 (`KeyPress`/`KeyRelease`/`ButtonPress`/`ButtonRelease`/`MotionNotify`) adalah produsen otoritatif** — sehingga 1 klik mouse tidak pernah terhitung ganda (double-toggle) walau game mendaftar core + XI2 sekaligus. `XI_RawMotion` hanya dipakai sebagai fallback delta relatif bila tidak ada `MotionNotify` absolut selama menu terbuka.
   - **Saat `gui_open` bertransisi `true → false` atau `FocusOut` (`end_blocking`):**
     - Reset seluruh bitset `owed_*` dan jadwalkan pemulihan pointer confinement game.

5. **Pengelolaan Cursor Confinement (`CursorBlockState` — Setara `ClipCursor` OptiScaler):**
   - `SavedGameGrab`: menyimpan parameter panggilan `XGrabPointer` terakhir milik game (`active`, `display`, `grab_window`, `owner_events`, `event_mask`, `pointer_mode`, `keyboard_mode`, `confine_to`, `cursor`).
   - `DeferredGameGrab`: menyimpan permintaan `XGrabPointer` / `XUngrabPointer` baru yang dipanggil game *selama* menu sedang terbuka.
   - **Transisi `begin_blocking` (menu dibuka):**
     - Jika `SavedGameGrab.active == true`: tandai `grab_released_for_menu = true` dan set flag atomik `PENDING_UNGRAB_GAME_POINTER = true`.
     - **Keselamatan thread & anti stale `Display*`:** `real_XUngrabPointer(dpy, CurrentTime)` + `real_XFlush(dpy)` (dan kebalikannya `real_XGrabPointer` saat `PENDING_REGRAB_GAME_POINTER`) dieksekusi **hanya pada panggilan X11 game berikutnya ketika `dpy == saved.display`** di dalam `TidBypassGuard`. Dengan cara ini: (a) tidak pernah terjadi *race condition* lintas-thread pada `Display*` milik game, dan (b) tidak pernah memanggil Xlib dengan `Display*` yang sudah ditutup (`XCloseDisplay`).
   - **Saat menu terbuka:**
     - `hk_XGrabPointer`: simpan parameter ke `DeferredGameGrab`, kembalikan `GRAB_SUCCESS (0)` tanpa benar-benar mengunci kursor.
     - `hk_XUngrabPointer`: tandai `DeferredGameGrab = ExplicitlyUngrabbed`, kembalikan `1`.
     - `hk_XWarpPointer`: langsung kembalikan `1` (no-op) sehingga game tidak bisa menarik kursor kembali ke tengah layar.
     - `hk_XQueryPointer`: panggil `real_XQueryPointer` untuk mengisi `root_ret`/`child_ret` valid, lalu timpa koordinat dengan `blocked_cursor_pos` dan saring bit tombol mouse (sisakan hanya `owed_buttons`).
   - **Transisi `end_blocking` (menu ditutup):**
     - Set `PENDING_REGRAB_GAME_POINTER = true`. Pada panggilan X11 berikutnya dari thread game, panggil `real_XGrabPointer` dengan parameter `DeferredGameGrab` (jika ada & bukan `ExplicitlyUngrabbed`) atau `SavedGameGrab`.

---

### 5.3 Detail 12 Interposer X11 (`x11_hooks.rs`) — Anti-Deadlock & XInput2

Daftar 12 simbol X11 yang diekspor:
1. `XCheckIfEvent` *(jalur utama `winex11.so`!)*
2. `XNextEvent`
3. `XPeekEvent`
4. `XCheckMaskEvent`
5. `XCheckWindowEvent`
6. `XCheckTypedWindowEvent`
7. `XWindowEvent`
8. `XQueryPointer`
9. `XQueryKeymap`
10. `XWarpPointer`
11. `XGrabPointer`
12. `XUngrabPointer`

**Penanganan Kunci di `x11_hooks.rs`:**
- **Fast-path tertutup:** untuk #1–#10, jika `!MENU_BLOCKING.load(Relaxed)` atau `dpy == HUD_X11_DISPLAY` atau `TidBypassGuard::is_active()`:
  - Cek 1 flag `PENDING_REGRAB_GAME_POINTER` (1 atomic load) bila perlu memulihkan grab game, lalu langsung panggil `real_fn(...)`.
  - Untuk `XGrabPointer` / `XUngrabPointer`: selalu mencatat `SavedGameGrab` bahkan saat menu tertutup (panggilan sangat jarang, bukan hot-path).
- **Dekoder `GenericEvent` (`type == 35`, XInput2 di `winex11.so`):**
  - Saat `MENU_BLOCKING == true` dan event yang keluar memiliki `type_ == 35`:
    - Panggil `real_XGetEventData(dpy, &mut ev.xcookie)` (di-resolve via `RTLD_NEXT` dari `libX11.so.6`).
    - Inspeksi `ev.xcookie.evtype`:
      - `XI_KeyPress (2)` / `XI_RawKeyPress (13)`: kirim ke ring HUD, **telan**.
      - `XI_KeyRelease (3)` / `XI_RawKeyRelease (14)`: kirim ke ring HUD; loloskan hanya jika ada di `owed_keys`, selain itu **telan**.
      - `XI_ButtonPress (4)` / `XI_RawButtonPress (15)`: kirim ke ring HUD (termasuk tombol 4/5 untuk scroll!), **telan**.
      - `XI_ButtonRelease (5)` / `XI_RawButtonRelease (16)`: kirim ke ring HUD; loloskan hanya jika ada di `owed_buttons`, selain itu **telan**.
      - `XI_Motion (6)` / `XI_RawMotion (17)`: kirim koordinat / delta ke ring HUD, **telan**.
      - `evtype` lain (mis. `XI_HierarchyChanged`, `XI_FocusIn/Out`): panggil `real_XFreeEventData` lalu **loloskan** (biarkan game memanggil `XGetEventData` sendiri).
    - **Penting:** setiap `GenericEvent` yang **ditelan** wajib memanggil `real_XFreeEventData(dpy, &mut ev.xcookie)` sebelum menimpa/membuang event agar tidak terjadi kebocoran memori Xlib.
- **Anti-Deadlock untuk Fungsi *Blocking* (`XNextEvent`, `XWindowEvent`, `XPeekEvent`):**
  - Pada fungsi *non-blocking* (`XCheckIfEvent`, `XCheckMaskEvent`, `XCheckWindowEvent`, `XCheckTypedWindowEvent`): loop menarik event berikutnya (batas maks 64 iterasi per panggilan) sampai mendapat event yang lolos atau `real_fn` mengembalikan `0` (`False`).
  - Pada fungsi *blocking* (`XNextEvent`, `XWindowEvent`): setelah menelan 1 event input, cek `real_XPending(dpy) > 0` terlebih dahulu. Jika masih ada event di antrean, tarik event berikutnya (maks 64 iterasi). Jika antrean sudah kosong, **jangan tidur di `real_XNextEvent` lagi** — isi `*event_return` dengan event sintetis tidak berbahaya **`NoExpose` (`type = 14`)** lalu return `0`, sehingga loop `while (XPending(dpy)) { XNextEvent(dpy, &ev); }` di game langsung keluar mulus tanpa *hang*!
  - Pada `XPeekEvent`: jika event teratas di antrean adalah event input yang harus ditelan, keluarkan dulu dengan `real_XNextEvent`, dan jika `real_XPending(dpy) == 0`, kembalikan `NoExpose` (`type = 14`).
- **Sinkronisasi Fokus (`FocusOut` / `FocusIn`):**
  - Event `FocusOut (10)` dan `FocusIn (9)` **tidak pernah ditelan**, tetapi interposer mencatat perubahan fokus (`FocusChanged { focused }`) dan pada `FocusOut` sementara menonaktifkan `MENU_BLOCKING` agar aplikasi lain saat Alt+Tab tidak terpengaruh.

---

### 5.4 Detail 2 Interposer Wayland (`wl_hooks.rs`) — Tanpa Merusak `user_data`

Daftar 2 simbol Wayland yang diekspor:
1. `wl_proxy_add_listener`
2. `wl_proxy_destroy`

**Desain Kunci (Aman untuk `winewayland.so` & Wayland Native):**
- **Jangan pernah mengganti argumen `data` (`user_data`)!** `winewayland.so` memanggil `wl_proxy_get_user_data(proxy)`. Argumen `data` diteruskan **utuh 100%** ke `real_wl_proxy_add_listener(proxy, wrapper_impl, data)`.
- Saat `wl_proxy_add_listener(proxy, implementation, data)` dipanggil:
  1. Resolve `real_wl_proxy_add_listener` dan `real_wl_proxy_get_interface` via `dlsym(RTLD_NEXT, ...)`.
  2. Baca nama interface (`(*iface).name`):
     - `"wl_pointer"` → simpan `(proxy, original_impl)` ke `WL_POINTER_SLOTS: [WlSlot; 16]`, teruskan `WL_POINTER_WRAPPER_IMPL` + `data` asli.
     - `"wl_keyboard"` → simpan `(proxy, original_impl)` ke `WL_KEYBOARD_SLOTS: [WlSlot; 16]`, teruskan `WL_KEYBOARD_WRAPPER_IMPL` + `data` asli.
     - `"zwp_relative_pointer_v1"` → simpan `(proxy, original_impl)` ke `WL_REL_POINTER_SLOTS: [WlSlot; 16]`, teruskan `WL_REL_POINTER_WRAPPER_IMPL` + `data` asli.
     - Interface lain (`wl_surface`, `xdg_surface`, `wl_output`, dll.) → langsung *pass-through* ke `real_wl_proxy_add_listener`.
  3. Di dalam tiap callback wrapper (`extern "C" fn`), cari `original_impl` berdasarkan pointer `proxy` di tabel 16 slot (pencarian linear 16 pointer = ~10 ns, tanpa heap):
     - **`wl_keyboard::key`:** selalu mengobservasi key press/release untuk hotkey (`F12`, `F11`, `Print`, `Shift+F9`) & pelacakan `wl_held_keys` (memberi hotkey pure Wayland *focus-aware* tanpa `/dev/input`!). Saat `MENU_BLOCKING == true`: kirim ke `InterposedEventRing`, telan press baru, loloskan release yang ada di `owed_keys`.
     - **`wl_keyboard::modifiers`:** update `mod_mask` HUD; loloskan saat tertutup, telan saat `MENU_BLOCKING == true` (atau sinkronkan saat tutup).
     - **`wl_keyboard::leave` / `wl_pointer::leave`:** kosongkan `wl_held_keys` / `wl_held_buttons`, tandai `FocusChanged { focused: false }`, selalu loloskan ke game.
     - **`wl_pointer::motion` / `button` / `axis` / `axis_value120`:** saat `MENU_BLOCKING == true`, kirim koordinat (`wl_fixed_to_double` → `f32`), klik (Linux `BTN_LEFT`/`RIGHT`/`MIDDLE`), dan scroll ke `InterposedEventRing`; telan motion/axis/press baru; loloskan release yang ada di `owed_buttons`.
     - **`zwp_relative_pointer_v1::relative_motion`:** saat `MENU_BLOCKING == true`, kirim delta relatif ke `InterposedEventRing` dan **telan** (tidak memanggil `original_impl->relative_motion`).
  4. **Kompatibilitas versi protokol `wl_pointer` (v1–v9):** wrapper memeriksa `wl_proxy_get_version(proxy)` (atau cukup mengecek `original_fn != null` sebelum memanggil — karena untuk `wl_pointer` versi lebih lama, server Wayland tidak mengirim event dari versi baru; namun untuk `wl_pointer_listener` struct yang ukurannya berbeda antar versi, kita **hanya membaca slot function pointer sampai batas versi `wl_proxy_get_version(proxy)`** agar tidak pernah *out-of-bounds read* terhadap struct listener pendek milik caller!).
     - Detail versi `wl_pointer_listener`: v1..v4 = 5 fn (`enter..frame` = 5 pada v5, 4 pada v1..v4), v5 = 9 fn (`..axis_discrete`), v8 = 10 fn (`..axis_value120`), v9 = 11 fn (`..axis_relative_direction`). Wrapper `WL_POINTER_WRAPPER_IMPL` memiliki 11 entri, dan tiap callback mengecek `slot.version >= required_version` sebelum mendereferensi field `original_impl`!
- **`wl_proxy_destroy(proxy)`:** menghapus slot yang cocok dengan `proxy` (jika ada) lalu memanggil `real_wl_proxy_destroy(proxy)`.

---

### 5.5 Integrasi dengan `InputController` & `RuntimeHub`

1. **Sinkronisasi Transisi `gui_open`:**
   - Di `RuntimeHub::prepare_frame`, setiap kali `state.cfg.gui_open` berubah (baik lewat hotkey `F12`, tombol `Close`/X di menu, `Esc`, maupun `shutdown_all`):
     - Panggil `input_filter::set_menu_blocking(state.cfg.gui_open)` (yang menjalankan `begin_blocking` / `end_blocking` secara atomik).
2. **Mode Dual-Source di `InputController::poll_frame_at`:**
   - Cek `input_filter::is_interposer_active()`:
     - **Jika aktif (dijalankan via `LD_PRELOAD` / `dolphin-hud run`):**
       - Kuras `InterposedEventRing` untuk menggerakkan kursor menu, klik, scroll, navigasi keyboard, dan rekam keybind saat `gui_open == true` (juga hotkey dari Wayland `wl_keyboard`).
       - Saat `gui_open == false` pada X11: tetap gunakan `XQueryKeymap` ter-throttle 30 Hz pada koneksi terpisah `LiveX11Driver` (yang bebas dari interposer karena `HUD_X11_DISPLAY`) agar *fast-path* X11 game tetap 1 instruksi atomik!
       - Kursor software (`draw_soft_cursor`) digambar saat `gui_open == true` (menggunakan posisi absolut dari `MotionNotify`/`wl_pointer::motion` atau akumulasi `RelMotion` yang di-clamp ke `viewport`).
     - **Jika tidak aktif (hanya `DOLPHIN_HUD=1` tanpa `LD_PRELOAD`):**
       - Berjalan persis seperti mode pasif non-grab saat ini (0 regresi, 0 `XGrabKeyboard`).
3. **Pembersihan `shutdown_all()`:**
   - Saat `VkInstance` terakhir dihancurkan, panggil `input_filter::set_menu_blocking(false)` dan `input_filter::reset_on_shutdown()` agar jika ada grab yang sedang ditahan langsung dipulihkan sebelum `dlclose`.

---

### 5.6 Wrapper CLI Mandiri `dolphin-hud` (`crates/dolphin-hud-cli`)

1. **Sintaks Baru (Backward-Compatible Penuh):**
   - `dolphin-hud run [--] <command> [args...]`
   - `dolphin-hud -- <command> [args...]`
   - Subcommand lama tetap utuh: `doctor [--json]`, `version`, `config --path|--reset`, `--help`.
   - `MAX_ARGS` di `crates/dolphin-hud-cli/src/main.rs` dinaikkan dari `16` menjadi `128` agar mampu meneruskan argumen peluncuran game yang panjang.
2. **Resolusi Path `libdolphin_hud.so` (Urutan Prioritas):**
   1. Env `DOLPHIN_HUD_LIB_PATH` (jika diset dan file ada).
   2. Direktori biner asli dari `readlink("/proc/self/exe")` + `/libdolphin_hud.so` (bekerja otomatis baik untuk `~/.local/bin/dolphin-hud -> ~/.local/share/dolphin-hud/dolphin-hud` maupun `target/release/dolphin-hud`).
   3. Fallback `$HOME/.local/share/dolphin-hud/libdolphin_hud.so`.
3. **Konstruksi Environment & `execvp` (`#![no_std]`):**
   - Set `DOLPHIN_HUD=1` (kecuali `DISABLE_DOLPHIN_HUD=1`).
   - Prepend path `libdolphin_hud.so` ke `LD_PRELOAD` (dipisahkan `:`), melewati prepend bila path yang sama persis sudah ada di `LD_PRELOAD` agar idempoten.
   - Panggil `libc::execvp` dengan `argv` target; jika gagal, tulis pesan error ke `stderr` dan keluar dengan kode `127`.
4. **Update `dolphin-hud doctor` & `scripts/install.sh`:**
   - `doctor` menampilkan baris diagnostik baru untuk ketersediaan wrapper & status isolasi input ELF (`LD_PRELOAD`), serta petunjuk pemakaian `dolphin-hud -- <command>`.
   - `scripts/install.sh` mencetak contoh peluncuran untuk mode penuh (`dolphin-hud -- %command%`) dan mode layer-only (`DOLPHIN_HUD=1 %command%`).

---

### 5.7 Kontrak Simbol ABI (`manifest/libdolphin_hud.version` & `scripts/verify_rust_abi.sh`)

Daftar tepat **22 simbol** yang diekspor `libdolphin_hud.so`:
- **Grafis (8):** `vkNegotiateLoaderLayerInterfaceVersion`, `vkGetInstanceProcAddr`, `vkGetDeviceProcAddr`, `glXSwapBuffers`, `glXGetProcAddress`, `glXGetProcAddressARB`, `eglSwapBuffers`, `eglGetProcAddress`
- **Input X11 (12):** `XCheckIfEvent`, `XNextEvent`, `XPeekEvent`, `XCheckMaskEvent`, `XCheckWindowEvent`, `XCheckTypedWindowEvent`, `XWindowEvent`, `XQueryPointer`, `XQueryKeymap`, `XWarpPointer`, `XGrabPointer`, `XUngrabPointer`
- **Input Wayland (2):** `wl_proxy_add_listener`, `wl_proxy_destroy`

Semua gerbang lain di `verify_rust_abi.sh` **tetap tidak berubah**: 0 file C/C++, 0 banned `DT_NEEDED`, 0 simbol `std::`/`rust_begin_unwind`, dan floor `GLIBC <= 2.35`.

---

## 6. Strategi Verifikasi & Pengujian

1. **Unit Tests (`cargo test --workspace`):**
   - Uji mesin status `OwedReleaseState` (*press before open* → *release passes*; *press while open* → *release swallowed*; repeat key tidak merusak owed release).
   - Uji `CursorBlockState` (save grab → release on open → defer new grab while open → restore deferred/saved on close; explicit ungrab clears deferred).
   - Uji `XQueryPointer` freeze & `XQueryKeymap` masking (hanya menyisakan bit `owed_*`).
   - Uji `InterposedEventRing` (overflow aman, ordering FIFO, reset).
   - Uji `WlSlot` table (version-gated dispatch untuk `wl_pointer` v1 vs v5 vs v8 vs v9, `user_data` tidak berubah, cleanup pada `wl_proxy_destroy`).
   - Uji `dolphin-hud-cli` arg parser (`run`, `--`, error tanpa command, backward-compatibility semua test lama) + builder `LD_PRELOAD` (kosong, sudah ada library lain, deduplikasi idempoten).
2. **Gerbang ABI & Build Release:**
   - `cargo clippy --workspace --all-targets -- -D warnings` (0 warning).
   - `scripts/build_rust_release.sh` + `scripts/verify_rust_abi.sh` (5/5 lulus: tepat 22 simbol, 0 `DT_NEEDED` terlarang, 0 `std::`, `GLIBC <= 2.35`).
   - `scripts/test_vulkan_headless.sh` (120 frame lulus) & `scripts/test_e2e_install.sh` (termasuk smoke test `dolphin-hud -- vkcube --c 60`).
3. **Uji Nyata Interposer (X11/XWayland + Wuthering Waves):**
   - Uji harness X11 dengan `LD_PRELOAD=libdolphin_hud.so` membuktikan `XCheckIfEvent`/`XNextEvent`/`XQueryPointer`/`XWarpPointer`/`XGrabPointer` benar-benar ditelan/dibekukan saat `F12` terbuka, tidak memblokir `NoExpose`, dan meloloskan *owed release*.
   - Uji live **Wuthering Waves** lewat `dolphin-hud -- ...`:
     - Membuka `F12` tepat saat `HotFixManager-SdkLogin` → lolos tanpa *hang* `GameThread`.
     - Klik/drag di menu `F12` → tombol game di belakang menu tidak ikut terklik, kamera tidak ikut bergerak, dan saat `F12` ditutup kontrol game + pointer lock kembali mulus.

---

## 7. Keputusan Implementasi yang Diserahkan ke Builder

- Ukuran internal bitset/slot (`16` untuk `WL_*_SLOTS`, `16` untuk `TidBypassGuard`, `256` untuk `InterposedEventRing`, `64` batas iterasi drain per panggilan X11) dapat disesuaikan sedikit bila profil uji menunjukkan kebutuhan berbeda, selama seluruhnya tetap statis di `.bss` (`NoAlloc`).
- Penempatan helper internal `input_filter` (submodul di `dolphin-hud-engine` vs pemisahan file FFI di `dolphin-hud-sys`) boleh dirapikan selama tetap menjaga DAG crate asiklik.
- Detail teks baris output baru di `dolphin-hud doctor` (human & JSON) mengikuti format schema eksisting di `crates/dolphin-hud-cli/src/doctor.rs` & `json.rs`.
