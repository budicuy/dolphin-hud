//! Full 5-Tab In-Game Configurator Menu (`Metrics`, `Layout`, `Hotkeys`, `Capture`, `System Health`).

use crate::RecorderUiStatus;
use crate::atlas::FontAtlasView;
use crate::draw::DrawList;
use crate::widgets::{
    KeybindSlot, NavKey, UiAction, UiInputFrame, draw_action_button, draw_checkbox,
    draw_cycle_button, draw_keybind_row, draw_panel, draw_slider, draw_tab_bar,
};
use dolphin_hud_core::format::fmt_u32;
use dolphin_hud_core::{
    FontChoice, HudConfig, HudOrientation, HudPosition, HudPreset, MetricType, RecordAudioMode,
    RecordCaptureMode, RecordEncoderPref, RecordResolution, ScreenshotQuality, format_keybind,
    pack_rgba8,
};
use dolphin_hud_sensors::{DiagStatus, SensorDiagnosticReport};
use dolphin_hud_sys::StackString;

pub const MENU_TAB_COUNT: usize = 5;
pub const MENU_TABS: [&str; MENU_TAB_COUNT] =
    ["Metrics", "Layout", "Hotkeys", "Capture", "System Health"];

/// Persistent navigation & capture state for the 5-tab in-game menu.
#[derive(Debug, Clone)]
pub struct MenuState {
    pub active_tab: usize,
    pub focus_idx: usize,
    pub capturing_keybind: Option<KeybindSlot>,
    pub status_msg: StackString<48>,
}

impl Default for MenuState {
    fn default() -> Self {
        Self::new()
    }
}

impl MenuState {
    #[inline]
    pub const fn new() -> Self {
        Self {
            active_tab: 0,
            focus_idx: 0,
            capturing_keybind: None,
            status_msg: StackString::new(),
        }
    }

