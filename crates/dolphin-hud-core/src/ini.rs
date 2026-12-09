//! Zero-allocation `#![no_std]` INI parser, serializer, and atomic disk persistence.

use crate::config::{
    FontChoice, HudConfig, HudOrientation, HudPosition, MetricType, RecordAudioMode,
    RecordCaptureMode, RecordEncoderPref, RecordResolution, ScreenshotQuality, pack_rgba8,
};
use crate::format::{fmt_f32_2, fmt_f32_3, fmt_hex_u32, fmt_i32, fmt_u32};
use crate::keybind::{Keybind, normalize_mod_mask};
use crate::paths::config_file_path;
use dolphin_hud_sys::StackString;
use dolphin_hud_sys::os::{
    close_fd, mkdir_p, open_create_trunc, read_file_to_stack, rename_path, unlink_path,
    write_all_fd,
};

fn parse_bool(val: &str) -> Option<bool> {
    let t = val.trim();
    if t == "1" || t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("yes") {
        Some(true)
    } else if t == "0" || t.eq_ignore_ascii_case("false") || t.eq_ignore_ascii_case("no") {
        Some(false)
    } else {
        None
    }
}

fn parse_keybind(val: &str) -> Option<Keybind> {
    let t = val.trim();
    if let Some((mod_s, code_s)) = t.split_once(',') {
        let raw_mod = mod_s.trim().parse::<u32>().ok()?;
        let code = code_s.trim().parse::<u16>().ok()?;
        Some(Keybind::new(normalize_mod_mask(raw_mod), code))
    } else {
        let code = t.parse::<u16>().ok()?;
        Some(Keybind::new(0, code))
    }
}

fn parse_color_rgba8(val: &str) -> Option<u32> {
    let t = val.trim();
    if let Some(hex) = t.strip_prefix('#').or_else(|| t.strip_prefix("0x")) {
        if hex.len() == 8 {
            return u32::from_str_radix(hex, 16).ok();
        }
        if hex.len() == 6 {
            let rgb = u32::from_str_radix(hex, 16).ok()?;
            let r = ((rgb >> 16) & 0xFF) as u8;
            let g = ((rgb >> 8) & 0xFF) as u8;
            let b = (rgb & 0xFF) as u8;
            return Some(pack_rgba8(r, g, b, 255));
        }
    }
    if t.len() == 8 && t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return u32::from_str_radix(t, 16).ok();
    }

    let mut parts = t.split(',');
    let r = parts.next()?.trim().parse::<u8>().ok()?;
    let g = parts.next()?.trim().parse::<u8>().ok()?;
    let b = parts.next()?.trim().parse::<u8>().ok()?;
    let a = match parts.next() {
        Some(a_s) => a_s.trim().parse::<u8>().ok()?,
        None => 255,
    };
    Some(pack_rgba8(r, g, b, a))
}

