# Changelog v0.1.0 — Perombakan Total ke Dolphin HUD (`budicuy/dolphin-hud`)

- **Versi:** `v0.1.0` (BETA)
- **Tanggal:** 08-12-26
- **Tipe Perubahan:** INIT
- **Referensi Perencanaan:** `docs/brains/design/2026-12-08-rebrand-dolphin-hud-design.md`, `docs/brains/plan/2026-12-08-rebrand-dolphin-hud-plan.md`

## Ringkasan

Merombak total identitas proyek dari `FPS_HUD_FOR_LINUX` menjadi **Dolphin HUD** (`budicuy/dolphin-hud`) secara *clean break* 100% di seluruh 10 workspace crates Rust, Vulkan Implicit Layer, linker version script, protokol IPC/SHM, skrip instalasi/build/verifikasi, CI/CD GitHub Actions, dan dokumentasi, merelokasi direktori instalasi default ke `~/.local/share/dolphin-hud/` (sejajar `~/.local/share/dolphin-launcher/`), menghapus arsip lama `docs/superpowers/`, dan memulai versi rilis baru dari `v0.1.0`.

## Detail Perubahan (Keep a Changelog)

### Added (Ditambahkan)
- Helper deterministik `dolphin_hud::launcher::locate_ui_binary_with(self_so_path, home_dir)` di `crates/dolphin-hud-layer/src/launcher.rs`.
- Unit test relokasi jalur instalasi `.local/share/dolphin-hud/` (`locate_bundled_ffmpeg_uses_local_share_dolphin_hud_and_ignores_legacy_lib_dirs` dan `locate_ui_binary_uses_local_share_dolphin_hud_and_ignores_legacy_lib_dirs`).
- Dokumen perencanaan & changelog di `docs/brains/` (`design/`, `plan/`, `changelog/`).

### Changed (Diubah)
- Merename 10 workspace crates (`crates/fpshud-*` → `crates/dolphin-hud-*`) dengan `workspace.package.version = "0.1.0"`, `[lib] name = "dolphin_hud"` (`libdolphin_hud.so`), dan `[[bin]] name = "dolphin-hud-ui"`.
- Merename Vulkan Implicit Layer menjadi `VK_LAYER_DOLPHIN_HUD_overlay` (`manifest/VkLayer_dolphin_hud_overlay.json.in`, `@DOLPHIN_HUD_LIB_PATH@`, `DOLPHIN_HUD=1`, `DISABLE_DOLPHIN_HUD=1`) dan linker script menjadi `manifest/libdolphin_hud.version` (mempertahankan tepat 8 simbol C-ABI ekspor).
- Memperbarui seluruh environment variables runtime, installer, dan CI (`DOLPHIN_HUD`, `DISABLE_DOLPHIN_HUD`, `DOLPHIN_HUD_FFMPEG_PATH`, `DOLPHIN_HUD_REC_SMOKE_SEC`, `DOLPHIN_HUD_DISABLE_WAYLAND_OVERLAY`, `DOLPHIN_HUD_RELEASE_URL`, `DOLPHIN_HUD_RELEASE_SHA_URL`, `DOLPHIN_HUD_STRICT_GLIBC`, `DOLPHIN_HUD_REQUIRE_FFMPEG`, `DOLPHIN_HUD_ZIGBUILD`, `DOLPHIN_HUD_REBUILD_FFMPEG`, `DOLPHIN_HUD_PACKAGE_FFMPEG_SOURCES`, `DOLPHIN_HUD_INSTALL_AFTER_PACKAGE`).
- Merelokasi jalur instalasi default dari `~/.local/lib/fpshud` menjadi `~/.local/share/dolphin-hud/` (`install.sh`, `scripts/install.sh`, `scripts/uninstall.sh`, `launcher.rs`, `locate.rs`), config ke `~/.config/dolphin-hud/config.ini`, runtime socket ke `$XDG_RUNTIME_DIR/dolphin-hud/dolphin-hud-{pid}.sock`, media ke `DolphinHUD` (mempertahankan fallback locale Indonesia `~/Video/DolphinHUD` & `~/Gambar/DolphinHUD`), dan protokol IPC/SHM ke `IPC_MAGIC = *b"DHUD"` & `dolphin_hud_shm`.
- Memperbarui seluruh 6 thread names (`dhud_x11`, `dhud_player`, `dhud_rec`, `dhud_shot`, `dhud_telemetry`, `dhud_scan`, seluruhnya `<= 14` byte), metadata Wayland (`dolphin-hud-gui`, `Dolphin HUD Settings`, `dolphin-hud-settings`), `LICENSE`, `.gitignore` (menghapus baris `docs/` agar `docs/brains/` ter-track git), `.github/workflows/{ci,release}.yml`, serta `README.md` & `README.id.md`.

