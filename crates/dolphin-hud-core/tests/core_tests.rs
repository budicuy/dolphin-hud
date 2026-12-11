use dolphin_hud_core::config::{
    FontChoice, HudColors, HudConfig, HudOrientation, HudPosition, HudPreset, MetricType,
    RecordAudioMode, RecordCaptureMode, RecordEncoderPref, RecordResolution, RecorderConfig,
    ScreenshotQuality,
};
use dolphin_hud_core::format::{fmt_f32_1, fmt_f32_2, fmt_i32, fmt_u32};
use dolphin_hud_core::frametime::{FRAMETIME_HISTORY_LEN, FrametimeRing};
use dolphin_hud_core::ini::{
    load_config_from_path, parse_config_ini, save_config_to_path, serialize_config_ini,
};
use dolphin_hud_core::keybind::{
    KEY_F9, KEY_F11, KEY_F12, KEY_SYSRQ, Keybind, MOD_CTRL, MOD_NONE, MOD_SHIFT, evdev_key_name,
    format_keybind,
};
use dolphin_hud_core::math::{
    abs_f32, ceil_f32, clamp_f32, exp2_f32, floor_f32, log2_f32, powf_approx, round_f32, sqrt_f32,
    trunc_f32,
};
use dolphin_hud_core::paths::{
    config_file_path, pictures_dir, resolve_config_file_path, resolve_pictures_dir,
    resolve_videos_dir, videos_dir,
};
use dolphin_hud_sys::StackString;
use std::collections::HashSet;
use std::sync::Mutex;

static ENV_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn test_v010_config_compat_and_clamp() {
    let legacy = b"# Dolphin HUD Configuration\nfps=1\ncpuhybrid=1\nkey_benchmark=67\nbenchmark_duration=30\npaper_white_nits=9999\nfont_scale=0.1\n";
    let cfg = parse_config_ini(legacy);
    assert!(cfg.is_metric_enabled(MetricType::Fps));
    assert!(cfg.is_metric_enabled(MetricType::CpuAllCoreLoad));
    assert_eq!(cfg.paper_white_nits, 500.0);
    assert!((cfg.font_scale - 0.75).abs() < 0.001);

    // Extreme low/NaN/negative values must also clamp cleanly
    let extreme = b"paper_white_nits=10\nfont_scale=9.5\nbg_alpha=-2.0\nrounding=999\noffset_x=-50\n";
    let cfg2 = parse_config_ini(extreme);
    assert_eq!(cfg2.paper_white_nits, 80.0);
    assert!((cfg2.font_scale - 2.0).abs() < 0.001);
    assert_eq!(cfg2.bg_alpha, 0.0);
    assert!((cfg2.rounding - 24.0).abs() < 0.001);
    assert_eq!(cfg2.offset_x, 0);
}

#[test]
fn test_config_roundtrip_zero_alloc() {
    let mut cfg = HudConfig {
        paper_white_nits: 260.0,
        font_scale: 1.25,
        bg_alpha: 0.85,
        rounding: 8.0,
        position: HudPosition::BottomRight,
        orientation: HudOrientation::Horizontal,
        font: FontChoice::FiraCode,
        offset_x: 24,
        offset_y: 32,
        key_toggle_menu: Keybind::new(MOD_CTRL, KEY_F12),
        key_record: Keybind::new(MOD_SHIFT, KEY_F9),
        recorder: RecorderConfig {
            encoder: RecordEncoderPref::H264Nvenc,
            audio_mode: RecordAudioMode::GameAndMic,
            capture_mode: RecordCaptureMode::WithHud,
            resolution: RecordResolution::P1080,
            fps: 60,
            bitrate_kbps: 18_000,
        },
        screenshot_quality: ScreenshotQuality::High,
        colors: HudColors {
            text: 0xFFFF_EEFF,
            ..HudColors::default()
        },
        ..HudConfig::default()
    };
    cfg.set_metric_enabled(MetricType::Battery, true);
    cfg.set_metric_enabled(MetricType::NetSpeed, true);

    let mut buf = StackString::<8192>::new();
    serialize_config_ini(&cfg, &mut buf);
    assert_eq!(parse_config_ini(buf.as_bytes()), cfg);
}

