//! CPU telemetry sensor using persistent FDs + `pread` (load, per-core load/clock, temp, power).

use crate::diag::{DiagStatus, SensorDiagnosticReport};
use crate::parse::{
    ProcStatSample, parse_cpuinfo_model, parse_i64_ascii, parse_proc_stat, parse_u64_ascii,
    trim_ascii,
};
use crate::snapshot::{CpuPowerSource, MAX_CPU_CORES, TelemetrySnapshot};
use dolphin_hud_core::format::{fmt_f32_0, fmt_u32};
use dolphin_hud_core::math::clamp_f32;
use dolphin_hud_sys::StackString;
use dolphin_hud_sys::os::{self, RawFd};

/// Persistent-FD CPU sensor (zero `open`/`close` and zero heap allocation per tick).
pub struct CpuSensor {
    stat_fd: RawFd,
    temp_fd: RawFd,
    hwmon_power_fd: RawFd,
    rapl_fd: RawFd,
    freq_fds: [RawFd; MAX_CPU_CORES],
    freq_fd_count: usize,

    model: StackString<48>,
    temp_source: StackString<24>,
    rapl_max_energy_uj: u64,
    rapl_present_unreadable: bool,

    prev_stat: ProcStatSample,
    has_prev_stat: bool,
    prev_rapl_uj: u64,
    prev_rapl_ns: u64,
    has_prev_rapl: bool,
}

impl CpuSensor {
    pub fn init(proc_root: &str, sys_root: &str) -> Self {
        let mut path = StackString::<256>::new();

        // /proc/stat
        path.clear();
        let _ = path.push_str(proc_root);
        let _ = path.push_str("/stat");
        let stat_fd = os::open_ro(path.as_str()).unwrap_or(-1);

        // /proc/cpuinfo (one-shot model name)
        let mut model = StackString::<48>::new();
        path.clear();
        let _ = path.push_str(proc_root);
        let _ = path.push_str("/cpuinfo");
        let mut info_buf = [0u8; 4096];
        if let Some(n) = os::read_file_to_stack(path.as_str(), &mut info_buf) {
            parse_cpuinfo_model(&info_buf[..n], &mut model);
        }

        // Per-core scaling_cur_freq persistent FDs
        let mut freq_fds = [-1i32; MAX_CPU_CORES];
        let mut freq_fd_count = 0usize;
        let mut consecutive_misses = 0usize;
        for (i, slot) in freq_fds.iter_mut().enumerate() {
            path.clear();
            let _ = path.push_str(sys_root);
            let _ = path.push_str("/devices/system/cpu/cpu");
            fmt_u32(&mut path, i as u32);
            let _ = path.push_str("/cpufreq/scaling_cur_freq");
            if let Some(fd) = os::open_ro(path.as_str()) {
                *slot = fd;
                freq_fd_count = i + 1;
                consecutive_misses = 0;
            } else {
                consecutive_misses += 1;
                if consecutive_misses >= 4 {
                    break;
                }
            }
        }

        // CPU temperature & optional hwmon power from /sys/class/hwmon/hwmon*
        let (temp_fd, temp_source, hwmon_power_fd) = discover_cpu_hwmon(sys_root);

        // RAPL energy_uj (try both standard sysfs layouts)
        let (rapl_fd, rapl_max_energy_uj, rapl_present_unreadable) = discover_rapl(sys_root);

        Self {
            stat_fd,
            temp_fd,
            hwmon_power_fd,
            rapl_fd,
            freq_fds,
            freq_fd_count,
            model,
            temp_source,
            rapl_max_energy_uj,
            rapl_present_unreadable,
            prev_stat: ProcStatSample::empty(),
            has_prev_stat: false,
            prev_rapl_uj: 0,
            prev_rapl_ns: 0,
            has_prev_rapl: false,
        }
    }

