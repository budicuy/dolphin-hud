//! GPU telemetry sensor with NVIDIA D3cold suspend guard, lazy NVML, and AMD/Intel DRM sysfs.

use crate::diag::{DiagStatus, SensorDiagnosticReport};
use crate::parse::{parse_hex_u32, parse_i64_ascii, parse_u64_ascii, trim_ascii};
use crate::snapshot::{GpuBackend, TelemetrySnapshot};
use dolphin_hud_core::format::{fmt_f32_0, fmt_f32_1};
use dolphin_hud_sys::StackString;
use dolphin_hud_sys::ffi::nvml::{NvmlApi, NvmlDevice};
use dolphin_hud_sys::os::{self, RawFd};

const PCI_VENDOR_NVIDIA: u32 = 0x10de;
const PCI_VENDOR_AMD: u32 = 0x1002;
const PCI_VENDOR_INTEL: u32 = 0x8086;

struct DrmFds {
    busy_fd: RawFd,
    vram_used_fd: RawFd,
    vram_total_fd: RawFd,
    temp_fd: RawFd,
    power_fd: RawFd,
    fan_fd: RawFd,
    sclk_fd: RawFd,
    mclk_fd: RawFd,
    intel_freq_fd: RawFd,
}

impl DrmFds {
    const fn empty() -> Self {
        Self {
            busy_fd: -1,
            vram_used_fd: -1,
            vram_total_fd: -1,
            temp_fd: -1,
            power_fd: -1,
            fan_fd: -1,
            sclk_fd: -1,
            mclk_fd: -1,
            intel_freq_fd: -1,
        }
    }

    fn close_all(&mut self) {
        os::close_fd(self.busy_fd);
        os::close_fd(self.vram_used_fd);
        os::close_fd(self.vram_total_fd);
        os::close_fd(self.temp_fd);
        os::close_fd(self.power_fd);
        os::close_fd(self.fan_fd);
        os::close_fd(self.sclk_fd);
        os::close_fd(self.mclk_fd);
        os::close_fd(self.intel_freq_fd);
        *self = Self::empty();
    }
}

/// GPU telemetry sensor supporting NVIDIA NVML (with D3cold guard), AMD DRM, and Intel DRM.
pub struct GpuSensor {
    backend: GpuBackend,
    model: StackString<48>,
    nvml: Option<NvmlApi>,
    nvml_dev: NvmlDevice,
    drm: DrmFds,
    nvml_dlopen_attempted: bool,
    d3cold_suspended: bool,
}

impl GpuSensor {
    pub fn init(sys_root: &str) -> Self {
        let mut sensor = Self {
            backend: GpuBackend::None,
            model: StackString::new(),
            nvml: None,
            nvml_dev: NvmlDevice::null(),
            drm: DrmFds::empty(),
            nvml_dlopen_attempted: false,
            d3cold_suspended: false,
        };

        // CRITICAL Review Focus #1 (D3cold guard):
        // Scan <sys_root>/bus/pci/devices/*/vendor for NVIDIA (0x10de) and check
        // power/runtime_status BEFORE ever calling NvmlApi::load() / dlopen("libnvidia-ml.so.1").
        let (nvidia_total, nvidia_suspended) = scan_nvidia_pci_d3cold(sys_root);
        if nvidia_total > 0 {
            if nvidia_suspended == nvidia_total {
                // All NVIDIA PCI devices are in D3cold `suspended` — stay strictly passive.
                sensor.d3cold_suspended = true;
                sensor.nvml_dlopen_attempted = false;
                return sensor;
            }

            // At least one NVIDIA GPU is active: safe to lazily load libnvidia-ml.so.1.
            sensor.nvml_dlopen_attempted = true;
            // SAFETY: Guarded by PCI D3cold check above.
            if let Some(api) = unsafe { NvmlApi::load() }
                && api.device_count().unwrap_or(0) > 0
                && let Some(dev) = api.device_by_index(0)
            {
                let mut name_buf = [0u8; 96];
                if let Some(len) = api.device_name(dev, &mut name_buf) {
                    sensor.model = StackString::from_c_bytes_lossy(&name_buf[..len]);
                } else {
                    sensor.model = StackString::from_str_trunc("NVIDIA GPU");
                }
                sensor.nvml = Some(api);
                sensor.nvml_dev = dev;
                sensor.backend = GpuBackend::Nvml;
                return sensor;
            }
        }

        // Fallback: probe DRM sysfs cards for AMD (0x1002) or Intel (0x8086).
        sensor.probe_drm_sysfs(sys_root);
        sensor
    }