#[test]
fn test_frametime_ring_percentiles_and_zero_delta_guard() {
    let mut ring = FrametimeRing::new();
    ring.push_frame_ns(1_000_000_000);
    ring.push_frame_ns(1_000_000_000); // zero delta must not produce NaN/Inf
    ring.push_frame_ns(999_000_000); // negative delta must not produce NaN/Inf
    for i in 1..=100 {
        ring.push_frame_ns(1_000_000_000 + i * 16_666_667);
    }
    let st = ring.stats();
    assert!(st.fps.is_finite() && (st.fps - 60.0).abs() < 1.5);
    assert!(st.fps_avg.is_finite() && (st.fps_avg - 60.0).abs() < 1.5);
    assert!(st.fps_1pct_low.is_finite() && st.fps_01pct_low.is_finite());
    assert!(st.frametime_ms.is_finite() && (st.frametime_ms - 16.667).abs() < 0.2);

    // Inject a 100ms stutter spike and verify 1% low / 0.1% low drop below average FPS
    ring.push_frame_ns(1_000_000_000 + 100 * 16_666_667 + 100_000_000);
    let st_spike = ring.stats();
    assert!(st_spike.fps_01pct_low < 15.0);
    assert!(st_spike.fps_1pct_low < st_spike.fps);

    let mut hist = [0.0f32; FRAMETIME_HISTORY_LEN];
    let n = ring.history(&mut hist);
    assert_eq!(n, 101);
    assert!((hist[n - 1] - 100.0).abs() < 0.5);
}

#[test]
fn test_indonesian_locale_media_dir_fallback() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path();
    std::fs::create_dir(home.join("Gambar")).expect("create Gambar");
    std::fs::create_dir(home.join("Video")).expect("create Video");

    let home_str = home.to_str().expect("utf8 path");
    let pic = resolve_pictures_dir(Some(home_str), None, None);
    let vid = resolve_videos_dir(Some(home_str), None, None);
    assert_eq!(pic.as_str(), format!("{home_str}/Gambar/DolphinHUD"));
    assert_eq!(vid.as_str(), format!("{home_str}/Video/DolphinHUD"));

    // Also verify env-based pictures_dir()/videos_dir() under lock
    {
        let _guard = ENV_LOCK.lock().unwrap();
        let prev_home = std::env::var_os("HOME");
        let prev_xdg_cfg = std::env::var_os("XDG_CONFIG_HOME");
        let prev_xdg_pic = std::env::var_os("XDG_PICTURES_DIR");
        let prev_xdg_vid = std::env::var_os("XDG_VIDEOS_DIR");

        unsafe {
            std::env::set_var("HOME", home_str);
            std::env::remove_var("XDG_CONFIG_HOME");
            std::env::remove_var("XDG_PICTURES_DIR");
            std::env::remove_var("XDG_VIDEOS_DIR");
        }

        assert_eq!(pictures_dir().as_str(), format!("{home_str}/Gambar/DolphinHUD"));
        assert_eq!(videos_dir().as_str(), format!("{home_str}/Video/DolphinHUD"));
        assert_eq!(
            config_file_path().as_str(),
            format!("{home_str}/.config/dolphin-hud/config.ini")
        );

        unsafe {
            match prev_home {
                Some(v) => std::env::set_var("HOME", v),
                None => std::env::remove_var("HOME"),
            }
            match prev_xdg_cfg {
                Some(v) => std::env::set_var("XDG_CONFIG_HOME", v),
                None => std::env::remove_var("XDG_CONFIG_HOME"),
            }
            match prev_xdg_pic {
                Some(v) => std::env::set_var("XDG_PICTURES_DIR", v),
                None => std::env::remove_var("XDG_PICTURES_DIR"),
            }
            match prev_xdg_vid {
                Some(v) => std::env::set_var("XDG_VIDEOS_DIR", v),
                None => std::env::remove_var("XDG_VIDEOS_DIR"),
            }
        }
    }
}

