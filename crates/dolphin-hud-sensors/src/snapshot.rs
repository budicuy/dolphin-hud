//! Fixed-size `Copy` telemetry snapshot covering all 31 Dolphin HUD metrics.

use dolphin_hud_core::MetricType;
use dolphin_hud_core::format::{fmt_f32_0, fmt_f32_1, fmt_u32};
use dolphin_hud_sys::StackString;

/// Maximum number of per-core CPU entries stored inline in [`TelemetrySnapshot`].
pub const MAX_CPU_CORES: usize = 64;

/// Provenance of CPU package power measurement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum CpuPowerSource {
    Rapl = 0,
    Hwmon = 1,
    EstimatedDvfs = 2,
    #[default]
    Unavailable = 3,
}

impl CpuPowerSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rapl => "rapl",
            Self::Hwmon => "hwmon",
            Self::EstimatedDvfs => "estimated_dvfs",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Active GPU telemetry backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum GpuBackend {
    Nvml = 0,
    AmdDrm = 1,
    IntelDrm = 2,
    #[default]
    None = 3,
}

impl GpuBackend {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Nvml => "nvml",
            Self::AmdDrm => "amd_drm",
            Self::IntelDrm => "intel_drm",
            Self::None => "none",
        }
    }
}

/// Battery charge state reported by `/sys/class/power_supply/BAT*/status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum BatteryStatus {
    #[default]
    Unknown = 0,
    Charging = 1,
    Discharging = 2,
    Full = 3,
    NotCharging = 4,
}

impl BatteryStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown",
            Self::Charging => "Charging",
            Self::Discharging => "Discharging",
            Self::Full => "Full",
            Self::NotCharging => "Not charging",
        }
    }
}

/// Fixed-size, lock-free-publishable (`Copy`) snapshot of all hardware & system telemetry.
#[derive(Debug, Clone, Copy)]
pub struct TelemetrySnapshot {
    // GPU
    pub gpu_available: bool,
    pub gpu_backend: GpuBackend,
    pub gpu_model: StackString<48>,
    pub gpu_load_pct: f32,
    pub gpu_clock_mhz: u32,
    pub gpu_vram_clock_mhz: u32,
    pub gpu_vram_used_mb: f32,
    pub gpu_vram_total_mb: f32,
    pub gpu_bandwidth_pct: f32,
    pub gpu_temp_c: f32,
    pub gpu_fan_pct: i16,
    pub gpu_power_w: f32,

    // CPU
    pub cpu_model: StackString<48>,
    pub cpu_load_pct: f32,
    pub cpu_clock_mhz: u32,
    pub cpu_temp_c: f32,
    pub cpu_power_w: f32,
    pub cpu_power_source: CpuPowerSource,
    pub core_loads: [f32; MAX_CPU_CORES],
    pub core_clocks: [u16; MAX_CPU_CORES],
    pub core_count: u8,

    // Memory
    pub ram_used_mb: f32,
    pub ram_total_mb: f32,
    pub game_ram_mb: f32,
    pub swap_used_mb: f32,
    pub swap_total_mb: f32,
    pub mem_psi_some_pct: f32,

    // Battery
    pub battery_available: bool,
    pub battery_pct: f32,
    pub battery_watts: f32,
    pub battery_status: BatteryStatus,

    // Storage
    pub disk_read_mbs: f32,
    pub disk_write_mbs: f32,
    pub nvme_temp_c: f32,

    // Network
    pub net_rx_kbs: f32,
    pub net_tx_kbs: f32,

    // System & Render API
    pub system_time: StackString<8>,
    pub render_api: StackString<16>,
    pub timestamp_ns: u64,
}

impl Default for TelemetrySnapshot {
    #[inline]
    fn default() -> Self {
        Self::empty()
    }
}

