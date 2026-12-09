use dolphin_hud_core::{
    FontChoice, FrameStats, HudConfig, HudOrientation, HudPosition, MetricType,
};
use dolphin_hud_sensors::{DiagStatus, SensorDiagnosticReport, TelemetrySnapshot};
use dolphin_hud_sys::StackString;
use dolphin_hud_ui::atlas::font_atlas_r8;
use dolphin_hud_ui::draw::{DrawList, MAX_DRAW_CMDS, MAX_INDICES, MAX_VERTICES};
use dolphin_hud_ui::toast::{MAX_TOASTS, ToastLevel, ToastQueue};
use dolphin_hud_ui::widgets::{
    NavKey, UiAction, UiInputFrame, draw_checkbox, draw_slider, draw_soft_cursor, draw_tab_bar,
};
use dolphin_hud_ui::{MENU_TAB_COUNT, RecorderUiStatus, UiState};

#[test]
fn test_atlas_has_solid_white_corner_and_hud_glyphs() {
    for font in [
        FontChoice::JetBrainsMono,
        FontChoice::Poppins,
        FontChoice::FiraCode,
    ] {
        let atlas = font_atlas_r8(font);
        assert!(atlas.width >= 256 && atlas.height >= 256);
        assert_eq!(atlas.pixels_r8.len(), (atlas.width * atlas.height) as usize);
        for y in 0..4 {
            for x in 0..4 {
                assert_eq!(atlas.pixels_r8[(y * atlas.width + x) as usize], 255);
            }
        }
        assert!(atlas.lookup('°', 18).is_some());
        assert!(atlas.lookup('●', 18).is_some());
        assert!(atlas.lookup('A', 28).is_some());
        assert!(atlas.lookup('✓', 18).is_some());
        assert!(atlas.lookup('▲', 18).is_some());
    }
}

#[test]
fn test_draw_list_overflow_clips_safely_without_panic() {
    let mut dl = DrawList::new();
    for _ in 0..10_000 {
        dl.push_rect([0.0, 0.0, 10.0, 10.0], 0xFFFF_FFFF);
    }
    assert!(dl.vertices().len() <= MAX_VERTICES);
    assert!(dl.indices().len() <= MAX_INDICES);
    assert!(dl.cmds().len() <= MAX_DRAW_CMDS);
    assert!(!dl.vertices().is_empty());
    assert!(!dl.indices().is_empty());
}

#[test]
fn test_toast_queue_fifo_and_expiration() {
    let mut q = ToastQueue::new();
    for i in 0..(MAX_TOASTS + 2) {
        q.push(
            &format!("toast-{i}"),
            ToastLevel::Info,
            1_000 + (i as u64) * 10,
            500,
        );
    }
    assert_eq!(q.len(), MAX_TOASTS);
    assert_eq!(q.active()[0].text.as_str(), "toast-2");
    q.prune_expired(1_525);
    assert!(q.len() < MAX_TOASTS);
    q.prune_expired(2_000);
    assert!(q.is_empty());
}

