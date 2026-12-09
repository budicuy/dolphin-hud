//! Zero-allocation `#![no_std]` hardware telemetry subsystem (31 metrics, persistent FDs,
//! `pread` stack buffers, NVIDIA D3cold guard, and lock-free `Seqlock` publishing).

#![cfg_attr(not(test), no_std)]

pub mod cpu;
pub mod diag;
pub mod gpu;
pub mod hub;
pub mod memory;
pub mod parse;
pub mod snapshot;
pub mod system;

pub use diag::{DiagItem, DiagStatus, MAX_DIAG_ITEMS, SensorDiagnosticReport};
pub use hub::{SensorHub, SensorPoller};
pub use snapshot::{
    BatteryStatus, CpuPowerSource, GpuBackend, MAX_CPU_CORES, TelemetrySnapshot,
};
