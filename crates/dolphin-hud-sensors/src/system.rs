//! System telemetry sensor (Disk I/O, NVMe Temp, Network Speed, Battery, Clock) via persistent FDs.

use crate::diag::{DiagStatus, SensorDiagnosticReport};
use crate::parse::{
    DiskStatsSample, NetDevSample, format_hhmm_from_epoch, parse_diskstats, parse_i64_ascii,
    parse_net_dev, parse_u64_ascii, trim_ascii,
};
use crate::snapshot::{BatteryStatus, TelemetrySnapshot};
use dolphin_hud_core::format::fmt_f32_0;
use dolphin_hud_sys::StackString;
use dolphin_hud_sys::os::{self, RawFd};

/// Persistent-FD system sensor for storage, network, battery, and wall-clock time.
pub struct SystemSensor {
    diskstats_fd: RawFd,
    net_dev_fd: RawFd,
    nvme_temp_fd: RawFd,

    bat_capacity_fd: RawFd,
    bat_power_fd: RawFd,
    bat_voltage_fd: RawFd,
    bat_status_fd: RawFd,
    bat_power_is_current: bool,

    prev_disk: DiskStatsSample,
    prev_disk_ns: u64,
    has_prev_disk: bool,

    prev_net: NetDevSample,
    prev_net_ns: u64,
    has_prev_net: bool,
}

impl SystemSensor {
    pub fn init(proc_root: &str, sys_root: &str) -> Self {
        let mut path = StackString::<256>::new();

        path.clear();
        let _ = path.push_str(proc_root);
        let _ = path.push_str("/diskstats");
        let diskstats_fd = os::open_ro(path.as_str()).unwrap_or(-1);

        path.clear();
        let _ = path.push_str(proc_root);
        let _ = path.push_str("/net/dev");
        let net_dev_fd = os::open_ro(path.as_str()).unwrap_or(-1);

        let nvme_temp_fd = discover_nvme_temp(sys_root);
        let (bat_capacity_fd, bat_power_fd, bat_voltage_fd, bat_status_fd, bat_power_is_current) =
            discover_battery(sys_root);

        Self {
            diskstats_fd,
            net_dev_fd,
            nvme_temp_fd,
            bat_capacity_fd,
            bat_power_fd,
            bat_voltage_fd,
            bat_status_fd,
            bat_power_is_current,
            prev_disk: DiskStatsSample::default(),
            prev_disk_ns: 0,
            has_prev_disk: false,
            prev_net: NetDevSample::default(),
            prev_net_ns: 0,
            has_prev_net: false,
        }
    }

