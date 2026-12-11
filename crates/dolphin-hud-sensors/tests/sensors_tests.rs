use dolphin_hud_core::MetricType;
use dolphin_hud_sensors::parse::{
    parse_cpuinfo_model, parse_diskstats, parse_f32_ascii, parse_hex_u32, parse_mem_psi_some_avg10,
    parse_meminfo, parse_net_dev, parse_proc_stat, parse_statm_rss_pages, parse_u64_ascii,
};
use dolphin_hud_sensors::{
    BatteryStatus, CpuPowerSource, DiagStatus, GpuBackend, MAX_CPU_CORES, SensorPoller,
    TelemetrySnapshot,
};
use dolphin_hud_sys::StackString;
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use tempfile::TempDir;

fn write_file(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent dirs");
    }
    fs::write(path, contents).expect("write mock file");
}

#[test]
fn test_d3cold_suspended_skips_nvml() {
    let tmp = TempDir::new().expect("tempdir");
    let proc_root = tmp.path().join("proc");
    let sys_root = tmp.path().join("sys");
    fs::create_dir_all(&proc_root).unwrap();

    // Mock NVIDIA PCI device (0x10de) in D3cold suspended state.
    let pci_dev = sys_root.join("bus/pci/devices/0000:01:00.0");
    write_file(&pci_dev.join("vendor"), "0x10de\n");
    write_file(&pci_dev.join("power/runtime_status"), "suspended\n");

    let mut poller = SensorPoller::init_with_roots(
        proc_root.to_str().unwrap(),
        sys_root.to_str().unwrap(),
    );

    assert!(
        !poller.nvml_dlopen_attempted(),
        "D3cold suspended NVIDIA GPU must NOT trigger dlopen(libnvidia-ml.so.1)"
    );

    let snap = poller.tick_once(1_000_000_000);
    assert!(!snap.gpu_available);
    assert_eq!(snap.gpu_backend, GpuBackend::None);

    let diag = poller.diagnostics();
    let gpu_item = diag
        .items()
        .iter()
        .find(|item| item.id.as_str() == "gpu")
        .expect("gpu diagnostic item");
    assert_eq!(gpu_item.status, DiagStatus::Warn);
    assert!(
        gpu_item.detail.as_str().contains("D3cold")
            || gpu_item.detail.as_str().contains("suspended"),
        "expected D3cold/suspended note in diagnostic detail, got: {}",
        gpu_item.detail.as_str()
    );
}

#[test]
fn test_d3cold_suspended_gpu_ignores_active_nvidia_hda_sibling() {
    let tmp = TempDir::new().expect("tempdir");
    let proc_root = tmp.path().join("proc");
    let sys_root = tmp.path().join("sys");
    fs::create_dir_all(&proc_root).unwrap();

    // Suspended NVIDIA display controller (0x030000)
    let gpu_dev = sys_root.join("bus/pci/devices/0000:01:00.0");
    write_file(&gpu_dev.join("vendor"), "0x10de\n");
    write_file(&gpu_dev.join("class"), "0x030000\n");
    write_file(&gpu_dev.join("power/runtime_status"), "suspended\n");

    // Active NVIDIA HDA audio sibling function (0x040300) — must NOT defeat D3cold guard
    let hda_dev = sys_root.join("bus/pci/devices/0000:01:00.1");
    write_file(&hda_dev.join("vendor"), "0x10de\n");
    write_file(&hda_dev.join("class"), "0x040300\n");
    write_file(&hda_dev.join("power/runtime_status"), "active\n");

    let mut poller = SensorPoller::init_with_roots(
        proc_root.to_str().unwrap(),
        sys_root.to_str().unwrap(),
    );

    assert!(
        !poller.nvml_dlopen_attempted(),
        "Active NVIDIA HDA sibling must NOT cause dlopen(libnvidia-ml.so.1) while dGPU is suspended"
    );
    let snap = poller.tick_once(1_000_000_000);
    assert!(!snap.gpu_available);
    assert_eq!(snap.gpu_backend, GpuBackend::None);
}