#[test]
fn test_31_metrics_uniqueness_and_presets() {
    assert_eq!(MetricType::COUNT, 31);
    assert_eq!(MetricType::ALL.len(), 31);

    let mut keys = HashSet::new();
    for (idx, &m) in MetricType::ALL.iter().enumerate() {
        assert_eq!(m.index(), idx);
        assert!(keys.insert(m.id_key()), "duplicate key {}", m.id_key());
        assert_eq!(MetricType::from_id_key(m.id_key()), Some(m));
        assert!(!m.display_name().is_empty());
    }
    assert_eq!(
        MetricType::from_id_key("cpuhybrid"),
        Some(MetricType::CpuAllCoreLoad)
    );
    assert_eq!(MetricType::from_id_key("nonexistent"), None);

    let mut cfg = HudConfig::default();
    cfg.apply_preset(HudPreset::Minimal);
    assert!(cfg.is_metric_enabled(MetricType::Fps));
    assert!(cfg.enabled_metric_count() <= 4);

    cfg.apply_preset(HudPreset::Compact);
    assert!(cfg.is_metric_enabled(MetricType::GpuTemp));
    assert!(cfg.is_metric_enabled(MetricType::CpuTemp));
    assert!(cfg.enabled_metric_count() > 4 && cfg.enabled_metric_count() < 31);

    cfg.apply_preset(HudPreset::Full);
    assert_eq!(cfg.enabled_metric_count(), 31);
}

#[test]
fn test_keybind_defaults_and_formatting() {
    let cfg = HudConfig::default();
    assert_eq!(cfg.key_toggle_menu, Keybind::new(MOD_NONE, KEY_F12));
    assert_eq!(cfg.key_toggle_hud, Keybind::new(MOD_NONE, KEY_F11));
    assert_eq!(cfg.key_screenshot, Keybind::new(MOD_NONE, KEY_SYSRQ));
    assert_eq!(cfg.key_record, Keybind::new(MOD_SHIFT, KEY_F9));

    assert_eq!(evdev_key_name(KEY_F12), "F12");
    assert_eq!(evdev_key_name(KEY_SYSRQ), "PrintScr");

    let mut s = StackString::<32>::new();
    format_keybind(cfg.key_record, &mut s);
    assert_eq!(s.as_str(), "Shift + F9");

    s.clear();
    format_keybind(Keybind::new(MOD_NONE, 0), &mut s);
    assert_eq!(s.as_str(), "None");
}

#[test]
fn test_nostd_math_and_format_helpers() {
    assert_eq!(floor_f32(3.7), 3.0);
    assert_eq!(floor_f32(-3.2), -4.0);
    assert_eq!(ceil_f32(3.2), 4.0);
    assert_eq!(ceil_f32(-3.7), -3.0);
    assert_eq!(trunc_f32(-3.7), -3.0);
    assert_eq!(round_f32(2.5), 3.0);
    assert_eq!(round_f32(-2.5), -3.0);
    assert_eq!(abs_f32(-42.5), 42.5);
    assert_eq!(clamp_f32(150.0, 80.0, 500.0), 150.0);
    assert_eq!(clamp_f32(f32::NAN, 80.0, 500.0), 80.0);

    // Check log2, exp2, powf_approx accuracy for PQ / gamma curves
    assert!((log2_f32(8.0) - 3.0).abs() < 1e-4);
    assert!((exp2_f32(3.0) - 8.0).abs() < 1e-4);
    assert!((powf_approx(0.5, 2.2) - 0.5_f32.powf(2.2)).abs() < 1e-3);
    assert!((powf_approx(200.0 / 10_000.0, 0.159_301_76) - (0.02_f32).powf(0.159_301_76)).abs() < 1e-3);

    let mut s = StackString::<32>::new();
    fmt_u32(&mut s, 12345);
    assert_eq!(s.as_str(), "12345");
    s.clear();
    fmt_i32(&mut s, -42);
    assert_eq!(s.as_str(), "-42");
    s.clear();
    fmt_f32_1(&mut s, 68.46);
    assert_eq!(s.as_str(), "68.5");
    s.clear();
    fmt_f32_2(&mut s, -0.05);
    assert_eq!(s.as_str(), "-0.05");
}

#[test]
fn test_atomic_save_and_load_config_disk() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cfg_path = dir.path().join("nested/dolphin-hud/config.ini");
    let cfg_path_str = cfg_path.to_str().expect("utf8");

    let cfg = HudConfig {
        paper_white_nits: 315.0,
        font: FontChoice::Poppins,
        ..HudConfig::default()
    };
    assert!(save_config_to_path(cfg_path_str, &cfg));
    assert!(cfg_path.exists());

    let loaded = load_config_from_path(cfg_path_str);
    assert_eq!(loaded, cfg);
}

