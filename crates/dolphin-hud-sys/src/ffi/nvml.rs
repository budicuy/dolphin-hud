use crate::dl::DynLib;
use core::ffi::{c_char, c_void};

pub type NvmlReturn = u32;
/// Opaque NVML device handle (`nvmlDevice_t`, ABI-identical to `*mut c_void`).
///
/// Inner pointer is private so safe code cannot forge invalid handles.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NvmlDevice(*mut c_void);

// SAFETY: NVML device handles are opaque thread-safe identifiers.
unsafe impl Send for NvmlDevice {}
// SAFETY: NVML device handles may be queried across threads.
unsafe impl Sync for NvmlDevice {}

impl NvmlDevice {
    #[inline]
    pub const fn null() -> Self {
        Self(core::ptr::null_mut())
    }

    #[inline]
    pub fn is_null(self) -> bool {
        self.0.is_null()
    }

    #[inline]
    pub const fn as_raw(self) -> *mut c_void {
        self.0
    }
}

pub const NVML_SUCCESS: NvmlReturn = 0;
pub const NVML_TEMPERATURE_GPU: u32 = 0;
pub const NVML_CLOCK_GRAPHICS: u32 = 0;
pub const NVML_CLOCK_MEM: u32 = 2;

/// `nvmlUtilization_t` C ABI struct (8 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NvmlUtilization {
    pub gpu: u32,
    pub memory: u32,
}

/// `nvmlMemory_t` C ABI struct (24 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NvmlMemory {
    pub total: u64,
    pub free: u64,
    pub used: u64,
}

/// Lazy `dlopen("libnvidia-ml.so.1")` wrapper for NVIDIA GPU telemetry.
///
/// Callers MUST verify the target NVIDIA PCI device is not in D3cold `suspended` state before
/// invoking [`NvmlApi::load`].
pub struct NvmlApi {
    _lib: DynLib,
    shutdown: unsafe extern "C" fn() -> NvmlReturn,
    device_get_count: unsafe extern "C" fn(count: *mut u32) -> NvmlReturn,
    device_get_handle_by_index:
        unsafe extern "C" fn(index: u32, device: *mut NvmlDevice) -> NvmlReturn,
    device_get_name:
        unsafe extern "C" fn(device: NvmlDevice, name: *mut c_char, length: u32) -> NvmlReturn,
    device_get_temperature:
        unsafe extern "C" fn(device: NvmlDevice, sensor_type: u32, temp: *mut u32) -> NvmlReturn,
    device_get_utilization:
        unsafe extern "C" fn(device: NvmlDevice, util: *mut NvmlUtilization) -> NvmlReturn,
    device_get_memory_info:
        unsafe extern "C" fn(device: NvmlDevice, mem: *mut NvmlMemory) -> NvmlReturn,
    device_get_clock_info:
        unsafe extern "C" fn(device: NvmlDevice, clock_type: u32, clock: *mut u32) -> NvmlReturn,
    device_get_power_usage: Option<unsafe extern "C" fn(device: NvmlDevice, power: *mut u32) -> NvmlReturn>,
    device_get_fan_speed: Option<unsafe extern "C" fn(device: NvmlDevice, speed: *mut u32) -> NvmlReturn>,
}

impl NvmlApi {
    /// Lazily loads `libnvidia-ml.so.1` and initializes NVML via `nvmlInit_v2`.
    ///
    /// # Safety
    /// Dynamically loads and initializes the NVIDIA Management Library.
    pub unsafe fn load() -> Option<Self> {
        let lib = unsafe { DynLib::open(c"libnvidia-ml.so.1") }?;
        let init: unsafe extern "C" fn() -> NvmlReturn = unsafe {
            lib.symbol(c"nvmlInit_v2")
                .or_else(|| lib.symbol(c"nvmlInit"))?
        };
        let shutdown = unsafe { lib.symbol(c"nvmlShutdown")? };
        let device_get_count = unsafe {
            lib.symbol(c"nvmlDeviceGetCount_v2")
                .or_else(|| lib.symbol(c"nvmlDeviceGetCount"))?
        };
        let device_get_handle_by_index = unsafe {
            lib.symbol(c"nvmlDeviceGetHandleByIndex_v2")
                .or_else(|| lib.symbol(c"nvmlDeviceGetHandleByIndex"))?
        };
        let device_get_name = unsafe { lib.symbol(c"nvmlDeviceGetName")? };
        let device_get_temperature = unsafe { lib.symbol(c"nvmlDeviceGetTemperature")? };
        let device_get_utilization = unsafe { lib.symbol(c"nvmlDeviceGetUtilizationRates")? };
        let device_get_memory_info = unsafe { lib.symbol(c"nvmlDeviceGetMemoryInfo")? };
        let device_get_clock_info = unsafe { lib.symbol(c"nvmlDeviceGetClockInfo")? };
        let device_get_power_usage = unsafe { lib.symbol(c"nvmlDeviceGetPowerUsage") };
        let device_get_fan_speed = unsafe { lib.symbol(c"nvmlDeviceGetFanSpeed") };

        if unsafe { init() } != NVML_SUCCESS {
            return None;
        }

        Some(Self {
            _lib: lib,
            shutdown,
            device_get_count,
            device_get_handle_by_index,
            device_get_name,
            device_get_temperature,
            device_get_utilization,
            device_get_memory_info,
            device_get_clock_info,
            device_get_power_usage,
            device_get_fan_speed,
        })
    }

