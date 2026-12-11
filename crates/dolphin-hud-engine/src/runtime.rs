use crate::input::{InputController, LiveX11Driver};
use dolphin_hud_core::{
    FontChoice, FrametimeRing, HudConfig, RecordCaptureMode, RecordResolution, ScreenshotQuality,
    load_config_from_disk, save_config_to_disk,
};
use dolphin_hud_media::{
    RecorderSession, RecorderUiStatus as MediaRecorderStatus, last_screenshot_status,
    spawn_screenshot_save, wait_active_screenshots,
};
use dolphin_hud_sensors::SensorHub;
use dolphin_hud_sys::os;
use dolphin_hud_sys::{FutexMutex, MmapBuf, StackString};
use dolphin_hud_ui::{
    DrawList, KeybindSlot, RecorderUiStatus as UiRecorderStatus, ToastLevel, UiAction, UiState,
};

const TOAST_SHORT_NS: u64 = 3_000_000_000;
const TOAST_LONG_NS: u64 = 5_000_000_000;

/// Returns `true` iff `val` equals `Some(b"1")`.
#[inline]
pub(crate) fn is_hud_enabled_value(val: Option<&[u8]>) -> bool {
    matches!(val, Some(b"1"))
}

/// Returns `true` iff `DOLPHIN_HUD=1`.
#[inline]
pub fn is_hud_enabled_by_env() -> bool {
    is_hud_enabled_value(os::get_env(b"DOLPHIN_HUD"))
}

/// Computes even-aligned capture dimensions for `res` given swapchain `(src_w, src_h)`.
#[inline]
pub fn compute_capture_dims(res: RecordResolution, src_w: u32, src_h: u32) -> (u32, u32) {
    let (mut w, mut h) = match res {
        RecordResolution::Native => (src_w, src_h),
        RecordResolution::P1080 => {
            if src_h <= 1080 || src_h == 0 {
                (src_w, src_h)
            } else {
                let scaled_w = ((src_w as u64) * 1080 / (src_h as u64)) as u32;
                (scaled_w.max(2), 1080)
            }
        }
        RecordResolution::P720 => {
            if src_h <= 720 || src_h == 0 {
                (src_w, src_h)
            } else {
                let scaled_w = ((src_w as u64) * 720 / (src_h as u64)) as u32;
                (scaled_w.max(2), 720)
            }
        }
    };
    // Video encoders (NVENC/VA-API/x264 NV12/YUV420) require even dimensions.
    w &= !1;
    h &= !1;
    (w.max(2), h.max(2))
}

/// Per-frame execution plan returned by [`RuntimeHub::prepare_frame`] before GPU submission.
#[derive(Clone, Copy, Debug)]
pub struct FramePlan {
    pub draw_hud: bool,
    pub font: FontChoice,
    pub paper_white_nits: f32,
    pub capture_screenshot_before: bool,
    pub capture_screenshot_after: bool,
    pub capture_record_before: bool,
    pub capture_record_after: bool,
    pub record_target_dims: (u32, u32),
    pub screenshot_quality: ScreenshotQuality,
}

impl FramePlan {
    #[inline]
    pub const fn empty() -> Self {
        Self {
            draw_hud: false,
            font: FontChoice::JetBrainsMono,
            paper_white_nits: 200.0,
            capture_screenshot_before: false,
            capture_screenshot_after: false,
            capture_record_before: false,
            capture_record_after: false,
            record_target_dims: (0, 0),
            screenshot_quality: ScreenshotQuality::Balanced,
        }
    }

    #[inline]
    pub const fn need_capture_before_hud(&self) -> bool {
        self.capture_screenshot_before || self.capture_record_before
    }

    #[inline]
    pub const fn need_capture_after_hud(&self) -> bool {
        self.capture_screenshot_after || self.capture_record_after
    }

    #[inline]
    pub const fn any_capture_active(&self) -> bool {
        self.need_capture_before_hud() || self.need_capture_after_hud()
    }
}

