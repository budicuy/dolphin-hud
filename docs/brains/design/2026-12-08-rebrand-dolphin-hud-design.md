# Desain Plan — Perombakan Total `FPS_HUD_FOR_LINUX` ke Dolphin HUD (`v0.1.0`)

- **Tanggal:** 2026-12-08
- **Topik:** `rebrand-dolphin-hud`
- **Proyek Saat Ini:** `/home/budicuy/Dokumen/PROJEK/PROJEK/FPS_HUD_FOR_LINUX` → target rename `/home/budicuy/Dokumen/PROJEK/PROJEK/dolphin-hud`
- **Target Repo GitHub:** `budicuy/FPS_HUD_FOR_LINUX` → rename `budicuy/dolphin-hud`
- **Target Versi Awal:** `0.1.0` (`v0.1.0`, fase BETA)

---

## 1. Ringkasan Kebutuhan & Keputusan Brainstorming

### Tujuan & Alasan (*Intent & Why*)
Merombak total seluruh identitas proyek `FPS_HUD_FOR_LINUX` menjadi **Dolphin HUD** (`budicuy/dolphin-hud`) secara menyeluruh dari folder lokal, repositori GitHub, 10 Rust workspace crates, shared library, binary, Vulkan implicit layer, environment variables, protokol IPC/SHM, skrip build/install/verifikasi, CI/CD, dokumentasi, hingga seluruh komentar kode — agar konsisten penuh dengan ekosistem `dolphin-*` (`dolphin-launcher`, `dolphin-proton`, `dolphin-gamescope`, `dolphin-web`) dan memulai siklus rilis bersih dari `v0.1.0`.

### Goals, Non-Goals, & Anti-Goals
- **Goals:**
  1. **Clean break 100%** dari seluruh penamaan lama (`FPS_HUD_FOR_LINUX`, `FPSHUD`, `FPS_HUD`, `fpshud`, `fps_hud`, `fps-hud`, `FPS HUD`, `FPSH`) di kode, komentar, test, manifest, skrip, CI/CD, dan README (*zero-occurrence grep verified*).
  2. Menghapus seluruh arsip lama `docs/superpowers/` serta folder kosong peninggalan lama (`.superpowers/`, `.worktrees/`), dan menghapus entri `docs/` dari `.gitignore` agar `docs/brains/` (`design/`, `plan/`, `changelog/`) ikut di-commit ke git.
  3. Memindahkan lokasi instalasi default dari `~/.local/lib/fpshud` menjadi **`~/.local/share/dolphin-hud/`** (sejajar `~/.local/share/dolphin-launcher/`), sementara manifest Vulkan implicit layer tetap dipasang di jalur standar loader `~/.local/share/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json` yang menunjuk ke `~/.local/share/dolphin-hud/libdolphin_hud.so`.
  4. Mereset versi workspace ke **`0.1.0`** (`Cargo.toml` & `Cargo.lock`) dan mencatat changelog perdana `v0.1.0` di `docs/brains/changelog/`.
  5. Melakukan cutover akhir setelah seluruh kode terverifikasi penuh: merge ke `main`, rename folder lokal → `dolphin-hud`, rename repo GitHub `budicuy/FPS_HUD_FOR_LINUX` → `budicuy/dolphin-hud` + perbarui remote `origin`, hapus seluruh GitHub Releases & tag lama (remote + lokal), lalu push `main` dan tag baru **`v0.1.0`** agar workflow `release.yml` menerbitkan aset `dolphin-hud-linux-x86_64.tar.gz`.
  6. Cutover instalasi lokal: uninstall `fpshud` lama (termasuk reset bersih `~/.config/fpshud`), membiarkan `~/Video/FPSHUD/` apa adanya, memasang `dolphin-hud` baru ke `~/.local/share/dolphin-hud/`, dan memperbarui `FPS_HUD=1` → `DOLPHIN_HUD=1` pada `~/.config/dolphin-launcher/config.json`.
- **Non-Goals:**
  - Tidak mengubah arsitektur rendering Vulkan/OpenGL, algoritma 31 sensor telemetry, recorder FFmpeg, maupun menambah fitur baru di luar rebrand dan relokasi direktori instalasi.
  - Tidak mengubah source code proyek saudara (`dolphin-launcher`, `dolphin-proton`, `dolphin-web`, `dolphin-gamescope`).
  - Tidak memindahkan atau menghapus rekaman eksisting di `~/Video/FPSHUD/` dan tidak mengganti file gambar biner di `assets/preview/`.
- **Anti-Goals:**
  - Dilarang mempertahankan alias/fallback nama lama (`FPS_HUD=1`, `~/.config/fpshud`, `VK_LAYER_FPSHUD_overlay`, `fpshud-ffmpeg`, dsb.) di kode produksi maupun test.
  - Dilarang membuat repo GitHub baru yang memutus histori git (harus rename repo eksisting).

### Pendekatan Terpilih & Trade-off
- **Terpilih — Pendekatan A:** Kerjakan seluruh rebrand kode, manifest, skrip, CI, README, dan penghapusan `docs/superpowers/` di `.worktree/rebrand-dolphin-hud`, verifikasi 100% lulus (`cargo test`, `clippy`, `verify_rust_abi.sh`, `test_vulkan_headless.sh`, `test_e2e_install.sh`, audit zero-occurrence grep), baru lakukan cutover akhir secara atomik (merge `main`, hapus worktree, rename folder, rename repo GitHub, hapus release/tag lama, push `main` + tag `v0.1.0`, uninstall `fpshud` & install `dolphin-hud` lokal, update `dolphin-launcher/config.json`).
- **Trade-off:** Nama folder dan URL GitHub baru berubah pada tahap penutupan, sehingga repo publik dan instalasi lokal tidak pernah berada dalam kondisi campuran/setengah jadi selama implementasi.