#[test]
fn test_persistent_fd_pread_reflects_updated_proc_meminfo_and_stat() {
    let tmp = TempDir::new().expect("tempdir");
    let proc_root = tmp.path().join("proc");
    let sys_root = tmp.path().join("sys");
    fs::create_dir_all(&sys_root).unwrap();

    let stat_path = proc_root.join("stat");
    let meminfo_path = proc_root.join("meminfo");
    let statm_path = proc_root.join("self/statm");

    write_file(
        &stat_path,
        "cpu  100 0 100 800 0 0 0 0 0 0\ncpu0 50 0 50 400 0 0 0 0 0 0\ncpu1 50 0 50 400 0 0 0 0 0 0\n",
    );
    write_file(
        &meminfo_path,
        "MemTotal:       16777216 kB\nMemFree:         4194304 kB\nMemAvailable:    8388608 kB\nSwapTotal:       4194304 kB\nSwapFree:        3145728 kB\n",
    );
    write_file(&statm_path, "10000 4096 1000 10 0 2000 0\n");

    let mut poller = SensorPoller::init_with_roots(
        proc_root.to_str().unwrap(),
        sys_root.to_str().unwrap(),
    );

    let snap1 = poller.tick_once(1_000_000_000);
    assert_eq!(snap1.core_count, 2);
    assert!((snap1.ram_total_mb - 16384.0).abs() < 1.0);
    assert!((snap1.ram_used_mb - 8192.0).abs() < 1.0);
    assert!((snap1.swap_total_mb - 4096.0).abs() < 1.0);
    assert!((snap1.swap_used_mb - 1024.0).abs() < 1.0);
    assert!(snap1.game_ram_mb > 0.0);

    // Overwrite files IN-PLACE (same inode, simulating procfs update without re-opening FDs).
    {
        let mut f = fs::OpenOptions::new().write(true).open(&stat_path).unwrap();
        f.set_len(0).unwrap();
        f.seek(SeekFrom::Start(0)).unwrap();
        // Delta: aggregate +150 busy, +50 idle => 75% load.
        // cpu0: +90 busy, +10 idle => 90% load.
        // cpu1: +60 busy, +40 idle => 60% load.
        write!(
            f,
            "cpu  200 0 150 850 0 0 0 0 0 0\ncpu0 110 0 80 410 0 0 0 0 0 0\ncpu1 90 0 70 440 0 0 0 0 0 0\n"
        )
        .unwrap();
        f.flush().unwrap();
    }
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .open(&meminfo_path)
            .unwrap();
        f.set_len(0).unwrap();
        f.seek(SeekFrom::Start(0)).unwrap();
        write!(
            f,
            "MemTotal:       16777216 kB\nMemFree:         2097152 kB\nMemAvailable:    4194304 kB\nSwapTotal:       4194304 kB\nSwapFree:        2097152 kB\n"
        )
        .unwrap();
        f.flush().unwrap();
    }

    let snap2 = poller.tick_once(1_500_000_000);
    assert!(
        (snap2.cpu_load_pct - 75.0).abs() < 0.5,
        "expected ~75% CPU load from persistent FD pread, got {}",
        snap2.cpu_load_pct
    );
    assert!(
        (snap2.core_loads[0] - 90.0).abs() < 0.5,
        "expected ~90% core0 load, got {}",
        snap2.core_loads[0]
    );
    assert!(
        (snap2.core_loads[1] - 60.0).abs() < 0.5,
        "expected ~60% core1 load, got {}",
        snap2.core_loads[1]
    );
    assert!(
        (snap2.ram_used_mb - 12288.0).abs() < 1.0,
        "expected ~12288 MB RAM used, got {}",
        snap2.ram_used_mb
    );
    assert!(
        (snap2.swap_used_mb - 2048.0).abs() < 1.0,
        "expected ~2048 MB swap used, got {}",
        snap2.swap_used_mb
    );
}

#[test]
fn test_rapl_unreadable_falls_back_to_estimated_dvfs() {
    let tmp = TempDir::new().expect("tempdir");
    let proc_root = tmp.path().join("proc");
    let sys_root = tmp.path().join("sys");

    write_file(
        &proc_root.join("stat"),
        "cpu  100 0 100 800 0 0 0 0 0 0\ncpu0 100 0 100 800 0 0 0 0 0 0\n",
    );
    write_file(
        &sys_root.join("devices/system/cpu/cpu0/cpufreq/scaling_cur_freq"),
        "3800000\n",
    );
    // Intentionally omit readable RAPL energy_uj and hwmon power files.

    let mut poller = SensorPoller::init_with_roots(
        proc_root.to_str().unwrap(),
        sys_root.to_str().unwrap(),
    );

    let snap = poller.tick_once(1_000_000_000);
    assert_eq!(snap.cpu_power_source, CpuPowerSource::EstimatedDvfs);
    assert!(snap.cpu_power_w > 0.0 && snap.cpu_power_w.is_finite());

    let mut formatted = StackString::<64>::new();
    snap.format_metric(MetricType::CpuPower, &mut formatted);
    assert!(
        formatted.as_str().starts_with('~'),
        "EstimatedDvfs CpuPower must start with '~', got: {}",
        formatted.as_str()
    );
}

