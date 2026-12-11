//! 5-section live hardware & environment diagnostics for `dolphin-hud doctor [--json]`.

use dolphin_hud_core::format::fmt_u32;
use dolphin_hud_core::{config_file_path, pictures_dir, videos_dir};
use dolphin_hud_media::{is_sandboxed_env, probe_host_ffmpeg};
use dolphin_hud_sensors::{DiagStatus, SensorPoller};
use dolphin_hud_sys::evdev::EvdevHub;
use dolphin_hud_sys::{DynLib, StackString, os};

pub const VERSION_STR: &str = "0.2.0";
pub const MAX_DOCTOR_CHECKS: usize = 32;

const VK_SUCCESS: i32 = 0;
const VK_INCOMPLETE: i32 = 5;

/// Khronos `VkLayerProperties` C ABI struct (520 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
struct VkLayerProperties {
    layer_name: [u8; 256],
    spec_version: u32,
    implementation_version: u32,
    description: [u8; 256],
}

impl VkLayerProperties {
    const fn zeroed() -> Self {
        Self {
            layer_name: [0; 256],
            spec_version: 0,
            implementation_version: 0,
            description: [0; 256],
        }
    }
}

/// Outcome status of a single diagnostic check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CheckStatus {
    Ok = 0,
    Warn = 1,
    Fail = 2,
}

impl CheckStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }

    pub const fn tag(self) -> &'static str {
        match self {
            Self::Ok => "[OK]  ",
            Self::Warn => "[WARN]",
            Self::Fail => "[FAIL]",
        }
    }

    pub const fn combine(self, other: Self) -> Self {
        match (self, other) {
            (Self::Fail, _) | (_, Self::Fail) => Self::Fail,
            (Self::Warn, _) | (_, Self::Warn) => Self::Warn,
            _ => Self::Ok,
        }
    }
}

impl From<DiagStatus> for CheckStatus {
    fn from(s: DiagStatus) -> Self {
        match s {
            DiagStatus::Ok => Self::Ok,
            DiagStatus::Warn => Self::Warn,
            DiagStatus::Fail => Self::Fail,
        }
    }
}

/// Section category in `doctor` output & JSON v1 schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CheckCategory {
    Layer = 0,
    Sensors = 1,
    Input = 2,
    Media = 3,
    Config = 4,
}

impl CheckCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Layer => "layer",
            Self::Sensors => "sensors",
            Self::Input => "input",
            Self::Media => "media",
            Self::Config => "config",
        }
    }

    pub const fn header(self) -> &'static str {
        match self {
            Self::Layer => "[1/5] Layer & Graphics ABI",
            Self::Sensors => "[2/5] GPU & Hardware Sensors (Live Probe)",
            Self::Input => "[3/5] Display Server & In-Game Input",
            Self::Media => "[4/5] Host Recorder & Media Directories",
            Self::Config => "[5/5] Config & Environment",
        }
    }

    pub const ALL: &'static [CheckCategory] = &[
        Self::Layer,
        Self::Sensors,
        Self::Input,
        Self::Media,
        Self::Config,
    ];
}

/// Individual diagnostic check entry stored inline on the stack.
#[derive(Debug, Clone, Copy)]
pub struct DoctorCheck {
    pub id: StackString<32>,
    pub category: CheckCategory,
    pub status: CheckStatus,
    pub label: StackString<32>,
    pub detail: StackString<160>,
    pub hint: StackString<160>,
}

impl DoctorCheck {
    pub const fn empty() -> Self {
        Self {
            id: StackString::new(),
            category: CheckCategory::Layer,
            status: CheckStatus::Ok,
            label: StackString::new(),
            detail: StackString::new(),
            hint: StackString::new(),
        }
    }
}

/// High-level feature readiness matrix in JSON v1 schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeatureSummary {
    pub vulkan_overlay: CheckStatus,
    pub opengl_overlay: CheckStatus,
    pub sensors: CheckStatus,
    pub input: CheckStatus,
    pub screenshot: CheckStatus,
    pub recorder: CheckStatus,
}