impl TelemetrySnapshot {
    /// Creates an empty snapshot with sentinel `-1.0` / `-1` values for unavailable sensors.
    pub const fn empty() -> Self {
        Self {
            gpu_available: false,
            gpu_backend: GpuBackend::None,
            gpu_model: StackString::new(),
            gpu_load_pct: 0.0,
            gpu_clock_mhz: 0,
            gpu_vram_clock_mhz: 0,
            gpu_vram_used_mb: 0.0,
            gpu_vram_total_mb: 0.0,
            gpu_bandwidth_pct: -1.0,
            gpu_temp_c: -1.0,
            gpu_fan_pct: -1,
            gpu_power_w: -1.0,

            cpu_model: StackString::new(),
            cpu_load_pct: 0.0,
            cpu_clock_mhz: 0,
            cpu_temp_c: -1.0,
            cpu_power_w: -1.0,
            cpu_power_source: CpuPowerSource::Unavailable,
            core_loads: [0.0; MAX_CPU_CORES],
            core_clocks: [0; MAX_CPU_CORES],
            core_count: 0,

            ram_used_mb: 0.0,
            ram_total_mb: 0.0,
            game_ram_mb: 0.0,
            swap_used_mb: 0.0,
            swap_total_mb: 0.0,
            mem_psi_some_pct: -1.0,

            battery_available: false,
            battery_pct: -1.0,
            battery_watts: -1.0,
            battery_status: BatteryStatus::Unknown,

            disk_read_mbs: 0.0,
            disk_write_mbs: 0.0,
            nvme_temp_c: -1.0,

            net_rx_kbs: 0.0,
            net_tx_kbs: 0.0,

            system_time: StackString::new(),
            render_api: StackString::new(),
            timestamp_ns: 0,
        }
    }

