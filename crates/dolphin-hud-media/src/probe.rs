//! Host `ffmpeg` capability probing (version, HW encoders, `pulse` demuxer) and PipeWire-Pulse
//! socket detection. Shared by `RecorderSession` and `dolphin-hud doctor`.

use crate::locate::{is_sandboxed_env, locate_host_ffmpeg, sanitize_child_env};
use dolphin_hud_core::RecordEncoderPref;
use dolphin_hud_core::format::fmt_u32;
use dolphin_hud_sys::os::{
    RawFd, get_env, getuid, monotonic_ns, read_fd_nonblock, unix_socket_connectable,
};
use dolphin_hud_sys::{StackString, StackVec, proc, thread};

const EAGAIN: i32 = 11;
const PROBE_TIMEOUT_NS: u64 = 3_000_000_000;

/// Hardware and software video encoders detected in the host `ffmpeg` binary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EncoderCaps {
    pub h264_nvenc: bool,
    pub hevc_nvenc: bool,
    pub h264_vaapi: bool,
    pub h264_vulkan: bool,
    pub libx264: bool,
}

impl EncoderCaps {
    /// Returns `true` if any GPU hardware encoder is available.
    pub const fn any_hw(&self) -> bool {
        self.h264_nvenc || self.hevc_nvenc || self.h264_vaapi || self.h264_vulkan
    }

    /// Returns `true` if at least one supported encoder is available.
    pub const fn any(&self) -> bool {
        self.any_hw() || self.libx264
    }

    /// Selects the best matching FFmpeg encoder name for `pref`, or `None` if unavailable.
    pub const fn select(&self, pref: RecordEncoderPref) -> Option<&'static str> {
        match pref {
            RecordEncoderPref::Auto => {
                if self.h264_nvenc {
                    Some("h264_nvenc")
                } else if self.h264_vaapi {
                    Some("h264_vaapi")
                } else if self.h264_vulkan {
                    Some("h264_vulkan")
                } else if self.libx264 {
                    Some("libx264")
                } else if self.hevc_nvenc {
                    Some("hevc_nvenc")
                } else {
                    None
                }
            }
            RecordEncoderPref::H264Nvenc => {
                if self.h264_nvenc {
                    Some("h264_nvenc")
                } else {
                    None
                }
            }
            RecordEncoderPref::HevcNvenc => {
                if self.hevc_nvenc {
                    Some("hevc_nvenc")
                } else {
                    None
                }
            }
            RecordEncoderPref::H264Vaapi => {
                if self.h264_vaapi {
                    Some("h264_vaapi")
                } else {
                    None
                }
            }
            RecordEncoderPref::H264Vulkan => {
                if self.h264_vulkan {
                    Some("h264_vulkan")
                } else {
                    None
                }
            }
            RecordEncoderPref::Libx264 => {
                if self.libx264 {
                    Some("libx264")
                } else {
                    None
                }
            }
        }
    }
}

/// Summary of host `ffmpeg` availability, encoders, audio demuxer, and sandbox status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostFfmpegReport {
    pub bin_path: Option<StackString<256>>,
    pub version: StackString<64>,
    pub encoders: EncoderCaps,
    pub has_pulse_demuxer: bool,
    pub pulse_socket_ready: bool,
    pub sandboxed: bool,
}

impl Default for HostFfmpegReport {
    fn default() -> Self {
        Self {
            bin_path: None,
            version: StackString::new(),
            encoders: EncoderCaps::default(),
            has_pulse_demuxer: false,
            pulse_socket_ready: false,
            sandboxed: false,
        }
    }
}

/// Checks whether a PulseAudio / PipeWire-Pulse socket is reachable (`$PULSE_SERVER` or
/// `$XDG_RUNTIME_DIR/pulse/native` or `/run/user/<uid>/pulse/native`).
pub fn probe_pulse_socket() -> bool {
    if let Some(raw) = get_env(b"PULSE_SERVER")
        && let Ok(server) = core::str::from_utf8(raw)
    {
        let trimmed = server.trim();
        if !trimmed.is_empty() {
            if let Some(unix_path) = trimmed.strip_prefix("unix:") {
                return unix_socket_connectable(unix_path);
            }
            if trimmed.starts_with('/') {
                return unix_socket_connectable(trimmed);
            }
            if trimmed.starts_with("tcp:")
                || trimmed.starts_with("tcp4:")
                || trimmed.starts_with("tcp6:")
            {
                return true;
            }
        }
    }

    if let Some(raw) = get_env(b"XDG_RUNTIME_DIR")
        && let Ok(dir) = core::str::from_utf8(raw)
    {
        let clean = dir.trim().trim_end_matches('/');
        if !clean.is_empty() {
            let mut path = StackString::<256>::new();
            let _ = path.push_str(clean);
            let _ = path.push_str("/pulse/native");
            if unix_socket_connectable(path.as_str()) {
                return true;
            }
        }
    }

    let mut fallback = StackString::<256>::new();
    let _ = fallback.push_str("/run/user/");
    fmt_u32(&mut fallback, getuid());
    let _ = fallback.push_str("/pulse/native");
    unix_socket_connectable(fallback.as_str())
}