    /// Polls CPU metrics using `pread_at` on persistent FDs only.
    pub fn poll(&mut self, now_ns: u64, snap: &mut TelemetrySnapshot) {
        snap.cpu_model = self.model;

        // 1. Aggregate & per-core CPU utilization from /proc/stat
        if self.stat_fd >= 0 {
            let mut buf = [0u8; 8192];
            if let Some(n) = os::pread_at(self.stat_fd, &mut buf, 0) {
                let sample = parse_proc_stat(&buf[..n]);
                snap.core_count = sample.core_count;

                if self.has_prev_stat {
                    snap.cpu_load_pct =
                        calc_cpu_pct(self.prev_stat.total[0], self.prev_stat.idle[0], sample.total[0], sample.idle[0]);
                    let count = (sample.core_count as usize).min(MAX_CPU_CORES);
                    for (i, core_load) in snap.core_loads.iter_mut().enumerate().take(count) {
                        let slot = i + 1;
                        *core_load = calc_cpu_pct(
                            self.prev_stat.total[slot],
                            self.prev_stat.idle[slot],
                            sample.total[slot],
                            sample.idle[slot],
                        );
                    }
                }
                self.prev_stat = sample;
                self.has_prev_stat = true;
            }
        }

        // 2. Per-core clocks from cpufreq scaling_cur_freq
        let mut clock_sum = 0u64;
        let mut clock_n = 0u64;
        let mut fbuf = [0u8; 32];
        for i in 0..self.freq_fd_count {
            let fd = self.freq_fds[i];
            if fd < 0 {
                continue;
            }
            if let Some(n) = os::pread_at(fd, &mut fbuf, 0)
                && let Some(khz) = parse_u64_ascii(&fbuf[..n])
            {
                let mhz = (khz / 1000).min(u64::from(u16::MAX)) as u16;
                snap.core_clocks[i] = mhz;
                if mhz > 0 {
                    clock_sum += u64::from(mhz);
                    clock_n += 1;
                }
            }
        }
        if let Some(avg_mhz) = clock_sum.checked_div(clock_n) {
            snap.cpu_clock_mhz = avg_mhz as u32;
            if snap.core_count == 0 {
                snap.core_count = (self.freq_fd_count.min(MAX_CPU_CORES)) as u8;
            }
        }

        // 3. CPU temperature (millidegrees C -> C)
        if self.temp_fd >= 0 {
            let mut tbuf = [0u8; 32];
            if let Some(n) = os::pread_at(self.temp_fd, &mut tbuf, 0)
                && let Some(mc) = parse_i64_ascii(&tbuf[..n])
            {
                snap.cpu_temp_c = (mc as f32) / 1000.0;
            }
        }

        // 4. CPU package power: Hwmon -> RAPL -> EstimatedDvfs fallback
        if self.hwmon_power_fd >= 0 {
            let mut pbuf = [0u8; 32];
            if let Some(n) = os::pread_at(self.hwmon_power_fd, &mut pbuf, 0)
                && let Some(uw) = parse_u64_ascii(&pbuf[..n])
            {
                snap.cpu_power_w = (uw as f32) / 1_000_000.0;
                snap.cpu_power_source = CpuPowerSource::Hwmon;
                return;
            }
        }

        if self.rapl_fd >= 0 {
            let mut rbuf = [0u8; 32];
            if let Some(n) = os::pread_at(self.rapl_fd, &mut rbuf, 0)
                && let Some(uj) = parse_u64_ascii(&rbuf[..n])
            {
                if self.has_prev_rapl && now_ns > self.prev_rapl_ns {
                    let delta_uj = if uj >= self.prev_rapl_uj {
                        uj - self.prev_rapl_uj
                    } else {
                        self.rapl_max_energy_uj
                            .saturating_sub(self.prev_rapl_uj)
                            .saturating_add(uj)
                    };
                    let dt_sec = ((now_ns - self.prev_rapl_ns) as f64) / 1_000_000_000.0;
                    if dt_sec > 0.0 {
                        snap.cpu_power_w = ((delta_uj as f64) / 1_000_000.0 / dt_sec) as f32;
                    }
                } else {
                    snap.cpu_power_w = 0.0;
                }
                snap.cpu_power_source = CpuPowerSource::Rapl;
                self.prev_rapl_uj = uj;
                self.prev_rapl_ns = now_ns;
                self.has_prev_rapl = true;
                return;
            }
        }

        // Sudo-free DVFS fallback estimation
        snap.cpu_power_w = estimate_dvfs_watts(snap.cpu_load_pct, snap.cpu_clock_mhz, snap.core_count);
        snap.cpu_power_source = CpuPowerSource::EstimatedDvfs;
    }