#[test]
fn test_missing_mem_psi_reports_negative_one_and_na() {
    let tmp = TempDir::new().expect("tempdir");
    let proc_root = tmp.path().join("proc");
    let sys_root = tmp.path().join("sys");
    fs::create_dir_all(&sys_root).unwrap();

    write_file(
        &proc_root.join("meminfo"),
        "MemTotal:       8388608 kB\nMemAvailable:    4194304 kB\n",
    );
    // Intentionally omit proc/pressure/memory.

    let mut poller = SensorPoller::init_with_roots(
        proc_root.to_str().unwrap(),
        sys_root.to_str().unwrap(),
    );
    let snap = poller.tick_once(1_000_000_000);
    assert_eq!(snap.mem_psi_some_pct, -1.0);

    let mut formatted = StackString::<64>::new();
    snap.format_metric(MetricType::MemPressure, &mut formatted);
    assert_eq!(formatted.as_str(), "N/A");
}

#[test]
fn test_parse_edge_cases() {
    assert_eq!(parse_u64_ascii(b"  12345 \n"), Some(12345));
    assert_eq!(parse_u64_ascii(b""), None);
    assert_eq!(parse_u64_ascii(b"-5"), None);
    assert_eq!(parse_hex_u32(b"0x10de\n"), Some(0x10de));
    assert_eq!(parse_hex_u32(b"1002"), Some(0x1002));
    assert_eq!(parse_hex_u32(b"xyz"), None);

    let f = parse_f32_ascii(b"12.34").unwrap();
    assert!((f - 12.34).abs() < 0.001);
    assert_eq!(parse_f32_ascii(b"bad"), None);

    // /proc/pressure/memory
    let psi = b"some avg10=1.25 avg60=0.50 avg300=0.10 total=12345\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n";
    assert!((parse_mem_psi_some_avg10(psi).unwrap() - 1.25).abs() < 0.001);
    assert_eq!(parse_mem_psi_some_avg10(b"garbage"), None);

    // /proc/self/statm
    assert_eq!(parse_statm_rss_pages(b"10000 4096 1000 0 0 0 0\n"), Some(4096));
    assert_eq!(parse_statm_rss_pages(b"onlyone"), None);

    // /proc/meminfo
    let mi = parse_meminfo(b"MemTotal: 16384 kB\nMemAvailable: 8192 kB\nSwapTotal: 2048 kB\nSwapFree: 1024 kB\n");
    assert_eq!(mi.total_kb, 16384);
    assert_eq!(mi.available_kb, 8192);
    assert_eq!(mi.swap_total_kb, 2048);
    assert_eq!(mi.swap_free_kb, 1024);

    // /proc/stat
    let st = parse_proc_stat(b"cpu  10 20 30 40 5 0 0 0\ncpu0 5 10 15 20 2 0 0 0\n");
    assert_eq!(st.core_count, 1);
    assert_eq!(st.total[0], 105);
    assert_eq!(st.idle[0], 45);
    assert_eq!(st.total[1], 52);
    assert_eq!(st.idle[1], 22);

    // /proc/diskstats (whole disks only, skip partitions and loop)
    let ds = parse_diskstats(
        b" 259       0 nvme0n1 10 0 200 0 5 0 400 0 0 0 0\n 259       1 nvme0n1p1 10 0 200 0 5 0 400 0 0 0 0\n   7       0 loop0 1 0 100 0 0 0 0 0 0 0 0\n",
    );
    assert_eq!(ds.read_sectors, 200);
    assert_eq!(ds.write_sectors, 400);

    // /proc/net/dev (skips lo)
    let nd = parse_net_dev(
        b"Inter-|   Receive |  Transmit\n face |bytes packets errs drop fifo frame compressed multicast|bytes packets\n    lo: 99999 1 0 0 0 0 0 0 99999 1 0 0 0 0 0 0\n  eth0: 10240 10 0 0 0 0 0 0 20480 20 0 0 0 0 0 0\n",
    );
    assert_eq!(nd.rx_bytes, 10240);
    assert_eq!(nd.tx_bytes, 20480);

    // /proc/cpuinfo
    let mut model = StackString::<48>::new();
    parse_cpuinfo_model(
        b"processor\t: 0\nmodel name\t: AMD Ryzen 5 5600X 6-Core Processor\n",
        &mut model,
    );
    assert_eq!(model.as_str(), "AMD Ryzen 5 5600X 6-Core Processor");
}

