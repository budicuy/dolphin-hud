#![cfg_attr(not(test), no_std)]

pub mod atlas;
pub mod draw;
pub mod hud;
pub mod menu;
pub mod toast;
pub mod widgets;

pub use atlas::{FontAtlasView, GlyphMetric, font_atlas_r8};
pub use draw::{DrawCmd, DrawList, HudVertex, MAX_DRAW_CMDS, MAX_INDICES, MAX_VERTICES};
pub use menu::{MENU_TAB_COUNT, MENU_TABS, MenuState};
pub use toast::{MAX_TOASTS, ToastItem, ToastLevel, ToastQueue};
pub use widgets::{KeybindSlot, NavKey, UiAction, UiInputFrame};

use dolphin_hud_core::{FrameStats, HudConfig};
use dolphin_hud_sensors::{SensorDiagnosticReport, TelemetrySnapshot};
use dolphin_hud_sys::StackString;

/// Lightweight recorder status snapshot passed into `UiState::build_frame`.
#[derive(Clone, Copy, Debug, Default)]
pub struct RecorderUiStatus {
    pub recording: bool,
    pub elapsed_sec: u32,
    pub frames_written: u64,
    pub frames_dropped: u64,
    pub active_encoder: StackString<32>,
    pub audio_fallback_warn: bool,
    pub last_error: StackString<128>,
}

/// Top-level immediate-mode UI state driving both the HUD overlay and 5-tab in-game menu.
#[derive(Default)]
pub struct UiState {
    pub menu: MenuState,
    pub toasts: ToastQueue,
}

impl UiState {
    #[inline]
    pub const fn new() -> Self {
        Self {
            menu: MenuState::new(),
            toasts: ToastQueue::new(),
        }
    }

    pub fn push_toast(&mut self, text: &str, level: ToastLevel, now_ns: u64, duration_ns: u64) {
        self.toasts.push(text, level, now_ns, duration_ns);
    }

    /// Builds a complete frame of HUD + optional 5-tab menu + optional software cursor into `out`.
    #[allow(clippy::too_many_arguments)]
    pub fn build_frame(
        &mut self,
        cfg: &mut HudConfig,
        snap: &TelemetrySnapshot,
        frame_stats: &FrameStats,
        ft_hist: &[f32],
        diag: &SensorDiagnosticReport,
        rec_status: &RecorderUiStatus,
        viewport: [f32; 2],
        input: &UiInputFrame,
        draw_soft_cursor: bool,
        out: &mut DrawList,
    ) -> UiAction {
        out.clear();
        out.set_viewport(viewport[0] as i32, viewport[1] as i32);

        let atlas = font_atlas_r8(cfg.font);
        out.set_white_uv(atlas.white_uv());

        if snap.timestamp_ns > 0 {
            self.toasts.prune_expired(snap.timestamp_ns);
        }

        if cfg.hud_visible {
            hud::draw_hud(
                out,
                &atlas,
                cfg,
                snap,
                frame_stats,
                ft_hist,
                rec_status,
                &self.toasts,
                viewport,
            );
        }

        let mut action = UiAction::None;
        if cfg.gui_open {
            action = self
                .menu
                .draw_menu(out, &atlas, cfg, diag, rec_status, viewport, input);
            if draw_soft_cursor {
                widgets::draw_soft_cursor(out, input.mouse_x, input.mouse_y, cfg.colors.accent);
            }
        }

        action
    }
}