    pub fn append_diagnostics(&self, snap: &TelemetrySnapshot, diag: &mut SensorDiagnosticReport) {
        let mut detail = StackString::<128>::new();
        fmt_u32(&mut detail, u32::from(snap.core_count));
        let _ = detail.push_str(" cores detected");
        if snap.cpu_temp_c >= 0.0 {
            let _ = detail.push_str(" (temp: ");
            fmt_f32_0(&mut detail, snap.cpu_temp_c);
            let _ = detail.push_str("°C via ");
            if self.temp_source.is_empty() {
                let _ = detail.push_str("hwmon");
            } else {
                let _ = detail.push_str(self.temp_source.as_str());
            }
            let _ = detail.push(')');
            diag.push("cpu", "CPU", DiagStatus::Ok, detail.as_str(), "");
        } else {
            let _ = detail.push_str(" (temp sensor unavailable)");
            diag.push(
                "cpu",
                "CPU",
                DiagStatus::Warn,
                detail.as_str(),
                "Load k10temp/coretemp kernel module for CPU temperature",
            );
        }

        match snap.cpu_power_source {
            CpuPowerSource::Hwmon => {
                diag.push("cpu_power", "CPU Power", DiagStatus::Ok, "Direct hwmon power active", "");
            }
            CpuPowerSource::Rapl => {
                diag.push("cpu_power", "CPU Power", DiagStatus::Ok, "Direct RAPL energy_uj active", "");
            }
            CpuPowerSource::EstimatedDvfs => {
                let msg = if self.rapl_present_unreadable {
                    "RAPL energy_uj unreadable -> fallback EstimatedDvfs (~W)"
                } else {
                    "No readable RAPL/hwmon power -> fallback EstimatedDvfs (~W)"
                };
                diag.push(
                    "cpu_power",
                    "CPU Power",
                    DiagStatus::Warn,
                    msg,
                    "Grant read access to /sys/class/powercap/intel-rapl:0/energy_uj via udev if exact wattage is desired",
                );
            }
            CpuPowerSource::Unavailable => {
                diag.push(
                    "cpu_power",
                    "CPU Power",
                    DiagStatus::Warn,
                    "CPU power unavailable",
                    "Check hwmon/RAPL sysfs permissions",
                );
            }
        }
    }
}

impl Drop for CpuSensor {
    fn drop(&mut self) {
        os::close_fd(self.stat_fd);
        os::close_fd(self.temp_fd);
        os::close_fd(self.hwmon_power_fd);
        os::close_fd(self.rapl_fd);
        for &fd in &self.freq_fds[..self.freq_fd_count] {
            os::close_fd(fd);
        }
    }
}

#[inline]
fn calc_cpu_pct(prev_total: u64, prev_idle: u64, cur_total: u64, cur_idle: u64) -> f32 {
    let dt = cur_total.saturating_sub(prev_total);
    if dt == 0 {
        return 0.0;
    }
    let di = cur_idle.saturating_sub(prev_idle);
    let busy = dt.saturating_sub(di);
    clamp_f32(((busy as f64) * 100.0 / (dt as f64)) as f32, 0.0, 100.0)
}

#[inline]
fn estimate_dvfs_watts(load_pct: f32, clock_mhz: u32, core_count: u8) -> f32 {
    let cores = if core_count == 0 { 4.0 } else { f32::from(core_count) };
    let freq_ghz = if clock_mhz > 0 {
        (clock_mhz as f32) / 1000.0
    } else {
        2.5
    };
    let load_frac = clamp_f32(load_pct / 100.0, 0.0, 1.0);
    let freq_scale = clamp_f32(freq_ghz / 3.0, 0.4, 2.0);
    let idle_w = clamp_f32(4.0 + cores * 0.45, 4.0, 20.0);
    let max_dyn_w = clamp_f32(cores * 5.0, 15.0, 95.0);
    idle_w + max_dyn_w * load_frac * freq_scale
}