/// Parses `config.ini` bytes into a `HudConfig` without heap allocations.
///
/// Preserves compatibility with `v0.1.0` keys (including `cpuhybrid`, CSV `metrics=...`,
/// individual metric flags like `fps=1`, and legacy key names), silently ignores removed
/// benchmark keys, and clamps all numeric fields to safe bounds.
pub fn parse_config_ini(bytes: &[u8]) -> HudConfig {
    let mut cfg = HudConfig::default();
    let Ok(text) = core::str::from_utf8(bytes) else {
        return cfg;
    };

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.starts_with('[')
        {
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once('=') else {
            continue;
        };
        let key = raw_key.trim();
        let val = raw_val.trim();

        match key {
            "hud_visible" => {
                if let Some(b) = parse_bool(val) {
                    cfg.hud_visible = b;
                }
            }
            "position" | "layout" => {
                if let Some(p) = HudPosition::from_str_value(val) {
                    cfg.position = p;
                }
            }
            "orientation" | "arrangement" => {
                if let Some(o) = HudOrientation::from_str_value(val) {
                    cfg.orientation = o;
                }
            }
            "offset_x" => {
                if let Ok(v) = val.parse::<i32>() {
                    cfg.offset_x = v;
                }
            }
            "offset_y" => {
                if let Ok(v) = val.parse::<i32>() {
                    cfg.offset_y = v;
                }
            }
            "font" | "font_family" => {
                if let Some(f) = FontChoice::from_str_value(val) {
                    cfg.font = f;
                }
            }
            "font_scale" | "gui_scale" => {
                if let Ok(v) = val.parse::<f32>()
                    && v.is_finite()
                {
                    cfg.font_scale = v;
                }
            }
            "bg_alpha" => {
                if let Ok(v) = val.parse::<f32>()
                    && v.is_finite()
                {
                    cfg.bg_alpha = v;
                }
            }
            "rounding" => {
                if let Ok(v) = val.parse::<f32>()
                    && v.is_finite()
                {
                    cfg.rounding = v;
                }
            }
            "paper_white_nits" => {
                if let Ok(v) = val.parse::<f32>()
                    && v.is_finite()
                {
                    cfg.paper_white_nits = v;
                }
            }
            "metrics" => {
                cfg.enabled_metrics = [false; MetricType::COUNT];
                for token in val.split(',') {
                    if let Some(m) = MetricType::from_id_key(token) {
                        cfg.set_metric_enabled(m, true);
                    }
                }
            }
            "color_text" | "text_color" => {
                if let Some(c) = parse_color_rgba8(val) {
                    cfg.colors.text = c;
                }
            }
            "color_bg" => {
                if let Some(c) = parse_color_rgba8(val) {
                    cfg.colors.bg = c;
                }
            }
            "color_accent" => {
                if let Some(c) = parse_color_rgba8(val) {
                    cfg.colors.accent = c;
                }
            }
            "color_gpu" => {
                if let Some(c) = parse_color_rgba8(val) {
                    cfg.colors.gpu = c;
                }
            }
            "color_cpu" => {
                if let Some(c) = parse_color_rgba8(val) {
                    cfg.colors.cpu = c;
                }
            }
            "color_ram" => {
                if let Some(c) = parse_color_rgba8(val) {
                    cfg.colors.ram = c;
                }
            }
            "color_fps" => {
                if let Some(c) = parse_color_rgba8(val) {
                    cfg.colors.fps = c;
                }
            }
            "color_warn" => {
                if let Some(c) = parse_color_rgba8(val) {
                    cfg.colors.warn = c;
                }
            }
            "color_critical" => {
                if let Some(c) = parse_color_rgba8(val) {
                    cfg.colors.critical = c;
                }
            }
            "key_toggle_menu" | "bind_toggle_gui" => {
                if let Some(kb) = parse_keybind(val) {
                    cfg.key_toggle_menu = kb;
                }
            }
            "key_toggle_gui" => {
                // Ignore legacy v0.1.0 dropdown indices (0..=4) when no comma is present
                let is_legacy_idx = !val.contains(',')
                    && val.parse::<u16>().is_ok_and(|n| n <= 4);
                if !is_legacy_idx
                    && let Some(kb) = parse_keybind(val)
                {
                    cfg.key_toggle_menu = kb;
                }
            }
            "bind_toggle_hud" => {
                if let Some(kb) = parse_keybind(val) {
                    cfg.key_toggle_hud = kb;
                }
            }
            "key_toggle_hud" => {
                // Ignore legacy v0.1.0 dropdown indices (0..=4) when no comma is present
                let is_legacy_idx = !val.contains(',')
                    && val.parse::<u16>().is_ok_and(|n| n <= 4);
                if !is_legacy_idx
                    && let Some(kb) = parse_keybind(val)
                {
                    cfg.key_toggle_hud = kb;
                }
            }
            "key_screenshot" | "bind_screenshot" => {
                if let Some(kb) = parse_keybind(val) {
                    cfg.key_screenshot = kb;
                }
            }
            "key_record" | "bind_record" => {
                if let Some(kb) = parse_keybind(val) {
                    cfg.key_record = kb;
                }
            }
            "record_encoder" => {
                if let Some(enc) = RecordEncoderPref::from_str_value(val) {
                    cfg.recorder.encoder = enc;
                }
            }
            "record_codec" => {
                // Legacy v0.1.0 enum: 0 = H264/Auto, 1 = HEVC
                if let Ok(n) = val.parse::<i32>() {
                    cfg.recorder.encoder = match n {
                        0 => RecordEncoderPref::Auto,
                        1 => RecordEncoderPref::HevcNvenc,
                        other => RecordEncoderPref::from_i32(other),
                    };
                } else if let Some(enc) = RecordEncoderPref::from_str_value(val) {
                    cfg.recorder.encoder = enc;
                }
            }
            "record_audio_mode" => {
                if let Some(mode) = RecordAudioMode::from_str_value(val) {
                    cfg.recorder.audio_mode = mode;
                }
            }
            "record_capture_mode" | "record_with_hud" => {
                if let Some(mode) = RecordCaptureMode::from_str_value(val) {
                    cfg.recorder.capture_mode = mode;
                }
            }
            "record_resolution" => {
                if let Some(res) = RecordResolution::from_str_value(val) {
                    cfg.recorder.resolution = res;
                }
            }
            "record_fps" => {
                if let Ok(raw) = val.parse::<u32>() {
                    cfg.recorder.fps = match raw {
                        0 => 30,
                        1 => 60,
                        2 => 120,
                        other => other,
                    };
                }
            }
            "record_bitrate" => {
                if let Ok(raw) = val.parse::<u32>() {
                    cfg.recorder.bitrate_kbps = match raw {
                        0 => 12_000,
                        1 => 8_000,
                        2 => 15_000,
                        3 => 25_000,
                        4 => 40_000,
                        5 => 60_000,
                        other => other,
                    };
                }
            }
            "record_bitrate_kbps" => {
                if let Ok(br) = val.parse::<u32>() {
                    cfg.recorder.bitrate_kbps = br;
                }
            }
            "screenshot_quality" => {
                if let Some(q) = ScreenshotQuality::from_str_value(val) {
                    cfg.screenshot_quality = q;
                }
            }
            "screenshot_capture_mode" | "screenshot_with_hud" => {
                if let Some(mode) = RecordCaptureMode::from_str_value(val) {
                    cfg.screenshot_capture_mode = mode;
                }
            }
            // Removed v0.1.0 benchmark keys: explicitly ignored without error
            "key_benchmark" | "bind_benchmark" | "benchmark_duration" => {}
            other => {
                if let Some(m) = MetricType::from_id_key(other)
                    && let Some(b) = parse_bool(val)
                {
                    cfg.set_metric_enabled(m, b);
                }
            }
        }
    }

    cfg.gui_open = false;
    cfg.clamp_fields();
    cfg
}