### Keputusan User vs Usulan Agen
- **Keputusan User:** Clean break 100%; hapus `docs/superpowers/`; pakai repo GitHub eksisting → `budicuy/dolphin-hud`; lokasi instalasi `~/.local/share/dolphin-hud/` sejajar `~/.local/share/dolphin-launcher/`; reset bersih `config.ini` (1B) & biarkan `~/Video/FPSHUD/`; mulai versi baru dari `v0.1.0` & hapus seluruh release/tag GitHub lama (2A); uninstall lama & pasang lokal + update config `dolphin-launcher`; Pendekatan A.
- **Usulan Agen (Kamus Penamaan Disepakati):** Seluruh pemetaan simbol pada Bagian 4 di bawah.

---

## 2. Ringkasan Arsitektur & Alur Data

Arsitektur proses **Dolphin HUD** tetap mempertahankan pemisahan 3 komponen Pure-Rust + 1 companion binary statis, dengan identitas & jalur instalasi baru:

```mermaid
flowchart LR
    Game["Game Process (Vulkan / OpenGL)<br/>DOLPHIN_HUD=1"] -->|"Vulkan Implicit Layer / LD_PRELOAD"| Layer["libdolphin_hud.so<br/>(crate: dolphin-hud-layer)<br/>~/.local/share/dolphin-hud/"]
    VkJson["~/.local/share/vulkan/implicit_layer.d/<br/>VkLayer_dolphin_hud_overlay.json"] -.->|"library_path"| Layer
    Layer -->|"Unix SEQPACKET ($XDG_RUNTIME_DIR/dolphin-hud/dolphin-hud-PID.sock)<br/>IPC_MAGIC = DHUD + memfd dolphin_hud_shm"| UI["dolphin-hud-ui<br/>(crate: dolphin-hud-ui-bin)<br/>DISABLE_DOLPHIN_HUD=1"]
    UI -->|"Config & Media"| Paths["~/.config/dolphin-hud/config.ini<br/>~/Pictures/DolphinHUD<br/>~/Videos/DolphinHUD"]
    Layer -->|"Recording / Probing (sanitized env)"| FF["dolphin-hud-ffmpeg<br/>~/.local/share/dolphin-hud/"]
    UI -->|"Playback / Library Scan (sanitized env)"| FF
```

### Hierarki Dependensi 10 Workspace Crates (Acyclic DAG)
1. **Leaf / Base:** `dolphin-hud-core`
2. **Tier 1 (depend on core):** `dolphin-hud-analytics`, `dolphin-hud-input`, `dolphin-hud-screenshot`, `dolphin-hud-recorder`
3. **Tier 2 (depend on core + analytics):** `dolphin-hud-telemetry`
4. **Tier 3 (depend on core + analytics + telemetry + input):** `dolphin-hud-ipc`
5. **Tier 4 (depend on core..ipc):** `dolphin-hud-ui`
6. **Tier 5 (entry binaries / cdylib):**
   - `dolphin-hud-layer` (`[lib] name = "dolphin_hud"`, `crate-type = ["cdylib", "rlib"]` → menghasilkan `libdolphin_hud.so`, menautkan `manifest/libdolphin_hud.version`)
   - `dolphin-hud-ui-bin` (`[[bin]] name = "dolphin-hud-ui"`)

---

## 3. Peta File (Create / Modify / Delete / Rename / Test)

Pemisahan kepemilikan file dirancang ketat untuk menghindari konflik antar-worker maupun bentrok `Cargo.lock` pada shared `.worktree/rebrand-dolphin-hud`:
- **Wave 1 (Single-Owner Foundation):** Melakukan `git mv` seluruh 10 direktori crate (`crates/fpshud-*` → `crates/dolphin-hud-*`) & 2 file `manifest/`, memperbarui root `Cargo.toml`, **seluruh 10 `crates/dolphin-hud-*/Cargo.toml`**, `.gitignore`, dan `LICENSE`.
- **Wave 2 (Paralel Eksklusif per Grup Crate/Skrip):** Setiap worker hanya mengedit file kode/test/skrip/dokumen milik grupnya masing-masing **tanpa menyentuh `Cargo.lock`** dan **tanpa menjalankan perintah `cargo`** (mencegah gagal compile parsial antar-DAG crate & korupsi `Cargo.lock`).
- **Wave 3 (Single-Owner Consolidation & Verification):** Me-regenerate `Cargo.lock` (`cargo check --workspace`), menjalankan seluruh suite verifikasi (`cargo clippy`, `cargo test --workspace`, zero-occurrence grep, release build + FFmpeg, `verify_rust_abi.sh`, `test_vulkan_headless.sh`, `test_e2e_install.sh`).

### A. Delete & Sinkronisasi Root Working Tree vs `.worktree`
> **Catatan Kondisi Git:** Karena `.gitignore` eksisting mengabaikan `docs/`, `.superpowers/`, dan `.worktrees/`, seluruh 22 file di `docs/superpowers/**` serta `.superpowers/sdd/.gitignore` (sehingga `.superpowers/` **tidak kosong**) berstatus *untracked & ignored* (`git ls-files` = 0) dan hanya ada di root working tree utama (`/home/budicuy/Dokumen/PROJEK/PROJEK/FPS_HUD_FOR_LINUX`).