    pub fn poll(&mut self, now_ns: u64, snap: &mut TelemetrySnapshot) {
        // 1. Disk I/O MB/s from /proc/diskstats
        if self.diskstats_fd >= 0 {
            let mut buf = [0u8; 8192];
            if let Some(n) = os::pread_at(self.diskstats_fd, &mut buf, 0) {
                let sample = parse_diskstats(&buf[..n]);
                if self.has_prev_disk && now_ns > self.prev_disk_ns {
                    let dt_sec = ((now_ns - self.prev_disk_ns) as f64) / 1_000_000_000.0;
                    if dt_sec > 0.0 {
                        let dr = sample.read_sectors.saturating_sub(self.prev_disk.read_sectors);
                        let dw = sample.write_sectors.saturating_sub(self.prev_disk.write_sectors);
                        // 1 sector = 512 bytes; MB/s = sectors * 512 / 1_048_576 / dt_sec = sectors / 2048 / dt_sec
                        snap.disk_read_mbs = ((dr as f64) / 2048.0 / dt_sec) as f32;
                        snap.disk_write_mbs = ((dw as f64) / 2048.0 / dt_sec) as f32;
                    }
                }
                self.prev_disk = sample;
                self.prev_disk_ns = now_ns;
                self.has_prev_disk = true;
            }
        }

        // 2. Network RX/TX KB/s from /proc/net/dev
        if self.net_dev_fd >= 0 {
            let mut buf = [0u8; 4096];
            if let Some(n) = os::pread_at(self.net_dev_fd, &mut buf, 0) {
                let sample = parse_net_dev(&buf[..n]);
                if self.has_prev_net && now_ns > self.prev_net_ns {
                    let dt_sec = ((now_ns - self.prev_net_ns) as f64) / 1_000_000_000.0;
                    if dt_sec > 0.0 {
                        let drx = sample.rx_bytes.saturating_sub(self.prev_net.rx_bytes);
                        let dtx = sample.tx_bytes.saturating_sub(self.prev_net.tx_bytes);
                        snap.net_rx_kbs = ((drx as f64) / 1024.0 / dt_sec) as f32;
                        snap.net_tx_kbs = ((dtx as f64) / 1024.0 / dt_sec) as f32;
                    }
                }
                self.prev_net = sample;
                self.prev_net_ns = now_ns;
                self.has_prev_net = true;
            }
        }

        // 3. NVMe temperature
        if self.nvme_temp_fd >= 0 {
            let mut tbuf = [0u8; 32];
            if let Some(n) = os::pread_at(self.nvme_temp_fd, &mut tbuf, 0)
                && let Some(mc) = parse_i64_ascii(&tbuf[..n])
            {
                snap.nvme_temp_c = (mc as f32) / 1000.0;
            }
        }

        // 4. Battery
        if self.bat_capacity_fd >= 0 {
            let mut bbuf = [0u8; 32];
            if let Some(n) = os::pread_at(self.bat_capacity_fd, &mut bbuf, 0)
                && let Some(cap) = parse_u64_ascii(&bbuf[..n])
            {
                snap.battery_available = true;
                snap.battery_pct = cap.min(100) as f32;
            }

            if self.bat_status_fd >= 0
                && let Some(n) = os::pread_at(self.bat_status_fd, &mut bbuf, 0)
            {
                snap.battery_status = match trim_ascii(&bbuf[..n]) {
                    b"Charging" => BatteryStatus::Charging,
                    b"Discharging" => BatteryStatus::Discharging,
                    b"Full" => BatteryStatus::Full,
                    b"Not charging" => BatteryStatus::NotCharging,
                    _ => BatteryStatus::Unknown,
                };
            }

            if self.bat_power_fd >= 0
                && let Some(n) = os::pread_at(self.bat_power_fd, &mut bbuf, 0)
                && let Some(raw) = parse_i64_ascii(&bbuf[..n])
            {
                let mag = raw.unsigned_abs() as f64;
                if self.bat_power_is_current && self.bat_voltage_fd >= 0 {
                    let mut vbuf = [0u8; 32];
                    if let Some(vn) = os::pread_at(self.bat_voltage_fd, &mut vbuf, 0)
                        && let Some(uv) = parse_u64_ascii(&vbuf[..vn])
                    {
                        // uA * uV / 1e12 = W
                        snap.battery_watts = ((mag * (uv as f64)) / 1_000_000_000_000.0) as f32;
                    }
                } else {
                    // uW / 1e6 = W
                    snap.battery_watts = (mag / 1_000_000.0) as f32;
                }
            }
        }

        // 5. System clock HH:MM
        format_hhmm_from_epoch(os::realtime_sec(), &mut snap.system_time);
    }

    pub fn append_diagnostics(&self, snap: &TelemetrySnapshot, diag: &mut SensorDiagnosticReport) {
        let mut detail = StackString::<128>::new();
        if self.diskstats_fd >= 0 {
            let _ = detail.push_str("Disk I/O active");
        } else {
            let _ = detail.push_str("Disk I/O unavailable");
        }
        if snap.nvme_temp_c >= 0.0 {
            let _ = detail.push_str(", NVMe temp ");
            fmt_f32_0(&mut detail, snap.nvme_temp_c);
            let _ = detail.push_str("°C");
        }
        if self.net_dev_fd >= 0 {
            let _ = detail.push_str(", Net speed active");
        } else {
            let _ = detail.push_str(", Net speed unavailable");
        }
        let status = if self.diskstats_fd >= 0 && self.net_dev_fd >= 0 {
            DiagStatus::Ok
        } else {
            DiagStatus::Warn
        };
        diag.push("storage_net", "Storage/Net", status, detail.as_str(), "");

        if snap.battery_available {
            let mut bdet = StackString::<128>::new();
            fmt_f32_0(&mut bdet, snap.battery_pct);
            let _ = bdet.push_str("% (");
            let _ = bdet.push_str(snap.battery_status.as_str());
            let _ = bdet.push(')');
            diag.push("battery", "Battery", DiagStatus::Ok, bdet.as_str(), "");
        } else {
            diag.push("battery", "Battery", DiagStatus::Ok, "Desktop / AC (no battery)", "");
        }
    }
}