impl FeatureSummary {
    pub const fn all_ok() -> Self {
        Self {
            vulkan_overlay: CheckStatus::Ok,
            opengl_overlay: CheckStatus::Ok,
            sensors: CheckStatus::Ok,
            input: CheckStatus::Ok,
            screenshot: CheckStatus::Ok,
            recorder: CheckStatus::Ok,
        }
    }
}

/// Complete fixed-size doctor report.
#[derive(Debug, Clone, Copy)]
pub struct DoctorReport {
    checks: [DoctorCheck; MAX_DOCTOR_CHECKS],
    len: usize,
    pub features: FeatureSummary,
}

impl Default for DoctorReport {
    fn default() -> Self {
        Self::new()
    }
}

impl DoctorReport {
    pub const fn new() -> Self {
        Self {
            checks: [DoctorCheck::empty(); MAX_DOCTOR_CHECKS],
            len: 0,
            features: FeatureSummary::all_ok(),
        }
    }

    pub fn push(
        &mut self,
        id: &str,
        category: CheckCategory,
        status: CheckStatus,
        label: &str,
        detail: &str,
        hint: &str,
    ) -> bool {
        if self.len >= MAX_DOCTOR_CHECKS {
            return false;
        }
        self.checks[self.len] = DoctorCheck {
            id: StackString::from_str_trunc(id),
            category,
            status,
            label: StackString::from_str_trunc(label),
            detail: StackString::from_str_trunc(detail),
            hint: StackString::from_str_trunc(hint),
        };
        self.len += 1;
        true
    }

    #[inline]
    pub fn checks(&self) -> &[DoctorCheck] {
        &self.checks[..self.len]
    }

    pub fn count_status(&self, status: CheckStatus) -> usize {
        let mut n = 0usize;
        for c in self.checks() {
            if c.status == status {
                n += 1;
            }
        }
        n
    }

    #[inline]
    pub fn ok_count(&self) -> usize {
        self.count_status(CheckStatus::Ok)
    }

    #[inline]
    pub fn warn_count(&self) -> usize {
        self.count_status(CheckStatus::Warn)
    }

    #[inline]
    pub fn fail_count(&self) -> usize {
        self.count_status(CheckStatus::Fail)
    }

    #[inline]
    pub fn is_ready(&self) -> bool {
        self.fail_count() == 0
    }

    /// Returns `0` if `fail == 0` (warnings allowed), `1` if any `Fail` check exists.
    #[inline]
    pub fn exit_code(&self) -> i32 {
        if self.fail_count() == 0 { 0 } else { 1 }
    }

    /// Sample report with quotes, backslashes, and newlines for JSON escaping tests.
    pub fn sample_with_quotes_and_newlines() -> Self {
        let mut r = Self::new();
        r.push(
            "vulkan_loader",
            CheckCategory::Layer,
            CheckStatus::Ok,
            "Vulkan Loader",
            "Detected \"VK_LAYER_DOLPHIN_HUD_overlay\"\npath: C:\\test",
            "",
        );
        r.push(
            "pure_wayland",
            CheckCategory::Input,
            CheckStatus::Warn,
            "Pure Wayland",
            "No readable /dev/input/event*\npermission denied",
            "Run: sudo usermod -aG input \"$USER\"",
        );
        r.features.input = CheckStatus::Warn;
        r
    }

    /// Sample report with `warns` warnings and 0 failures.
    pub fn ok_with_warns(warns: usize) -> Self {
        let mut r = Self::new();
        r.push("ok_item", CheckCategory::Layer, CheckStatus::Ok, "Layer", "ok", "");
        for _ in 0..warns {
            r.push("warn_item", CheckCategory::Sensors, CheckStatus::Warn, "Warn", "warn", "hint");
        }
        r
    }

    /// Sample report with `fails` failures.
    pub fn with_fail(fails: usize) -> Self {
        let mut r = Self::new();
        for _ in 0..fails {
            r.push("fail_item", CheckCategory::Layer, CheckStatus::Fail, "Fail", "missing", "install");
        }
        r.features.vulkan_overlay = CheckStatus::Fail;
        r
    }
}

