//! Fixed-size `#![no_std]` HUD configuration, 31 canonical telemetry metrics, and presets.

use crate::keybind::Keybind;
use crate::math::clamp_f32;

/// Canonical 31 HUD telemetry metrics matching v0.1.0 order and keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MetricType {
    Fps = 0,
    FpsAvg,
    Fps1Low,
    Fps01Low,
    FrameTimes,
    GpuLoad,
    GpuClock,
    GpuVramClock,
    GpuVram,
    GpuBandwidth,
    GpuTemp,
    GpuFan,
    GpuPower,
    CpuLoad,
    CpuAllCoreLoad,
    CpuClock,
    CpuAllCoreClock,
    CpuPower,
    CpuTemp,
    Ram,
    GameRam,
    SwapRam,
    MemPressure,
    EngineApi,
    GpuModel,
    CpuModel,
    SystemClock,
    Battery,
    DiskIo,
    DiskTemp,
    NetSpeed,
}

impl MetricType {
    /// Total number of supported telemetry metrics.
    pub const COUNT: usize = 31;

    /// Ordered list of all 31 telemetry metrics.
    pub const ALL: &'static [MetricType] = &[
        Self::Fps,
        Self::FpsAvg,
        Self::Fps1Low,
        Self::Fps01Low,
        Self::FrameTimes,
        Self::GpuLoad,
        Self::GpuClock,
        Self::GpuVramClock,
        Self::GpuVram,
        Self::GpuBandwidth,
        Self::GpuTemp,
        Self::GpuFan,
        Self::GpuPower,
        Self::CpuLoad,
        Self::CpuAllCoreLoad,
        Self::CpuClock,
        Self::CpuAllCoreClock,
        Self::CpuPower,
        Self::CpuTemp,
        Self::Ram,
        Self::GameRam,
        Self::SwapRam,
        Self::MemPressure,
        Self::EngineApi,
        Self::GpuModel,
        Self::CpuModel,
        Self::SystemClock,
        Self::Battery,
        Self::DiskIo,
        Self::DiskTemp,
        Self::NetSpeed,
    ];

    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[inline]
    pub const fn from_index(idx: usize) -> Option<Self> {
        if idx < Self::COUNT {
            Some(Self::ALL[idx])
        } else {
            None
        }
    }

    /// Stable INI key used in `config.ini` (identical to v0.1.0).
    #[must_use]
    pub const fn id_key(self) -> &'static str {
        match self {
            Self::Fps => "fps",
            Self::FpsAvg => "fpsavg",
            Self::Fps1Low => "fps1low",
            Self::Fps01Low => "fps01low",
            Self::FrameTimes => "frametimes",
            Self::GpuLoad => "gpuload",
            Self::GpuClock => "gpuclock",
            Self::GpuVramClock => "gpuvramclock",
            Self::GpuVram => "gpuvram",
            Self::GpuBandwidth => "gpubw",
            Self::GpuTemp => "gputemp",
            Self::GpuFan => "gpufan",
            Self::GpuPower => "gpuwatt",
            Self::CpuLoad => "cpuload",
            Self::CpuAllCoreLoad => "cpuallload",
            Self::CpuClock => "cpuclock",
            Self::CpuAllCoreClock => "cpuallclock",
            Self::CpuPower => "cpuwatt",
            Self::CpuTemp => "cputemp",
            Self::Ram => "ram",
            Self::GameRam => "gameram",
            Self::SwapRam => "swap",
            Self::MemPressure => "mempsi",
            Self::EngineApi => "api",
            Self::GpuModel => "gpumodel",
            Self::CpuModel => "cpumodel",
            Self::SystemClock => "clock",
            Self::Battery => "battery",
            Self::DiskIo => "disk_io",
            Self::DiskTemp => "disk_temp",
            Self::NetSpeed => "net_speed",
        }
    }

    /// Parses a metric INI key, preserving legacy aliases like `cpuhybrid`.
    #[must_use]
    pub fn from_id_key(key: &str) -> Option<Self> {
        let trimmed = key.trim();
        if trimmed.eq_ignore_ascii_case("cpuhybrid") {
            return Some(Self::CpuAllCoreLoad);
        }
        let mut i = 0usize;
        while i < Self::ALL.len() {
            let m = Self::ALL[i];
            if m.id_key().eq_ignore_ascii_case(trimmed) {
                return Some(m);
            }
            i += 1;
        }
        None
    }

    /// Concise display label for UI rows.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Fps => "FPS",
            Self::FpsAvg => "FPS Avg",
            Self::Fps1Low => "1% Low",
            Self::Fps01Low => "0.1% Low",
            Self::FrameTimes => "Frametime",
            Self::GpuLoad => "GPU Load",
            Self::GpuClock => "GPU Clock",
            Self::GpuVramClock => "VRAM Clock",
            Self::GpuVram => "VRAM",
            Self::GpuBandwidth => "GPU BW",
            Self::GpuTemp => "GPU Temp",
            Self::GpuFan => "GPU Fan",
            Self::GpuPower => "GPU Power",
            Self::CpuLoad => "CPU Load",
            Self::CpuAllCoreLoad => "CPU Cores",
            Self::CpuClock => "CPU Clock",
            Self::CpuAllCoreClock => "CPU Clocks",
            Self::CpuPower => "CPU Power",
            Self::CpuTemp => "CPU Temp",
            Self::Ram => "RAM",
            Self::GameRam => "Game RAM",
            Self::SwapRam => "Swap",
            Self::MemPressure => "Mem PSI",
            Self::EngineApi => "API",
            Self::GpuModel => "GPU",
            Self::CpuModel => "CPU",
            Self::SystemClock => "Clock",
            Self::Battery => "Battery",
            Self::DiskIo => "Disk I/O",
            Self::DiskTemp => "Disk Temp",
            Self::NetSpeed => "Net",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum HudPosition {
    #[default]
    TopLeft = 0,
    TopRight = 1,
    BottomLeft = 2,
    BottomRight = 3,
}

