#![cfg_attr(not(test), no_std)]

pub mod dl;
pub mod evdev;
pub mod ffi;
pub mod mmap;
pub mod os;
pub mod proc;
pub mod stack;
pub mod sync;
pub mod thread;

pub use dl::DynLib;
pub use mmap::MmapBuf;
pub use stack::{FixedPool, StackString, StackVec};
pub use sync::{FutexGuard, FutexMutex, Seqlock};