    pub fn device_count(&self) -> Option<u32> {
        let mut count = 0u32;
        let rc = unsafe { (self.device_get_count)(&mut count) };
        (rc == NVML_SUCCESS).then_some(count)
    }

    pub fn device_by_index(&self, index: u32) -> Option<NvmlDevice> {
        let mut dev = NvmlDevice::null();
        let rc = unsafe { (self.device_get_handle_by_index)(index, &mut dev) };
        (rc == NVML_SUCCESS && !dev.is_null()).then_some(dev)
    }

    /// Reads the GPU model name into `buf` (NUL-terminated). Returns length excluding NUL.
    pub fn device_name(&self, dev: NvmlDevice, buf: &mut [u8; 96]) -> Option<usize> {
        buf.fill(0);
        let rc = unsafe {
            (self.device_get_name)(dev, buf.as_mut_ptr().cast::<c_char>(), buf.len() as u32)
        };
        if rc != NVML_SUCCESS {
            return None;
        }
        let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        Some(len)
    }

    pub fn temperature_c(&self, dev: NvmlDevice) -> Option<u32> {
        let mut temp = 0u32;
        let rc = unsafe { (self.device_get_temperature)(dev, NVML_TEMPERATURE_GPU, &mut temp) };
        (rc == NVML_SUCCESS).then_some(temp)
    }

    pub fn utilization(&self, dev: NvmlDevice) -> Option<NvmlUtilization> {
        let mut util = NvmlUtilization::default();
        let rc = unsafe { (self.device_get_utilization)(dev, &mut util) };
        (rc == NVML_SUCCESS).then_some(util)
    }

    pub fn memory_info(&self, dev: NvmlDevice) -> Option<NvmlMemory> {
        let mut mem = NvmlMemory::default();
        let rc = unsafe { (self.device_get_memory_info)(dev, &mut mem) };
        (rc == NVML_SUCCESS).then_some(mem)
    }

    pub fn clock_graphics_mhz(&self, dev: NvmlDevice) -> Option<u32> {
        let mut mhz = 0u32;
        let rc = unsafe { (self.device_get_clock_info)(dev, NVML_CLOCK_GRAPHICS, &mut mhz) };
        (rc == NVML_SUCCESS).then_some(mhz)
    }

    pub fn clock_mem_mhz(&self, dev: NvmlDevice) -> Option<u32> {
        let mut mhz = 0u32;
        let rc = unsafe { (self.device_get_clock_info)(dev, NVML_CLOCK_MEM, &mut mhz) };
        (rc == NVML_SUCCESS).then_some(mhz)
    }

    pub fn power_mw(&self, dev: NvmlDevice) -> Option<u32> {
        let f = self.device_get_power_usage?;
        let mut mw = 0u32;
        let rc = unsafe { f(dev, &mut mw) };
        (rc == NVML_SUCCESS).then_some(mw)
    }

    pub fn fan_speed_pct(&self, dev: NvmlDevice) -> Option<u32> {
        let f = self.device_get_fan_speed?;
        let mut pct = 0u32;
        let rc = unsafe { f(dev, &mut pct) };
        (rc == NVML_SUCCESS).then_some(pct)
    }
}

impl Drop for NvmlApi {
    fn drop(&mut self) {
        // SAFETY: `nvmlInit_v2` succeeded in `load()`.
        unsafe {
            let _ = (self.shutdown)();
        }
    }
}