| Jalur | Lokasi Eksekusi | Aksi | Alasan |
|---|---|---|---|
| `docs/superpowers/` (22 file) | Root working tree utama (sebelum/saat Fase 0 `swarm-executor`) | `rm -rf docs/superpowers` | Untracked/ignored sehingga `git rm` tidak berlaku; wajib dihapus di root agar tidak muncul sebagai untracked files saat `docs/` dihapus dari `.gitignore` lalu di-merge ke `main`. |
| `.superpowers/` (berisi `sdd/.gitignore`), `.worktrees/` | Root working tree utama | `rm -rf .superpowers .worktrees` | `.superpowers/` tidak kosong sehingga `rmdir` akan gagal; hapus bersih dengan `rm -rf`. |
| `docs/brains/design/*-design.md`, `docs/brains/plan/*-plan.md` | Dipindahkan (`mv`) dari root working tree utama ke `.worktree/rebrand-dolphin-hud/docs/brains/` | `mv` lalu `git add` & `git commit` di `.worktree` (setelah `docs/` dihapus dari `.gitignore`) | Memastikan dokumen perencanaan ikut ter-commit di branch fitur dan tidak menimbulkan konflik *untracked file would be overwritten by merge* saat fast-forward merge ke `main`. |

### B. Rename & Modify — Fondasi Workspace, Manifest, & Root Config
| Jalur Lama | Jalur Baru | Tanggung Jawab |
|---|---|---|
| `Cargo.toml` | `Cargo.toml` (Modify) | Ganti 10 `members` ke `crates/dolphin-hud-*`, reset `workspace.package.version = "0.1.0"`. |
| `Cargo.lock` | `Cargo.lock` (Regenerate) | Diperbarui otomatis oleh `cargo metadata` / `cargo test` pasca-rename 10 crate & versi `0.1.0`. |
| `.gitignore` | `.gitignore` (Modify) | Hapus `docs/` (agar `docs/brains/` bisa di-commit), ganti `fpshud_test` → `dolphin_hud_test`, `VkLayer_FPSHUD_overlay.json` → `VkLayer_dolphin_hud_overlay.json`, hapus entri `.superpowers/` & `.worktrees/`. |
| `LICENSE` | `LICENSE` (Modify) | Ubah `Copyright (c) 2026 FPSHUD Contributors` → `Copyright (c) 2026 Dolphin HUD Contributors`. |
| `manifest/VkLayer_FPSHUD_overlay.json.in` | `manifest/VkLayer_dolphin_hud_overlay.json.in` (Rename + Modify) | `name`: `VK_LAYER_DOLPHIN_HUD_overlay`, `library_path`: `@DOLPHIN_HUD_LIB_PATH@`, `description`: `Dolphin HUD Minimalist Performance Overlay Layer`, `enable_environment`: `{"DOLPHIN_HUD": "1"}`, `disable_environment`: `{"DISABLE_DOLPHIN_HUD": "1"}`. |
| `manifest/libfpshud.version` | `manifest/libdolphin_hud.version` (Rename) | Konten tepat 8 simbol global C-ABI dipertahankan identik (`vkNegotiateLoaderLayerInterfaceVersion`, `vkGetInstanceProcAddr`, `vkGetDeviceProcAddr`, `glXSwapBuffers`, `glXGetProcAddress`, `glXGetProcAddressARB`, `eglSwapBuffers`, `eglGetProcAddress`). |

### C. Rename & Modify — 10 Workspace Crates (Kode & Unit/Integration Tests)
| Direktori Lama | Direktori Baru | Cakupan Perubahan Inti |
|---|---|---|
| `crates/fpshud-core/` | `crates/dolphin-hud-core/` | `Cargo.toml`, `src/lib.rs`, `src/config.rs` (header `# Dolphin HUD Configuration`, doc comments), `src/paths.rs` (`dolphin-hud` config & runtime dir, `DolphinHUD` media dirs termasuk mempertahankan fallback locale Indonesia `~/Video/DolphinHUD` & `~/Gambar/DolphinHUD`, fallback prefix `"DolphinHUD"`), `tests/config_compat_tests.rs`. |
| `crates/fpshud-analytics/` | `crates/dolphin-hud-analytics/` | `Cargo.toml`, `src/benchmark.rs` (`DolphinHUD_Benchmark_{stamp}.csv`), `tests/analytics_tests.rs`, seluruh import `dolphin_hud_core`. |
| `crates/fpshud-telemetry/` | `crates/dolphin-hud-telemetry/` | `Cargo.toml`, `src/lib.rs` (thread name `dhud_telemetry`), `src/snapshot.rs`, `tests/telemetry_tests.rs`, import `dolphin_hud_*`. |
| `crates/fpshud-input/` | `crates/dolphin-hud-input/` | `Cargo.toml`, `src/x11.rs` (thread name `dhud_x11`), `src/manager.rs`, `src/keycodes.rs`, `tests/input_tests.rs`. |
| `crates/fpshud-screenshot/` | `crates/dolphin-hud-screenshot/` | `Cargo.toml`, `src/writer.rs` (thread name `dhud_shot`, default prefix `"DolphinHUD"`), `tests/screenshot_tests.rs`. |
| `crates/fpshud-recorder/` | `crates/dolphin-hud-recorder/` | `Cargo.toml`, `src/lib.rs`, `src/locate.rs` (`DOLPHIN_HUD_FFMPEG_PATH`, `dolphin-hud-ffmpeg`, `~/.local/share/dolphin-hud/dolphin-hud-ffmpeg`, sanitize `DOLPHIN_HUD`/`DISABLE_DOLPHIN_HUD`/`VK_LAYER_DOLPHIN_HUD_overlay`), `src/library.rs`, `src/pacer.rs`, `src/probe.rs`, `src/player.rs` (`"Dolphin HUD Player"`, `dolphin_hud_hwdec_probe_{pid}.mp4`, thread `dhud_player`), `src/session.rs` (thread `dhud_rec`, filename `dolphin_hud_rec_{stamp}.mp4` / `_part{idx}.mp4`), `tests/{core,player,session_library,yuv}_tests.rs` (termasuk unit test baru memverifikasi fallback `<tmp_home>/.local/share/dolphin-hud/dolphin-hud-ffmpeg` dan mengabaikan `.local/lib/dolphin-hud/` maupun `.local/lib/fpshud/`). |
| `crates/fpshud-ipc/` | `crates/dolphin-hud-ipc/` | `Cargo.toml`, `src/protocol.rs` (`IPC_MAGIC = *b"DHUD"`), `src/shm.rs` (`memfd_create(c"dolphin_hud_shm", ...)`), `tests/ipc_tests.rs`. |
| `crates/fpshud-ui/` | `crates/dolphin-hud-ui/` | `Cargo.toml`, `src/cpu_dashboard.rs` (`"Dolphin HUD Settings"`), `src/toast.rs` (`"Dolphin HUD active | ..."`), `src/cpu_canvas.rs`, `src/cpu_hud.rs`, `src/state.rs`, `tests/{cpu_canvas,cpu_dashboard,ui_state}_tests.rs`. |
| `crates/fpshud-ui-bin/` | `crates/dolphin-hud-ui-bin/` | `Cargo.toml` (`[[bin]] name = "dolphin-hud-ui"`), `src/main.rs` (thread `dhud_scan`, `DISABLE_DOLPHIN_HUD`, `DOLPHIN_HUD_DISABLE_WAYLAND_OVERLAY`, dialog title `"Select Dolphin HUD Screenshot Folder"`, error prefix `"dolphin-hud-ui"`), `src/wayland_overlay.rs` (namespace `"dolphin-hud-gui"`, title `"Dolphin HUD Settings"`, `app_id` `"dolphin-hud-settings"`, `memfd` `c"dolphin-hud-wl-overlay"` & `c"dolphin-hud-wl-video"`), `src/vulkan_video.rs`, `tests/daemon_tests.rs` (`CARGO_BIN_EXE_dolphin-hud-ui`). |
| `crates/fpshud-layer/` | `crates/dolphin-hud-layer/` | `Cargo.toml` (`[lib] name = "dolphin_hud"`), `build.rs` (`../../manifest/libdolphin_hud.version`), `src/lib.rs`, `src/launcher.rs` (`dolphin-hud-ui`, tambah helper deterministik `locate_ui_binary_with(self_so_path, home_dir)` untuk testability, fallback `.local/share/dolphin-hud/dolphin-hud-ui` lalu `.local/bin/dolphin-hud-ui`, sanitize `DOLPHIN_HUD`/`DISABLE_DOLPHIN_HUD`/`VK_LAYER_DOLPHIN_HUD_overlay`), `src/runtime.rs` (`DOLPHIN_HUD`, `DISABLE_DOLPHIN_HUD`, `DOLPHIN_HUD_REC_SMOKE_SEC`, `dolphin-hud-{pid}.sock`, test dirs `dolphin_hud_test_*`), `src/opengl/{blit,glx}.rs`, `src/vulkan/{capture,hooks,swapchain}.rs`, `tests/{layer,opengl_abi,vulkan_abi}_tests.rs` (`use dolphin_hud::...`, `c"vkNonExistentDolphinHudFn"`, plus unit test fallback `<tmp_home>/.local/share/dolphin-hud/dolphin-hud-ui` dan menolak `.local/lib/dolphin-hud/` maupun `.local/lib/fpshud/`). |