#[test]
fn test_format_all_31_metrics() {
    let mut snap = TelemetrySnapshot::empty();
    snap.gpu_available = true;
    snap.gpu_backend = GpuBackend::Nvml;
    snap.gpu_model = StackString::from_str_trunc("NVIDIA GTX 1660 SUPER");
    snap.gpu_load_pct = 94.0;
    snap.gpu_clock_mhz = 1860;
    snap.gpu_vram_clock_mhz = 7000;
    snap.gpu_vram_used_mb = 4096.0;
    snap.gpu_vram_total_mb = 6144.0;
    snap.gpu_bandwidth_pct = 55.0;
    snap.gpu_temp_c = 68.0;
    snap.gpu_fan_pct = 62;
    snap.gpu_power_w = 112.5;

    snap.cpu_model = StackString::from_str_trunc("Ryzen 5 5600X");
    snap.cpu_load_pct = 38.0;
    snap.cpu_clock_mhz = 4200;
    snap.cpu_temp_c = 61.0;
    snap.cpu_power_w = 48.2;
    snap.cpu_power_source = CpuPowerSource::Rapl;
    snap.core_count = 2;
    snap.core_loads[0] = 40.0;
    snap.core_loads[1] = 36.0;
    snap.core_clocks[0] = 4200;
    snap.core_clocks[1] = 4150;

    snap.ram_used_mb = 11673.6;
    snap.ram_total_mb = 16384.0;
    snap.game_ram_mb = 2560.0;
    snap.swap_used_mb = 512.0;
    snap.swap_total_mb = 4096.0;
    snap.mem_psi_some_pct = 1.5;

    snap.battery_available = true;
    snap.battery_pct = 82.0;
    snap.battery_watts = 18.5;
    snap.battery_status = BatteryStatus::Discharging;

    snap.disk_read_mbs = 12.4;
    snap.disk_write_mbs = 3.2;
    snap.nvme_temp_c = 38.0;
    snap.net_rx_kbs = 240.0;
    snap.net_tx_kbs = 45.0;
    snap.system_time = StackString::from_str_trunc("14:30");
    snap.render_api = StackString::from_str_trunc("VULKAN");

    assert_eq!(MAX_CPU_CORES, 64);

    let mut out = StackString::<64>::new();
    for &metric in MetricType::ALL {
        snap.format_metric(metric, &mut out);
        assert!(
            !out.is_empty(),
            "metric {:?} formatted to empty string",
            metric
        );
    }

    snap.format_metric(MetricType::GpuTemp, &mut out);
    assert_eq!(out.as_str(), "68°C");

    snap.format_metric(MetricType::GpuPower, &mut out);
    assert_eq!(out.as_str(), "112.5W");

    snap.format_metric(MetricType::CpuPower, &mut out);
    assert_eq!(out.as_str(), "48.2W");

    snap.format_metric(MetricType::MemPressure, &mut out);
    assert_eq!(out.as_str(), "1.5%");

    snap.format_metric(MetricType::EngineApi, &mut out);
    assert_eq!(out.as_str(), "VULKAN");

    snap.format_metric(MetricType::SystemClock, &mut out);
    assert_eq!(out.as_str(), "14:30");
}

