# Indeks Changelog Proyek

> Acuan cepat riwayat versi (terbaru di atas). Saat `systematic-debugging` Fase 1, pindai kolom **Area / File Utama** dan **Ringkasan** terlebih dahulu untuk menemukan versi yang menyentuh fitur bermasalah sebelum membuka file detailnya.

| Versi | Tanggal | Topik | Ringkasan | Area / File Utama | File |
|---|---|---|---|---|---|
| `v0.2.0` | 09-12-26 | `pure-rust-nostd` | Perombakan total ke single-process 100% Pure Rust `#![no_std]` tanpa `alloc` (8 crate, HUD & 5-Tab Menu in-swapchain Vulkan/OpenGL + HDR10/scRGB, 31 sensor persistent-FD + D3cold, host `ffmpeg` recorder, CLI `dolphin-hud doctor`, `latest.json`, tarball 318 KB) | Cargo.toml, shaders/, crates/dolphin-hud-{sys,core,sensors,ui,media,engine,layer,cli}/, scripts/, install.sh, .github/workflows/, README*.md | [changelog-v0.2.0-pure-rust-nostd-09-12-26.md](./changelog-v0.2.0-pure-rust-nostd-09-12-26.md) |
| `v0.1.0` | 08-12-26 | `rebrand-dolphin-hud` | Perombakan total ke Dolphin HUD (budicuy/dolphin-hud v0.1.0), 10 crate dolphin-hud-*, clean break 100%, relokasi instalasi ke ~/.local/share/dolphin-hud/ | Cargo.toml, crates/dolphin-hud-*, manifest/, install.sh, scripts/, .github/workflows/, README*.md | [changelog-v0.1.0-rebrand-dolphin-hud-08-12-26.md](./changelog-v0.1.0-rebrand-dolphin-hud-08-12-26.md) |