/// Returns `true` iff colon-separated `path_env` contains `dir` (ignoring trailing `/`).
pub fn path_contains_dir(path_env: Option<&str>, dir: &str) -> bool {
    let target = dir.trim_end_matches('/');
    if target.is_empty() {
        return false;
    }
    let Some(path) = path_env else {
        return false;
    };
    for seg in path.split(':') {
        if seg.trim_end_matches('/') == target {
            return true;
        }
    }
    false
}

fn env_str(key: &[u8]) -> Option<&'static str> {
    let b = os::get_env(key)?;
    let s = core::str::from_utf8(b).ok()?;
    if s.is_empty() { None } else { Some(s) }
}

fn resolve_data_path(suffix: &str) -> StackString<256> {
    let mut out = StackString::<256>::new();
    if let Some(xdg) = env_str(b"XDG_DATA_HOME")
        && xdg.starts_with('/')
    {
        let _ = out.push_str(xdg.trim_end_matches('/'));
        let _ = out.push('/');
        let _ = out.push_str(suffix);
        return out;
    }
    if let Some(home) = env_str(b"HOME") {
        let _ = out.push_str(home.trim_end_matches('/'));
        let _ = out.push_str("/.local/share/");
        let _ = out.push_str(suffix);
        return out;
    }
    let _ = out.push_str("/usr/local/share/");
    let _ = out.push_str(suffix);
    out
}

fn probe_vulkan_loader_has_dolphin_layer() -> (bool, bool, u32) {
    // SAFETY: Lazy `dlopen("libvulkan.so.1")` to query instance layers via standard Vulkan loader ABI.
    let Some(lib) = (unsafe { DynLib::open(c"libvulkan.so.1") }) else {
        return (false, false, 0);
    };
    type PfnEnumLayers =
        unsafe extern "C" fn(count: *mut u32, props: *mut VkLayerProperties) -> i32;
    let Some(enum_layers) = (unsafe { lib.symbol::<PfnEnumLayers>(c"vkEnumerateInstanceLayerProperties") })
    else {
        return (false, false, 0);
    };

    let mut total_count = 0u32;
    let rc1 = unsafe { enum_layers(&mut total_count, core::ptr::null_mut()) };
    if rc1 != VK_SUCCESS {
        return (true, false, 0);
    }

    let mut props = [VkLayerProperties::zeroed(); 32];
    let mut fetch_count = total_count.min(32);
    let rc2 = unsafe { enum_layers(&mut fetch_count, props.as_mut_ptr()) };
    if rc2 != VK_SUCCESS && rc2 != VK_INCOMPLETE {
        return (true, false, total_count);
    }

    let target = b"VK_LAYER_DOLPHIN_HUD_overlay";
    for item in &props[..fetch_count as usize] {
        let end = item
            .layer_name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(item.layer_name.len());
        if &item.layer_name[..end] == target {
            return (true, true, total_count);
        }
    }

    (true, false, total_count)
}

fn dir_or_parent_writable(path: &str) -> bool {
    let mut cur = path.trim_end_matches('/');
    loop {
        if cur.is_empty() {
            return os::stat_is_dir("/") && os::access_w("/");
        }
        if os::stat_is_dir(cur) {
            return os::access_w(cur);
        }
        match cur.rfind('/') {
            Some(0) => return os::stat_is_dir("/") && os::access_w("/"),
            Some(slash) => cur = &cur[..slash],
            None => return false,
        }
    }
}