#[test]
fn test_widgets_and_text_emit_geometry() {
    let atlas = font_atlas_r8(FontChoice::JetBrainsMono);
    let mut dl = DrawList::new();
    dl.set_viewport(1280, 720);
    dl.set_white_uv(atlas.white_uv());

    let input = UiInputFrame {
        mouse_x: 100.0,
        mouse_y: 30.0,
        left_pressed: true,
        nav_key: Some(NavKey::Right),
        ..UiInputFrame::default()
    };

    let tab = draw_tab_bar(
        &mut dl,
        &atlas,
        [10.0, 10.0, 500.0, 32.0],
        &["Metrics", "Layout", "Hotkeys", "Capture", "Health"],
        0,
        &input,
        0xFFF8_BD38,
        0xFFFF_FFFF,
    );
    assert_eq!(tab, Some(0));

    let toggled = draw_checkbox(
        &mut dl,
        &atlas,
        [10.0, 60.0, 200.0, 24.0],
        "FPS",
        true,
        false,
        &UiInputFrame {
            mouse_x: 50.0,
            mouse_y: 70.0,
            left_pressed: true,
            ..UiInputFrame::default()
        },
        0xFFF8_BD38,
        0xFFFF_FFFF,
    );
    assert!(toggled);

    let mut nits = 200.0f32;
    let changed = draw_slider(
        &mut dl,
        &atlas,
        [10.0, 100.0, 360.0, 24.0],
        "HDR Paper-White",
        &mut nits,
        80.0,
        500.0,
        10.0,
        true,
        &UiInputFrame {
            nav_key: Some(NavKey::Right),
            ..UiInputFrame::default()
        },
        0xFFF8_BD38,
        0xFFFF_FFFF,
    );
    assert!(changed);
    assert_eq!(nits, 210.0);

    dl.push_sparkline(
        [10.0, 140.0, 160.0, 28.0],
        &[16.6, 16.7, 25.0, 16.5],
        0.0,
        33.3,
        0xFF15_CCFA,
        0xAA10_141C,
    );
    draw_soft_cursor(&mut dl, 100.0, 100.0, 0xFFF8_BD38);
    assert!(!dl.vertices().is_empty());
    assert!(!dl.cmds().is_empty());
}

#[test]
fn test_menu_five_tabs_keyboard_and_mouse_navigation() {
    let mut ui = UiState::new();
    let mut cfg = HudConfig {
        gui_open: true,
        ..HudConfig::default()
    };
    let snap = TelemetrySnapshot::empty();
    let stats = FrameStats {
        fps: 118.0,
        fps_avg: 115.0,
        fps_1pct_low: 96.0,
        fps_01pct_low: 88.0,
        frametime_ms: 8.4,
    };
    let ft_hist = [8.4f32; 32];
    let mut diag = SensorDiagnosticReport::new();
    diag.push("gpu", "GPU", DiagStatus::Ok, "NVIDIA GTX 1660 SUPER", "");
    diag.push(
        "cpu_power",
        "CPU Power",
        DiagStatus::Warn,
        "EstimatedDvfs",
        "Grant RAPL read access",
    );
    let rec = RecorderUiStatus {
        recording: true,
        elapsed_sec: 84,
        frames_written: 5040,
        frames_dropped: 0,
        active_encoder: StackString::from_str_trunc("h264_nvenc"),
        audio_fallback_warn: false,
        last_error: StackString::new(),
    };
    let viewport = [1280.0, 720.0];
    let mut dl = DrawList::new();

    // 1. Cycle all 5 tabs via Tab key and verify non-empty DrawList on every tab
    for expected_tab in 1..=MENU_TAB_COUNT {
        let act = ui.build_frame(
            &mut cfg,
            &snap,
            &stats,
            &ft_hist,
            &diag,
            &rec,
            viewport,
            &UiInputFrame {
                nav_key: Some(NavKey::Tab),
                ..UiInputFrame::default()
            },
            true,
            &mut dl,
        );
        assert_eq!(act, UiAction::None);
        assert_eq!(ui.menu.active_tab, expected_tab % MENU_TAB_COUNT);
        assert!(!dl.vertices().is_empty());
        assert!(!dl.indices().is_empty());
    }

    // Back on Tab 0 (Metrics): focus index 3 is MetricType::Fps checkbox -> press Enter to toggle
    assert_eq!(ui.menu.active_tab, 0);
    let was_fps = cfg.is_metric_enabled(MetricType::Fps);
    ui.menu.focus_idx = 3;
    ui.build_frame(
        &mut cfg,
        &snap,
        &stats,
        &ft_hist,
        &diag,
        &rec,
        viewport,
        &UiInputFrame {
            nav_key: Some(NavKey::Enter),
            ..UiInputFrame::default()
        },
        false,
        &mut dl,
    );
    assert_eq!(cfg.is_metric_enabled(MetricType::Fps), !was_fps);

    // Switch to Tab 1 (Layout) via Tab key, focus HDR Paper-White slider (index 6), press Right
    ui.build_frame(
        &mut cfg,
        &snap,
        &stats,
        &ft_hist,
        &diag,
        &rec,
        viewport,
        &UiInputFrame {
            nav_key: Some(NavKey::Tab),
            ..UiInputFrame::default()
        },
        false,
        &mut dl,
    );
    assert_eq!(ui.menu.active_tab, 1);
    ui.menu.focus_idx = 6; // HDR Paper-White (nits)
    let before_nits = cfg.paper_white_nits;
    ui.build_frame(
        &mut cfg,
        &snap,
        &stats,
        &ft_hist,
        &diag,
        &rec,
        viewport,
        &UiInputFrame {
            nav_key: Some(NavKey::Right),
            ..UiInputFrame::default()
        },
        false,
        &mut dl,
    );
    assert!(cfg.paper_white_nits > before_nits);
    assert!((80.0..=500.0).contains(&cfg.paper_white_nits));

    // Focus Save Config button (footer_focus_base = 9 on Layout tab) and press Enter
    ui.menu.focus_idx = 9;
    let save_act = ui.build_frame(
        &mut cfg,
        &snap,
        &stats,
        &ft_hist,
        &diag,
        &rec,
        viewport,
        &UiInputFrame {
            nav_key: Some(NavKey::Enter),
            ..UiInputFrame::default()
        },
        false,
        &mut dl,
    );
    assert_eq!(save_act, UiAction::SaveConfig);

    // Press Esc to close menu
    let esc_act = ui.build_frame(
        &mut cfg,
        &snap,
        &stats,
        &ft_hist,
        &diag,
        &rec,
        viewport,
        &UiInputFrame {
            nav_key: Some(NavKey::Esc),
            ..UiInputFrame::default()
        },
        false,
        &mut dl,
    );
    assert_eq!(esc_act, UiAction::CloseMenu);
    assert!(!cfg.gui_open);
}