### D. Modify — Installer, Skrip, CI/CD, & Dokumentasi
| Jalur | Tanggung Jawab |
|---|---|
| `install.sh` | Repo `budicuy/dolphin-hud`, URL default `dolphin-hud-linux-x86_64.tar.gz`, env `DOLPHIN_HUD_RELEASE_URL` / `DOLPHIN_HUD_RELEASE_SHA_URL`, target install **`${HOME}/.local/share/dolphin-hud`**, Vulkan layer `${HOME}/.local/share/vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json`, `sed` `@DOLPHIN_HUD_LIB_PATH@`, perbarui teks usang `GPUI-CE Daemon` → `CPU UI Daemon`. |
| `scripts/install.sh` | Target install **`${HOME}/.local/share/dolphin-hud`**, salin `libdolphin_hud.so`, `dolphin-hud-ui`, `dolphin-hud-ffmpeg`, `LICENSE.ffmpeg-gpl`, `uninstall.sh`, tulis `VkLayer_dolphin_hud_overlay.json`. |
| `scripts/uninstall.sh` | Hapus bersih `${HOME}/.local/share/dolphin-hud`, `VkLayer_dolphin_hud_overlay.json` (user & Flatpak Steam), `${XDG_CONFIG_HOME:-${HOME}/.config}/dolphin-hud`, `${HOME}/.config/dolphin-hud`, serta daftar nama eksplisit `${HOME}/.local/bin/dolphin-hud` dan `${HOME}/.local/bin/dolphin-hud-ui` (tanpa wildcard `dolphin-hud*`), plus `flatpak override --user --nofilesystem="${HOME}/.local/share/dolphin-hud" com.valvesoftware.Steam`. |
| `scripts/build_rust_release.sh` | `DOLPHIN_HUD_ZIGBUILD`, `-p dolphin-hud-layer -p dolphin-hud-ui-bin`, output `target/release/libdolphin_hud.so` & `target/release/dolphin-hud-ui`. |
| `scripts/build_bundled_ffmpeg.sh` | Output `target/release/dolphin-hud-ffmpeg`, env `DOLPHIN_HUD_REBUILD_FFMPEG`, `DOLPHIN_HUD_PACKAGE_FFMPEG_SOURCES`, tarball `dist/dolphin-hud-ffmpeg-sources.tar.gz`. |
| `scripts/package_release.sh` | `DOLPHIN_HUD_PACKAGE_FFMPEG_SOURCES=1`, `DOLPHIN_HUD_REQUIRE_FFMPEG=1`, `DOLPHIN_HUD_INSTALL_AFTER_PACKAGE`, arsip `dist/dolphin-hud-linux-x86_64.tar.gz` + `.sha256` berisi `libdolphin_hud.so`, `dolphin-hud-ui`, `dolphin-hud-ffmpeg`, `LICENSE.ffmpeg-gpl`, `VkLayer_dolphin_hud_overlay.json.in`, `uninstall.sh`. |
| `scripts/verify_rust_abi.sh` | `DOLPHIN_HUD_STRICT_GLIBC`, `DOLPHIN_HUD_REQUIRE_FFMPEG`, default artifact `libdolphin_hud.so`, `dolphin-hud-ui`, `dolphin-hud-ffmpeg`, tetap validasi tepat 8 simbol C-ABI & 0 C/C++ file & 0 banned `DT_NEEDED` & GLIBC `<= 2.35`. |
| `scripts/test_e2e_install.sh` | Verifikasi penuh siklus `install.sh` (tarball + SHA256 + penolakan tampered SHA256), `scripts/install.sh`, lokasi **`${TEST_HOME}/.local/share/dolphin-hud/`**, `VkLayer_dolphin_hud_overlay.json`, dan `uninstall.sh` hingga 0 residu. |
| `scripts/test_vulkan_headless.sh` | `VkLayer_dolphin_hud_overlay.json`, `VK_LAYER_DOLPHIN_HUD_overlay`, `DOLPHIN_HUD=1`, `libdolphin_hud.so`, `dolphin-hud-ui`. |
| `scripts/bench_overhead.sh` | `DOLPHIN_HUD=1`, `DISABLE_DOLPHIN_HUD=1`, `dolphin-hud-ui` (14 char ≤ 15 char Linux `comm`), `dolphin-hud/config.ini`. |
| `.github/workflows/ci.yml` | `DOLPHIN_HUD_STRICT_GLIBC`, cache `target/release/dolphin-hud-ffmpeg`, `DOLPHIN_HUD_RELEASE_URL` / `DOLPHIN_HUD_RELEASE_SHA_URL`, artifact `dolphin-hud-linux-x86_64`, perintah distro smoke `dolphin-hud-linux-x86_64.tar.gz` / `libdolphin_hud.so` / `dolphin-hud-ui` / `dolphin-hud-ffmpeg`. |
| `.github/workflows/release.yml` | Sama dengan `ci.yml` + attest & upload `dist/dolphin-hud-linux-x86_64.tar.gz`, `.sha256`, `dist/dolphin-hud-ffmpeg-sources.tar.gz`. |
| `README.md`, `README.id.md` | Rebrand penuh ke **Dolphin HUD**, URL `budicuy/dolphin-hud`, path `~/.local/share/dolphin-hud/`, env `DOLPHIN_HUD=1`, daftar 10 crate akurat, serta bersihkan referensi usang `GPUI-CE`, `fpshud-gpui-platform`, dan `cargo clippy -p gpui_ce_wgpu --lib -- -D warnings`. |