fn drain_discard(fd: Option<RawFd>) {
    let Some(fd) = fd else {
        return;
    };
    let mut tmp = [0u8; 512];
    loop {
        match read_fd_nonblock(fd, &mut tmp) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

fn run_ffmpeg_stdout_lines<F: FnMut(&str)>(
    bin_path: &StackString<256>,
    extra_args: &[&str],
    env_ptrs: &[*const u8],
    mut on_line: F,
) {
    let mut arg_storage = StackVec::<StackString<64>, 8>::new();
    for &arg in extra_args {
        if arg_storage.is_full() {
            break;
        }
        let _ = arg_storage.push(StackString::from_str_trunc(arg));
    }

    let mut argv = [core::ptr::null::<u8>(); 10];
    argv[0] = bin_path.as_c_str();
    let mut argc = 1usize;
    for item in arg_storage.as_slice() {
        if argc + 1 >= argv.len() {
            break;
        }
        argv[argc] = item.as_c_str();
        argc += 1;
    }
    argv[argc] = core::ptr::null();

    // SAFETY: `argv` points to `bin_path` and `arg_storage` entries (all NUL-terminated);
    // `env_ptrs` points to caller-owned NUL-terminated sanitized environment strings.
    let Some(mut child) =
        (unsafe { proc::spawn_piped(&argv[..=argc], env_ptrs, false, true, true) })
    else {
        return;
    };

    if let Some(fd) = child.stdout_fd {
        let _ = proc::set_nonblocking(fd, true);
    }
    if let Some(fd) = child.stderr_fd {
        let _ = proc::set_nonblocking(fd, true);
    }

    let deadline = monotonic_ns().saturating_add(PROBE_TIMEOUT_NS);
    let mut read_buf = [0u8; 4096];
    let mut line_buf = StackString::<512>::new();
    let mut stdout_eof = child.stdout_fd.is_none();
    let mut exited = false;

    while !stdout_eof || !exited {
        let mut made_progress = false;

        if !stdout_eof && let Some(fd) = child.stdout_fd {
            match read_fd_nonblock(fd, &mut read_buf) {
                Ok(0) => {
                    stdout_eof = true;
                    if !line_buf.is_empty() {
                        on_line(line_buf.as_str());
                        line_buf.clear();
                    }
                    made_progress = true;
                }
                Ok(n) => {
                    made_progress = true;
                    for &b in &read_buf[..n] {
                        if b == b'\n' {
                            on_line(line_buf.as_str());
                            line_buf.clear();
                        } else if b != b'\r' {
                            let ch = if b.is_ascii() { b as char } else { '?' };
                            let _ = line_buf.push(ch);
                        }
                    }
                }
                Err(EAGAIN) => {}
                Err(_) => {
                    stdout_eof = true;
                }
            }
        }

        drain_discard(child.stderr_fd);

        if !exited && child.try_wait().is_some() {
            exited = true;
            made_progress = true;
        }

        if monotonic_ns() >= deadline {
            let _ = child.kill_wait();
            break;
        }

        if !made_progress {
            thread::sleep_ms(2);
        }
    }

    if !line_buf.is_empty() {
        on_line(line_buf.as_str());
    }
}

fn parse_version_line(line: &str, out: &mut StackString<64>) {
    if !out.is_empty() {
        return;
    }
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix("ffmpeg version ") {
        let ver = rest.split_whitespace().next().unwrap_or("");
        if !ver.is_empty() {
            let _ = out.push_str(ver);
        }
    }
}

fn parse_encoder_line(line: &str, caps: &mut EncoderCaps) {
    let mut tokens = line.split_whitespace();
    let Some(first) = tokens.next() else {
        return;
    };
    let name = match tokens.next() {
        Some(second) if first.starts_with('V') => second,
        _ => first,
    };
    match name {
        "h264_nvenc" => caps.h264_nvenc = true,
        "hevc_nvenc" => caps.hevc_nvenc = true,
        "h264_vaapi" => caps.h264_vaapi = true,
        "h264_vulkan" => caps.h264_vulkan = true,
        "libx264" => caps.libx264 = true,
        _ => {}
    }
}

fn parse_demuxer_line(line: &str, has_pulse: &mut bool) {
    if *has_pulse {
        return;
    }
    let mut tokens = line.split_whitespace();
    let Some(first) = tokens.next() else {
        return;
    };
    if first == "pulse" {
        *has_pulse = true;
        return;
    }
    if first.contains('D')
        && let Some(second) = tokens.next()
        && (second == "pulse" || (second == "d" && tokens.next() == Some("pulse")))
    {
        *has_pulse = true;
    }
}

/// Probes host `ffmpeg` binary, version, supported encoders, `pulse` demuxer, PipeWire-Pulse
/// socket readiness, and sandbox environment status.
pub fn probe_host_ffmpeg() -> HostFfmpegReport {
    let mut report = HostFfmpegReport {
        bin_path: locate_host_ffmpeg(),
        version: StackString::new(),
        encoders: EncoderCaps::default(),
        has_pulse_demuxer: false,
        pulse_socket_ready: probe_pulse_socket(),
        sandboxed: is_sandboxed_env(),
    };

    let Some(ref bin_path) = report.bin_path else {
        return report;
    };

    let mut env_storage = StackVec::<StackString<512>, 128>::new();
    sanitize_child_env(&mut env_storage);
    let mut env_ptrs = [core::ptr::null::<u8>(); 129];
    for (i, item) in env_storage.as_slice().iter().enumerate() {
        env_ptrs[i] = item.as_c_str();
    }
    let env_slice = &env_ptrs[..=env_storage.len()];

    run_ffmpeg_stdout_lines(bin_path, &["-version"], env_slice, |line| {
        parse_version_line(line, &mut report.version);
    });

    run_ffmpeg_stdout_lines(
        bin_path,
        &["-hide_banner", "-encoders"],
        env_slice,
        |line| {
            parse_encoder_line(line, &mut report.encoders);
        },
    );

    run_ffmpeg_stdout_lines(
        bin_path,
        &["-hide_banner", "-demuxers"],
        env_slice,
        |line| {
            parse_demuxer_line(line, &mut report.has_pulse_demuxer);
        },
    );

    report
}
