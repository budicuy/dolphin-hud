#![cfg_attr(not(test), no_std)]

pub mod locate;
pub mod png;
pub mod probe;
pub mod recorder;
pub mod screenshot;

use dolphin_hud_core::format::fmt_u32;
use dolphin_hud_sys::StackString;

/// Errors returned by `dolphin-hud-media` encoders and I/O helpers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaError {
    InvalidDimensions,
    InvalidBufferLength,
    AllocFailed,
    IoError,
    EncodeFailed,
}

pub use locate::{
    is_sandboxed_env, locate_host_ffmpeg, locate_host_ffmpeg_with, sanitize_child_env,
    sanitize_env_entries,
};
pub use png::{adler32, crc32, encode_png_rgb24};
pub use probe::{EncoderCaps, HostFfmpegReport, probe_host_ffmpeg, probe_pulse_socket};
pub use recorder::{RecorderSession, RecorderUiStatus, STDERR_RING_CAP, StderrRing};
pub use screenshot::{
    ScreenshotStatus, last_screenshot_status, spawn_screenshot_save, spawn_screenshot_save_to_path,
    wait_active_screenshots,
};

/// Formats UNIX epoch seconds as a compact UTC timestamp `YYYYMMDD_HHMMSS`.
pub(crate) fn format_utc_timestamp(unix_sec: i64, out: &mut StackString<32>) {
    out.clear();
    let secs = if unix_sec < 0 { 0 } else { unix_sec };
    let days = secs / 86_400;
    let rem = (secs % 86_400) as u32;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Howard Hinnant's civil-from-days algorithm (Gregorian calendar).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = (if month <= 2 { y + 1 } else { y }).clamp(1970, 9999) as u32;

    push_pad4(out, year);
    push_pad2(out, month);
    push_pad2(out, day);
    let _ = out.push('_');
    push_pad2(out, hour);
    push_pad2(out, minute);
    push_pad2(out, second);
}

fn push_pad2(out: &mut StackString<32>, v: u32) {
    if v < 10 {
        let _ = out.push('0');
    }
    fmt_u32(out, v);
}

fn push_pad4(out: &mut StackString<32>, v: u32) {
    if v < 1000 {
        let _ = out.push('0');
    }
    if v < 100 {
        let _ = out.push('0');
    }
    if v < 10 {
        let _ = out.push('0');
    }
    fmt_u32(out, v);
}
