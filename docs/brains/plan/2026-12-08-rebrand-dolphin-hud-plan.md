# Perombakan Total ke Dolphin HUD (`v0.1.0`) — Writing Plan

> **Untuk eksekutor:** Jalankan rencana ini menggunakan skill `swarm-executor` (terisolasi di `.worktree/rebrand-dolphin-hud`). Worker dilarang menjalankan `git commit` atau menyentuh branch `main`/`master`; seluruh commit per task & cutover dikelola oleh Koordinator.

**Tujuan:** Merombak total identitas proyek `FPS_HUD_FOR_LINUX` menjadi **Dolphin HUD** (`budicuy/dolphin-hud`, `v0.1.0`) dengan *clean break* 100% (0 sisa nama lama hingga komentar kode), lokasi instalasi default `~/.local/share/dolphin-hud/` (sejajar `~/.local/share/dolphin-launcher/`), penghapusan arsip lama `docs/superpowers/`, serta kesiapan cutover GitHub & instalasi lokal.

**Arsitektur:** Workspace Pure-Rust 10 crate (`dolphin-hud-{core,analytics,telemetry,screenshot,recorder,input,ipc,ui,ui-bin,layer}`) dengan `libdolphin_hud.so` (tepat 8 simbol C-ABI ekspor via `manifest/libdolphin_hud.version`), Vulkan Implicit Layer `VK_LAYER_DOLPHIN_HUD_overlay`, daemon CPU UI `dolphin-hud-ui`, companion binary statis `dolphin-hud-ffmpeg`, dan IPC `DHUD` / `dolphin_hud_shm`.

**Tech Stack:** Rust 2024 (`rust-version = 1.95`), Cargo workspace, `ash`/`glow`/`x11rb`/`wayland-client`/`swash`/`postcard`/`rustix`, Bash scripts, GitHub Actions (`ubuntu-22.04` / `ubuntu-24.04`), `cargo clippy`, `cargo test`, `vkcube`.

**Referensi Desain:** [2026-12-08-rebrand-dolphin-hud-design.md](../design/2026-12-08-rebrand-dolphin-hud-design.md)

---

## Batasan Global
- **Clean Break 100%:** Nol alias/fallback nama lama (`FPS_HUD`, `DISABLE_FPS_HUD`, `~/.config/fpshud`, `~/.local/lib/fpshud`, `VK_LAYER_FPSHUD_overlay`, `fpshud-*`, `b"FPSH"`) di kode produksi, test, skrip, manifest, CI, maupun README.
- **Kamus Penamaan Kanonis:**
  - Repo/folder: `dolphin-hud` (`budicuy/dolphin-hud`), workspace version: `0.1.0`.
  - Crates (10): `dolphin-hud-{core,analytics,telemetry,screenshot,recorder,input,ipc,ui,ui-bin,layer}`.
  - Shared lib & binaries: `libdolphin_hud.so` (`[lib] name = "dolphin_hud"`), `dolphin-hud-ui`, `dolphin-hud-ffmpeg`.
  - Manifest & linker: `manifest/VkLayer_dolphin_hud_overlay.json.in` (`VK_LAYER_DOLPHIN_HUD_overlay`, `@DOLPHIN_HUD_LIB_PATH@`), `manifest/libdolphin_hud.version` (tepat 8 simbol C-ABI tidak berubah).
  - Env vars runtime: `DOLPHIN_HUD`, `DISABLE_DOLPHIN_HUD`, `DOLPHIN_HUD_FFMPEG_PATH`, `DOLPHIN_HUD_REC_SMOKE_SEC`, `DOLPHIN_HUD_DISABLE_WAYLAND_OVERLAY`.
  - Env vars build/CI/install: `DOLPHIN_HUD_RELEASE_URL`, `DOLPHIN_HUD_RELEASE_SHA_URL`, `DOLPHIN_HUD_STRICT_GLIBC`, `DOLPHIN_HUD_REQUIRE_FFMPEG`, `DOLPHIN_HUD_ZIGBUILD`, `DOLPHIN_HUD_REBUILD_FFMPEG`, `DOLPHIN_HUD_PACKAGE_FFMPEG_SOURCES`, `DOLPHIN_HUD_INSTALL_AFTER_PACKAGE`.
  - Path: install `~/.local/share/dolphin-hud/`, Vulkan layer `~/.local/share/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json`, config `~/.config/dolphin-hud/config.ini`, runtime `$XDG_RUNTIME_DIR/dolphin-hud` (`dolphin-hud-{pid}.sock`), media `<XDG_PICTURES_DIR>/DolphinHUD` (locale ID `~/Gambar/DolphinHUD`) & `<XDG_VIDEOS_DIR>/DolphinHUD` (locale ID `~/Video/DolphinHUD`).
  - Prefix file & IPC: `"DolphinHUD"`, `DolphinHUD_Benchmark_{stamp}.csv`, `dolphin_hud_rec_{stamp}.mp4`, `IPC_MAGIC = *b"DHUD"`, `memfd` `c"dolphin_hud_shm"`, `c"dolphin-hud-wl-overlay"`, `c"dolphin-hud-wl-video"`.
  - Thread names (wajib `<= 15` byte): `dhud_x11`, `dhud_player`, `dhud_rec`, `dhud_shot`, `dhud_telemetry`, `dhud_scan`.
  - Display strings: `"Dolphin HUD Settings"`, `"dolphin-hud-gui"`, `"dolphin-hud-settings"`, `"Dolphin HUD Player"`, `"Dolphin HUD active"`.