impl Drop for SystemSensor {
    fn drop(&mut self) {
        os::close_fd(self.diskstats_fd);
        os::close_fd(self.net_dev_fd);
        os::close_fd(self.nvme_temp_fd);
        os::close_fd(self.bat_capacity_fd);
        os::close_fd(self.bat_power_fd);
        os::close_fd(self.bat_voltage_fd);
        os::close_fd(self.bat_status_fd);
    }
}

fn discover_nvme_temp(sys_root: &str) -> RawFd {
    let mut hwmon_root = StackString::<256>::new();
    let _ = hwmon_root.push_str(sys_root);
    let _ = hwmon_root.push_str("/class/hwmon");

    let mut found_fd: RawFd = -1;
    os::list_dir(hwmon_root.as_str(), |entry| {
        if found_fd >= 0 || !entry.starts_with("hwmon") {
            return;
        }
        let mut p = StackString::<256>::new();
        let _ = p.push_str(hwmon_root.as_str());
        let _ = p.push('/');
        let _ = p.push_str(entry);
        let base_len = p.len();

        let _ = p.push_str("/name");
        let mut nbuf = [0u8; 32];
        let Some(n) = os::read_file_to_stack(p.as_str(), &mut nbuf) else {
            return;
        };
        if trim_ascii(&nbuf[..n]) != b"nvme" {
            return;
        }

        p.truncate(base_len);
        let _ = p.push_str("/temp1_input");
        if let Some(fd) = os::open_ro(p.as_str()) {
            found_fd = fd;
        }
    });
    found_fd
}

fn discover_battery(sys_root: &str) -> (RawFd, RawFd, RawFd, RawFd, bool) {
    let mut ps_root = StackString::<256>::new();
    let _ = ps_root.push_str(sys_root);
    let _ = ps_root.push_str("/class/power_supply");

    let mut cap_fd: RawFd = -1;
    let mut pow_fd: RawFd = -1;
    let mut volt_fd: RawFd = -1;
    let mut status_fd: RawFd = -1;
    let mut power_is_current = false;

    os::list_dir(ps_root.as_str(), |entry| {
        if cap_fd >= 0 || !entry.starts_with("BAT") {
            return;
        }
        let mut p = StackString::<256>::new();
        let _ = p.push_str(ps_root.as_str());
        let _ = p.push('/');
        let _ = p.push_str(entry);
        let base_len = p.len();

        let _ = p.push_str("/capacity");
        let Some(cfd) = os::open_ro(p.as_str()) else {
            return;
        };
        cap_fd = cfd;

        p.truncate(base_len);
        let _ = p.push_str("/status");
        status_fd = os::open_ro(p.as_str()).unwrap_or(-1);

        p.truncate(base_len);
        let _ = p.push_str("/power_now");
        if let Some(pfd) = os::open_ro(p.as_str()) {
            pow_fd = pfd;
            power_is_current = false;
        } else {
            p.truncate(base_len);
            let _ = p.push_str("/current_now");
            if let Some(ifd) = os::open_ro(p.as_str()) {
                pow_fd = ifd;
                power_is_current = true;
                p.truncate(base_len);
                let _ = p.push_str("/voltage_now");
                volt_fd = os::open_ro(p.as_str()).unwrap_or(-1);
            }
        }
    });

    (cap_fd, pow_fd, volt_fd, status_fd, power_is_current)
}