    #[inline]
    pub const fn nvml_dlopen_attempted(&self) -> bool {
        self.nvml_dlopen_attempted
    }

    #[inline]
    pub const fn is_d3cold_suspended(&self) -> bool {
        self.d3cold_suspended
    }

    pub fn poll(&mut self, snap: &mut TelemetrySnapshot) {
        snap.gpu_backend = self.backend;
        snap.gpu_model = self.model;

        match self.backend {
            GpuBackend::Nvml => {
                if let Some(api) = &self.nvml {
                    snap.gpu_available = true;
                    if let Some(temp) = api.temperature_c(self.nvml_dev) {
                        snap.gpu_temp_c = temp as f32;
                    }
                    if let Some(util) = api.utilization(self.nvml_dev) {
                        snap.gpu_load_pct = util.gpu as f32;
                        snap.gpu_bandwidth_pct = util.memory as f32;
                    }
                    if let Some(mem) = api.memory_info(self.nvml_dev) {
                        snap.gpu_vram_used_mb = (mem.used as f32) / 1_048_576.0;
                        snap.gpu_vram_total_mb = (mem.total as f32) / 1_048_576.0;
                    }
                    if let Some(clk) = api.clock_graphics_mhz(self.nvml_dev) {
                        snap.gpu_clock_mhz = clk;
                    }
                    if let Some(mclk) = api.clock_mem_mhz(self.nvml_dev) {
                        snap.gpu_vram_clock_mhz = mclk;
                    }
                    if let Some(mw) = api.power_mw(self.nvml_dev) {
                        snap.gpu_power_w = (mw as f32) / 1000.0;
                    }
                    if let Some(fan) = api.fan_speed_pct(self.nvml_dev) {
                        snap.gpu_fan_pct = fan.min(100) as i16;
                    }
                } else {
                    snap.gpu_available = false;
                }
            }
            GpuBackend::AmdDrm => {
                snap.gpu_available = true;
                let mut buf = [0u8; 64];
                if let Some(v) = pread_u64(self.drm.busy_fd, &mut buf) {
                    snap.gpu_load_pct = v as f32;
                }
                if let Some(v) = pread_u64(self.drm.vram_used_fd, &mut buf) {
                    snap.gpu_vram_used_mb = (v as f32) / 1_048_576.0;
                }
                if let Some(v) = pread_u64(self.drm.vram_total_fd, &mut buf) {
                    snap.gpu_vram_total_mb = (v as f32) / 1_048_576.0;
                }
                if let Some(mc) = pread_i64(self.drm.temp_fd, &mut buf) {
                    snap.gpu_temp_c = (mc as f32) / 1000.0;
                }
                if let Some(uw) = pread_u64(self.drm.power_fd, &mut buf) {
                    snap.gpu_power_w = (uw as f32) / 1_000_000.0;
                }
                if let Some(hz) = pread_u64(self.drm.sclk_fd, &mut buf) {
                    snap.gpu_clock_mhz = (hz / 1_000_000) as u32;
                }
                if let Some(hz) = pread_u64(self.drm.mclk_fd, &mut buf) {
                    snap.gpu_vram_clock_mhz = (hz / 1_000_000) as u32;
                }
                if let Some(rpm_or_pct) = pread_u64(self.drm.fan_fd, &mut buf) {
                    // hwmon pwm1 is 0..255; normalize to 0..100%
                    let pct = ((rpm_or_pct.min(255) * 100) / 255) as i16;
                    snap.gpu_fan_pct = pct;
                }
            }
            GpuBackend::IntelDrm => {
                snap.gpu_available = true;
                let mut buf = [0u8; 64];
                if let Some(mhz) = pread_u64(self.drm.intel_freq_fd, &mut buf) {
                    snap.gpu_clock_mhz = mhz as u32;
                }
                if let Some(mc) = pread_i64(self.drm.temp_fd, &mut buf) {
                    snap.gpu_temp_c = (mc as f32) / 1000.0;
                }
                if let Some(uw) = pread_u64(self.drm.power_fd, &mut buf) {
                    snap.gpu_power_w = (uw as f32) / 1_000_000.0;
                }
            }
            GpuBackend::None => {
                snap.gpu_available = false;
            }
        }
    }