fn convert_recorder_status(src: &MediaRecorderStatus, last_err: &StackString<128>) -> UiRecorderStatus {
    let err = if !src.last_error.is_empty() {
        StackString::<128>::from_str_trunc(src.last_error.as_str())
    } else {
        *last_err
    };
    UiRecorderStatus {
        recording: src.recording,
        elapsed_sec: src.elapsed_sec,
        frames_written: src.frames_written,
        frames_dropped: src.frames_dropped,
        active_encoder: src.active_encoder,
        audio_fallback_warn: src.audio_fallback_warn,
        last_error: err,
    }
}

struct RuntimeState {
    cfg: HudConfig,
    frametime: FrametimeRing,
    sensors: &'static SensorHub,
    ui: UiState,
    input: InputController<LiveX11Driver>,
    recorder: Option<RecorderSession>,
    last_recorder_error: StackString<128>,
    notified_audio_fallback: bool,
    pending_screenshot: bool,
    last_shot_saved: u32,
    last_shot_failed: u32,
    capturing_slot: Option<KeybindSlot>,
    api_set: bool,
}

impl RuntimeState {
    fn init(api: &str) -> Self {
        let cfg = load_config_from_disk();
        let sensors = SensorHub::start();
        sensors.set_render_api(api);
        let shot_st = last_screenshot_status();
        Self {
            cfg,
            frametime: FrametimeRing::new(),
            sensors,
            ui: UiState::new(),
            input: InputController::init_live(),
            recorder: None,
            last_recorder_error: StackString::new(),
            notified_audio_fallback: false,
            pending_screenshot: false,
            last_shot_saved: shot_st.saved_count,
            last_shot_failed: shot_st.failed_count,
            capturing_slot: None,
            api_set: true,
        }
    }

    fn toggle_recording(&mut self, viewport_w: u32, viewport_h: u32, flip_y: bool, now_ns: u64) {
        if let Some(mut sess) = self.recorder.take() {
            sess.stop_and_join();
            self.notified_audio_fallback = false;
            self.ui
                .push_toast("Recording saved", ToastLevel::Success, now_ns, TOAST_SHORT_NS);
            return;
        }

        let (tw, th) = compute_capture_dims(self.cfg.recorder.resolution, viewport_w, viewport_h);
        match RecorderSession::start(&self.cfg.recorder, tw, th, flip_y) {
            Ok(sess) => {
                let st = sess.status();
                self.notified_audio_fallback = false;
                self.last_recorder_error.clear();
                self.recorder = Some(sess);
                if st.audio_fallback_warn {
                    self.notified_audio_fallback = true;
                    self.ui.push_toast(
                        "Audio unavailable — recording video only",
                        ToastLevel::Warn,
                        now_ns,
                        TOAST_LONG_NS,
                    );
                } else {
                    self.ui.push_toast(
                        "Recording started",
                        ToastLevel::Info,
                        now_ns,
                        TOAST_SHORT_NS,
                    );
                }
            }
            Err(err) => {
                self.last_recorder_error = err;
                self.ui
                    .push_toast(err.as_str(), ToastLevel::Error, now_ns, TOAST_LONG_NS);
            }
        }
    }
}

static RUNTIME: FutexMutex<Option<RuntimeState>> = FutexMutex::new(None);
static DRAW_LIST: FutexMutex<DrawList> = FutexMutex::new(DrawList::new());

/// Process-wide singleton coordinator shared by Vulkan and OpenGL backends.
pub struct RuntimeHub;

