//! Memory telemetry sensor (RAM, Game RSS, Swap, Memory PSI) via persistent FDs + `pread`.

use crate::diag::{DiagStatus, SensorDiagnosticReport};
use crate::parse::{parse_mem_psi_some_avg10, parse_meminfo, parse_statm_rss_pages};
use crate::snapshot::TelemetrySnapshot;
use dolphin_hud_core::format::fmt_f32_1;
use dolphin_hud_sys::StackString;
use dolphin_hud_sys::os::{self, RawFd};

/// Persistent-FD memory & PSI sensor.
pub struct MemorySensor {
    meminfo_fd: RawFd,
    statm_fd: RawFd,
    psi_fd: RawFd,
    page_size_bytes: u64,
}

impl MemorySensor {
    pub fn init(proc_root: &str) -> Self {
        let mut path = StackString::<256>::new();

        path.clear();
        let _ = path.push_str(proc_root);
        let _ = path.push_str("/meminfo");
        let meminfo_fd = os::open_ro(path.as_str()).unwrap_or(-1);

        path.clear();
        let _ = path.push_str(proc_root);
        let _ = path.push_str("/self/statm");
        let statm_fd = os::open_ro(path.as_str()).unwrap_or(-1);

        path.clear();
        let _ = path.push_str(proc_root);
        let _ = path.push_str("/pressure/memory");
        let psi_fd = os::open_ro(path.as_str()).unwrap_or(-1);

        const PAGE_SIZE_BYTES: u64 = 4096;

        Self {
            meminfo_fd,
            statm_fd,
            psi_fd,
            page_size_bytes: PAGE_SIZE_BYTES,
        }
    }

    pub fn poll(&mut self, snap: &mut TelemetrySnapshot) {
        if self.meminfo_fd >= 0 {
            let mut buf = [0u8; 4096];
            if let Some(n) = os::pread_at(self.meminfo_fd, &mut buf, 0) {
                let mi = parse_meminfo(&buf[..n]);
                let avail_kb = if mi.has_available {
                    mi.available_kb
                } else {
                    mi.free_kb
                        .saturating_add(mi.buffers_kb)
                        .saturating_add(mi.cached_kb)
                };
                let used_kb = mi.total_kb.saturating_sub(avail_kb);
                snap.ram_total_mb = (mi.total_kb as f32) / 1024.0;
                snap.ram_used_mb = (used_kb as f32) / 1024.0;

                let swap_used_kb = mi.swap_total_kb.saturating_sub(mi.swap_free_kb);
                snap.swap_total_mb = (mi.swap_total_kb as f32) / 1024.0;
                snap.swap_used_mb = (swap_used_kb as f32) / 1024.0;
            }
        }

        if self.statm_fd >= 0 {
            let mut buf = [0u8; 128];
            if let Some(n) = os::pread_at(self.statm_fd, &mut buf, 0)
                && let Some(rss_pages) = parse_statm_rss_pages(&buf[..n])
            {
                let bytes = rss_pages.saturating_mul(self.page_size_bytes);
                snap.game_ram_mb = (bytes as f32) / 1_048_576.0;
            }
        }

        if self.psi_fd >= 0 {
            let mut buf = [0u8; 256];
            if let Some(n) = os::pread_at(self.psi_fd, &mut buf, 0)
                && let Some(some_avg10) = parse_mem_psi_some_avg10(&buf[..n])
            {
                snap.mem_psi_some_pct = some_avg10;
            } else {
                snap.mem_psi_some_pct = -1.0;
            }
        } else {
            snap.mem_psi_some_pct = -1.0;
        }
    }

    pub fn append_diagnostics(&self, snap: &TelemetrySnapshot, diag: &mut SensorDiagnosticReport) {
        let mut detail = StackString::<128>::new();
        if snap.ram_total_mb > 0.0 {
            fmt_f32_1(&mut detail, snap.ram_used_mb / 1024.0);
            let _ = detail.push('/');
            fmt_f32_1(&mut detail, snap.ram_total_mb / 1024.0);
            let _ = detail.push_str(" GB");
        } else {
            let _ = detail.push_str("RAM unavailable");
        }

        if snap.mem_psi_some_pct >= 0.0 {
            let _ = detail.push_str(", Memory PSI available");
            let status = if snap.ram_total_mb > 0.0 {
                DiagStatus::Ok
            } else {
                DiagStatus::Warn
            };
            diag.push("memory", "RAM & PSI", status, detail.as_str(), "");
        } else {
            let _ = detail.push_str(", Memory PSI unavailable (reporting N/A)");
            diag.push(
                "memory",
                "RAM & PSI",
                DiagStatus::Warn,
                detail.as_str(),
                "Enable CONFIG_PSI / psi=1 kernel parameter if memory pressure metrics are desired",
            );
        }
    }
}

impl Drop for MemorySensor {
    fn drop(&mut self) {
        os::close_fd(self.meminfo_fd);
        os::close_fd(self.statm_fd);
        os::close_fd(self.psi_fd);
    }
}