    fn tab_item_count(tab: usize) -> usize {
        match tab {
            0 => 3 + MetricType::COUNT + 2, // 3 presets + 31 metrics + Save/Reset
            1 => 9 + 2,                     // 9 layout controls + Save/Reset
            2 => 4 + 2,                     // 4 keybind rows + Save/Reset
            3 => 9 + 2,                     // 7 capture settings + 2 actions + Save/Reset
            _ => 2,                         // Health tab + Save/Reset
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_menu(
        &mut self,
        dl: &mut DrawList,
        atlas: &FontAtlasView,
        cfg: &mut HudConfig,
        diag: &SensorDiagnosticReport,
        rec_status: &RecorderUiStatus,
        viewport: [f32; 2],
        input: &UiInputFrame,
    ) -> UiAction {
        let mut action = UiAction::None;

        // Global keyboard navigation when menu is open
        match input.nav_key {
            Some(NavKey::Esc) => {
                if self.capturing_keybind.take().is_some() {
                    return UiAction::CancelKeybindCapture;
                }
                cfg.gui_open = false;
                return UiAction::CloseMenu;
            }
            Some(NavKey::Tab) => {
                self.active_tab = (self.active_tab + 1) % MENU_TAB_COUNT;
                self.focus_idx = 0;
            }
            Some(NavKey::Up) => {
                let count = Self::tab_item_count(self.active_tab);
                if count > 0 {
                    self.focus_idx = if self.focus_idx == 0 {
                        count - 1
                    } else {
                        self.focus_idx - 1
                    };
                }
            }
            Some(NavKey::Down) => {
                let count = Self::tab_item_count(self.active_tab);
                if count > 0 {
                    self.focus_idx = (self.focus_idx + 1) % count;
                }
            }
            _ => {}
        }

        let vw = viewport[0].max(640.0);
        let vh = viewport[1].max(480.0);
        let panel_w = (vw - 40.0).min(680.0);
        let panel_h = (vh - 40.0).min(540.0);
        let px = (vw - panel_w) * 0.5;
        let py = (vh - panel_h) * 0.5;

        let bg = pack_rgba8(12, 17, 28, 242);
        let border = pack_rgba8(56, 189, 248, 190);
        let accent = cfg.colors.accent;
        let text_col = cfg.colors.text;

        draw_panel(dl, [px, py, panel_w, panel_h], 8.0, bg, border);

        // Title bar
        let header_h = 36.0;
        dl.push_rect([px, py, panel_w, header_h], pack_rgba8(18, 26, 42, 245));
        dl.push_text(
            atlas,
            [px + 14.0, py + 9.0],
            17.0,
            accent,
            "DOLPHIN HUD v0.2.0",
        );

        let close_rect = [px + panel_w - 34.0, py + 6.0, 26.0, 24.0];
        if draw_action_button(
            dl,
            atlas,
            close_rect,
            "✕",
            false,
            input,
            pack_rgba8(40, 24, 34, 220),
            cfg.colors.critical,
            text_col,
        ) {
            cfg.gui_open = false;
            return UiAction::CloseMenu;
        }

        // 5-Tab bar
        let tab_rect = [px + 8.0, py + header_h + 4.0, panel_w - 16.0, 32.0];
        if let Some(clicked_tab) = draw_tab_bar(
            dl,
            atlas,
            tab_rect,
            &MENU_TABS,
            self.active_tab,
            input,
            accent,
            text_col,
        ) {
            self.active_tab = clicked_tab;
            self.focus_idx = 0;
        }

        // Content area
        let content_x = px + 14.0;
        let content_y = py + header_h + 44.0;
        let content_w = panel_w - 28.0;
        let footer_h = 42.0;
        let content_h = (panel_h - header_h - 44.0 - footer_h - 8.0).max(120.0);

        dl.push_scissor([
            content_x as i32,
            content_y as i32,
            content_w as i32,
            content_h as i32,
        ]);

        let footer_focus_base = match self.active_tab {
            0 => {
                self.draw_tab_metrics(
                    dl, atlas, cfg, [content_x, content_y, content_w, content_h], input, accent,
                    text_col,
                );
                3 + MetricType::COUNT
            }
            1 => {
                self.draw_tab_layout(
                    dl, atlas, cfg, [content_x, content_y, content_w, content_h], input, accent,
                    text_col,
                );
                9
            }
            2 => {
                if let Some(slot) = self.draw_tab_hotkeys(
                    dl, atlas, cfg, [content_x, content_y, content_w, content_h], input, accent,
                    text_col,
                ) {
                    self.capturing_keybind = Some(slot);
                    action = UiAction::StartKeybindCapture(slot);
                }
                4
            }
            3 => {
                let cap_action = self.draw_tab_capture(
                    dl, atlas, cfg, rec_status, [content_x, content_y, content_w, content_h], input,
                    accent, text_col,
                );
                if cap_action != UiAction::None {
                    action = cap_action;
                }
                9
            }
            _ => {
                self.draw_tab_health(
                    dl, atlas, cfg, diag, rec_status, [content_x, content_y, content_w, content_h],
                );
                0
            }
        };

        dl.pop_scissor();

        // Footer bar: Save Config & Reset Defaults
        let fy = py + panel_h - footer_h;
        dl.push_rect([px, fy, panel_w, 1.0], pack_rgba8(48, 66, 94, 200));

        let save_rect = [px + 14.0, fy + 8.0, 128.0, 26.0];
        if draw_action_button(
            dl,
            atlas,
            save_rect,
            "Save Config",
            self.focus_idx == footer_focus_base,
            input,
            pack_rgba8(22, 52, 76, 235),
            accent,
            text_col,
        ) {
            self.status_msg = StackString::from_str_trunc("Saved ✓");
            action = UiAction::SaveConfig;
        }

        let reset_rect = [px + 154.0, fy + 8.0, 144.0, 26.0];
        if draw_action_button(
            dl,
            atlas,
            reset_rect,
            "Reset Defaults",
            self.focus_idx == footer_focus_base + 1,
            input,
            pack_rgba8(44, 30, 36, 235),
            cfg.colors.warn,
            text_col,
        ) {
            *cfg = HudConfig::default();
            cfg.gui_open = true;
            self.status_msg = StackString::from_str_trunc("Defaults restored");
            action = UiAction::ResetConfig;
        }

        if !self.status_msg.is_empty() {
            dl.push_text(
                atlas,
                [px + panel_w - 160.0, fy + 13.0],
                14.0,
                cfg.colors.gpu,
                self.status_msg.as_str(),
            );
        }

        cfg.clamp_fields();
        action
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_tab_metrics(
        &self,
        dl: &mut DrawList,
        atlas: &FontAtlasView,
        cfg: &mut HudConfig,
        area: [f32; 4],
        input: &UiInputFrame,
        accent: u32,
        text_col: u32,
    ) {
        let [x, y, w, _] = area;
        dl.push_text(atlas, [x, y + 4.0], 15.0, accent, "Presets:");
        let presets = [
            ("Minimal", HudPreset::Minimal),
            ("Compact", HudPreset::Compact),
            ("Full", HudPreset::Full),
        ];
        for (i, &(label, preset)) in presets.iter().enumerate() {
            let br = [x + 84.0 + (i as f32) * 102.0, y, 94.0, 24.0];
            if draw_action_button(
                dl,
                atlas,
                br,
                label,
                self.focus_idx == i,
                input,
                pack_rgba8(22, 32, 48, 230),
                accent,
                text_col,
            ) {
                cfg.apply_preset(preset);
            }
        }

        let grid_y = y + 34.0;
        let col_w = w * 0.5 - 6.0;
        let row_h = 22.0;

        for (i, &metric) in MetricType::ALL.iter().enumerate() {
            let col = i % 2;
            let row = i / 2;
            let rx = x + (col as f32) * (col_w + 12.0);
            let ry = grid_y + (row as f32) * row_h;
            let checked = cfg.is_metric_enabled(metric);
            if draw_checkbox(
                dl,
                atlas,
                [rx, ry, col_w, row_h],
                metric.display_name(),
                checked,
                self.focus_idx == 3 + i,
                input,
                accent,
                text_col,
            ) {
                cfg.toggle_metric(metric);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_tab_layout(
        &self,
        dl: &mut DrawList,
        atlas: &FontAtlasView,
        cfg: &mut HudConfig,
        area: [f32; 4],
        input: &UiInputFrame,
        accent: u32,
        text_col: u32,
    ) {
        let [x, y, w, _] = area;
        let row_h = 30.0;
        let mut r = 0usize;

        // 0: Position
        let pos_dir = draw_cycle_button(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Position",
            cfg.position.as_str(),
            self.focus_idx == r,
            input,
            accent,
            text_col,
        );
        if pos_dir != 0 {
            let next = (cfg.position.as_i32() + i32::from(pos_dir)).rem_euclid(4);
            cfg.position = HudPosition::from_i32(next);
        }
        r += 1;

        // 1: Orientation
        let ori_dir = draw_cycle_button(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Orientation",
            cfg.orientation.as_str(),
            self.focus_idx == r,
            input,
            accent,
            text_col,
        );
        if ori_dir != 0 {
            let next = (cfg.orientation.as_i32() + i32::from(ori_dir)).rem_euclid(2);
            cfg.orientation = HudOrientation::from_i32(next);
        }
        r += 1;

        // 2: Font
        let font_dir = draw_cycle_button(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Font Family",
            cfg.font.as_str(),
            self.focus_idx == r,
            input,
            accent,
            text_col,
        );
        if font_dir != 0 {
            let next = (cfg.font.as_i32() + i32::from(font_dir)).rem_euclid(3);
            cfg.font = FontChoice::from_i32(next);
        }
        r += 1;

        // 3: Font Scale
        let _ = draw_slider(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Font Scale",
            &mut cfg.font_scale,
            HudConfig::MIN_FONT_SCALE,
            HudConfig::MAX_FONT_SCALE,
            0.05,
            self.focus_idx == r,
            input,
            accent,
            text_col,
        );
        r += 1;

        // 4: Background Alpha
        let _ = draw_slider(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Background Alpha",
            &mut cfg.bg_alpha,
            HudConfig::MIN_BG_ALPHA,
            HudConfig::MAX_BG_ALPHA,
            0.05,
            self.focus_idx == r,
            input,
            accent,
            text_col,
        );
        r += 1;

        // 5: Corner Rounding
        let _ = draw_slider(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Corner Rounding",
            &mut cfg.rounding,
            HudConfig::MIN_ROUNDING,
            HudConfig::MAX_ROUNDING,
            1.0,
            self.focus_idx == r,
            input,
            accent,
            text_col,
        );
        r += 1;

        // 6: HDR Paper-White (nits)
        let _ = draw_slider(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "HDR Paper-White (nits)",
            &mut cfg.paper_white_nits,
            HudConfig::MIN_PAPER_WHITE_NITS,
            HudConfig::MAX_PAPER_WHITE_NITS,
            10.0,
            self.focus_idx == r,
            input,
            accent,
            text_col,
        );
        r += 1;

        // 7: Offset X
        let mut ox = cfg.offset_x as f32;
        if draw_slider(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Offset X (px)",
            &mut ox,
            0.0,
            200.0,
            4.0,
            self.focus_idx == r,
            input,
            accent,
            text_col,
        ) {
            cfg.offset_x = ox as i32;
        }
        r += 1;

        // 8: Offset Y
        let mut oy = cfg.offset_y as f32;
        if draw_slider(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Offset Y (px)",
            &mut oy,
            0.0,
            200.0,
            4.0,
            self.focus_idx == r,
            input,
            accent,
            text_col,
        ) {
            cfg.offset_y = oy as i32;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_tab_hotkeys(
        &self,
        dl: &mut DrawList,
        atlas: &FontAtlasView,
        cfg: &HudConfig,
        area: [f32; 4],
        input: &UiInputFrame,
        accent: u32,
        text_col: u32,
    ) -> Option<KeybindSlot> {
        let [x, y, w, _] = area;
        let rows = [
            ("Toggle Menu", KeybindSlot::ToggleMenu, cfg.key_toggle_menu),
            ("Toggle HUD", KeybindSlot::ToggleHud, cfg.key_toggle_hud),
            ("Take Screenshot", KeybindSlot::Screenshot, cfg.key_screenshot),
            ("Start / Stop Record", KeybindSlot::Record, cfg.key_record),
        ];

        let mut triggered = None;
        let mut buf = StackString::<32>::new();
        for (i, &(label, slot, kb)) in rows.iter().enumerate() {
            buf.clear();
            format_keybind(kb, &mut buf);
            let capturing = self.capturing_keybind == Some(slot);
            if draw_keybind_row(
                dl,
                atlas,
                [x, y + (i as f32) * 36.0, w, 30.0],
                label,
                buf.as_str(),
                capturing,
                self.focus_idx == i,
                input,
                accent,
                text_col,
            ) {
                triggered = Some(slot);
            }
        }
        triggered
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_tab_capture(
        &self,
        dl: &mut DrawList,
        atlas: &FontAtlasView,
        cfg: &mut HudConfig,
        rec_status: &RecorderUiStatus,
        area: [f32; 4],
        input: &UiInputFrame,
        accent: u32,
        text_col: u32,
    ) -> UiAction {
        let [x, y, w, _] = area;
        let row_h = 30.0;
        let mut r = 0usize;

        // 0: Encoder
        let enc_dir = draw_cycle_button(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Video Encoder",
            cfg.recorder.encoder.as_str(),
            self.focus_idx == r,
            input,
            accent,
            text_col,
        );
        if enc_dir != 0 {
            let next = (cfg.recorder.encoder.as_i32() + i32::from(enc_dir)).rem_euclid(6);
            cfg.recorder.encoder = RecordEncoderPref::from_i32(next);
        }
        r += 1;

        // 1: Audio Mode
        let aud_dir = draw_cycle_button(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Audio Source",
            cfg.recorder.audio_mode.as_str(),
            self.focus_idx == r,
            input,
            accent,
            text_col,
        );
        if aud_dir != 0 {
            let next = (cfg.recorder.audio_mode.as_i32() + i32::from(aud_dir)).rem_euclid(4);
            cfg.recorder.audio_mode = RecordAudioMode::from_i32(next);
        }
        r += 1;

        // 2: Capture Mode
        let cap_dir = draw_cycle_button(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Capture Mode",
            cfg.recorder.capture_mode.as_str(),
            self.focus_idx == r,
            input,
            accent,
            text_col,
        );
        if cap_dir != 0 {
            let next = (cfg.recorder.capture_mode.as_i32() + i32::from(cap_dir)).rem_euclid(2);
            cfg.recorder.capture_mode = RecordCaptureMode::from_i32(next);
        }
        r += 1;

        // 3: Resolution
        let res_dir = draw_cycle_button(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Resolution",
            cfg.recorder.resolution.as_str(),
            self.focus_idx == r,
            input,
            accent,
            text_col,
        );
        if res_dir != 0 {
            let next = (cfg.recorder.resolution.as_i32() + i32::from(res_dir)).rem_euclid(3);
            cfg.recorder.resolution = RecordResolution::from_i32(next);
        }
        r += 1;

        // 4: Record FPS
        let mut fps_str = StackString::<16>::new();
        fmt_u32(&mut fps_str, cfg.recorder.fps);
        let _ = fps_str.push_str(" FPS");
        let fps_dir = draw_cycle_button(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Target FPS",
            fps_str.as_str(),
            self.focus_idx == r,
            input,
            accent,
            text_col,
        );
        if fps_dir != 0 {
            cfg.recorder.fps = match (cfg.recorder.fps, fps_dir > 0) {
                (30, true) => 60,
                (60, true) => 120,
                (120, true) => 30,
                (120, false) => 60,
                (60, false) => 30,
                _ => 120,
            };
        }
        r += 1;

        // 5: Bitrate
        let mut br = cfg.recorder.bitrate_kbps as f32;
        if draw_slider(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Bitrate (kbps)",
            &mut br,
            4_000.0,
            60_000.0,
            2_000.0,
            self.focus_idx == r,
            input,
            accent,
            text_col,
        ) {
            cfg.recorder.bitrate_kbps = br as u32;
        }
        r += 1;

        // 6: Screenshot Quality
        let sq_dir = draw_cycle_button(
            dl,
            atlas,
            [x, y + (r as f32) * row_h, w, 26.0],
            "Screenshot Quality",
            cfg.screenshot_quality.as_str(),
            self.focus_idx == r,
            input,
            accent,
            text_col,
        );
        if sq_dir != 0 {
            let next = (cfg.screenshot_quality.as_i32() + i32::from(sq_dir)).rem_euclid(4);
            cfg.screenshot_quality = ScreenshotQuality::from_i32(next);
        }
        r += 1;

        // 7 & 8: Action buttons
        let btn_y = y + (r as f32) * row_h + 8.0;
        let mut action = UiAction::None;
        let rec_label = if rec_status.recording {
            "■ Stop Record"
        } else {
            "● Start Record"
        };
        if draw_action_button(
            dl,
            atlas,
            [x, btn_y, 180.0, 30.0],
            rec_label,
            self.focus_idx == r,
            input,
            if rec_status.recording {
                pack_rgba8(84, 24, 30, 235)
            } else {
                pack_rgba8(22, 54, 44, 235)
            },
            if rec_status.recording {
                cfg.colors.critical
            } else {
                cfg.colors.gpu
            },
            text_col,
        ) {
            action = UiAction::ToggleRecord;
        }
        r += 1;

        if draw_action_button(
            dl,
            atlas,
            [x + 194.0, btn_y, 180.0, 30.0],
            "Take Screenshot",
            self.focus_idx == r,
            input,
            pack_rgba8(24, 44, 68, 235),
            accent,
            text_col,
        ) {
            action = UiAction::TakeScreenshot;
        }

        // Error / warning banner
        let info_y = btn_y + 40.0;
        if !rec_status.last_error.is_empty() {
            dl.push_text(
                atlas,
                [x, info_y],
                13.0,
                cfg.colors.critical,
                rec_status.last_error.as_str(),
            );
        } else if rec_status.audio_fallback_warn {
            dl.push_text(
                atlas,
                [x, info_y],
                13.0,
                cfg.colors.warn,
                "Audio capture unavailable — recording video-only.",
            );
        }

        action
    }

    fn draw_tab_health(
        &self,
        dl: &mut DrawList,
        atlas: &FontAtlasView,
        cfg: &HudConfig,
        diag: &SensorDiagnosticReport,
        rec_status: &RecorderUiStatus,
        area: [f32; 4],
    ) {
        let [x, y, _, _] = area;
        let mut cy = y + 4.0;
        let row_h = 22.0;

        if diag.is_empty() {
            dl.push_text(
                atlas,
                [x, cy],
                14.0,
                cfg.colors.text,
                "No sensor diagnostics reported yet.",
            );
            cy += row_h;
        } else {
            for item in diag.items() {
                let (badge, col) = match item.status {
                    DiagStatus::Ok => ("[OK]", cfg.colors.gpu),
                    DiagStatus::Warn => ("[WARN]", cfg.colors.warn),
                    DiagStatus::Fail => ("[FAIL]", cfg.colors.critical),
                };
                dl.push_text(atlas, [x, cy], 14.0, col, badge);
                dl.push_text(atlas, [x + 62.0, cy], 14.0, cfg.colors.accent, item.label.as_str());
                dl.push_text(atlas, [x + 178.0, cy], 14.0, cfg.colors.text, item.detail.as_str());
                cy += row_h;
                if !item.hint.is_empty() {
                    dl.push_text(
                        atlas,
                        [x + 62.0, cy - 2.0],
                        12.0,
                        pack_rgba8(168, 184, 206, 230),
                        item.hint.as_str(),
                    );
                    cy += 18.0;
                }
            }
        }

        if !rec_status.last_error.is_empty() {
            cy += 6.0;
            dl.push_text(atlas, [x, cy], 14.0, cfg.colors.critical, "[REC ERR]");
            dl.push_text(
                atlas,
                [x + 84.0, cy],
                14.0,
                cfg.colors.text,
                rec_status.last_error.as_str(),
            );
        }
    }
}
