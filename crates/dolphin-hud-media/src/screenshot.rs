//! Asynchronous `#![no_std]` screenshot saver (`dhud_shot` background thread).
//! Owns the captured `MmapBuf` frame and unmaps it cleanly upon PNG encoding completion.

use crate::format_utc_timestamp;
use crate::png::encode_png_rgb24;
use core::ffi::c_void;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};
use dolphin_hud_core::ScreenshotQuality;
use dolphin_hud_core::format::fmt_u32;
use dolphin_hud_core::paths::pictures_dir;
use dolphin_hud_sys::os::realtime_sec;
use dolphin_hud_sys::thread::{self, ThreadHandle};
use dolphin_hud_sys::{FutexMutex, MmapBuf, Seqlock, StackString};

const MAX_CONCURRENT_SHOTS: usize = 4;

struct ScreenshotJob {
    buf: MmapBuf,
    width: u32,
    height: u32,
    is_bgra: bool,
    quality: ScreenshotQuality,
    out_path: StackString<256>,
}

/// Snapshot of the most recent asynchronous screenshot save operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenshotStatus {
    pub saved_count: u32,
    pub failed_count: u32,
    pub last_ok: bool,
    pub last_path: StackString<256>,
}

impl ScreenshotStatus {
    pub const fn new() -> Self {
        Self {
            saved_count: 0,
            failed_count: 0,
            last_ok: false,
            last_path: StackString::new(),
        }
    }
}

impl Default for ScreenshotStatus {
    fn default() -> Self {
        Self::new()
    }
}

static SHOT_SLOTS: FutexMutex<[Option<ScreenshotJob>; MAX_CONCURRENT_SHOTS]> =
    FutexMutex::new([const { None }; MAX_CONCURRENT_SHOTS]);
static LAST_SHOT_STATUS: Seqlock<ScreenshotStatus> = Seqlock::new(ScreenshotStatus::new());
static SHOT_TIMESTAMP_SEQ: FutexMutex<(i64, u32)> = FutexMutex::new((i64::MIN, 0));
static ACTIVE_SHOT_THREADS: AtomicU32 = AtomicU32::new(0);

/// Waits up to `max_ms` for any detached `dhud_shot` background threads to finish before library
/// unload (`dlclose`) so unmapped code is never executed.
pub fn wait_active_screenshots(max_ms: u32) {
    let mut waited = 0u32;
    while ACTIVE_SHOT_THREADS.load(Ordering::Acquire) > 0 && waited < max_ms {
        thread::sleep_ms(10);
        waited = waited.saturating_add(10);
    }
}

/// Returns the latest asynchronous screenshot completion status lock-free via `Seqlock`.
pub fn last_screenshot_status() -> ScreenshotStatus {
    LAST_SHOT_STATUS.read()
}

extern "C" fn shot_thread_entry(arg: *mut c_void) -> *mut c_void {
    struct ActiveGuard;
    impl Drop for ActiveGuard {
        fn drop(&mut self) {
            ACTIVE_SHOT_THREADS.fetch_sub(1, Ordering::Release);
        }
    }
    let _active_guard = ActiveGuard;

    let slot_idx = arg as usize;
    let job = {
        let mut slots = SHOT_SLOTS.lock();
        if slot_idx < MAX_CONCURRENT_SHOTS {
            slots[slot_idx].take()
        } else {
            None
        }
    };

    let Some(job) = job else {
        return ptr::null_mut();
    };

    let ok = encode_png_rgb24(
        job.width,
        job.height,
        job.buf.as_slice(),
        job.is_bgra,
        job.quality,
        job.out_path.as_str(),
    )
    .is_ok();

    let saved_path = job.out_path;
    // Explicitly drop `job` (unmapping `job.buf`) before publishing status.
    drop(job);

    LAST_SHOT_STATUS.update(|st| {
        if ok {
            st.saved_count = st.saved_count.saturating_add(1);
        } else {
            st.failed_count = st.failed_count.saturating_add(1);
        }
        st.last_ok = ok;
        st.last_path = saved_path;
    });

    ptr::null_mut()
}

/// Spawns background thread `dhud_shot` to encode `buf` as a PNG at an explicit `out_path` and
/// returns its joinable [`ThreadHandle`]. If spawning fails or all concurrent slots are full,
/// `buf` is dropped (`munmap`ped) immediately and `None` is returned.
pub fn spawn_screenshot_save_to_path(
    buf: MmapBuf,
    width: u32,
    height: u32,
    is_bgra: bool,
    quality: ScreenshotQuality,
    out_path: StackString<256>,
) -> Option<ThreadHandle> {
    let job = ScreenshotJob {
        buf,
        width,
        height,
        is_bgra,
        quality,
        out_path,
    };

    let slot_idx = {
        let mut slots = SHOT_SLOTS.lock();
        let mut found = None;
        for (i, slot) in slots.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = Some(job);
                found = Some(i);
                break;
            }
        }
        found
    };

    let Some(idx) = slot_idx else {
        LAST_SHOT_STATUS.update(|st| {
            st.failed_count = st.failed_count.saturating_add(1);
            st.last_ok = false;
        });
        return None;
    };

    ACTIVE_SHOT_THREADS.fetch_add(1, Ordering::AcqRel);
    match thread::spawn_named(b"dhud_shot", shot_thread_entry, idx as *mut c_void) {
        Some(handle) => Some(handle),
        None => {
            ACTIVE_SHOT_THREADS.fetch_sub(1, Ordering::Release);
            // Reclaim and drop `MmapBuf` cleanly if thread creation failed.
            let _ = SHOT_SLOTS.lock()[idx].take();
            LAST_SHOT_STATUS.update(|st| {
                st.failed_count = st.failed_count.saturating_add(1);
                st.last_ok = false;
            });
            None
        }
    }
}

fn build_screenshot_path() -> StackString<256> {
    let now = realtime_sec();
    let seq = {
        let mut guard = SHOT_TIMESTAMP_SEQ.lock();
        if guard.0 == now {
            guard.1 = guard.1.saturating_add(1);
        } else {
            guard.0 = now;
            guard.1 = 0;
        }
        guard.1
    };

    let dir = pictures_dir();
    let mut ts = StackString::<32>::new();
    format_utc_timestamp(now, &mut ts);

    let mut path = StackString::<256>::new();
    let _ = path.push_str(dir.as_str().trim_end_matches('/'));
    let _ = path.push_str("/DolphinHUD_");
    let _ = path.push_str(ts.as_str());
    if seq > 0 {
        let _ = path.push('_');
        fmt_u32(&mut path, seq);
    }
    let _ = path.push_str(".png");
    path
}

/// Spawns detached background thread `dhud_shot` to encode `buf` as an RGB24 PNG into
/// `pictures_dir()/DolphinHUD_<timestamp>.png`. `buf` is automatically unmapped once done.
pub fn spawn_screenshot_save(
    buf: MmapBuf,
    width: u32,
    height: u32,
    is_bgra: bool,
    quality: ScreenshotQuality,
) {
    let out_path = build_screenshot_path();
    if let Some(handle) =
        spawn_screenshot_save_to_path(buf, width, height, is_bgra, quality, out_path)
    {
        handle.detach();
    }
}