#[test]
fn test_amd_drm_rapl_and_system_sensors_mock() {
    let tmp = TempDir::new().expect("tempdir");
    let proc_root = tmp.path().join("proc");
    let sys_root = tmp.path().join("sys");

    // AMD DRM card + hwmon
    let card = sys_root.join("class/drm/card0");
    write_file(&card.join("device/vendor"), "0x1002\n");
    write_file(&card.join("device/gpu_busy_percent"), "88\n");
    write_file(&card.join("device/mem_info_vram_used"), "2147483648\n");
    write_file(&card.join("device/mem_info_vram_total"), "8589934592\n");
    write_file(&card.join("device/hwmon/hwmon0/temp1_input"), "64000\n");
    write_file(&card.join("device/hwmon/hwmon0/power1_average"), "145000000\n");

    // RAPL energy_uj + CPU hwmon temp
    let rapl = sys_root.join("class/powercap/intel-rapl:0");
    write_file(&rapl.join("energy_uj"), "100000000\n");
    write_file(&rapl.join("max_energy_range_uj"), "262143328850\n");
    write_file(&sys_root.join("class/hwmon/hwmon1/name"), "k10temp\n");
    write_file(&sys_root.join("class/hwmon/hwmon1/temp1_input"), "55000\n");

    // NVMe temp + Battery + Diskstats + Net + PSI
    write_file(&sys_root.join("class/hwmon/hwmon2/name"), "nvme\n");
    write_file(&sys_root.join("class/hwmon/hwmon2/temp1_input"), "41000\n");
    write_file(&sys_root.join("class/power_supply/BAT0/capacity"), "77\n");
    write_file(&sys_root.join("class/power_supply/BAT0/status"), "Discharging\n");
    write_file(&sys_root.join("class/power_supply/BAT0/power_now"), "15000000\n");
    write_file(
        &proc_root.join("pressure/memory"),
        "some avg10=2.50 avg60=1.00 avg300=0.50 total=99\n",
    );
    write_file(
        &proc_root.join("diskstats"),
        " 259 0 nvme0n1 1 0 2048 0 1 0 1024 0 0 0 0\n",
    );
    write_file(
        &proc_root.join("net/dev"),
        "Inter-|\n face |bytes\n eth0: 102400 0 0 0 0 0 0 0 51200 0 0 0 0 0 0 0\n",
    );

    let mut poller = SensorPoller::init_with_roots(
        proc_root.to_str().unwrap(),
        sys_root.to_str().unwrap(),
    );
    assert!(!poller.nvml_dlopen_attempted());

    let snap1 = poller.tick_once(1_000_000_000);
    assert!(snap1.gpu_available);
    assert_eq!(snap1.gpu_backend, GpuBackend::AmdDrm);
    assert!((snap1.gpu_load_pct - 88.0).abs() < 0.1);
    assert!((snap1.gpu_temp_c - 64.0).abs() < 0.1);
    assert!((snap1.gpu_power_w - 145.0).abs() < 0.1);
    assert!((snap1.gpu_vram_used_mb - 2048.0).abs() < 0.5);
    assert!((snap1.gpu_vram_total_mb - 8192.0).abs() < 0.5);
    assert!((snap1.cpu_temp_c - 55.0).abs() < 0.1);
    assert_eq!(snap1.cpu_power_source, CpuPowerSource::Rapl);
    assert!((snap1.nvme_temp_c - 41.0).abs() < 0.1);
    assert!(snap1.battery_available);
    assert!((snap1.battery_pct - 77.0).abs() < 0.1);
    assert!((snap1.battery_watts - 15.0).abs() < 0.1);
    assert_eq!(snap1.battery_status, BatteryStatus::Discharging);
    assert!((snap1.mem_psi_some_pct - 2.5).abs() < 0.01);

    // Advance RAPL by +50 J in 1.0s => 50 W
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .open(rapl.join("energy_uj"))
            .unwrap();
        f.set_len(0).unwrap();
        f.seek(SeekFrom::Start(0)).unwrap();
        writeln!(f, "150000000").unwrap();
    }
    let snap2 = poller.tick_once(2_000_000_000);
    assert_eq!(snap2.cpu_power_source, CpuPowerSource::Rapl);
    assert!(
        (snap2.cpu_power_w - 50.0).abs() < 0.5,
        "expected ~50W from RAPL delta, got {}",
        snap2.cpu_power_w
    );
}

#[test]
fn test_sensor_hub_start_read_and_stop() {
    use dolphin_hud_sensors::SensorHub;

    let hub = SensorHub::start();
    hub.set_render_api("VULKAN");
    let snap = hub.read_snapshot();
    assert_eq!(snap.render_api.as_str(), "VULKAN");
    hub.stop();
}