    pub fn append_diagnostics(&self, snap: &TelemetrySnapshot, diag: &mut SensorDiagnosticReport) {
        if self.d3cold_suspended {
            diag.push(
                "gpu",
                "GPU",
                DiagStatus::Warn,
                "NVIDIA dGPU in D3cold suspended state (passive mode; NVML skipped)",
                "GPU will activate automatically when a game uses the dGPU",
            );
            return;
        }

        match self.backend {
            GpuBackend::Nvml | GpuBackend::AmdDrm | GpuBackend::IntelDrm => {
                let mut detail = StackString::<128>::new();
                if self.model.is_empty() {
                    let _ = detail.push_str(self.backend.as_str());
                } else {
                    let _ = detail.push_str(self.model.as_str());
                }
                let _ = detail.push_str(" (");
                let _ = detail.push_str(self.backend.as_str());
                if snap.gpu_temp_c >= 0.0 {
                    let _ = detail.push_str(", ");
                    fmt_f32_0(&mut detail, snap.gpu_temp_c);
                    let _ = detail.push_str("°C");
                }
                if snap.gpu_vram_total_mb > 0.0 {
                    let _ = detail.push_str(", ");
                    fmt_f32_1(&mut detail, snap.gpu_vram_used_mb / 1024.0);
                    let _ = detail.push('/');
                    fmt_f32_1(&mut detail, snap.gpu_vram_total_mb / 1024.0);
                    let _ = detail.push_str(" GB VRAM");
                }
                let _ = detail.push(')');
                diag.push("gpu", "GPU", DiagStatus::Ok, detail.as_str(), "");
            }
            GpuBackend::None => {
                let hint = if self.nvml_dlopen_attempted {
                    "Install NVIDIA proprietary driver / libnvidia-ml.so.1"
                } else {
                    "No NVIDIA NVML or AMD/Intel DRM telemetry nodes found"
                };
                diag.push("gpu", "GPU", DiagStatus::Warn, "No active GPU telemetry backend", hint);
            }
        }
    }

    fn probe_drm_sysfs(&mut self, sys_root: &str) {
        let mut drm_root = StackString::<256>::new();
        let _ = drm_root.push_str(sys_root);
        let _ = drm_root.push_str("/class/drm");

        let mut chosen_vendor = 0u32;
        let mut chosen_card = StackString::<32>::new();

        os::list_dir(drm_root.as_str(), |entry| {
            if !entry.starts_with("card") || entry.contains('-') {
                return;
            }
            let mut p = StackString::<256>::new();
            let _ = p.push_str(drm_root.as_str());
            let _ = p.push('/');
            let _ = p.push_str(entry);
            let _ = p.push_str("/device/vendor");

            let mut vbuf = [0u8; 32];
            let Some(n) = os::read_file_to_stack(p.as_str(), &mut vbuf) else {
                return;
            };
            let Some(vendor) = parse_hex_u32(&vbuf[..n]) else {
                return;
            };
            // Prefer AMD discrete/integrated over Intel if both exist
            if (vendor == PCI_VENDOR_AMD && chosen_vendor != PCI_VENDOR_AMD)
                || (vendor == PCI_VENDOR_INTEL && chosen_vendor == 0)
            {
                chosen_vendor = vendor;
                chosen_card = StackString::from_str_trunc(entry);
            }
        });

        if chosen_vendor == 0 {
            return;
        }

        let mut base = StackString::<256>::new();
        let _ = base.push_str(drm_root.as_str());
        let _ = base.push('/');
        let _ = base.push_str(chosen_card.as_str());
        let card_base_len = base.len();

        if chosen_vendor == PCI_VENDOR_AMD {
            self.backend = GpuBackend::AmdDrm;
            self.model = StackString::from_str_trunc("AMD Radeon GPU");

            base.truncate(card_base_len);
            let _ = base.push_str("/device/gpu_busy_percent");
            self.drm.busy_fd = os::open_ro(base.as_str()).unwrap_or(-1);

            base.truncate(card_base_len);
            let _ = base.push_str("/device/mem_info_vram_used");
            self.drm.vram_used_fd = os::open_ro(base.as_str()).unwrap_or(-1);

            base.truncate(card_base_len);
            let _ = base.push_str("/device/mem_info_vram_total");
            self.drm.vram_total_fd = os::open_ro(base.as_str()).unwrap_or(-1);
        } else {
            self.backend = GpuBackend::IntelDrm;
            self.model = StackString::from_str_trunc("Intel Graphics");

            for rel in ["/gt_cur_freq_mhz", "/gt/gt0/rps_cur_freq_mhz"] {
                base.truncate(card_base_len);
                let _ = base.push_str(rel);
                if let Some(fd) = os::open_ro(base.as_str()) {
                    self.drm.intel_freq_fd = fd;
                    break;
                }
            }
        }

        // Open card's device/hwmon/hwmon* sensors if present
        base.truncate(card_base_len);
        let _ = base.push_str("/device/hwmon");
        let hwmon_dir = base;
        os::list_dir(hwmon_dir.as_str(), |h_entry| {
            if !h_entry.starts_with("hwmon") {
                return;
            }
            let mut hp = StackString::<256>::new();
            let _ = hp.push_str(hwmon_dir.as_str());
            let _ = hp.push('/');
            let _ = hp.push_str(h_entry);
            let hlen = hp.len();

            if self.drm.temp_fd < 0 {
                hp.truncate(hlen);
                let _ = hp.push_str("/temp1_input");
                self.drm.temp_fd = os::open_ro(hp.as_str()).unwrap_or(-1);
            }
            if self.drm.power_fd < 0 {
                for cand in ["/power1_average", "/power1_input"] {
                    hp.truncate(hlen);
                    let _ = hp.push_str(cand);
                    if let Some(fd) = os::open_ro(hp.as_str()) {
                        self.drm.power_fd = fd;
                        break;
                    }
                }
            }
            if self.drm.fan_fd < 0 {
                hp.truncate(hlen);
                let _ = hp.push_str("/pwm1");
                self.drm.fan_fd = os::open_ro(hp.as_str()).unwrap_or(-1);
            }
            if self.drm.sclk_fd < 0 {
                hp.truncate(hlen);
                let _ = hp.push_str("/freq1_input");
                self.drm.sclk_fd = os::open_ro(hp.as_str()).unwrap_or(-1);
            }
            if self.drm.mclk_fd < 0 {
                hp.truncate(hlen);
                let _ = hp.push_str("/freq2_input");
                self.drm.mclk_fd = os::open_ro(hp.as_str()).unwrap_or(-1);
            }
        });
    }
}