/// Runs all 5 live diagnostic sections and returns a complete [`DoctorReport`].
pub fn run_doctor() -> DoctorReport {
    let mut report = DoctorReport::new();

    // =========================================================================
    // [1/5] Layer & Graphics ABI
    // =========================================================================
    let lib_path = resolve_data_path("dolphin-hud/libdolphin_hud.so");
    let lib_present = os::stat_is_file(lib_path.as_str());
    let lib_status = if lib_present {
        let mut det = StackString::<160>::new();
        let _ = det.push_str(lib_path.as_str());
        let _ = det.push_str(" (no_std, 24 ABI symbols)");
        report.push("layer_library", CheckCategory::Layer, CheckStatus::Ok, "Library", det.as_str(), "");
        CheckStatus::Ok
    } else {
        let mut det = StackString::<160>::new();
        let _ = det.push_str("Missing: ");
        let _ = det.push_str(lib_path.as_str());
        report.push(
            "layer_library",
            CheckCategory::Layer,
            CheckStatus::Fail,
            "Library",
            det.as_str(),
            "Run ./scripts/install.sh to install libdolphin_hud.so",
        );
        CheckStatus::Fail
    };

    let manifest_path = resolve_data_path("vulkan/implicit_layer.d/VkLayer_dolphin_hud_overlay.json");
    let manifest_present = os::stat_is_file(manifest_path.as_str());
    let manifest_status = if manifest_present {
        report.push(
            "vulkan_manifest",
            CheckCategory::Layer,
            CheckStatus::Ok,
            "Vulkan JSON",
            manifest_path.as_str(),
            "",
        );
        CheckStatus::Ok
    } else {
        let mut det = StackString::<160>::new();
        let _ = det.push_str("Missing: ");
        let _ = det.push_str(manifest_path.as_str());
        report.push(
            "vulkan_manifest",
            CheckCategory::Layer,
            CheckStatus::Fail,
            "Vulkan JSON",
            det.as_str(),
            "Run ./scripts/install.sh to register VkLayer_dolphin_hud_overlay.json",
        );
        CheckStatus::Fail
    };

    let (vk_loaded, vk_has_layer, vk_layer_count) = probe_vulkan_loader_has_dolphin_layer();
    let vk_loader_status = if !vk_loaded {
        report.push(
            "vulkan_loader",
            CheckCategory::Layer,
            CheckStatus::Fail,
            "Vulkan Loader",
            "libvulkan.so.1 not loadable",
            "Install vulkan-icd-loader / libvulkan1 for your distro",
        );
        CheckStatus::Fail
    } else if vk_has_layer {
        report.push(
            "vulkan_loader",
            CheckCategory::Layer,
            CheckStatus::Ok,
            "Vulkan Loader",
            "VK_LAYER_DOLPHIN_HUD_overlay detected via libvulkan.so.1",
            "",
        );
        CheckStatus::Ok
    } else {
        let mut det = StackString::<160>::new();
        let _ = det.push_str("libvulkan.so.1 loaded (");
        fmt_u32(&mut det, vk_layer_count);
        let _ = det.push_str(" layers), VK_LAYER_DOLPHIN_HUD_overlay not registered");
        report.push(
            "vulkan_loader",
            CheckCategory::Layer,
            CheckStatus::Warn,
            "Vulkan Loader",
            det.as_str(),
            "Verify VkLayer_dolphin_hud_overlay.json and library_path",
        );
        CheckStatus::Warn
    };

    let opengl_status = if lib_present {
        report.push(
            "opengl_hooks",
            CheckCategory::Layer,
            CheckStatus::Ok,
            "OpenGL Hooks",
            "GLX/EGL entrypoints ready (launch with: dolphin-hud %command%)",
            "",
        );
        CheckStatus::Ok
    } else {
        report.push(
            "opengl_hooks",
            CheckCategory::Layer,
            CheckStatus::Warn,
            "OpenGL Hooks",
            "libdolphin_hud.so not installed yet",
            "Install libdolphin_hud.so to enable OpenGL overlay via dolphin-hud %command%",
        );
        CheckStatus::Warn
    };

    report.features.vulkan_overlay = lib_status.combine(manifest_status).combine(vk_loader_status);
    report.features.opengl_overlay = opengl_status;

    // =========================================================================
    // [2/5] GPU & 31 Live Sensors
    // =========================================================================
    let mut poller = SensorPoller::init();
    let _ = poller.tick_once(os::monotonic_ns());
    let sensor_diag = poller.diagnostics();
    let mut sensors_overall = CheckStatus::Ok;
    for item in sensor_diag.items() {
        let st = CheckStatus::from(item.status);
        sensors_overall = sensors_overall.combine(st);
        report.push(
            item.id.as_str(),
            CheckCategory::Sensors,
            st,
            item.label.as_str(),
            item.detail.as_str(),
            item.hint.as_str(),
        );
    }
    report.features.sensors = sensors_overall;

    // =========================================================================
    // [3/5] Display Server & In-Game Input
    // =========================================================================
    let wayland = env_str(b"WAYLAND_DISPLAY");
    let display = env_str(b"DISPLAY");
    let desktop = env_str(b"XDG_CURRENT_DESKTOP").unwrap_or("unknown");

    let mut sess_det = StackString::<160>::new();
    let sess_status = if let Some(wd) = wayland {
        let _ = sess_det.push_str("Wayland (");
        let _ = sess_det.push_str(desktop);
        let _ = sess_det.push_str(", ");
        let _ = sess_det.push_str(wd);
        let _ = sess_det.push(')');
        if let Some(d) = display {
            let _ = sess_det.push_str(" + XWayland DISPLAY=");
            let _ = sess_det.push_str(d);
        }
        CheckStatus::Ok
    } else if let Some(d) = display {
        let _ = sess_det.push_str("X11 (");
        let _ = sess_det.push_str(desktop);
        let _ = sess_det.push_str(", DISPLAY=");
        let _ = sess_det.push_str(d);
        let _ = sess_det.push(')');
        CheckStatus::Ok
    } else {
        let _ = sess_det.push_str("Headless (no WAYLAND_DISPLAY or DISPLAY)");
        CheckStatus::Warn
    };
    report.push(
        "display_session",
        CheckCategory::Input,
        sess_status,
        "Session",
        sess_det.as_str(),
        "",
    );

    // SAFETY: Lazy probe for libX11.so.6 availability.
    let has_x11 = unsafe { DynLib::open(c"libX11.so.6") }.is_some();
    let x11_status = if has_x11 {
        report.push(
            "x11_input",
            CheckCategory::Input,
            CheckStatus::Ok,
            "X11/XWayland",
            "libX11.so.6 loadable — ELF input isolation ready via `dolphin-hud %command%`",
            "",
        );
        CheckStatus::Ok
    } else {
        report.push(
            "x11_input",
            CheckCategory::Input,
            CheckStatus::Warn,
            "X11/XWayland",
            "libX11.so.6 not found — X11/XWayland input isolation unavailable",
            "Install libX11 for X11/XWayland in-game menu input isolation",
        );
        CheckStatus::Warn
    };

    let evdev_count = EvdevHub::probe_readable_count();
    let evdev_status = if evdev_count > 0 {
        let mut det = StackString::<160>::new();
        fmt_u32(&mut det, evdev_count as u32);
        let _ = det.push_str(
            " readable /dev/input/event* nodes (note: pure Wayland evdev has global focus)",
        );
        report.push(
            "pure_wayland_evdev",
            CheckCategory::Input,
            CheckStatus::Ok,
            "Pure Wayland",
            det.as_str(),
            "",
        );
        CheckStatus::Ok
    } else {
        report.push(
            "pure_wayland_evdev",
            CheckCategory::Input,
            CheckStatus::Warn,
            "Pure Wayland",
            "/dev/input/event* unreadable (not in 'input' group); pure Wayland hotkeys use global evdev",
            "Run: sudo usermod -aG input $USER && re-login (needed for native Wayland hotkeys)",
        );
        CheckStatus::Warn
    };
    report.features.input = sess_status.combine(x11_status).combine(evdev_status);

    // =========================================================================
    // [4/5] Host Recorder & Media Directories
    // =========================================================================
    let ff = probe_host_ffmpeg();
    let ff_status = if let Some(ref bin) = ff.bin_path {
        let mut det = StackString::<160>::new();
        let _ = det.push_str(bin.as_str());
        if !ff.version.is_empty() {
            let _ = det.push_str(" (version ");
            let _ = det.push_str(ff.version.as_str());
            let _ = det.push(')');
        }
        report.push("host_ffmpeg", CheckCategory::Media, CheckStatus::Ok, "Host FFmpeg", det.as_str(), "");
        CheckStatus::Ok
    } else {
        let hint = if ff.sandboxed || is_sandboxed_env() {
            "Sandbox detected — set DOLPHIN_HUD_FFMPEG_PATH to host ffmpeg or run outside sandbox"
        } else {
            "Install host ffmpeg (e.g. apt/dnf/pacman install ffmpeg) or set DOLPHIN_HUD_FFMPEG_PATH"
        };
        report.push(
            "host_ffmpeg",
            CheckCategory::Media,
            CheckStatus::Warn,
            "Host FFmpeg",
            "ffmpeg not found in DOLPHIN_HUD_FFMPEG_PATH, PATH, or /usr/bin",
            hint,
        );
        CheckStatus::Warn
    };

    let enc_status = if ff.encoders.any() {
        let mut det = StackString::<160>::new();
        let list = [
            (ff.encoders.h264_nvenc, "h264_nvenc"),
            (ff.encoders.hevc_nvenc, "hevc_nvenc"),
            (ff.encoders.h264_vaapi, "h264_vaapi"),
            (ff.encoders.h264_vulkan, "h264_vulkan"),
            (ff.encoders.libx264, "libx264"),
        ];
        let mut first = true;
        for (ok, name) in list {
            if ok {
                if !first {
                    let _ = det.push_str(", ");
                }
                let _ = det.push_str(name);
                first = false;
            }
        }
        report.push("hw_encoders", CheckCategory::Media, CheckStatus::Ok, "HW Encoders", det.as_str(), "");
        CheckStatus::Ok
    } else {
        report.push(
            "hw_encoders",
            CheckCategory::Media,
            CheckStatus::Warn,
            "HW Encoders",
            "No supported H.264/HEVC encoder detected",
            "Install ffmpeg with NVENC, VA-API, Vulkan, or libx264 support",
        );
        CheckStatus::Warn
    };

    let audio_status = if ff.pulse_socket_ready && ff.has_pulse_demuxer {
        report.push(
            "audio_source",
            CheckCategory::Media,
            CheckStatus::Ok,
            "Audio Source",
            "PipeWire-Pulse socket & ffmpeg pulse demuxer ready",
            "",
        );
        CheckStatus::Ok
    } else {
        let detail = if !ff.pulse_socket_ready {
            "PipeWire-Pulse socket unreachable (recorder falls back to video-only)"
        } else {
            "Host ffmpeg lacks 'pulse' demuxer (recorder falls back to video-only)"
        };
        report.push(
            "audio_source",
            CheckCategory::Media,
            CheckStatus::Warn,
            "Audio Source",
            detail,
            "Start pipewire-pulse / pulseaudio and ensure ffmpeg includes the pulse demuxer",
        );
        CheckStatus::Warn
    };

    let pic_dir = pictures_dir();
    let vid_dir = videos_dir();
    let pic_ok = dir_or_parent_writable(pic_dir.as_str());
    let vid_ok = dir_or_parent_writable(vid_dir.as_str());
    let media_dir_status = if pic_ok && vid_ok {
        let mut det = StackString::<160>::new();
        let _ = det.push_str(vid_dir.as_str());
        let _ = det.push_str(" & ");
        let _ = det.push_str(pic_dir.as_str());
        let _ = det.push_str(" writable");
        report.push("media_dirs", CheckCategory::Media, CheckStatus::Ok, "Media Dirs", det.as_str(), "");
        CheckStatus::Ok
    } else {
        report.push(
            "media_dirs",
            CheckCategory::Media,
            CheckStatus::Warn,
            "Media Dirs",
            "Pictures or Videos parent directory is not writable",
            "Check permissions on ~/Pictures and ~/Videos (or XDG_PICTURES_DIR / XDG_VIDEOS_DIR)",
        );
        CheckStatus::Warn
    };

    report.features.screenshot = media_dir_status;
    report.features.recorder = ff_status.combine(enc_status).combine(media_dir_status);

    // =========================================================================
    // [5/5] Config & Environment
    // =========================================================================
    let cfg_path = config_file_path();
    if os::stat_is_file(cfg_path.as_str()) {
        let mut det = StackString::<160>::new();
        let _ = det.push_str(cfg_path.as_str());
        let _ = det.push_str(" (present)");
        report.push("config_file", CheckCategory::Config, CheckStatus::Ok, "Config File", det.as_str(), "");
    } else {
        let mut det = StackString::<160>::new();
        let _ = det.push_str(cfg_path.as_str());
        let _ = det.push_str(" (not created yet — defaults will be used)");
        report.push("config_file", CheckCategory::Config, CheckStatus::Ok, "Config File", det.as_str(), "");
    }

    if let Some(home) = env_str(b"HOME") {
        let mut local_bin = StackString::<256>::new();
        let _ = local_bin.push_str(home.trim_end_matches('/'));
        let _ = local_bin.push_str("/.local/bin");
        if path_contains_dir(env_str(b"PATH"), local_bin.as_str()) {
            report.push(
                "cli_path",
                CheckCategory::Config,
                CheckStatus::Ok,
                "CLI PATH",
                "~/.local/bin is in PATH (launch with: dolphin-hud %command%)",
                "",
            );
        } else {
            report.push(
                "cli_path",
                CheckCategory::Config,
                CheckStatus::Warn,
                "CLI PATH",
                "~/.local/bin is not in PATH",
                "Add ~/.local/bin to PATH or use ~/.local/bin/dolphin-hud %command%",
            );
        }
    } else {
        report.push(
            "cli_path",
            CheckCategory::Config,
            CheckStatus::Warn,
            "CLI PATH",
            "HOME is not set; cannot verify ~/.local/bin in PATH",
            "Use the full path to dolphin-hud (e.g. /path/to/dolphin-hud %command%)",
        );
    }

    if env_str(b"DOLPHIN_HUD") == Some("0") {
        report.push(
            "env_clean",
            CheckCategory::Config,
            CheckStatus::Warn,
            "Env Clean",
            "DOLPHIN_HUD=0 is set in current environment",
            "Unset DOLPHIN_HUD or set DOLPHIN_HUD=1 to allow Dolphin HUD to load",
        );
    } else {
        report.push(
            "env_clean",
            CheckCategory::Config,
            CheckStatus::Ok,
            "Env Clean",
            "No disabling DOLPHIN_HUD=0 detected",
            "",
        );
    }

    let _ = audio_status;
    report
}