fn push_kv_str<const N: usize>(out: &mut StackString<N>, key: &str, val: &str) {
    let _ = out.push_str(key);
    let _ = out.push('=');
    let _ = out.push_str(val);
    let _ = out.push('\n');
}

fn push_kv_bool<const N: usize>(out: &mut StackString<N>, key: &str, val: bool) {
    push_kv_str(out, key, if val { "1" } else { "0" });
}

fn push_kv_i32<const N: usize>(out: &mut StackString<N>, key: &str, val: i32) {
    let _ = out.push_str(key);
    let _ = out.push('=');
    fmt_i32(out, val);
    let _ = out.push('\n');
}

fn push_kv_u32<const N: usize>(out: &mut StackString<N>, key: &str, val: u32) {
    let _ = out.push_str(key);
    let _ = out.push('=');
    fmt_u32(out, val);
    let _ = out.push('\n');
}

fn push_kv_f32_2<const N: usize>(out: &mut StackString<N>, key: &str, val: f32) {
    let _ = out.push_str(key);
    let _ = out.push('=');
    fmt_f32_2(out, val);
    let _ = out.push('\n');
}

fn push_kv_f32_3<const N: usize>(out: &mut StackString<N>, key: &str, val: f32) {
    let _ = out.push_str(key);
    let _ = out.push('=');
    fmt_f32_3(out, val);
    let _ = out.push('\n');
}

fn push_kv_color<const N: usize>(out: &mut StackString<N>, key: &str, rgba: u32) {
    let _ = out.push_str(key);
    let _ = out.push_str("=#");
    fmt_hex_u32(out, rgba);
    let _ = out.push('\n');
}

fn push_kv_keybind<const N: usize>(out: &mut StackString<N>, key: &str, kb: Keybind) {
    let _ = out.push_str(key);
    let _ = out.push('=');
    fmt_u32(out, kb.mod_mask as u32);
    let _ = out.push(',');
    fmt_u32(out, kb.evdev_code as u32);
    let _ = out.push('\n');
}