impl RuntimeHub {
    /// Runs one frame of input polling, frametime tracking, lock-free telemetry read, UI layout
    /// into the static [`DrawList`], and recorder/screenshot state updates. Zero heap allocations.
    pub fn prepare_frame(
        api: &str,
        viewport_w: u32,
        viewport_h: u32,
        flip_y: bool,
        x11_window: u64,
    ) -> FramePlan {
        if !is_hud_enabled_by_env() || viewport_w == 0 || viewport_h == 0 {
            return FramePlan::empty();
        }

        let now_ns = os::monotonic_ns();
        let mut guard = RUNTIME.lock();
        let state = guard.get_or_insert_with(|| RuntimeState::init(api));
        if !state.api_set {
            state.sensors.set_render_api(api);
            state.api_set = true;
        }
        if x11_window != 0 {
            state.input.set_target_window(x11_window);
        }

        // 1. Frametime ring update
        state.frametime.push_frame_ns(now_ns);
        let frame_stats = state.frametime.stats();
        let mut ft_hist = [0.0f32; 128];
        let ft_len = state.frametime.history(&mut ft_hist);

        // 2. Poll async screenshot status for completion toasts
        let shot_st = last_screenshot_status();
        if shot_st.saved_count > state.last_shot_saved {
            state.last_shot_saved = shot_st.saved_count;
            state.ui.push_toast(
                "Screenshot saved",
                ToastLevel::Success,
                now_ns,
                TOAST_SHORT_NS,
            );
        } else if shot_st.failed_count > state.last_shot_failed {
            state.last_shot_failed = shot_st.failed_count;
            state.ui.push_toast(
                "Screenshot failed",
                ToastLevel::Error,
                now_ns,
                TOAST_LONG_NS,
            );
        }

        // 3. Poll active recorder status (lock-free Seqlock)
        let mut media_rec_status = MediaRecorderStatus::new();
        let mut recorder_died_msg: Option<StackString<128>> = None;
        if let Some(ref sess) = state.recorder {
            media_rec_status = sess.status();
            if media_rec_status.audio_fallback_warn && !state.notified_audio_fallback {
                state.notified_audio_fallback = true;
                state.ui.push_toast(
                    "Audio unavailable — recording video only",
                    ToastLevel::Warn,
                    now_ns,
                    TOAST_LONG_NS,
                );
            }
            if !media_rec_status.recording {
                let msg = if !media_rec_status.last_error.is_empty() {
                    StackString::<128>::from_str_trunc(media_rec_status.last_error.as_str())
                } else {
                    StackString::from_str_trunc("Recorder stopped unexpectedly")
                };
                recorder_died_msg = Some(msg);
            }
        }
        if let Some(msg) = recorder_died_msg {
            if let Some(mut sess) = state.recorder.take() {
                sess.stop_and_join();
            }
            state.last_recorder_error = msg;
            state
                .ui
                .push_toast(msg.as_str(), ToastLevel::Error, now_ns, TOAST_LONG_NS);
            media_rec_status.recording = false;
        }

        // 4. Poll input (X11 / evdev)
        let viewport = [viewport_w as f32, viewport_h as f32];
        let (in_actions, ui_input) =
            state.input.poll_frame_at(&mut state.cfg, viewport, now_ns);

        if in_actions.cancelled_capture {
            state.capturing_slot = None;
            state.ui.menu.capturing_keybind = None;
            state.input.set_keybind_capture(false);
        } else if let Some(kb) = in_actions.captured_keybind {
            if let Some(slot) = state.capturing_slot.take() {
                match slot {
                    KeybindSlot::ToggleMenu => state.cfg.key_toggle_menu = kb,
                    KeybindSlot::ToggleHud => state.cfg.key_toggle_hud = kb,
                    KeybindSlot::Screenshot => state.cfg.key_screenshot = kb,
                    KeybindSlot::Record => state.cfg.key_record = kb,
                }
                state.ui.menu.capturing_keybind = None;
                state.ui.push_toast(
                    "Keybind updated",
                    ToastLevel::Success,
                    now_ns,
                    TOAST_SHORT_NS,
                );
            }
            state.input.set_keybind_capture(false);
        }

        if in_actions.toggle_menu {
            state.cfg.gui_open = !state.cfg.gui_open;
            if !state.cfg.gui_open {
                state.capturing_slot = None;
                state.ui.menu.capturing_keybind = None;
                state.input.set_keybind_capture(false);
            }
            state.input.sync_blocking_state(state.cfg.gui_open);
        }
        if in_actions.toggle_hud {
            state.cfg.hud_visible = !state.cfg.hud_visible;
        }
        if in_actions.take_screenshot {
            state.pending_screenshot = true;
        }
        if in_actions.toggle_record {
            state.toggle_recording(viewport_w, viewport_h, flip_y, now_ns);
        }

        // 5. Read telemetry snapshot & diagnostics lock-free (< 100 ns)
        let mut snap = state.sensors.read_snapshot();
        if snap.timestamp_ns == 0 {
            snap.timestamp_ns = now_ns;
        }
        if snap.render_api.is_empty() {
            snap.render_api = StackString::from_str_trunc(api);
        }
        let diag = state.sensors.diagnostics();
        let ui_rec_status = convert_recorder_status(&media_rec_status, &state.last_recorder_error);

        // 6. Build DrawList
        let (ui_action, has_draw_cmds) = {
            let mut dl = DRAW_LIST.lock();
            let act = state.ui.build_frame(
                &mut state.cfg,
                &snap,
                &frame_stats,
                &ft_hist[..ft_len],
                &diag,
                &ui_rec_status,
                viewport,
                &ui_input,
                &mut dl,
            );
            (act, !dl.indices().is_empty() && !dl.cmds().is_empty())
        };

        // 7. Handle UI menu actions
        match ui_action {
            UiAction::None => {}
            UiAction::SaveConfig => {
                if save_config_to_disk(&state.cfg) {
                    state.ui.push_toast(
                        "Config saved",
                        ToastLevel::Success,
                        now_ns,
                        TOAST_SHORT_NS,
                    );
                } else {
                    state.ui.push_toast(
                        "Failed to save config",
                        ToastLevel::Error,
                        now_ns,
                        TOAST_LONG_NS,
                    );
                }
            }
            UiAction::ResetConfig => {
                let keep_open = state.cfg.gui_open;
                state.cfg = HudConfig::default();
                state.cfg.gui_open = keep_open;
                state.ui.push_toast(
                    "Defaults restored",
                    ToastLevel::Info,
                    now_ns,
                    TOAST_SHORT_NS,
                );
            }
            UiAction::ToggleRecord => {
                state.toggle_recording(viewport_w, viewport_h, flip_y, now_ns);
            }
            UiAction::TakeScreenshot => {
                state.pending_screenshot = true;
            }
            UiAction::StartKeybindCapture(slot) => {
                state.capturing_slot = Some(slot);
                state.input.set_keybind_capture(true);
            }
            UiAction::CancelKeybindCapture => {
                state.capturing_slot = None;
                state.input.set_keybind_capture(false);
            }
            UiAction::CloseMenu => {
                state.cfg.gui_open = false;
                state.capturing_slot = None;
                state.input.set_keybind_capture(false);
                state.input.sync_blocking_state(false);
            }
        }

        // 8. Build capture plan (CleanGame vs WithHud)
        let take_shot = state.pending_screenshot;
        state.pending_screenshot = false;
        let is_rec = state.recorder.is_some();

        let capture_screenshot_before =
            take_shot && state.cfg.screenshot_capture_mode == RecordCaptureMode::CleanGame;
        let capture_screenshot_after =
            take_shot && state.cfg.screenshot_capture_mode == RecordCaptureMode::WithHud;
        let capture_record_before =
            is_rec && state.cfg.recorder.capture_mode == RecordCaptureMode::CleanGame;
        let capture_record_after =
            is_rec && state.cfg.recorder.capture_mode == RecordCaptureMode::WithHud;

        FramePlan {
            draw_hud: has_draw_cmds,
            font: state.cfg.font,
            paper_white_nits: state.cfg.paper_white_nits,
            capture_screenshot_before,
            capture_screenshot_after,
            capture_record_before,
            capture_record_after,
            record_target_dims: compute_capture_dims(
                state.cfg.recorder.resolution,
                viewport_w,
                viewport_h,
            ),
            screenshot_quality: state.cfg.screenshot_quality,
        }
    }