/// Formats a [`DoctorReport`] as human-readable 5-section terminal output.
pub fn format_doctor_human(report: &DoctorReport, out: &mut StackString<8192>) {
    out.clear();
    let _ = out.push_str("Dolphin HUD v");
    let _ = out.push_str(VERSION_STR);
    let _ = out.push_str(" — System & Hardware Doctor\n");
    let _ = out.push_str("============================================================\n");

    for &cat in CheckCategory::ALL {
        let _ = out.push('\n');
        let _ = out.push_str(cat.header());
        let _ = out.push('\n');
        for check in report.checks() {
            if check.category != cat {
                continue;
            }
            let _ = out.push_str("  ");
            let _ = out.push_str(check.status.tag());
            let _ = out.push(' ');
            let _ = out.push_str(check.label.as_str());
            let pad = 14usize.saturating_sub(check.label.len());
            for _ in 0..pad {
                let _ = out.push(' ');
            }
            let _ = out.push(' ');
            let _ = out.push_str(check.detail.as_str());
            let _ = out.push('\n');
            if !check.hint.is_empty() {
                let _ = out.push_str("         Hint:          ");
                let _ = out.push_str(check.hint.as_str());
                let _ = out.push('\n');
            }
        }
    }

    let _ = out.push_str("\n============================================================\nSummary: ");
    fmt_u32(out, report.ok_count() as u32);
    let _ = out.push_str(" OK, ");
    fmt_u32(out, report.warn_count() as u32);
    let _ = out.push_str(" WARN, ");
    fmt_u32(out, report.fail_count() as u32);
    let _ = out.push_str(" FAIL — ");
    if report.is_ready() {
        let _ = out.push_str("Ready for Vulkan/OpenGL Gaming!\n");
    } else {
        let _ = out.push_str("Action required (see [FAIL] items above).\n");
    }
}