- **Kontrak Sanitasi Subproses:** Filtering per-layer `VK_INSTANCE_LAYERS` + penghapusan `DOLPHIN_HUD` berlaku pada `sanitize_ui_child_env` (`launcher.rs`) dan `sanitize_child_env_map` (`locate.rs`); 6 callsite helper (`xdg-open`, `zenity`, `kdialog`) cukup mengganti `DISABLE_FPS_HUD` → `DISABLE_DOLPHIN_HUD` tanpa mengubah perilaku eksisting.
- **Aturan Paralelisme Wave 2:** Worker Wave 2 **dilarang** menyentuh `Cargo.lock`, **dilarang** menjalankan perintah `cargo` (`cargo test`/`cargo check`), dan **dilarang** menjalankan `git commit`. Seluruh kompilasi & regenerasi `Cargo.lock` dilakukan di Wave 3.
- **Penghapusan Untracked Arsip Lama (Dikelola Koordinator di Fase 0):** `docs/superpowers/`, `.superpowers/`, dan `.worktrees/` adalah untracked/ignored di root working tree utama sehingga dihapus dengan `rm -rf` di root oleh Koordinator, sementara `docs/brains/{design,plan}/` dipindahkan (`mv`) ke `.worktree/rebrand-dolphin-hud/docs/brains/` dan di-commit di `.worktree` setelah baris `docs/` dihapus dari `.gitignore`.

---

## Fokus Verifikasi
1. **Zero-Occurrence Clean Break:** `git grep -iE 'fpshud|fps_hud|fps-hud|fps hud|\bFPSH\b' -- ':!docs/brains/'` mengembalikan **0 baris** dan `find` tidak menemukan 1 pun file/folder bernama lama.
2. **Relokasi Path `~/.local/share/dolphin-hud/` Teruji Unit & E2E:** Unit test `locate_ui_binary_with` & `locate_bundled_ffmpeg_with` membuktikan penemuan biner di `.local/share/dolphin-hud/` serta penolakan `.local/lib/dolphin-hud/` dan `.local/lib/fpshud/`; `scripts/test_e2e_install.sh` (dengan `file://` URL lokal) lulus penuh hingga 0 residu.
3. **Kontrak 8 Simbol C-ABI & Anti-Rekursi Layer:** `scripts/verify_rust_abi.sh` lulus tepat 8 simbol ekspor di `libdolphin_hud.so`, 0 file C/C++, 0 banned `DT_NEEDED`; `sanitize_ui_child_env` & `sanitize_child_env_map` menyaring `VK_LAYER_DOLPHIN_HUD_overlay`, menghapus `DOLPHIN_HUD`, dan menyetel `DISABLE_DOLPHIN_HUD=1`.
4. **Protokol IPC `DHUD` & Real Vulkan 120-Frame Hook:** `cargo test --workspace` 100% lulus, `cargo clippy --workspace --all-targets -- -D warnings` 0 warning, dan `./scripts/test_vulkan_headless.sh` lulus 120 frame `vkcube` dengan `VK_LAYER_DOLPHIN_HUD_overlay` + `DOLPHIN_HUD=1`.
5. **Integritas `scripts/uninstall.sh` & Kebersihan Metadata FFmpeg:** `uninstall.sh` memakai daftar biner eksplisit (tanpa wildcard `dolphin-hud*`), dan `./scripts/package_release.sh` membangun `dolphin-hud-ffmpeg` + tarball `dist/dolphin-hud-linux-x86_64.tar.gz` bersih tanpa referensi lama.

---

## Peta Gelombang (Wave)
- **Wave 1 (Single-Owner Foundation):**
  - **Task 1:** Rename 10 direktori crate & 2 file `manifest/`, update root `Cargo.toml` + seluruh 10 `crates/dolphin-hud-*/Cargo.toml`, `.gitignore`, `LICENSE`.
- **Wave 2 (Paralel — 5 Worker Eksklusif, Tanpa `cargo` & Tanpa `Cargo.lock`):**
  - **Task 2:** Rebrand 5 crate dasar (`dolphin-hud-core`, `dolphin-hud-analytics`, `dolphin-hud-telemetry`, `dolphin-hud-input`, `dolphin-hud-screenshot`).
  - **Task 3:** Rebrand `dolphin-hud-ipc` & `dolphin-hud-recorder` (+ unit test fallback `.local/share/dolphin-hud/dolphin-hud-ffmpeg`).
  - **Task 4:** Rebrand `dolphin-hud-ui` & `dolphin-hud-ui-bin`.
  - **Task 5:** Rebrand `dolphin-hud-layer` (+ helper `locate_ui_binary_with` & unit test fallback `.local/share/dolphin-hud/dolphin-hud-ui`).
  - **Task 6:** Rebrand `install.sh`, 9 `scripts/*.sh`, `.github/workflows/{ci,release}.yml`, `README.md`, `README.id.md`.
- **Wave 3 (Single-Owner Consolidation & Verification — Setelah Wave 2 Selesai):**
  - **Task 7:** Regenerate `Cargo.lock`, jalankan `cargo clippy`, `cargo test --workspace`, audit zero-occurrence grep, `bash -n`, `package_release.sh` (termasuk `verify_rust_abi.sh`), `test_vulkan_headless.sh`, dan `test_e2e_install.sh`.

---

## Rincian Task

### Task 1: Fondasi Rename Workspace, 10 Crate Manifest, Linker/Vulkan Manifest, `.gitignore`, & `LICENSE` (Wave 1)