---

## 4. Kontrak Interface, Kamus Penamaan, & Skema Data

### Tabel Kamus Penamaan Kanonis (Clean Break — Zero Legacy Fallback)

| Kategori | Lama (`FPS_HUD_FOR_LINUX`) | Baru (`Dolphin HUD`) |
|---|---|---|
| Folder lokal & Repo GitHub | `FPS_HUD_FOR_LINUX` / `budicuy/FPS_HUD_FOR_LINUX` | `dolphin-hud` / `budicuy/dolphin-hud` |
| Versi Workspace | `0.3.0` | `0.1.0` |
| Workspace Crates (10) | `fpshud-{core,analytics,telemetry,screenshot,recorder,input,ipc,ui,ui-bin,layer}` | `dolphin-hud-{core,analytics,telemetry,screenshot,recorder,input,ipc,ui,ui-bin,layer}` |
| Rust Lib Crate (`layer`) | `fpshud` (`libfpshud.so`) | `dolphin_hud` (`libdolphin_hud.so`) |
| Binaries | `fpshud-ui`, `fpshud-ffmpeg` | `dolphin-hud-ui`, `dolphin-hud-ffmpeg` |
| Linker Version Script | `manifest/libfpshud.version` | `manifest/libdolphin_hud.version` |
| Vulkan Implicit Layer | `VK_LAYER_FPSHUD_overlay` (`VkLayer_FPSHUD_overlay.json.in`) | `VK_LAYER_DOLPHIN_HUD_overlay` (`VkLayer_dolphin_hud_overlay.json.in`) |
| Placeholder Manifest | `@FPSHUD_LIB_PATH@` | `@DOLPHIN_HUD_LIB_PATH@` |
| Runtime Env Vars | `FPS_HUD`, `DISABLE_FPS_HUD`, `FPSHUD_FFMPEG_PATH`, `FPS_HUD_REC_SMOKE_SEC`, `FPSHUD_DISABLE_WAYLAND_OVERLAY` | `DOLPHIN_HUD`, `DISABLE_DOLPHIN_HUD`, `DOLPHIN_HUD_FFMPEG_PATH`, `DOLPHIN_HUD_REC_SMOKE_SEC`, `DOLPHIN_HUD_DISABLE_WAYLAND_OVERLAY` |
| Build / CI / Install Env Vars | `FPSHUD_RELEASE_URL`, `FPSHUD_RELEASE_SHA_URL`, `FPSHUD_STRICT_GLIBC`, `FPSHUD_REQUIRE_FFMPEG`, `FPSHUD_ZIGBUILD`, `FPSHUD_REBUILD_FFMPEG`, `FPSHUD_PACKAGE_FFMPEG_SOURCES`, `FPSHUD_INSTALL_AFTER_PACKAGE` | `DOLPHIN_HUD_RELEASE_URL`, `DOLPHIN_HUD_RELEASE_SHA_URL`, `DOLPHIN_HUD_STRICT_GLIBC`, `DOLPHIN_HUD_REQUIRE_FFMPEG`, `DOLPHIN_HUD_ZIGBUILD`, `DOLPHIN_HUD_REBUILD_FFMPEG`, `DOLPHIN_HUD_PACKAGE_FFMPEG_SOURCES`, `DOLPHIN_HUD_INSTALL_AFTER_PACKAGE` |
| Direktori Instalasi | `~/.local/lib/fpshud/` | **`~/.local/share/dolphin-hud/`** |
| Config & Runtime Dir | `~/.config/fpshud/config.ini`, `$XDG_RUNTIME_DIR/fpshud`, `fpshud-{pid}.sock` | `~/.config/dolphin-hud/config.ini`, `$XDG_RUNTIME_DIR/dolphin-hud`, `dolphin-hud-{pid}.sock` |
| Default Media Dirs | `<XDG_PICTURES_DIR>/FPSHUD`, `<XDG_VIDEOS_DIR>/FPSHUD` (locale ID: `~/Gambar/FPSHUD`, `~/Video/FPSHUD`) | `<XDG_PICTURES_DIR>/DolphinHUD`, `<XDG_VIDEOS_DIR>/DolphinHUD` (locale ID dipertahankan: `~/Gambar/DolphinHUD`, `~/Video/DolphinHUD`) |
| Output File Prefixes | `FPSHUD`, `FPSHUD_Benchmark_{stamp}.csv`, `fpshud_rec_{stamp}.mp4` | `DolphinHUD`, `DolphinHUD_Benchmark_{stamp}.csv`, `dolphin_hud_rec_{stamp}.mp4` |
| IPC & Shared Memory | `IPC_MAGIC = *b"FPSH"`, `c"fpshud_shm"`, `c"fpshud-wl-overlay"`, `c"fpshud-wl-video"` | `IPC_MAGIC = *b"DHUD"`, `c"dolphin_hud_shm"`, `c"dolphin-hud-wl-overlay"`, `c"dolphin-hud-wl-video"` |
| Thread Names (≤ 15 byte Linux `comm`) | `fpshud_x11`, `fpshud_player`, `fpshud_rec`, `fpshud_shot`, `fpshud_telemetry`, `fpshud_scan` | `dhud_x11`, `dhud_player`, `dhud_rec`, `dhud_shot`, `dhud_telemetry`, `dhud_scan` |
| Wayland / Display Strings | `"FPSHUD Settings"`, `"fpshud-gui"`, `"fpshud-settings"`, `"FPSHUD Player"`, `"FPSHUD active"` | `"Dolphin HUD Settings"`, `"dolphin-hud-gui"`, `"dolphin-hud-settings"`, `"Dolphin HUD Player"`, `"Dolphin HUD active"` |
| Release Archive Assets | `fpshud-linux-x86_64.tar.gz`, `fpshud-ffmpeg-sources.tar.gz` | `dolphin-hud-linux-x86_64.tar.gz`, `dolphin-hud-ffmpeg-sources.tar.gz` |