fn hwmon_cpu_priority(name: &[u8]) -> u8 {
    match name {
        b"k10temp" | b"coretemp" | b"zenpower" => 3,
        b"fam15h_power" | b"cpu_thermal" | b"amd_energy" => 2,
        b"acpitz" | b"x86_pkg_temp" => 1,
        _ => 0,
    }
}

fn discover_cpu_hwmon(sys_root: &str) -> (RawFd, StackString<24>, RawFd) {
    let mut hwmon_root = StackString::<256>::new();
    let _ = hwmon_root.push_str(sys_root);
    let _ = hwmon_root.push_str("/class/hwmon");

    let mut best_temp_fd: RawFd = -1;
    let mut best_temp_prio: u8 = 0;
    let mut best_temp_name = StackString::<24>::new();
    let mut power_fd: RawFd = -1;

    os::list_dir(hwmon_root.as_str(), |entry| {
        if !entry.starts_with("hwmon") {
            return;
        }
        let mut p = StackString::<256>::new();
        let _ = p.push_str(hwmon_root.as_str());
        let _ = p.push('/');
        let _ = p.push_str(entry);
        let base_len = p.len();

        let _ = p.push_str("/name");
        let mut nbuf = [0u8; 64];
        let Some(n) = os::read_file_to_stack(p.as_str(), &mut nbuf) else {
            return;
        };
        let name = trim_ascii(&nbuf[..n]);
        let prio = hwmon_cpu_priority(name);
        if prio == 0 {
            return;
        }

        // Check temperature input
        if prio > best_temp_prio {
            for candidate in ["/temp1_input", "/temp2_input", "/temp3_input"] {
                p.truncate(base_len);
                let _ = p.push_str(candidate);
                if let Some(fd) = os::open_ro(p.as_str()) {
                    os::close_fd(best_temp_fd);
                    best_temp_fd = fd;
                    best_temp_prio = prio;
                    best_temp_name = StackString::from_c_bytes_lossy(name);
                    break;
                }
            }
        }

        // Check direct hwmon power input on CPU sensors
        if power_fd < 0 && prio >= 2 {
            for candidate in ["/power1_average", "/power1_input"] {
                p.truncate(base_len);
                let _ = p.push_str(candidate);
                if let Some(fd) = os::open_ro(p.as_str()) {
                    power_fd = fd;
                    break;
                }
            }
        }
    });

    (best_temp_fd, best_temp_name, power_fd)
}

fn discover_rapl(sys_root: &str) -> (RawFd, u64, bool) {
    const RAPL_DIRS: &[&str] = &[
        "/class/powercap/intel-rapl:0",
        "/class/powercap/intel-rapl/intel-rapl:0",
    ];
    let mut present_unreadable = false;
    let mut path = StackString::<256>::new();

    for &rel in RAPL_DIRS {
        path.clear();
        let _ = path.push_str(sys_root);
        let _ = path.push_str(rel);
        let base_len = path.len();

        let _ = path.push_str("/energy_uj");
        if let Some(fd) = os::open_ro(path.as_str()) {
            let mut max_uj = u64::MAX;
            path.truncate(base_len);
            let _ = path.push_str("/max_energy_range_uj");
            let mut mbuf = [0u8; 32];
            if let Some(n) = os::read_file_to_stack(path.as_str(), &mut mbuf)
                && let Some(v) = parse_u64_ascii(&mbuf[..n])
            {
                max_uj = v;
            }
            return (fd, max_uj, false);
        } else if os::stat_is_file(path.as_str()) {
            present_unreadable = true;
        }
    }

    (-1, u64::MAX, present_unreadable)
}