**Files (Kepemilikan Eksklusif):**
- Rename (`git mv`):
  - `crates/fpshud-core` → `crates/dolphin-hud-core`
  - `crates/fpshud-analytics` → `crates/dolphin-hud-analytics`
  - `crates/fpshud-telemetry` → `crates/dolphin-hud-telemetry`
  - `crates/fpshud-screenshot` → `crates/dolphin-hud-screenshot`
  - `crates/fpshud-recorder` → `crates/dolphin-hud-recorder`
  - `crates/fpshud-input` → `crates/dolphin-hud-input`
  - `crates/fpshud-ipc` → `crates/dolphin-hud-ipc`
  - `crates/fpshud-ui` → `crates/dolphin-hud-ui`
  - `crates/fpshud-ui-bin` → `crates/dolphin-hud-ui-bin`
  - `crates/fpshud-layer` → `crates/dolphin-hud-layer`
  - `manifest/VkLayer_FPSHUD_overlay.json.in` → `manifest/VkLayer_dolphin_hud_overlay.json.in`
  - `manifest/libfpshud.version` → `manifest/libdolphin_hud.version`
- Modify:
  - `Cargo.toml`
  - `crates/dolphin-hud-{core,analytics,telemetry,screenshot,recorder,input,ipc,ui,ui-bin,layer}/Cargo.toml` (seluruh 10 file)
  - `manifest/VkLayer_dolphin_hud_overlay.json.in`
  - `.gitignore`
  - `LICENSE`

**Kontrak Interface:**
- Mengonsumsi: Kondisi awal branch `feat/rebrand-dolphin-hud` di `.worktree/rebrand-dolphin-hud`.
- Menghasilkan:
  - 10 package workspace baru bernama `dolphin-hud-*` dengan `workspace.package.version = "0.1.0"`.
  - `dolphin-hud-layer/Cargo.toml`: `[lib] name = "dolphin_hud"`, `crate-type = ["cdylib", "rlib"]`.
  - `dolphin-hud-ui-bin/Cargo.toml`: `[[bin]] name = "dolphin-hud-ui"`, `path = "src/main.rs"`.
  - `manifest/VkLayer_dolphin_hud_overlay.json.in`: JSON valid dengan `name: "VK_LAYER_DOLPHIN_HUD_overlay"`, `library_path: "@DOLPHIN_HUD_LIB_PATH@"`, `description: "Dolphin HUD Minimalist Performance Overlay Layer"`, `enable_environment: { "DOLPHIN_HUD": "1" }`, `disable_environment: { "DISABLE_DOLPHIN_HUD": "1" }`.
  - `manifest/libdolphin_hud.version`: tepat 8 simbol global ekspor tidak berubah.
  - `.gitignore`: baris `docs/`, `.superpowers/`, `.worktrees/` dihapus; `fpshud_test` → `dolphin_hud_test`; `VkLayer_FPSHUD_overlay.json` → `VkLayer_dolphin_hud_overlay.json`.
  - `LICENSE`: `Copyright (c) 2026 Dolphin HUD Contributors`.

**Langkah Implementasi (Verifikasi Objektif — Foundation):**
- [ ] **Langkah 1 (Baseline Check):** Pastikan 10 direktori `crates/fpshud-*` dan 2 file `manifest/*` ada sebelum dipindah (`ls -d crates/fpshud-* manifest/*`).
- [ ] **Langkah 2 (Rename):** Jalankan `git mv` untuk seluruh 10 direktori crate dan 2 file di `manifest/`.
- [ ] **Langkah 3 (Update Manifests & Root Config):**
  - Perbarui root `Cargo.toml`: ganti 10 `members` ke `crates/dolphin-hud-*` dan ubah `version = "0.3.0"` → `version = "0.1.0"`.
  - Perbarui seluruh 10 `crates/dolphin-hud-*/Cargo.toml`: ganti `name = "fpshud-*"` → `"dolphin-hud-*"`, seluruh path dependency `fpshud-* = { path = "../fpshud-*" }` → `dolphin-hud-* = { path = "../dolphin-hud-*" }`, `[lib] name = "dolphin_hud"` di `dolphin-hud-layer/Cargo.toml`, dan `[[bin]] name = "dolphin-hud-ui"` di `dolphin-hud-ui-bin/Cargo.toml`.
  - Perbarui `manifest/VkLayer_dolphin_hud_overlay.json.in`, `.gitignore`, dan `LICENSE`.
- [ ] **Langkah 4 (Verifikasi Objektif):**
  - Jalankan `python3 -m json.tool manifest/VkLayer_dolphin_hud_overlay.json.in >/dev/null` → Expected: exit 0.
  - Jalankan `grep -rn -iE 'fpshud|fps_hud|fps-hud|fps hud' Cargo.toml crates/dolphin-hud-*/Cargo.toml manifest/ .gitignore LICENSE` → Expected: 0 hasil.
  - Pastikan `git check-ignore docs/brains/design/test.md` mengembalikan exit 1 (tidak di-ignore!).
  - **DILARANG** menyentuh `Cargo.lock` dan **DILARANG** menjalankan `cargo test` pada Wave 1.

**Kriteria Selesai:**
- Semua 10 direktori crate & 2 file manifest telah di-rename via `git mv`, seluruh 11 `Cargo.toml` + `.gitignore` + `LICENSE` + `VkLayer_dolphin_hud_overlay.json.in` bersih dari nama lama, JSON manifest valid, dan `docs/brains/` tidak lagi di-ignore oleh `.gitignore`.