impl HudPosition {
    pub const fn as_i32(self) -> i32 {
        self as i32
    }

    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::TopRight,
            2 => Self::BottomLeft,
            3 => Self::BottomRight,
            _ => Self::TopLeft,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TopLeft => "top_left",
            Self::TopRight => "top_right",
            Self::BottomLeft => "bottom_left",
            Self::BottomRight => "bottom_right",
        }
    }

    pub fn from_str_value(s: &str) -> Option<Self> {
        let t = s.trim();
        if let Ok(n) = t.parse::<i32>() {
            return Some(Self::from_i32(n));
        }
        if t.eq_ignore_ascii_case("top_left") || t.eq_ignore_ascii_case("topleft") {
            Some(Self::TopLeft)
        } else if t.eq_ignore_ascii_case("top_right") || t.eq_ignore_ascii_case("topright") {
            Some(Self::TopRight)
        } else if t.eq_ignore_ascii_case("bottom_left") || t.eq_ignore_ascii_case("bottomleft") {
            Some(Self::BottomLeft)
        } else if t.eq_ignore_ascii_case("bottom_right") || t.eq_ignore_ascii_case("bottomright") {
            Some(Self::BottomRight)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum HudOrientation {
    #[default]
    Vertical = 0,
    Horizontal = 1,
}

impl HudOrientation {
    pub const fn as_i32(self) -> i32 {
        self as i32
    }

    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::Horizontal,
            _ => Self::Vertical,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Vertical => "vertical",
            Self::Horizontal => "horizontal",
        }
    }

    pub fn from_str_value(s: &str) -> Option<Self> {
        let t = s.trim();
        if let Ok(n) = t.parse::<i32>() {
            return Some(Self::from_i32(n));
        }
        if t.eq_ignore_ascii_case("vertical") || t.eq_ignore_ascii_case("stack") {
            Some(Self::Vertical)
        } else if t.eq_ignore_ascii_case("horizontal") || t.eq_ignore_ascii_case("linear") {
            Some(Self::Horizontal)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum FontChoice {
    #[default]
    JetBrainsMono = 0,
    Poppins = 1,
    FiraCode = 2,
}

impl FontChoice {
    pub const fn as_i32(self) -> i32 {
        self as i32
    }

    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::Poppins,
            2 => Self::FiraCode,
            _ => Self::JetBrainsMono,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::JetBrainsMono => "jetbrains_mono",
            Self::Poppins => "poppins",
            Self::FiraCode => "fira_code",
        }
    }

    pub fn from_str_value(s: &str) -> Option<Self> {
        let t = s.trim();
        if let Ok(n) = t.parse::<i32>() {
            return Some(Self::from_i32(n));
        }
        if t.eq_ignore_ascii_case("jetbrains_mono")
            || t.eq_ignore_ascii_case("jetbrainsmono")
            || t.eq_ignore_ascii_case("jetbrains")
        {
            Some(Self::JetBrainsMono)
        } else if t.eq_ignore_ascii_case("poppins") {
            Some(Self::Poppins)
        } else if t.eq_ignore_ascii_case("fira_code")
            || t.eq_ignore_ascii_case("firacode")
            || t.eq_ignore_ascii_case("fira")
        {
            Some(Self::FiraCode)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum HudPreset {
    Minimal = 0,
    Compact = 1,
    Full = 2,
}

impl HudPreset {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Minimal => "minimal",
            Self::Compact => "compact",
            Self::Full => "full",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum RecordAudioMode {
    Off = 0,
    #[default]
    GameAudio = 1,
    MicOnly = 2,
    GameAndMic = 3,
}

impl RecordAudioMode {
    pub const fn as_i32(self) -> i32 {
        self as i32
    }

    pub const fn from_i32(v: i32) -> Self {
        match v {
            0 => Self::Off,
            2 => Self::MicOnly,
            3 => Self::GameAndMic,
            _ => Self::GameAudio,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::GameAudio => "game_audio",
            Self::MicOnly => "mic_only",
            Self::GameAndMic => "game_and_mic",
        }
    }

    pub fn from_str_value(s: &str) -> Option<Self> {
        let t = s.trim();
        if let Ok(n) = t.parse::<i32>() {
            return Some(Self::from_i32(n));
        }
        if t.eq_ignore_ascii_case("off") || t.eq_ignore_ascii_case("none") {
            Some(Self::Off)
        } else if t.eq_ignore_ascii_case("game_audio") || t.eq_ignore_ascii_case("game") {
            Some(Self::GameAudio)
        } else if t.eq_ignore_ascii_case("mic_only") || t.eq_ignore_ascii_case("mic") {
            Some(Self::MicOnly)
        } else if t.eq_ignore_ascii_case("game_and_mic") || t.eq_ignore_ascii_case("both") {
            Some(Self::GameAndMic)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum RecordEncoderPref {
    #[default]
    Auto = 0,
    H264Nvenc = 1,
    HevcNvenc = 2,
    H264Vaapi = 3,
    H264Vulkan = 4,
    Libx264 = 5,
}

impl RecordEncoderPref {
    pub const fn as_i32(self) -> i32 {
        self as i32
    }

    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::H264Nvenc,
            2 => Self::HevcNvenc,
            3 => Self::H264Vaapi,
            4 => Self::H264Vulkan,
            5 => Self::Libx264,
            _ => Self::Auto,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::H264Nvenc => "h264_nvenc",
            Self::HevcNvenc => "hevc_nvenc",
            Self::H264Vaapi => "h264_vaapi",
            Self::H264Vulkan => "h264_vulkan",
            Self::Libx264 => "libx264",
        }
    }

    pub fn from_str_value(s: &str) -> Option<Self> {
        let t = s.trim();
        if let Ok(n) = t.parse::<i32>() {
            return Some(Self::from_i32(n));
        }
        if t.eq_ignore_ascii_case("auto") {
            Some(Self::Auto)
        } else if t.eq_ignore_ascii_case("h264_nvenc") {
            Some(Self::H264Nvenc)
        } else if t.eq_ignore_ascii_case("hevc_nvenc") {
            Some(Self::HevcNvenc)
        } else if t.eq_ignore_ascii_case("h264_vaapi") {
            Some(Self::H264Vaapi)
        } else if t.eq_ignore_ascii_case("h264_vulkan") {
            Some(Self::H264Vulkan)
        } else if t.eq_ignore_ascii_case("libx264") || t.eq_ignore_ascii_case("x264") {
            Some(Self::Libx264)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum RecordCaptureMode {
    #[default]
    CleanGame = 0,
    WithHud = 1,
}

impl RecordCaptureMode {
    pub const fn as_i32(self) -> i32 {
        self as i32
    }

    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::WithHud,
            _ => Self::CleanGame,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CleanGame => "clean_game",
            Self::WithHud => "with_hud",
        }
    }

    pub fn from_str_value(s: &str) -> Option<Self> {
        let t = s.trim();
        if let Ok(n) = t.parse::<i32>() {
            return Some(Self::from_i32(n));
        }
        if t.eq_ignore_ascii_case("clean_game")
            || t.eq_ignore_ascii_case("clean")
            || t.eq_ignore_ascii_case("false")
        {
            Some(Self::CleanGame)
        } else if t.eq_ignore_ascii_case("with_hud")
            || t.eq_ignore_ascii_case("hud")
            || t.eq_ignore_ascii_case("true")
        {
            Some(Self::WithHud)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum RecordResolution {
    #[default]
    Native = 0,
    P1080 = 1,
    P720 = 2,
}

impl RecordResolution {
    pub const fn as_i32(self) -> i32 {
        self as i32
    }

    pub const fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::P1080,
            2 => Self::P720,
            _ => Self::Native,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
        }
    }

    pub fn from_str_value(s: &str) -> Option<Self> {
        let t = s.trim();
        if let Ok(n) = t.parse::<i32>() {
            return Some(Self::from_i32(n));
        }
        if t.eq_ignore_ascii_case("native") {
            Some(Self::Native)
        } else if t.eq_ignore_ascii_case("1080p") || t.eq_ignore_ascii_case("p1080") {
            Some(Self::P1080)
        } else if t.eq_ignore_ascii_case("720p") || t.eq_ignore_ascii_case("p720") {
            Some(Self::P720)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum ScreenshotQuality {
    Fast = 0,
    #[default]
    Balanced = 1,
    High = 2,
    ExtraHigh = 3,
}

impl ScreenshotQuality {
    pub const fn as_i32(self) -> i32 {
        self as i32
    }

    pub const fn from_i32(v: i32) -> Self {
        match v {
            0 => Self::Fast,
            2 => Self::High,
            3 => Self::ExtraHigh,
            _ => Self::Balanced,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Balanced => "balanced",
            Self::High => "high",
            Self::ExtraHigh => "extra_high",
        }
    }

    pub fn from_str_value(s: &str) -> Option<Self> {
        let t = s.trim();
        if let Ok(n) = t.parse::<i32>() {
            return Some(Self::from_i32(n));
        }
        if t.eq_ignore_ascii_case("fast") {
            Some(Self::Fast)
        } else if t.eq_ignore_ascii_case("balanced") {
            Some(Self::Balanced)
        } else if t.eq_ignore_ascii_case("high") {
            Some(Self::High)
        } else if t.eq_ignore_ascii_case("extra_high") || t.eq_ignore_ascii_case("extrahigh") {
            Some(Self::ExtraHigh)
        } else {
            None
        }
    }
}

/// Packs 8-bit RGBA components into a little-endian `u32` (`R | G<<8 | B<<16 | A<<24`).
#[inline]
pub const fn pack_rgba8(r: u8, g: u8, b: u8, a: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16) | ((a as u32) << 24)
}

/// HUD color palette stored as packed RGBA8 (`R | G<<8 | B<<16 | A<<24`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HudColors {
    pub text: u32,
    pub bg: u32,
    pub accent: u32,
    pub gpu: u32,
    pub cpu: u32,
    pub ram: u32,
    pub fps: u32,
    pub warn: u32,
    pub critical: u32,
}

impl Default for HudColors {
    fn default() -> Self {
        Self {
            text: pack_rgba8(248, 250, 252, 255),
            bg: pack_rgba8(12, 16, 24, 255),
            accent: pack_rgba8(56, 189, 248, 255),
            gpu: pack_rgba8(74, 222, 128, 255),
            cpu: pack_rgba8(96, 165, 250, 255),
            ram: pack_rgba8(192, 132, 252, 255),
            fps: pack_rgba8(250, 204, 21, 255),
            warn: pack_rgba8(251, 146, 60, 255),
            critical: pack_rgba8(248, 113, 113, 255),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecorderConfig {
    pub encoder: RecordEncoderPref,
    pub audio_mode: RecordAudioMode,
    pub capture_mode: RecordCaptureMode,
    pub resolution: RecordResolution,
    pub fps: u32,
    pub bitrate_kbps: u32,
}

impl Default for RecorderConfig {
    fn default() -> Self {
        Self {
            encoder: RecordEncoderPref::Auto,
            audio_mode: RecordAudioMode::GameAudio,
            capture_mode: RecordCaptureMode::CleanGame,
            resolution: RecordResolution::Native,
            fps: 60,
            bitrate_kbps: 12_000,
        }
    }
}

/// Complete, fixed-size, `Copy` HUD configuration for Dolphin HUD v0.2.0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudConfig {
    pub hud_visible: bool,
    pub gui_open: bool,
    pub position: HudPosition,
    pub orientation: HudOrientation,
    pub offset_x: i32,
    pub offset_y: i32,
    pub font: FontChoice,
    pub font_scale: f32,
    pub bg_alpha: f32,
    pub rounding: f32,
    pub paper_white_nits: f32,
    pub enabled_metrics: [bool; MetricType::COUNT],
    pub colors: HudColors,
    pub key_toggle_menu: Keybind,
    pub key_toggle_hud: Keybind,
    pub key_screenshot: Keybind,
    pub key_record: Keybind,
    pub recorder: RecorderConfig,
    pub screenshot_quality: ScreenshotQuality,
    pub screenshot_capture_mode: RecordCaptureMode,
}

impl Default for HudConfig {
    fn default() -> Self {
        let mut cfg = Self {
            hud_visible: true,
            gui_open: false,
            position: HudPosition::TopLeft,
            orientation: HudOrientation::Vertical,
            offset_x: 16,
            offset_y: 16,
            font: FontChoice::JetBrainsMono,
            font_scale: 1.0,
            bg_alpha: 0.72,
            rounding: 6.0,
            paper_white_nits: 200.0,
            enabled_metrics: [false; MetricType::COUNT],
            colors: HudColors::default(),
            key_toggle_menu: Keybind::default_toggle_menu(),
            key_toggle_hud: Keybind::default_toggle_hud(),
            key_screenshot: Keybind::default_screenshot(),
            key_record: Keybind::default_record(),
            recorder: RecorderConfig::default(),
            screenshot_quality: ScreenshotQuality::Balanced,
            screenshot_capture_mode: RecordCaptureMode::CleanGame,
        };
        cfg.apply_preset(HudPreset::Compact);
        cfg
    }
}

impl HudConfig {
    pub const MIN_PAPER_WHITE_NITS: f32 = 80.0;
    pub const MAX_PAPER_WHITE_NITS: f32 = 500.0;
    pub const DEFAULT_PAPER_WHITE_NITS: f32 = 200.0;

    pub const MIN_FONT_SCALE: f32 = 0.75;
    pub const MAX_FONT_SCALE: f32 = 2.0;

    pub const MIN_BG_ALPHA: f32 = 0.0;
    pub const MAX_BG_ALPHA: f32 = 1.0;

    pub const MIN_ROUNDING: f32 = 0.0;
    pub const MAX_ROUNDING: f32 = 24.0;

    #[inline]
    pub const fn is_metric_enabled(&self, metric: MetricType) -> bool {
        self.enabled_metrics[metric.index()]
    }

    #[inline]
    pub fn set_metric_enabled(&mut self, metric: MetricType, enabled: bool) {
        self.enabled_metrics[metric.index()] = enabled;
    }

    #[inline]
    pub fn toggle_metric(&mut self, metric: MetricType) {
        let idx = metric.index();
        self.enabled_metrics[idx] = !self.enabled_metrics[idx];
    }

    pub fn enabled_metric_count(&self) -> usize {
        let mut count = 0usize;
        for &on in &self.enabled_metrics {
            if on {
                count += 1;
            }
        }
        count
    }

    /// Applies one of the 3 built-in metric presets (`Minimal`, `Compact`, `Full`).
    pub fn apply_preset(&mut self, preset: HudPreset) {
        self.enabled_metrics = [false; MetricType::COUNT];
        match preset {
            HudPreset::Minimal => {
                self.set_metric_enabled(MetricType::Fps, true);
                self.set_metric_enabled(MetricType::FrameTimes, true);
            }
            HudPreset::Compact => {
                const COMPACT: &[MetricType] = &[
                    MetricType::Fps,
                    MetricType::FpsAvg,
                    MetricType::Fps1Low,
                    MetricType::FrameTimes,
                    MetricType::GpuLoad,
                    MetricType::GpuClock,
                    MetricType::GpuVram,
                    MetricType::GpuTemp,
                    MetricType::GpuPower,
                    MetricType::CpuLoad,
                    MetricType::CpuClock,
                    MetricType::CpuTemp,
                    MetricType::CpuPower,
                    MetricType::Ram,
                    MetricType::EngineApi,
                ];
                for &m in COMPACT {
                    self.set_metric_enabled(m, true);
                }
            }
            HudPreset::Full => {
                self.enabled_metrics = [true; MetricType::COUNT];
            }
        }
    }

    /// Clamps all numeric fields to safe ranges and replaces non-finite floats with defaults.
    pub fn clamp_fields(&mut self) {
        self.paper_white_nits = if self.paper_white_nits.is_finite() {
            clamp_f32(
                self.paper_white_nits,
                Self::MIN_PAPER_WHITE_NITS,
                Self::MAX_PAPER_WHITE_NITS,
            )
        } else {
            Self::DEFAULT_PAPER_WHITE_NITS
        };

        self.font_scale = if self.font_scale.is_finite() {
            clamp_f32(self.font_scale, Self::MIN_FONT_SCALE, Self::MAX_FONT_SCALE)
        } else {
            1.0
        };

        self.bg_alpha = if self.bg_alpha.is_finite() {
            clamp_f32(self.bg_alpha, Self::MIN_BG_ALPHA, Self::MAX_BG_ALPHA)
        } else {
            0.72
        };

        self.rounding = if self.rounding.is_finite() {
            clamp_f32(self.rounding, Self::MIN_ROUNDING, Self::MAX_ROUNDING)
        } else {
            6.0
        };

        self.offset_x = self.offset_x.clamp(0, 4096);
        self.offset_y = self.offset_y.clamp(0, 4096);
        self.recorder.fps = self.recorder.fps.clamp(15, 120);
        self.recorder.bitrate_kbps = self.recorder.bitrate_kbps.clamp(1_000, 100_000);
    }
}