#[test]
fn test_v010_legacy_recorder_and_key_dropdown_compat() {
    let v010 = b"# Dolphin HUD Configuration\n\
        gui_scale=1.25\n\
        hud_visible=1\n\
        layout=1\n\
        arrangement=1\n\
        font_family=2\n\
        bg_alpha=0.650\n\
        key_toggle_gui=0\n\
        key_toggle_hud=1\n\
        key_benchmark=2\n\
        bind_benchmark=0,67\n\
        record_resolution=1\n\
        record_fps=1\n\
        record_codec=1\n\
        record_bitrate=3\n\
        record_audio_mode=3\n\
        record_with_hud=1\n\
        metrics=fps,gputemp,cpuhybrid\n";

    let cfg = parse_config_ini(v010);
    // Legacy key_toggle_gui=0 / key_toggle_hud=1 dropdown indices must NOT unbind F12/F11
    assert_eq!(cfg.key_toggle_menu, Keybind::new(MOD_NONE, KEY_F12));
    assert_eq!(cfg.key_toggle_hud, Keybind::new(MOD_NONE, KEY_F11));
    assert_eq!(cfg.recorder.fps, 60);
    assert_eq!(cfg.recorder.encoder, RecordEncoderPref::HevcNvenc);
    assert_eq!(cfg.recorder.bitrate_kbps, 25_000);
    assert_eq!(cfg.recorder.resolution, RecordResolution::P1080);
    assert_eq!(cfg.recorder.audio_mode, RecordAudioMode::GameAndMic);
    assert_eq!(cfg.recorder.capture_mode, RecordCaptureMode::WithHud);
    assert!(cfg.is_metric_enabled(MetricType::Fps));
    assert!(cfg.is_metric_enabled(MetricType::GpuTemp));
    assert!(cfg.is_metric_enabled(MetricType::CpuAllCoreLoad));
    assert!(!cfg.is_metric_enabled(MetricType::Ram));

    // Also verify all legacy enum mappings for record_fps, record_bitrate, and record_codec=0
    let v010_b = b"record_fps=0\nrecord_bitrate=5\nrecord_codec=0\n";
    let cfg_b = parse_config_ini(v010_b);
    assert_eq!(cfg_b.recorder.fps, 30);
    assert_eq!(cfg_b.recorder.bitrate_kbps, 60_000);
    assert_eq!(cfg_b.recorder.encoder, RecordEncoderPref::Auto);

    let v010_c = b"record_fps=2\nrecord_bitrate=1\n";
    let cfg_c = parse_config_ini(v010_c);
    assert_eq!(cfg_c.recorder.fps, 120);
    assert_eq!(cfg_c.recorder.bitrate_kbps, 8_000);
}

#[test]
fn test_math_edge_cases_and_relative_xdg_ignored() {
    // exp2_f32 in [127.5, 128.0) must be finite and accurate
    let x = 127.75f32;
    let y = exp2_f32(x);
    let expected = 2.0_f32.powf(x);
    assert!(y.is_finite());
    assert!(((y - expected) / expected).abs() < 1e-5);

    // round_f32 near 0.5 boundary (0.49999997 must round to 0.0, not 1.0)
    assert_eq!(round_f32(0.49999997), 0.0);
    assert_eq!(round_f32(-0.49999997), 0.0);

    // sqrt_f32 on subnormal positive f32
    let sub = f32::from_bits(1);
    let s = sqrt_f32(sub);
    let s_expected = sub.sqrt();
    assert!(s.is_finite() && s > 0.0);
    assert!(((s - s_expected) / s_expected).abs() < 1e-5);

    // Relative XDG_* paths must be ignored per XDG Base Directory spec
    let cfg_p = resolve_config_file_path(Some("/home/tester"), Some("relative/config"));
    assert_eq!(cfg_p.as_str(), "/home/tester/.config/dolphin-hud/config.ini");
    let pic_p = resolve_pictures_dir(Some("/home/tester"), None, Some("relative/pics"));
    assert_eq!(pic_p.as_str(), "/home/tester/Pictures/DolphinHUD");
    let vid_p = resolve_videos_dir(Some("/home/tester"), None, Some("relative/vids"));
    assert_eq!(vid_p.as_str(), "/home/tester/Videos/DolphinHUD");
}