---

### Task 2: Rebrand 5 Crate Dasar (`core`, `analytics`, `telemetry`, `input`, `screenshot`) (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify seluruh `src/**/*.rs` dan `tests/**/*.rs` di bawah:
  - `crates/dolphin-hud-core/`
  - `crates/dolphin-hud-analytics/`
  - `crates/dolphin-hud-telemetry/`
  - `crates/dolphin-hud-input/`
  - `crates/dolphin-hud-screenshot/`
- **Dilarang menyentuh:** `Cargo.toml`, `Cargo.lock`, atau crate lain.

**Kontrak Interface:**
- Mengonsumsi: Nama package `dolphin-hud-*` dari Task 1.
- Menghasilkan:
  - `dolphin_hud_core::paths`:
    - `get_config_file_path()` → `$XDG_CONFIG_HOME/dolphin-hud/config.ini` / `~/.config/dolphin-hud/config.ini` / `/tmp/dolphin-hud/config.ini`.
    - `get_default_record_dir()` → `<XDG_VIDEOS_DIR>/DolphinHUD` / `~/Video/DolphinHUD` (locale ID dipertahankan) / `~/Videos/DolphinHUD` / `/tmp/DolphinHUD`.
    - `get_default_screenshot_dir()` → `<XDG_PICTURES_DIR>/DolphinHUD` / `~/Gambar/DolphinHUD` (locale ID dipertahankan) / `~/Pictures/DolphinHUD` / `/tmp/DolphinHUD`.
    - `get_secure_runtime_dir()` → `$XDG_RUNTIME_DIR/dolphin-hud` / `<tmp>/dolphin-hud-runtime-{uid}` (izin `0700`, anti-symlink).
    - `sanitize_filename_prefix()` → fallback `"DolphinHUD"`.
  - `dolphin_hud_core::config`: header `# Dolphin HUD Configuration\n` dan seluruh komentar bebas nama lama.
  - `dolphin_hud_analytics::benchmark`: filename `DolphinHUD_Benchmark_{stamp}.csv`.
  - `dolphin_hud_telemetry::lib`: thread name `"dhud_telemetry"` (14 byte).
  - `dolphin_hud_input::x11`: thread name `"dhud_x11"` (8 byte); `manager.rs`: komentar merujuk `dolphin-hud-ui`.
  - `dolphin_hud_screenshot::writer`: thread name `"dhud_shot"` (9 byte), default prefix `"DolphinHUD"`.

**Langkah Implementasi (Static Verification — Tanpa Menjalankan `cargo`):**
- [ ] **Langkah 1 (Audit Awal):** Jalankan `grep -rn -iE 'fpshud|fps_hud|fps-hud|fps hud|\bFPSH\b' crates/dolphin-hud-{core,analytics,telemetry,input,screenshot}/{src,tests}` untuk mencatat semua baris target.
- [ ] **Langkah 2 (Implementasi & Update Tests):**
  - Perbarui semua `use fpshud_*` → `use dolphin_hud_*` dan path simbol internal di `src/` & `tests/` kelima crate.
  - Terapkan kontrak `paths.rs`, `config.rs`, `benchmark.rs`, `telemetry/src/lib.rs`, `input/src/{x11,manager,keycodes}.rs`, `screenshot/src/writer.rs`, serta seluruh komentar kode dan doc-comment.
  - Perbarui assertion test di `config_compat_tests.rs` (termasuk `sanitize_filename_prefix("../../../..") == "DolphinHUD"`, path `/nonexistent/dolphin-hud/config.ini`), `analytics_tests.rs`, `telemetry_tests.rs`, `input_tests.rs`, `screenshot_tests.rs`.
- [ ] **Langkah 3 (Verifikasi Objektif Wave 2):**
  - Jalankan `grep -rn -iE 'fpshud|fps_hud|fps-hud|fps hud|\bFPSH\b' crates/dolphin-hud-{core,analytics,telemetry,input,screenshot}/{src,tests}` → Expected: 0 hasil.
  - Pastikan panjang semua argumen `.name(...)` di 5 crate tersebut `<= 15` karakter.

**Kriteria Selesai:**
- 0 kemunculan nama lama di seluruh `src/` & `tests/` kelima crate, kontrak path/header/thread/prefix persis sesuai Batasan Global, dan tidak ada perubahan pada `Cargo.lock` maupun crate lain.

---

### Task 3: Rebrand `dolphin-hud-ipc` & `dolphin-hud-recorder` + Test Relokasi FFmpeg (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify seluruh `src/**/*.rs` dan `tests/**/*.rs` di bawah:
  - `crates/dolphin-hud-ipc/`
  - `crates/dolphin-hud-recorder/`
- **Dilarang menyentuh:** `Cargo.toml`, `Cargo.lock`, atau crate lain.