impl Drop for GpuSensor {
    fn drop(&mut self) {
        self.drm.close_all();
    }
}

/// Scans `<sys_root>/bus/pci/devices/*` for NVIDIA (`0x10de`) devices and counts how many
/// report `power/runtime_status == "suspended"`.
fn scan_nvidia_pci_d3cold(sys_root: &str) -> (u32, u32) {
    let mut pci_root = StackString::<256>::new();
    let _ = pci_root.push_str(sys_root);
    let _ = pci_root.push_str("/bus/pci/devices");

    let mut total = 0u32;
    let mut suspended = 0u32;

    os::list_dir(pci_root.as_str(), |dev| {
        let mut p = StackString::<256>::new();
        let _ = p.push_str(pci_root.as_str());
        let _ = p.push('/');
        let _ = p.push_str(dev);
        let base_len = p.len();

        let _ = p.push_str("/vendor");
        let mut vbuf = [0u8; 32];
        let Some(n) = os::read_file_to_stack(p.as_str(), &mut vbuf) else {
            return;
        };
        if parse_hex_u32(&vbuf[..n]) != Some(PCI_VENDOR_NVIDIA) {
            return;
        }

        // Skip non-display NVIDIA PCI sibling functions (e.g. HDA audio 0x040300, USB-C 0x0c0330)
        // which may remain active while the dGPU (PCI base class 0x03) is in D3cold suspended state.
        p.truncate(base_len);
        let _ = p.push_str("/class");
        let mut cbuf = [0u8; 32];
        if let Some(cn) = os::read_file_to_stack(p.as_str(), &mut cbuf)
            && let Some(class_code) = parse_hex_u32(&cbuf[..cn])
            && (class_code >> 16) != 0x03
        {
            return;
        }

        total += 1;

        p.truncate(base_len);
        let _ = p.push_str("/power/runtime_status");
        let mut sbuf = [0u8; 32];
        if let Some(sn) = os::read_file_to_stack(p.as_str(), &mut sbuf)
            && trim_ascii(&sbuf[..sn]) == b"suspended"
        {
            suspended += 1;
        }
    });

    (total, suspended)
}

#[inline]
fn pread_u64(fd: RawFd, buf: &mut [u8; 64]) -> Option<u64> {
    if fd < 0 {
        return None;
    }
    let n = os::pread_at(fd, buf, 0)?;
    parse_u64_ascii(&buf[..n])
}

#[inline]
fn pread_i64(fd: RawFd, buf: &mut [u8; 64]) -> Option<i64> {
    if fd < 0 {
        return None;
    }
    let n = os::pread_at(fd, buf, 0)?;
    parse_i64_ascii(&buf[..n])
}