    /// Formats a metric value into `out` with zero heap allocations.
    ///
    /// - Marks `CpuPowerSource::EstimatedDvfs` with a leading `~`.
    /// - Emits `"N/A"` when `mem_psi_some_pct < 0.0` or when a sensor is unavailable.
    pub fn format_metric(&self, metric: MetricType, out: &mut StackString<64>) {
        out.clear();
        match metric {
            // Frame timing metrics are populated by FrametimeRing in the engine/UI layer.
            MetricType::Fps
            | MetricType::FpsAvg
            | MetricType::Fps1Low
            | MetricType::Fps01Low
            | MetricType::FrameTimes => {
                let _ = out.push_str("N/A");
            }
            MetricType::GpuLoad => {
                if self.gpu_available {
                    fmt_f32_0(out, self.gpu_load_pct);
                    let _ = out.push('%');
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::GpuClock => {
                if self.gpu_available && self.gpu_clock_mhz > 0 {
                    fmt_u32(out, self.gpu_clock_mhz);
                    let _ = out.push_str(" MHz");
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::GpuVramClock => {
                if self.gpu_available && self.gpu_vram_clock_mhz > 0 {
                    fmt_u32(out, self.gpu_vram_clock_mhz);
                    let _ = out.push_str(" MHz");
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::GpuVram => {
                if self.gpu_available && self.gpu_vram_total_mb > 0.0 {
                    fmt_f32_1(out, self.gpu_vram_used_mb / 1024.0);
                    let _ = out.push('/');
                    fmt_f32_1(out, self.gpu_vram_total_mb / 1024.0);
                    let _ = out.push_str(" GB");
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::GpuBandwidth => {
                if self.gpu_available && self.gpu_bandwidth_pct >= 0.0 {
                    fmt_f32_0(out, self.gpu_bandwidth_pct);
                    let _ = out.push('%');
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::GpuTemp => {
                if self.gpu_available && self.gpu_temp_c >= 0.0 {
                    fmt_f32_0(out, self.gpu_temp_c);
                    let _ = out.push_str("°C");
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::GpuFan => {
                if self.gpu_available && self.gpu_fan_pct >= 0 {
                    fmt_u32(out, self.gpu_fan_pct as u32);
                    let _ = out.push('%');
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::GpuPower => {
                if self.gpu_available && self.gpu_power_w >= 0.0 {
                    fmt_f32_1(out, self.gpu_power_w);
                    let _ = out.push('W');
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::CpuLoad => {
                fmt_f32_0(out, self.cpu_load_pct);
                let _ = out.push('%');
            }
            MetricType::CpuAllCoreLoad => {
                let n = (self.core_count as usize).min(MAX_CPU_CORES);
                if n == 0 {
                    let _ = out.push_str("N/A");
                } else {
                    let show = n.min(8);
                    for (i, &load) in self.core_loads.iter().enumerate().take(show) {
                        if i > 0 {
                            let _ = out.push(' ');
                        }
                        fmt_f32_0(out, load);
                        let _ = out.push('%');
                    }
                }
            }
            MetricType::CpuClock => {
                if self.cpu_clock_mhz > 0 {
                    fmt_u32(out, self.cpu_clock_mhz);
                    let _ = out.push_str(" MHz");
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::CpuAllCoreClock => {
                let n = (self.core_count as usize).min(MAX_CPU_CORES);
                if n == 0 {
                    let _ = out.push_str("N/A");
                } else {
                    let show = n.min(8);
                    for (i, &clk) in self.core_clocks.iter().enumerate().take(show) {
                        if i > 0 {
                            let _ = out.push(' ');
                        }
                        fmt_u32(out, u32::from(clk));
                    }
                }
            }
            MetricType::CpuPower => {
                if self.cpu_power_source == CpuPowerSource::Unavailable || self.cpu_power_w < 0.0 {
                    let _ = out.push_str("N/A");
                } else {
                    if self.cpu_power_source == CpuPowerSource::EstimatedDvfs {
                        let _ = out.push('~');
                    }
                    fmt_f32_1(out, self.cpu_power_w);
                    let _ = out.push('W');
                }
            }
            MetricType::CpuTemp => {
                if self.cpu_temp_c >= 0.0 {
                    fmt_f32_0(out, self.cpu_temp_c);
                    let _ = out.push_str("°C");
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::Ram => {
                if self.ram_total_mb > 0.0 {
                    fmt_f32_1(out, self.ram_used_mb / 1024.0);
                    let _ = out.push('/');
                    fmt_f32_1(out, self.ram_total_mb / 1024.0);
                    let _ = out.push_str(" GB");
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::GameRam => {
                if self.game_ram_mb > 0.0 {
                    if self.game_ram_mb >= 1024.0 {
                        fmt_f32_1(out, self.game_ram_mb / 1024.0);
                        let _ = out.push_str(" GB");
                    } else {
                        fmt_f32_0(out, self.game_ram_mb);
                        let _ = out.push_str(" MB");
                    }
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::SwapRam => {
                if self.swap_total_mb > 0.0 {
                    fmt_f32_1(out, self.swap_used_mb / 1024.0);
                    let _ = out.push('/');
                    fmt_f32_1(out, self.swap_total_mb / 1024.0);
                    let _ = out.push_str(" GB");
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::MemPressure => {
                if self.mem_psi_some_pct < 0.0 {
                    let _ = out.push_str("N/A");
                } else {
                    fmt_f32_1(out, self.mem_psi_some_pct);
                    let _ = out.push('%');
                }
            }
            MetricType::EngineApi => {
                if self.render_api.is_empty() {
                    let _ = out.push_str("N/A");
                } else {
                    let _ = out.push_str(self.render_api.as_str());
                }
            }
            MetricType::GpuModel => {
                if self.gpu_model.is_empty() {
                    let _ = out.push_str("N/A");
                } else {
                    let _ = out.push_str(self.gpu_model.as_str());
                }
            }
            MetricType::CpuModel => {
                if self.cpu_model.is_empty() {
                    let _ = out.push_str("N/A");
                } else {
                    let _ = out.push_str(self.cpu_model.as_str());
                }
            }
            MetricType::SystemClock => {
                if self.system_time.is_empty() {
                    let _ = out.push_str("N/A");
                } else {
                    let _ = out.push_str(self.system_time.as_str());
                }
            }
            MetricType::Battery => {
                if self.battery_available && self.battery_pct >= 0.0 {
                    fmt_f32_0(out, self.battery_pct);
                    let _ = out.push('%');
                    if self.battery_watts >= 0.0 {
                        let _ = out.push(' ');
                        match self.battery_status {
                            BatteryStatus::Charging => {
                                let _ = out.push('+');
                            }
                            BatteryStatus::Discharging => {
                                let _ = out.push('-');
                            }
                            _ => {}
                        }
                        fmt_f32_1(out, self.battery_watts);
                        let _ = out.push('W');
                    }
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::DiskIo => {
                let _ = out.push_str("R:");
                fmt_f32_1(out, self.disk_read_mbs);
                let _ = out.push_str(" W:");
                fmt_f32_1(out, self.disk_write_mbs);
                let _ = out.push_str(" MB/s");
            }
            MetricType::DiskTemp => {
                if self.nvme_temp_c >= 0.0 {
                    fmt_f32_0(out, self.nvme_temp_c);
                    let _ = out.push_str("°C");
                } else {
                    let _ = out.push_str("N/A");
                }
            }
            MetricType::NetSpeed => {
                let _ = out.push_str("R:");
                fmt_f32_0(out, self.net_rx_kbs);
                let _ = out.push_str(" T:");
                fmt_f32_0(out, self.net_tx_kbs);
                let _ = out.push_str(" KB/s");
            }
        }
    }
}