    /// Invokes `f` with a shared reference to the most recently built [`DrawList`].
    pub fn with_draw_list<R>(f: impl FnOnce(&DrawList) -> R) -> Option<R> {
        let guard = DRAW_LIST.lock();
        Some(f(&guard))
    }

    /// Delivers a captured BGRA/RGBA frame to the active recorder and/or asynchronous PNG
    /// screenshot saver (`dhud_shot`).
    #[allow(clippy::too_many_arguments)]
    pub fn deliver_captured_frame(
        pixels: &[u8],
        width: u32,
        height: u32,
        is_bgra: bool,
        flip_y_for_png: bool,
        for_screenshot: bool,
        for_record: bool,
        quality: ScreenshotQuality,
    ) {
        if width == 0 || height == 0 {
            return;
        }
        let Some(expected) = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
        else {
            return;
        };
        if pixels.len() < expected {
            return;
        }

        if for_record {
            let guard = RUNTIME.lock();
            if let Some(ref state) = *guard
                && let Some(ref sess) = state.recorder
            {
                sess.push_frame(&pixels[..expected], width, height);
            }
        }

        if for_screenshot
            && let Some(mut buf) = MmapBuf::alloc_zeroed(expected)
        {
            let dst = buf.as_mut_slice();
            if flip_y_for_png {
                let row_bytes = (width as usize) * 4;
                let h = height as usize;
                for y in 0..h {
                    let src_off = (h - 1 - y) * row_bytes;
                    let dst_off = y * row_bytes;
                    dst[dst_off..dst_off + row_bytes]
                        .copy_from_slice(&pixels[src_off..src_off + row_bytes]);
                }
            } else {
                dst.copy_from_slice(&pixels[..expected]);
            }
            spawn_screenshot_save(buf, width, height, is_bgra, quality);
        }
    }