**Kontrak Interface:**
- Mengonsumsi: `dolphin_hud_core`, `dolphin_hud_analytics`, `dolphin_hud_telemetry`, `dolphin_hud_input`.
- Menghasilkan:
  - `dolphin_hud_ipc::protocol`: `pub const IPC_MAGIC: [u8; 4] = *b"DHUD";`.
  - `dolphin_hud_ipc::shm`: `memfd_create(c"dolphin_hud_shm", MemfdFlags::CLOEXEC)`.
  - `dolphin_hud_recorder::locate`:
    - `locate_bundled_ffmpeg()` membaca env `DOLPHIN_HUD_FFMPEG_PATH`.
    - `locate_bundled_ffmpeg_with(...)` mencari sibling `"dolphin-hud-ffmpeg"`, lalu fallback `home.join(".local/share/dolphin-hud/dolphin-hud-ffmpeg")` (tidak pernah fallback ke `.local/lib/` maupun host `ffmpeg`).
    - `sanitize_child_env_map(...)` menghapus `LD_PRELOAD` & `DOLPHIN_HUD`, menyetel `DISABLE_DOLPHIN_HUD=1`, dan menyaring `VK_LAYER_DOLPHIN_HUD_overlay` dari `VK_INSTANCE_LAYERS`.
  - `dolphin_hud_recorder::player`: PulseAudio stream name `"Dolphin HUD Player"`, probe temp `dolphin_hud_hwdec_probe_{pid}.mp4`, thread name `"dhud_player"`.
  - `dolphin_hud_recorder::session`: thread name `"dhud_rec"`, output `dolphin_hud_rec_{stamp}.mp4` & `dolphin_hud_rec_{stamp}_part{idx}.mp4`, pesan error merujuk `dolphin-hud-ffmpeg`.
  - `dolphin_hud_recorder::probe` & `library`: pesan & komentar merujuk `dolphin-hud-ffmpeg`.

**Langkah Implementasi (Static Verification + Tambah Unit Test Relokasi — Tanpa Menjalankan `cargo`):**
- [ ] **Langkah 1 (Audit Awal):** Jalankan `grep -rn -iE 'fpshud|fps_hud|fps-hud|fps hud|\bFPSH\b' crates/dolphin-hud-{ipc,recorder}/{src,tests}`.
- [ ] **Langkah 2 (Implementasi):**
  - Perbarui semua `use fpshud_*` → `use dolphin_hud_*`, konstanta, komentar, dan pesan error di `crates/dolphin-hud-ipc/` dan `crates/dolphin-hud-recorder/`.
  - Terapkan seluruh kontrak di atas (termasuk `IPC_MAGIC = *b"DHUD"`, `c"dolphin_hud_shm"`, `.local/share/dolphin-hud/dolphin-hud-ffmpeg`, `DOLPHIN_HUD_FFMPEG_PATH`, `DOLPHIN_HUD`/`DISABLE_DOLPHIN_HUD`/`VK_LAYER_DOLPHIN_HUD_overlay`, `"Dolphin HUD Player"`, `dhud_player`, `dhud_rec`, `dolphin_hud_rec_*`).
- [ ] **Langkah 3 (Tambah Unit Test Relokasi di `crates/dolphin-hud-recorder/tests/core_tests.rs`):**
  - Tambahkan test `locate_bundled_ffmpeg_uses_local_share_dolphin_hud_and_ignores_legacy_lib_dirs`:
    - Buat tempdir `home` berisi executable dummy di `.local/lib/dolphin-hud/dolphin-hud-ffmpeg` dan `.local/lib/fpshud/fpshud-ffmpeg` → pastikan `locate_bundled_ffmpeg_with(None, None, None, Some(home))` mengembalikan **`None`**.
    - Lalu buat executable dummy di `.local/share/dolphin-hud/dolphin-hud-ffmpeg` (mode `0o755`) → pastikan `locate_bundled_ffmpeg_with(None, None, None, Some(home))` mengembalikan **`Some(home.join(".local/share/dolphin-hud/dolphin-hud-ffmpeg"))`**.
  - Perbarui seluruh test eksisting di `ipc_tests.rs`, `core_tests.rs`, `player_tests.rs`, `session_library_tests.rs`, `yuv_tests.rs`.
- [ ] **Langkah 4 (Verifikasi Objektif Wave 2):**
  - Jalankan `grep -rn -iE 'fpshud|fps_hud|fps-hud|fps hud|\bFPSH\b' crates/dolphin-hud-{ipc,recorder}/{src,tests}` → Expected: 0 hasil.

**Kriteria Selesai:**
- 0 kemunculan nama lama di `dolphin-hud-ipc` & `dolphin-hud-recorder`, test baru relokasi `.local/share/dolphin-hud/dolphin-hud-ffmpeg` sudah ditulis, dan tidak menyentuh `Cargo.lock`.

---

### Task 4: Rebrand `dolphin-hud-ui` & `dolphin-hud-ui-bin` (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify seluruh `src/**/*.rs` dan `tests/**/*.rs` di bawah:
  - `crates/dolphin-hud-ui/`
  - `crates/dolphin-hud-ui-bin/`
- **Dilarang menyentuh:** `Cargo.toml`, `Cargo.lock`, atau crate lain.

**Kontrak Interface:**
- Mengonsumsi: `dolphin_hud_core`, `dolphin_hud_analytics`, `dolphin_hud_telemetry`, `dolphin_hud_input`, `dolphin_hud_ipc`, `dolphin_hud_recorder`.
- Menghasilkan:
  - `dolphin_hud_ui`:
    - `cpu_dashboard.rs`: judul dashboard `"Dolphin HUD Settings"`.
    - `toast.rs`: `format!("Dolphin HUD active | Dashboard: {gui_key} | HUD: {hud_key}")`.
  - `dolphin_hud_ui_bin`:
    - `main.rs`: thread name `"dhud_scan"`, pesan `"Bundled dolphin-hud-ffmpeg not found — run scripts/install.sh"`, dialog title `"--title=Select Dolphin HUD Screenshot Folder"`, env `DOLPHIN_HUD_DISABLE_WAYLAND_OVERLAY`, error prefix `"dolphin-hud-ui error:"` / `"dolphin-hud-ui fatal:"`, dan callsite `xdg-open`/`zenity`/`kdialog` mengganti `DISABLE_FPS_HUD` → `DISABLE_DOLPHIN_HUD` (mempertahankan `.env_remove(...)` eksisting).
    - `wayland_overlay.rs`: env `DOLPHIN_HUD_DISABLE_WAYLAND_OVERLAY`, layer-shell namespace `"dolphin-hud-gui"`, toplevel title `"Dolphin HUD Settings"`, `app_id` `"dolphin-hud-settings"`, `memfd` `c"dolphin-hud-wl-overlay"` & `c"dolphin-hud-wl-video"`.
    - `tests/daemon_tests.rs`: memakai `env!("CARGO_BIN_EXE_dolphin-hud-ui")`.