### Kontrak Pencarian Runtime (Diperbarui ke `~/.local/share/dolphin-hud/`)
1. **`dolphin_hud::launcher::locate_ui_binary_with(self_so_path: Option<PathBuf>, home_dir: Option<PathBuf>) -> PathBuf`** (dipanggil oleh `locate_ui_binary()`):
   - Prioritas 1: Sibling `dolphin-hud-ui` di direktori `self_so_path` (`libdolphin_hud.so`).
   - Prioritas 2: `$HOME/.local/share/dolphin-hud/dolphin-hud-ui` lalu `$HOME/.local/bin/dolphin-hud-ui`.
   - Fallback terakhir: `PathBuf::from("dolphin-hud-ui")`.
2. **`dolphin_hud_recorder::locate::locate_bundled_ffmpeg_with(...) -> Option<PathBuf>`:**
   - Prioritas 1: `DOLPHIN_HUD_FFMPEG_PATH` (jika file executable).
   - Prioritas 2: Sibling `dolphin-hud-ffmpeg` pada `self_module_path` atau `current_exe_path`.
   - Prioritas 3: `$HOME/.local/share/dolphin-hud/dolphin-hud-ffmpeg`.
   - Fallback: `None` (tetap dilarang jatuh ke `ffmpeg` sistem di `PATH`).
3. **8 Simbol C-ABI Ekspor (`manifest/libdolphin_hud.version`):** Tidak berubah sama sekali — tetap tepat 8 simbol Vulkan/GLX/EGL agar kompatibilitas loader 100% terjaga.

---

## 5. Penanganan Error, Edge Case, & Keamanan

1. **Batas Panjang Nama Thread Linux (`TASK_COMM_LEN = 16`, maks 15 karakter + NUL):**
   - Seluruh nama thread baru (`dhud_x11`, `dhud_player`, `dhud_rec`, `dhud_shot`, `dhud_telemetry`, `dhud_scan`) dan nama binary UI (`dolphin-hud-ui`, 14 karakter) semuanya `<= 14` byte sehingga tidak terpotong di `/proc/<pid>/comm` dan aman untuk deteksi `ps -eo comm` di `scripts/bench_overhead.sh`.
2. **Anti-Rekursi Layer pada Subproses (Kontrak Tegas Sesuai Kode Nyata):**
   - **Sanitasi penuh (`sanitize_ui_child_env` di `launcher.rs` & `sanitize_child_env_map` di `locate.rs`):** menghapus `LD_PRELOAD` & `DOLPHIN_HUD`, menyetel `DISABLE_DOLPHIN_HUD=1`, dan menyaring `VK_LAYER_DOLPHIN_HUD_overlay` dari `VK_INSTANCE_LAYERS`.
   - **Callsite helper eksternal (`runtime.rs:713-720` `xdg-open`, `main.rs:403-430, 553-561, 1245-1265` `xdg-open`/`zenity`/`kdialog`):** cukup mengganti nama env `DISABLE_FPS_HUD` → `DISABLE_DOLPHIN_HUD` sambil mempertahankan pemanggilan `.env_remove("LD_PRELOAD")` dan `.env_remove("VK_INSTANCE_LAYERS")` eksisting tanpa mengubah perilaku subproses di luar Non-Goal.
