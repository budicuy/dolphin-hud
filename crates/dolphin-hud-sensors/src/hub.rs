//! `SensorPoller` (persistent-FD single-threaded poller) and `SensorHub` (lock-free `Seqlock` singleton).

use crate::cpu::CpuSensor;
use crate::diag::SensorDiagnosticReport;
use crate::gpu::GpuSensor;
use crate::memory::MemorySensor;
use crate::snapshot::TelemetrySnapshot;
use crate::system::SystemSensor;
use core::ffi::c_void;
use core::ptr;
use core::sync::atomic::{AtomicBool, Ordering};
use dolphin_hud_sys::os;
use dolphin_hud_sys::thread::{self, ThreadHandle};
use dolphin_hud_sys::{FutexMutex, Seqlock, StackString};

const POLL_INTERVAL_MS: u32 = 500;
const SLEEP_SLICE_MS: u32 = 50;

/// Stateful, persistent-FD hardware telemetry poller.
///
/// Opens all procfs/sysfs file descriptors once during [`init`](Self::init) /
/// [`init_with_roots`](Self::init_with_roots), performs zero `open`/`close` syscalls per tick,
/// and closes all FDs cleanly on `Drop`.
pub struct SensorPoller {
    cpu: CpuSensor,
    memory: MemorySensor,
    gpu: GpuSensor,
    system: SystemSensor,
    render_api: StackString<16>,
    last_snap: TelemetrySnapshot,
}

impl SensorPoller {
    /// Initializes all sensor FDs against custom `proc_root` and `sys_root` paths (for testing).
    pub fn init_with_roots(proc_root: &str, sys_root: &str) -> Self {
        Self {
            cpu: CpuSensor::init(proc_root, sys_root),
            memory: MemorySensor::init(proc_root),
            gpu: GpuSensor::init(sys_root),
            system: SystemSensor::init(proc_root, sys_root),
            render_api: StackString::new(),
            last_snap: TelemetrySnapshot::empty(),
        }
    }

    /// Initializes all sensor FDs against live Linux `/proc` and `/sys`.
    pub fn init() -> Self {
        Self::init_with_roots("/proc", "/sys")
    }

    /// Sets the active render API label (e.g. `"VULKAN"`, `"OPENGL"`).
    pub fn set_render_api(&mut self, api: &str) {
        self.render_api = StackString::from_str_trunc(api);
    }

    /// Polls all persistent FDs via `pread_at` into stack buffers and returns a fresh snapshot.
    pub fn tick_once(&mut self, now_ns: u64) -> TelemetrySnapshot {
        let mut snap = TelemetrySnapshot::empty();
        snap.timestamp_ns = now_ns;
        snap.render_api = self.render_api;

        self.gpu.poll(&mut snap);
        self.cpu.poll(now_ns, &mut snap);
        self.memory.poll(&mut snap);
        self.system.poll(now_ns, &mut snap);

        self.last_snap = snap;
        snap
    }

    /// Generates a fixed-size diagnostic report summarizing all sensor subsystems.
    pub fn diagnostics(&self) -> SensorDiagnosticReport {
        let mut report = SensorDiagnosticReport::new();
        self.gpu.append_diagnostics(&self.last_snap, &mut report);
        self.cpu.append_diagnostics(&self.last_snap, &mut report);
        self.memory.append_diagnostics(&self.last_snap, &mut report);
        self.system.append_diagnostics(&self.last_snap, &mut report);
        report
    }

    /// Returns `true` if `dlopen("libnvidia-ml.so.1")` was attempted during GPU initialization.
    #[inline]
    pub const fn nvml_dlopen_attempted(&self) -> bool {
        self.gpu.nvml_dlopen_attempted()
    }
}

/// Process-wide background telemetry hub publishing snapshots via lock-free [`Seqlock`].
pub struct SensorHub {
    snapshot: Seqlock<TelemetrySnapshot>,
    diag: Seqlock<SensorDiagnosticReport>,
    render_api: Seqlock<StackString<16>>,
    running: AtomicBool,
    thread_handle: FutexMutex<Option<ThreadHandle>>,
}

static HUB: SensorHub = SensorHub::new();

impl SensorHub {
    const fn new() -> Self {
        Self {
            snapshot: Seqlock::new(TelemetrySnapshot::empty()),
            diag: Seqlock::new(SensorDiagnosticReport::new()),
            render_api: Seqlock::new(StackString::new()),
            running: AtomicBool::new(false),
            thread_handle: FutexMutex::new(None),
        }
    }

    /// Starts the singleton `dhud_sensors` background polling thread (idempotent) and returns `&'static Self`.
    pub fn start() -> &'static Self {
        let mut guard = HUB.thread_handle.lock();
        if guard.is_none() {
            HUB.running.store(true, Ordering::Release);
            let arg = (&HUB as *const SensorHub).cast_mut().cast::<c_void>();
            if let Some(handle) = thread::spawn_named(b"dhud_sensors", sensor_thread_main, arg) {
                *guard = Some(handle);
            } else {
                HUB.running.store(false, Ordering::Release);
            }
        }
        drop(guard);
        &HUB
    }

    /// Reads the latest telemetry snapshot lock-free (< 100 ns on the Present hot path).
    #[inline]
    pub fn read_snapshot(&self) -> TelemetrySnapshot {
        self.snapshot.read()
    }

    /// Reads the latest sensor diagnostic report lock-free.
    #[inline]
    pub fn diagnostics(&self) -> SensorDiagnosticReport {
        self.diag.read()
    }

    /// Updates the reported render API string (e.g. `"VULKAN"` or `"OPENGL"`).
    pub fn set_render_api(&self, api: &str) {
        let label = StackString::from_str_trunc(api);
        self.render_api.write(label);
        self.snapshot.update(|snap| {
            snap.render_api = label;
        });
    }

    /// Signals the background polling thread to stop and joins it cleanly.
    pub fn stop(&self) {
        let mut guard = self.thread_handle.lock();
        self.running.store(false, Ordering::Release);
        if let Some(h) = guard.take() {
            let _ = h.join();
        }
    }
}

extern "C" fn sensor_thread_main(arg: *mut c_void) -> *mut c_void {
    // SAFETY: `arg` points to the `'static` `HUB` singleton.
    let hub = unsafe { &*(arg as *const SensorHub) };
    let mut poller = SensorPoller::init();

    while hub.running.load(Ordering::Acquire) {
        let api = hub.render_api.read();
        poller.set_render_api(api.as_str());

        let snap = poller.tick_once(os::monotonic_ns());
        hub.snapshot.write(snap);
        hub.diag.write(poller.diagnostics());

        let mut slept = 0u32;
        while slept < POLL_INTERVAL_MS && hub.running.load(Ordering::Acquire) {
            thread::sleep_ms(SLEEP_SLICE_MS);
            slept += SLEEP_SLICE_MS;
        }
    }

    ptr::null_mut()
}