**Langkah Implementasi (Static Verification — Tanpa Menjalankan `cargo`):**
- [ ] **Langkah 1 (Audit Awal):** Jalankan `grep -rn -iE 'fpshud|fps_hud|fps-hud|fps hud|\bFPSH\b' crates/dolphin-hud-{ui,ui-bin}/{src,tests}`.
- [ ] **Langkah 2 (Implementasi & Update Tests):**
  - Perbarui seluruh `use fpshud_*` → `use dolphin_hud_*`, seluruh string UI, env var, thread name, `memfd` names, komentar, dan unit/integration tests (`cpu_canvas_tests.rs`, `cpu_dashboard_tests.rs`, `ui_state_tests.rs`, `daemon_tests.rs`, serta unit tests di `main.rs` seperti `parse_cli_args(["dolphin-hud-ui", ...])`).
- [ ] **Langkah 3 (Verifikasi Objektif Wave 2):**
  - Jalankan `grep -rn -iE 'fpshud|fps_hud|fps-hud|fps hud|\bFPSH\b' crates/dolphin-hud-{ui,ui-bin}/{src,tests}` → Expected: 0 hasil.

**Kriteria Selesai:**
- 0 kemunculan nama lama di `dolphin-hud-ui` & `dolphin-hud-ui-bin`, seluruh string display & Wayland metadata memakai identitas Dolphin HUD, dan tidak menyentuh `Cargo.lock`.

---

### Task 5: Rebrand `dolphin-hud-layer` + Helper & Test Relokasi UI Binary (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify:
  - `crates/dolphin-hud-layer/build.rs`
  - Seluruh `crates/dolphin-hud-layer/src/**/*.rs`
  - Seluruh `crates/dolphin-hud-layer/tests/**/*.rs`
- **Dilarang menyentuh:** `Cargo.toml`, `Cargo.lock`, atau crate lain.

**Kontrak Interface:**
- Mengonsumsi: `manifest/libdolphin_hud.version` (dari Task 1), `dolphin_hud_{core,analytics,input,screenshot,recorder,ipc}`.
- Menghasilkan:
  - `build.rs`: menautkan `../../manifest/libdolphin_hud.version` (`expect("missing manifest/libdolphin_hud.version")`).
  - `dolphin_hud::launcher`:
    - `pub fn resolve_ui_binary_path(self_so_path: &Path) -> PathBuf` → `dir.join("dolphin-hud-ui")` / `PathBuf::from("dolphin-hud-ui")`.
    - `pub fn locate_ui_binary_with(self_so_path: Option<PathBuf>, home_dir: Option<PathBuf>) -> PathBuf`:
      1. Jika `self_so_path` ada dan sibling `resolve_ui_binary_path(&so_path)` adalah file (`is_file()`), kembalikan sibling tersebut.
      2. Jika `home_dir` ada & tidak kosong, cek berurutan `[".local/share/dolphin-hud/dolphin-hud-ui", ".local/bin/dolphin-hud-ui"]` (`is_file()`).
      3. Fallback `PathBuf::from("dolphin-hud-ui")`.
    - `pub fn locate_ui_binary() -> PathBuf`: memanggil `locate_ui_binary_with(resolve_self_so_path(), std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from))`.
    - `pub fn sanitize_ui_child_env(env_map: &mut HashMap<String, String>)`: hapus `LD_PRELOAD` & `DOLPHIN_HUD`, set `DISABLE_DOLPHIN_HUD=1`, filter `VK_LAYER_DOLPHIN_HUD_overlay` dari `VK_INSTANCE_LAYERS`.
  - `dolphin_hud::runtime`: env `DOLPHIN_HUD`, `DISABLE_DOLPHIN_HUD`, `DOLPHIN_HUD_REC_SMOKE_SEC`, socket `dolphin-hud-{pid}.sock`, test temp dirs `dolphin_hud_test_bench` / `dolphin_hud_test_shots`, callsite `xdg-open` hanya mengganti `DISABLE_FPS_HUD` → `DISABLE_DOLPHIN_HUD`.
  - `dolphin_hud::lib`: 8 simbol C-ABI ekspor (`#[unsafe(no_mangle)] pub unsafe extern "C" fn ...`) **tidak berubah namanya**, doc comments diperbarui ke `libdolphin_hud.so`.

**Langkah Implementasi (Static Verification + Tambah Unit Test Relokasi — Tanpa Menjalankan `cargo`):**
- [ ] **Langkah 1 (Audit Awal):** Jalankan `grep -rn -iE 'fpshud|fps_hud|fps-hud|fps hud|\bFPSH\b' crates/dolphin-hud-layer/{build.rs,src,tests}`.
- [ ] **Langkah 2 (Implementasi):**
  - Perbarui `build.rs`, `src/lib.rs`, `src/launcher.rs` (termasuk tambah `locate_ui_binary_with`), `src/runtime.rs`, `src/opengl/{blit,glx}.rs`, `src/vulkan/{capture,hooks,swapchain}.rs`, serta seluruh `use fpshud_*` → `use dolphin_hud_*`.