### Removed (Dihapus)
- Menghapus seluruh arsip lama `docs/superpowers/`, `.superpowers/`, dan `.worktrees/`, serta membersihkan referensi usang `GPUI-CE`, `fpshud-gpui-platform`, dan `gpui_ce_wgpu` dari dokumentasi dan installer.

### Security (Keamanan)
- `scripts/uninstall.sh` mengganti penghapusan biner wildcard menjadi daftar nama eksplisit (`dolphin-hud`, `dolphin-hud-ui`) agar tidak berisiko menghapus skrip kustom milik user.

## Lokasi Commit & File Berubah

- **Branch:** `feat/rebrand-dolphin-hud` (digabung ke `main`)
- **Daftar Commit:**
  - `2dcbaf5` — `docs(brains): simpan dokumen perencanaan rebrand-dolphin-hud`
  - `c7a79b7` — `feat(rebrand-dolphin-hud): Task 1 - rename 10 crates, manifest, root Cargo.toml v0.1.0, .gitignore, & LICENSE`
  - `7b85866` — `feat(rebrand-dolphin-hud): Task 2 - rebrand 5 crate dasar (core, analytics, telemetry, input, screenshot)`
  - `7d9e3c5` — `feat(rebrand-dolphin-hud): Task 4 - rebrand dolphin-hud-ui & dolphin-hud-ui-bin`
  - `752ed2a` — `feat(rebrand-dolphin-hud): Task 6 - rebrand installer, 9 skrip, CI/CD workflows, & README`
  - `237a0e3` — `feat(rebrand-dolphin-hud): Task 3 - rebrand dolphin-hud-ipc & dolphin-hud-recorder + test relokasi FFmpeg`
  - `bda32c0` — `feat(rebrand-dolphin-hud): Task 5 - rebrand dolphin-hud-layer + helper & test relokasi UI binary`
  - `a452cbe` — `feat(rebrand-dolphin-hud): Task 7 - regenerate Cargo.lock dan verifikasi penuh workspace + E2E`
- **File yang Berubah (107 file):**
  - `[M]` `Cargo.toml`, `Cargo.lock`, `.gitignore`, `LICENSE`, `install.sh`, `README.md`, `README.id.md`, `.github/workflows/{ci,release}.yml`, `scripts/*.sh` (9 skrip)
  - `[R]` `crates/fpshud-*` → `crates/dolphin-hud-*` (10 crates: `core`, `analytics`, `telemetry`, `screenshot`, `recorder`, `input`, `ipc`, `ui`, `ui-bin`, `layer`)
  - `[R]` `manifest/VkLayer_FPSHUD_overlay.json.in` → `manifest/VkLayer_dolphin_hud_overlay.json.in`, `manifest/libfpshud.version` → `manifest/libdolphin_hud.version`
  - `[A]` `docs/brains/design/2026-12-08-rebrand-dolphin-hud-design.md`, `docs/brains/plan/2026-12-08-rebrand-dolphin-hud-plan.md`

## Catatan Dampak & Regresi (Untuk systematic-debugging)

- **Area / Fitur Terdampak:** Seluruh 10 workspace crates, Vulkan implicit layer (`VK_LAYER_DOLPHIN_HUD_overlay`), `libdolphin_hud.so`, `dolphin-hud-ui`, `dolphin-hud-ffmpeg`, jalur instalasi `~/.local/share/dolphin-hud/`, env vars `DOLPHIN_HUD*`, protokol IPC `DHUD`, skrip instalasi/CI/CD, dan README.
- **Verifikasi:** Diaudit oleh Verifier Neon High (`verifier-dhud`): `cargo clippy --workspace --all-targets -- -D warnings` 0 warning; `cargo test --workspace` **119/119 lulus**; `git grep` nama lama & `gpui-ce` **0 hasil**; `verify_rust_abi.sh` tepat 8 simbol C-ABI & 0 banned `DT_NEEDED`; `test_vulkan_headless.sh` 120 frame lulus; `test_e2e_install.sh` 4/4 tahap lulus hingga 0 residu.