3. **Keamanan Path & Runtime Dir (`0700`, `O_NOFOLLOW`):**
   - `get_secure_runtime_dir()` tetap menegakkan kepemilikan UID aktif, menolak symlink, dan mode `0700` pada `$XDG_RUNTIME_DIR/dolphin-hud` (fallback `/tmp/dolphin-hud-runtime-<uid>`).
   - `sanitize_filename_prefix()` tetap memblokir path traversal (`..`, `/`, `\`) dengan fallback `"DolphinHUD"`.
4. **Kebijakan `.gitignore` & `.git/info/exclude`:**
   - Menghapus `docs/` dari `.gitignore` memastikan `docs/brains/` ter-track git, sementara `.git/info/exclude` hanya berisi `.worktree/`.
5. **Build Bersih Biner `dolphin-hud-ffmpeg` (Zero Legacy Metadata):**
   - Karena biner lama `~/.local/lib/fpshud/fpshud-ffmpeg` masih menyimpan string `--prefix=/home/runner/work/FPS_HUD_FOR_LINUX/...` pada output `-version` dan `target/ffmpeg-build/` belum ada di host lokal, kita **tidak** menyalin ulang biner lama. Jalankan `./scripts/package_release.sh` (yang memanggil `./scripts/build_bundled_ffmpeg.sh`) secara bersih sehingga `target/release/dolphin-hud-ffmpeg` 100% bebas string lama sekaligus menghasilkan `dist/dolphin-hud-linux-x86_64.tar.gz` dan `.sha256` untuk gerbang `test_e2e_install.sh`. *(Bila build dilakukan sebelum rename folder lokal, cukup kompilasi ulang/pakai output di repo final `/home/budicuy/Dokumen/PROJEK/PROJEK/dolphin-hud` saat cutover instalasi lokal agar metadata `--prefix` pun menyebut `dolphin-hud`, bukan `FPS_HUD_FOR_LINUX`!)*
6. **Keamanan Data Personal Saat Cutover Lokal (Sesuai Keputusan User 1B):**
   - Menjalankan `~/.local/lib/fpshud/uninstall.sh` akan menghapus `~/.local/lib/fpshud`, `VkLayer_FPSHUD_overlay.json`, dan `~/.config/fpshud` (reset bersih sesuai pilihan 1B), dan **tidak menyentuh** `~/Video/FPSHUD/` (~8.1 GB rekaman lama user tetap utuh).
   - Pembaruan `~/.config/dolphin-launcher/config.json` (yang saat ini bermode `0600` dan memuat `steamgriddb_api_key`, dengan 3 entri `installs[*].settings.env_vars` mengandung `FPS_HUD=1`: `hsr`, `wuwa`, `zzz`) dilakukan lewat Python JSON parser: mengganti token env `FPS_HUD=1` → `DOLPHIN_HUD=1` hanya pada `settings.env_vars`, menulis file temp **di direktori yang sama** (`~/.config/dolphin-launcher/`, mencegah `EXDEV` lintas mount) dengan mode **`0600`**, lalu memindahkan secara atomik via `os.replace`.

---

## 6. Strategi Pengujian & Gerbang Verifikasi

Seluruh gerbang berikut wajib lulus 100% di `.worktree/rebrand-dolphin-hud` sebelum fase cutover dijalankan:

1. **Kompilasi & Linting Ketat:**
   - `cargo clippy --workspace --all-targets -- -D warnings` → **0 warning**.
2. **Suite Tes Unit & Integrasi Penuh (Termasuk Relokasi `.local/share/dolphin-hud/`):**
   - `cargo test --workspace` → seluruh test di 10 crate lulus **100%**, termasuk unit test baru yang memverifikasi `locate_bundled_ffmpeg_with` dan `locate_ui_binary_with` menemukan `<tmp_home>/.local/share/dolphin-hud/{dolphin-hud-ffmpeg,dolphin-hud-ui}` serta mengabaikan `.local/lib/dolphin-hud/` maupun `.local/lib/fpshud/`.
3. **Audit *Zero-Occurrence* Nama Lama (Gerbang Wajib Clean Break — Tracked & Untracked):**
   - `git grep -iE 'fpshud|fps_hud|fps-hud|fps hud|\bFPSH\b' -- ':!docs/brains/'` → **0 hasil**!
   - `find . -maxdepth 4 -not -path './.git*' -not -path './target*' -not -path './dist*' -iname '*fpshud*'` → **0 file/folder**!
   - `git status --short` → bersih (0 file untracked/sisa peninggalan nama lama).
4. **Release Build, Paket Tarball, & Verifikasi ELF ABI / Portability:**
   - `./scripts/package_release.sh` → membangun `target/release/{libdolphin_hud.so,dolphin-hud-ui,dolphin-hud-ffmpeg}`, memverifikasi via `DOLPHIN_HUD_REQUIRE_FFMPEG=1 ./scripts/verify_rust_abi.sh` (0 C/C++ files, tepat 8 simbol C-ABI, 0 banned `DT_NEEDED`, allowlist `dolphin-hud-ffmpeg`), dan menghasilkan `dist/dolphin-hud-linux-x86_64.tar.gz` + `.sha256`.
5. **Verifikasi Vulkan Hook Nyata (Headless/Local `vkcube` 120 Frame):**
   - `./scripts/test_vulkan_headless.sh` → lulus 120 frame dengan `VK_LAYER_DOLPHIN_HUD_overlay` + `DOLPHIN_HUD=1` + `dolphin-hud-ui`.
6. **Verifikasi E2E Install & Uninstall Lifecycle (Terisolasi di `TEST_HOME`, File URL Lokal):**
   - `DOLPHIN_HUD_RELEASE_URL="file://$PWD/dist/dolphin-hud-linux-x86_64.tar.gz" DOLPHIN_HUD_RELEASE_SHA_URL="file://$PWD/dist/dolphin-hud-linux-x86_64.tar.gz.sha256" ./scripts/test_e2e_install.sh` → memverifikasi `install.sh`, penolakan tampered SHA256, `scripts/install.sh` ke `${TEST_HOME}/.local/share/dolphin-hud/`, `VkLayer_dolphin_hud_overlay.json`, dan `uninstall.sh` hingga 0 residu.
7. **Verifikasi Pasca-Cutover Lokal & GitHub:**
   - Konfirmasi folder proyek `/home/budicuy/Dokumen/PROJEK/PROJEK/dolphin-hud` (0 sisa `docs/superpowers/`, `.superpowers/`, `.worktrees/`), remote `origin` → `budicuy/dolphin-hud`, `gh release list -R budicuy/dolphin-hud` hanya memproses rilis perdana `v0.1.0` (seluruh 5 release & 6 tag lama terhapus), `~/.local/share/dolphin-hud/` terpasang bersih (`dolphin-hud-ffmpeg -version` bebas `FPS_HUD_FOR_LINUX`), `~/.local/lib/fpshud` & `VkLayer_FPSHUD_overlay.json` hilang, `~/.config/dolphin-launcher/config.json` bermode `0600` dengan `DOLPHIN_HUD=1` pada `hsr`/`wuwa`/`zzz`, dan `DOLPHIN_HUD=1 vkcube --c 60` berjalan sukses.

---

## 7. Urutan Cutover Akhir (Fase 4 + Pasca-Merge) & Risiko Teknis

### Urutan Cutover Atomik (Hanya Setelah Persetujuan User Pasca-Verifikasi)
1. Pastikan tidak ada proses game/HUD aktif (`pgrep -f "fpshud|dolphin-hud"`).
2. Di `.worktree/rebrand-dolphin-hud`: catat changelog perdana `v0.1.0` (`docs/brains/changelog/changelog-v0.1.0-rebrand-dolphin-hud-08-12-26.md` + `INDEX.md`, mode `--init beta` sesuai `changelog/SKILL.md`), commit.
3. Pastikan `docs/superpowers/`, `.superpowers/`, `.worktrees/` sudah dihapus di root working tree utama (`rm -rf`) dan tidak ada duplikat untracked `docs/brains/` di root, lalu merge `feat/rebrand-dolphin-hud` ke `main` (fast-forward), hapus `.worktree/rebrand-dolphin-hud` dan branch sementara.
4. Rename folder proyek: `mv /home/budicuy/Dokumen/PROJEK/PROJEK/FPS_HUD_FOR_LINUX /home/budicuy/Dokumen/PROJEK/PROJEK/dolphin-hud`.
5. Rename repo GitHub: `gh repo rename dolphin-hud -R budicuy/FPS_HUD_FOR_LINUX --yes` dan update `git remote set-url origin https://github.com/budicuy/dolphin-hud.git` (atau SSH sesuai protokol terautentikasi di mesin).
6. Hapus seluruh 5 GitHub Releases lama (`v0.3.0`, `v0.2.1`, `v0.2.0`, `v0.1.0`, `0.0.0`) dan 6 tag lama (`0.0.0`, `latest`, `v0.1.0`, `v0.2.0`, `v0.2.1`, `v0.3.0`) baik remote maupun lokal.
7. Buat tag baru `v0.1.0` pada `HEAD` (`main`), lalu `git push origin main v0.1.0` (memicu CI `release.yml` menerbitkan `dolphin-hud-linux-x86_64.tar.gz`).
8. Jalankan `~/.local/lib/fpshud/uninstall.sh`, lalu di `/home/budicuy/Dokumen/PROJEK/PROJEK/dolphin-hud` jalankan `./scripts/install.sh` (membangun bersih `libdolphin_hud.so`, `dolphin-hud-ui`, dan `dolphin-hud-ffmpeg` dari jalur `dolphin-hud` sehingga 0 metadata `FPS_HUD_FOR_LINUX`) untuk memasang ke `~/.local/share/dolphin-hud/`.
9. Perbarui `FPS_HUD=1` → `DOLPHIN_HUD=1` di `~/.config/dolphin-launcher/config.json` secara atomik (temp file di direktori yang sama, izin `0600`), lalu jalankan smoke test `DOLPHIN_HUD=1 vkcube --c 60` menggunakan instalasi lokal baru!

### Risiko & Mitigasi
- **Risiko 1 — Remote Git menggunakan HTTPS vs SSH saat `git push`:** Cek `gh auth status` & protokol remote sebelum push agar tidak terhenti prompt kredensial.
- **Risiko 2 — `git mv` 10 direktori crate & rebutan `Cargo.lock` di shared `.worktree`:** Wave 1 (single-owner foundation) menuntaskan `git mv` 10 direktori + manifest + root `Cargo.toml` + seluruh 10 `crates/dolphin-hud-*/Cargo.toml` + `.gitignore`; Worker Wave 2 dilarang menyentuh `Cargo.lock` maupun menjalankan `cargo`; konsolidasi `Cargo.lock` & seluruh verifikasi `cargo` dijalankan di Wave 3.
- **Risiko 3 — `verify_rust_abi.sh` host GLIBC check pada Arch/CachyOS (glibc > 2.35):** Di host lokal `DOLPHIN_HUD_STRICT_GLIBC` default `0` (sesuai perilaku eksisting `verify_rust_abi.sh`), sedangkan CI Ubuntu 22.04 menegakkan `DOLPHIN_HUD_STRICT_GLIBC=1`.
- **Risiko 4 — Nama binary `dolphin-hud-ui` pada `ps -eo comm`:** Panjangnya tepat 14 karakter (`<= 15`), sehingga tidak terpotong oleh kernel Linux.