- [ ] **Langkah 3 (Update & Tambah Unit Test di `crates/dolphin-hud-layer/tests/`):**
  - Perbarui seluruh `use fpshud::` → `use dolphin_hud::`, `use fpshud_*` → `use dolphin_hud_*`, `c"vkNonExistentFpshudFn"` → `c"vkNonExistentDolphinHudFn"`, dan test `sanitize_ui_child_env`.
  - Tambahkan test `locate_ui_binary_uses_local_share_dolphin_hud_and_ignores_legacy_lib_dirs` di `crates/dolphin-hud-layer/tests/vulkan_abi_tests.rs`:
    - Buat tempdir `home` berisi file dummy `.local/lib/dolphin-hud/dolphin-hud-ui` dan `.local/lib/fpshud/fpshud-ui` → pastikan `dolphin_hud::launcher::locate_ui_binary_with(None, Some(home.clone()))` mengembalikan fallback `PathBuf::from("dolphin-hud-ui")` (mengabaikan `.local/lib/*`).
    - Lalu buat file `.local/share/dolphin-hud/dolphin-hud-ui` → pastikan `locate_ui_binary_with(None, Some(home))` mengembalikan `home.join(".local/share/dolphin-hud/dolphin-hud-ui")`.
- [ ] **Langkah 4 (Verifikasi Objektif Wave 2):**
  - Jalankan `grep -rn -iE 'fpshud|fps_hud|fps-hud|fps hud|\bFPSH\b' crates/dolphin-hud-layer/{build.rs,src,tests}` → Expected: 0 hasil.

**Kriteria Selesai:**
- 0 kemunculan nama lama di `dolphin-hud-layer`, 8 simbol ekspor C-ABI utuh, helper `locate_ui_binary_with` & unit test relokasi `.local/share/dolphin-hud/dolphin-hud-ui` sudah ditulis, dan tidak menyentuh `Cargo.lock`.

---

### Task 6: Rebrand Installer, 9 Skrip Bash, CI/CD Workflows, & Dokumentasi README (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify:
  - `install.sh`
  - `scripts/install.sh`
  - `scripts/uninstall.sh`
  - `scripts/build_rust_release.sh`
  - `scripts/build_bundled_ffmpeg.sh`
  - `scripts/package_release.sh`
  - `scripts/verify_rust_abi.sh`
  - `scripts/test_e2e_install.sh`
  - `scripts/test_vulkan_headless.sh`
  - `scripts/bench_overhead.sh`
  - `.github/workflows/ci.yml`
  - `.github/workflows/release.yml`
  - `README.md`
  - `README.id.md`

**Kontrak Interface:**
- Mengonsumsi: Seluruh nama artefak, manifest, env var, dan path dari Batasan Global.
- Menghasilkan:
  - `install.sh` & `scripts/install.sh`: `INSTALL_DIR="${HOME}/.local/share/dolphin-hud"`, Vulkan manifest `${HOME}/.local/share/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json` (`sed "s|@DOLPHIN_HUD_LIB_PATH@|${INSTALL_DIR}/libdolphin_hud.so|g"`), `REPO_NAME="dolphin-hud"`, aset `dolphin-hud-linux-x86_64.tar.gz`, env `DOLPHIN_HUD_RELEASE_URL` & `DOLPHIN_HUD_RELEASE_SHA_URL`, teks `CPU UI Daemon` (hapus `GPUI-CE Daemon`).
  - `scripts/uninstall.sh`: menghapus `${HOME}/.local/share/dolphin-hud`, `VkLayer_dolphin_hud_overlay.json` (user & Flatpak Steam), `${XDG_CONFIG_HOME:-${HOME}/.config}/dolphin-hud`, `${HOME}/.config/dolphin-hud`, serta daftar biner eksplisit `"${HOME}/.local/bin/dolphin-hud"` `"${HOME}/.local/bin/dolphin-hud-ui"` (tanpa wildcard `dolphin-hud*`), plus `flatpak override --user --nofilesystem="${HOME}/.local/share/dolphin-hud" com.valvesoftware.Steam`.
  - `scripts/build_rust_release.sh`, `scripts/build_bundled_ffmpeg.sh`, `scripts/package_release.sh`, `scripts/verify_rust_abi.sh`, `scripts/test_e2e_install.sh`, `scripts/test_vulkan_headless.sh`, `scripts/bench_overhead.sh`: 100% memakai nama `dolphin-hud-*`, `libdolphin_hud.so`, `DOLPHIN_HUD_*`, `VK_LAYER_DOLPHIN_HUD_overlay`, dan `${TEST_HOME}/.local/share/dolphin-hud/`.
  - `.github/workflows/{ci,release}.yml`: `DOLPHIN_HUD_STRICT_GLIBC`, `DOLPHIN_HUD_RELEASE_URL`, `DOLPHIN_HUD_RELEASE_SHA_URL`, `dolphin-hud-linux-x86_64.tar.gz`, `dolphin-hud-ffmpeg`, `dolphin-hud-ffmpeg-sources.tar.gz`, `libdolphin_hud.so`, `dolphin-hud-ui`.
  - `README.md` & `README.id.md`: seluruh judul, deskripsi 10 crate, URL `budicuy/dolphin-hud`, path `~/.local/share/dolphin-hud/`, `DOLPHIN_HUD=1`, serta menghapus referensi usang `GPUI-CE`, `fpshud-gpui-platform`, dan `cargo clippy -p gpui_ce_wgpu --lib -- -D warnings`.