/// Serializes `cfg` into `out` as clean INI text with zero heap allocations.
pub fn serialize_config_ini(cfg: &HudConfig, out: &mut StackString<8192>) {
    out.clear();
    let _ = out.push_str("# Dolphin HUD v0.2.0 Configuration\n");

    push_kv_bool(out, "hud_visible", cfg.hud_visible);
    push_kv_str(out, "position", cfg.position.as_str());
    push_kv_str(out, "orientation", cfg.orientation.as_str());
    push_kv_i32(out, "offset_x", cfg.offset_x);
    push_kv_i32(out, "offset_y", cfg.offset_y);
    push_kv_str(out, "font", cfg.font.as_str());
    push_kv_f32_2(out, "font_scale", cfg.font_scale);
    push_kv_f32_3(out, "bg_alpha", cfg.bg_alpha);
    push_kv_f32_2(out, "rounding", cfg.rounding);
    push_kv_f32_2(out, "paper_white_nits", cfg.paper_white_nits);

    push_kv_color(out, "color_text", cfg.colors.text);
    push_kv_color(out, "color_bg", cfg.colors.bg);
    push_kv_color(out, "color_accent", cfg.colors.accent);
    push_kv_color(out, "color_gpu", cfg.colors.gpu);
    push_kv_color(out, "color_cpu", cfg.colors.cpu);
    push_kv_color(out, "color_ram", cfg.colors.ram);
    push_kv_color(out, "color_fps", cfg.colors.fps);
    push_kv_color(out, "color_warn", cfg.colors.warn);
    push_kv_color(out, "color_critical", cfg.colors.critical);

    push_kv_keybind(out, "key_toggle_menu", cfg.key_toggle_menu);
    push_kv_keybind(out, "key_toggle_hud", cfg.key_toggle_hud);
    push_kv_keybind(out, "key_screenshot", cfg.key_screenshot);
    push_kv_keybind(out, "key_record", cfg.key_record);

    push_kv_str(out, "record_encoder", cfg.recorder.encoder.as_str());
    push_kv_str(out, "record_audio_mode", cfg.recorder.audio_mode.as_str());
    push_kv_str(
        out,
        "record_capture_mode",
        cfg.recorder.capture_mode.as_str(),
    );
    push_kv_str(out, "record_resolution", cfg.recorder.resolution.as_str());
    push_kv_u32(out, "record_fps", cfg.recorder.fps);
    push_kv_u32(out, "record_bitrate_kbps", cfg.recorder.bitrate_kbps);

    push_kv_str(out, "screenshot_quality", cfg.screenshot_quality.as_str());
    push_kv_str(
        out,
        "screenshot_capture_mode",
        cfg.screenshot_capture_mode.as_str(),
    );

    let _ = out.push_str("metrics=");
    let mut first = true;
    for &m in MetricType::ALL {
        if cfg.is_metric_enabled(m) {
            if !first {
                let _ = out.push(',');
            }
            let _ = out.push_str(m.id_key());
            first = false;
        }
    }
    let _ = out.push('\n');
}

/// Loads `HudConfig` from an explicit file path, returning `HudConfig::default()` if missing.
pub fn load_config_from_path(path: &str) -> HudConfig {
    let mut buf = [0u8; 8192];
    let Some(n) = read_file_to_stack(path, &mut buf) else {
        return HudConfig::default();
    };
    parse_config_ini(&buf[..n])
}

/// Loads `HudConfig` from the resolved user config path (`config_file_path()`).
pub fn load_config_from_disk() -> HudConfig {
    let path = config_file_path();
    load_config_from_path(path.as_str())
}

/// Atomically writes `cfg` to `path` via `<path>.tmp` + `rename_path`, creating parent directories.
pub fn save_config_to_path(path: &str, cfg: &HudConfig) -> bool {
    if path.is_empty() {
        return false;
    }

    if let Some(slash) = path.rfind('/')
        && slash > 0
        && !mkdir_p(&path[..slash])
    {
        return false;
    }

    let mut tmp_path = StackString::<300>::new();
    if !tmp_path.push_str(path) || !tmp_path.push_str(".tmp") {
        return false;
    }

    let mut serialized = StackString::<8192>::new();
    serialize_config_ini(cfg, &mut serialized);

    let Some(fd) = open_create_trunc(tmp_path.as_str(), 0o644) else {
        return false;
    };
    let ok = write_all_fd(fd, serialized.as_bytes());
    close_fd(fd);

    if !ok {
        let _ = unlink_path(tmp_path.as_str());
        return false;
    }

    if !rename_path(tmp_path.as_str(), path) {
        let _ = unlink_path(tmp_path.as_str());
        return false;
    }
    true
}

/// Atomically saves `cfg` to the resolved user config path (`config_file_path()`).
pub fn save_config_to_disk(cfg: &HudConfig) -> bool {
    let path = config_file_path();
    save_config_to_path(path.as_str(), cfg)
}