#[test]
fn test_hud_vertical_horizontal_corners_and_toasts() {
    let mut ui = UiState::new();
    ui.push_toast("Screenshot saved", ToastLevel::Success, 1_000, 3_000);

    let mut snap = TelemetrySnapshot::empty();
    snap.gpu_available = true;
    snap.gpu_temp_c = 68.0;
    snap.gpu_load_pct = 94.0;
    snap.cpu_temp_c = 61.0;
    snap.ram_used_mb = 8192.0;
    snap.ram_total_mb = 16384.0;
    snap.render_api = StackString::from_str_trunc("VULKAN");
    snap.timestamp_ns = 2_000;

    let stats = FrameStats {
        fps: 120.0,
        fps_avg: 118.0,
        fps_1pct_low: 95.0,
        fps_01pct_low: 84.0,
        frametime_ms: 8.3,
    };
    let ft_hist = [8.3f32; 40];
    let diag = SensorDiagnosticReport::new();
    let rec = RecorderUiStatus {
        recording: true,
        elapsed_sec: 12,
        ..RecorderUiStatus::default()
    };
    let mut dl = DrawList::new();

    for pos in [
        HudPosition::TopLeft,
        HudPosition::TopRight,
        HudPosition::BottomLeft,
        HudPosition::BottomRight,
    ] {
        for ori in [HudOrientation::Vertical, HudOrientation::Horizontal] {
            let mut cfg = HudConfig {
                position: pos,
                orientation: ori,
                ..HudConfig::default()
            };
            ui.build_frame(
                &mut cfg,
                &snap,
                &stats,
                &ft_hist,
                &diag,
                &rec,
                [1920.0, 1080.0],
                &UiInputFrame::default(),
                false,
                &mut dl,
            );
            assert!(!dl.vertices().is_empty());
            assert!(!dl.indices().is_empty());
            assert!(dl.vertices().len() <= MAX_VERTICES);
            assert!(dl.indices().len() <= MAX_INDICES);
        }
    }
}