**Langkah Implementasi (Static Verification):**
- [ ] **Langkah 1 (Audit Awal):** Jalankan `grep -rn -iE 'fpshud|fps_hud|fps-hud|fps hud|\bFPSH\b|gpui-ce|gpui_ce' install.sh scripts/ .github/workflows/ README.md README.id.md`.
- [ ] **Langkah 2 (Implementasi):** Perbarui seluruh 14 file di atas sesuai kontrak. Pertahankan permission executable (`chmod +x`) pada `install.sh` dan semua `scripts/*.sh`.
- [ ] **Langkah 3 (Verifikasi Objektif):**
  - Jalankan `bash -n install.sh scripts/*.sh` → Expected: exit 0 (0 syntax error).
  - Jalankan `grep -rn -iE 'fpshud|fps_hud|fps-hud|fps hud|\bFPSH\b|gpui-ce|gpui_ce' install.sh scripts/ .github/workflows/ README.md README.id.md` → Expected: 0 hasil.
  - Validasi YAML workflow dengan Python (`python3 -c 'import yaml; ...'` jika PyYAML tersedia, atau inspeksi indentasi).

**Kriteria Selesai:**
- Semua 14 file skrip, CI/CD, dan dokumentasi lulus `bash -n`, 0 kemunculan nama lama maupun referensi usang `GPUI-CE`, dan `scripts/uninstall.sh` tidak memakai wildcard berbahaya.

---

### Task 7: Konsolidasi `Cargo.lock`, Full Workspace Test/Clippy, Zero-Occurrence Audit, & E2E Verification (Wave 3)

**Files (Kepemilikan Eksklusif):**
- Modify: `Cargo.lock` (regenerated by Cargo; perbaikan minor hanya bila ditemukan sisa error kompilasi/tes dari Wave 2 — bila perlu mengubah file crate lain, catat jelas dalam laporan).

**Kontrak Interface:**
- Mengonsumsi: Seluruh hasil Wave 1 & Wave 2 yang sudah ter-commit di `.worktree/rebrand-dolphin-hud`.
- Menghasilkan: `Cargo.lock` yang sinkron dengan 10 crate `dolphin-hud-*` versi `0.1.0`, serta bukti empiris seluruh gerbang verifikasi lulus 100%.

**Langkah Implementasi (Full Verification Gate):**
- [ ] **Langkah 1 (Regenerate `Cargo.lock` & Compile Check):**
  - Jalankan `cargo check --workspace --all-targets` → Expected: 0 error, `Cargo.lock` ter-update tanpa satu pun package `fpshud-*`.
- [ ] **Langkah 2 (Clippy Strict Gate):**
  - Jalankan `cargo clippy --workspace --all-targets -- -D warnings` → Expected: 0 warning, exit 0.
- [ ] **Langkah 3 (Full Workspace Tests):**
  - Jalankan `cargo test --workspace` → Expected: seluruh test di 10 crate PASS (termasuk `locate_bundled_ffmpeg_uses_local_share_dolphin_hud_and_ignores_legacy_lib_dirs` dan `locate_ui_binary_uses_local_share_dolphin_hud_and_ignores_legacy_lib_dirs`).
- [ ] **Langkah 4 (Zero-Occurrence Clean Break Audit):**
  - Jalankan `git grep -iE 'fpshud|fps_hud|fps-hud|fps hud|\bFPSH\b' -- ':!docs/brains/'` → Expected: 0 hasil (exit 1).
  - Jalankan `find . -maxdepth 4 -not -path './.git*' -not -path './target*' -not -path './dist*' -iname '*fpshud*'` → Expected: 0 hasil.
- [ ] **Langkah 5 (Release Build, ABI, Headless Vulkan, & E2E Install Lifecycle):**
  - Jalankan `./scripts/package_release.sh` (membangun `libdolphin_hud.so`, `dolphin-hud-ui`, `dolphin-hud-ffmpeg`, memverifikasi `DOLPHIN_HUD_REQUIRE_FFMPEG=1 ./scripts/verify_rust_abi.sh`, dan menghasilkan `dist/dolphin-hud-linux-x86_64.tar.gz` + `.sha256`).
  - Jalankan `./scripts/test_vulkan_headless.sh` → Expected: 120-frame hook PASS.
  - Jalankan:
    ```bash
    DOLPHIN_HUD_RELEASE_URL="file://$PWD/dist/dolphin-hud-linux-x86_64.tar.gz" \
    DOLPHIN_HUD_RELEASE_SHA_URL="file://$PWD/dist/dolphin-hud-linux-x86_64.tar.gz.sha256" \
    ./scripts/test_e2e_install.sh
    ```
    → Expected: seluruh 4 tahap (install tarball, tampered SHA256 reject, dev `scripts/install.sh` ke `.local/share/dolphin-hud/`, dan `uninstall.sh` 0 residu) PASS.

**Kriteria Selesai:**
- `Cargo.lock` bersih dari nama lama, `cargo clippy` 0 warning, `cargo test --workspace` 100% lulus, zero-occurrence grep 0 hasil, `package_release.sh` + `verify_rust_abi.sh` + `test_vulkan_headless.sh` + `test_e2e_install.sh` seluruhnya lulus.