    /// Clears a destroyed X11 surface window handle from the active `InputController` so stale
    /// X11 window IDs can never trigger a `BadWindow` protocol error.
    pub fn clear_x11_window_if_matches(window: u64) {
        if window == 0 {
            return;
        }
        let mut guard = RUNTIME.lock();
        if let Some(ref mut state) = *guard {
            state.input.clear_target_window_if_matches(window);
        }
    }

    /// Flushes and stops any active `RecorderSession`.
    ///
    /// Called ONLY when `VulkanRegistry` reports `DestroyOutcome::should_stop_recorders == true`
    /// (i.e. the last active swapchain was destroyed — Review Focus #2).
    pub fn flush_and_stop_recorders() {
        let mut guard = RUNTIME.lock();
        if let Some(ref mut state) = *guard
            && let Some(mut sess) = state.recorder.take()
        {
            sess.stop_and_join();
            state.notified_audio_fallback = false;
        }
    }

    /// Stops and joins all background threads (`dhud_rec`, `dhud_sensors`, `dhud_shot`) and drops
    /// the X11 connection cleanly when the last `VkInstance` in the process is destroyed, so the
    /// Vulkan loader can safely `dlclose(libdolphin_hud.so)` without unmapping live thread code.
    pub fn shutdown_all() {
        crate::input_filter::reset_on_shutdown();
        let state_opt = { RUNTIME.lock().take() };
        if let Some(mut state) = state_opt {
            if let Some(mut sess) = state.recorder.take() {
                sess.stop_and_join();
            }
            let sensors = state.sensors;
            drop(state);
            sensors.stop();
        }
        wait_active_screenshots(2_000);
    }
}

#[cfg(test)]
mod tests {
    use super::is_hud_enabled_value;

    #[test]
    fn test_is_hud_enabled_value() {
        assert!(is_hud_enabled_value(Some(b"1")));
        assert!(!is_hud_enabled_value(Some(b"0")));
        assert!(!is_hud_enabled_value(None));
        assert!(!is_hud_enabled_value(Some(b"")));
        assert!(!is_hud_enabled_value(Some(b"true")));
    }
}
