//! Host `ffmpeg` video/audio recorder session (`dhud_recorder` thread, 1 MiB stdin pipe,
//! 4 KiB non-blocking `stderr` ring buffer, automatic single retry in video-only mode on audio
//! startup failure, and automatic segment splitting on frame dimension changes).

use crate::format_utc_timestamp;
use crate::locate::{is_sandboxed_env, locate_host_ffmpeg, sanitize_child_env};
use crate::probe::probe_host_ffmpeg;
use core::ffi::c_void;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use dolphin_hud_core::format::fmt_u32;
use dolphin_hud_core::paths::videos_dir;
use dolphin_hud_core::{RecordAudioMode, RecordEncoderPref, RecordResolution, RecorderConfig};
use dolphin_hud_sys::os::{
    RawFd, mkdir_p, monotonic_ns, read_fd_nonblock, realtime_sec, write_all_fd,
};
use dolphin_hud_sys::proc::{self, ChildProcess, DEFAULT_PIPE_CAPACITY};
use dolphin_hud_sys::thread::{self, ThreadHandle};
use dolphin_hud_sys::{FutexMutex, MmapBuf, Seqlock, StackString, StackVec};

/// Capacity in bytes of the captured `ffmpeg` stderr ring buffer (4 KiB).
pub const STDERR_RING_CAP: usize = 4096;

const MAX_RING_SLOTS: usize = 3;
const EAGAIN: i32 = 11;
const STARTUP_PENDING: u32 = 0;
const STARTUP_OK: u32 = 1;
const STARTUP_FAILED: u32 = 2;

/// Fixed-size 4 KiB circular byte buffer storing the tail of host `ffmpeg` stderr output.
#[derive(Clone, Copy)]
pub struct StderrRing {
    buf: [u8; STDERR_RING_CAP],
    write_pos: usize,
    len: usize,
}

impl StderrRing {
    pub const fn new() -> Self {
        Self {
            buf: [0u8; STDERR_RING_CAP],
            write_pos: 0,
            len: 0,
        }
    }

    pub fn clear(&mut self) {
        self.write_pos = 0;
        self.len = 0;
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Appends `bytes` into the ring, overwriting the oldest bytes once capacity is reached.
    pub fn push_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.buf[self.write_pos] = b;
            self.write_pos = (self.write_pos + 1) % STDERR_RING_CAP;
            if self.len < STDERR_RING_CAP {
                self.len += 1;
            }
        }
    }

    /// Copies the ring contents chronologically (oldest to newest) into `out`.
    pub fn copy_to(&self, out: &mut [u8]) -> usize {
        if self.len == 0 || out.is_empty() {
            return 0;
        }
        let start = if self.len < STDERR_RING_CAP {
            0
        } else {
            self.write_pos
        };
        let to_copy = self.len.min(out.len());
        let skip = self.len - to_copy;
        let begin = (start + skip) % STDERR_RING_CAP;
        let first_part = to_copy.min(STDERR_RING_CAP - begin);
        out[..first_part].copy_from_slice(&self.buf[begin..begin + first_part]);
        if to_copy > first_part {
            let rem = to_copy - first_part;
            out[first_part..to_copy].copy_from_slice(&self.buf[..rem]);
        }
        to_copy
    }

    /// Extracts the last non-empty line (trimmed of CR/LF/whitespace) into a `StackString`.
    pub fn last_nonempty_line<const N: usize>(&self) -> StackString<N> {
        let mut raw = [0u8; STDERR_RING_CAP];
        let n = self.copy_to(&mut raw);
        let mut end = n;
        while end > 0 {
            // Skip trailing line breaks and spaces.
            while end > 0 && matches!(raw[end - 1], b'\n' | b'\r' | b' ' | b'\t') {
                end -= 1;
            }
            if end == 0 {
                break;
            }
            let mut start = end;
            while start > 0 && raw[start - 1] != b'\n' && raw[start - 1] != b'\r' {
                start -= 1;
            }
            while start < end && matches!(raw[start], b' ' | b'\t') {
                start += 1;
            }
            if start < end {
                return StackString::from_c_bytes_lossy(&raw[start..end]);
            }
            end = start;
        }
        StackString::new()
    }
}

impl Default for StderrRing {
    fn default() -> Self {
        Self::new()
    }
}

/// Fixed-size, `Copy` snapshot of recorder status suitable for HUD badges, toasts, and UI menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecorderUiStatus {
    pub recording: bool,
    pub elapsed_sec: u32,
    pub frames_written: u64,
    pub frames_dropped: u64,
    pub active_encoder: StackString<32>,
    pub audio_fallback_warn: bool,
    pub last_error: StackString<256>,
}

impl RecorderUiStatus {
    pub const fn new() -> Self {
        Self {
            recording: false,
            elapsed_sec: 0,
            frames_written: 0,
            frames_dropped: 0,
            active_encoder: StackString::new(),
            audio_fallback_warn: false,
            last_error: StackString::new(),
        }
    }
}

impl Default for RecorderUiStatus {
    fn default() -> Self {
        Self::new()
    }
}

struct ReadyFrame {
    buf: MmapBuf,
    width: u32,
    height: u32,
    len: usize,
}

struct FrameQueue {
    free_bufs: [Option<MmapBuf>; MAX_RING_SLOTS],
    ready: [Option<ReadyFrame>; MAX_RING_SLOTS],
    head: usize,
    tail: usize,
    ready_count: usize,
    allocated_slots: usize,
}

impl FrameQueue {
    const fn new() -> Self {
        Self {
            free_bufs: [const { None }; MAX_RING_SLOTS],
            ready: [const { None }; MAX_RING_SLOTS],
            head: 0,
            tail: 0,
            ready_count: 0,
            allocated_slots: 0,
        }
    }

    fn take_free_or_reserve(&mut self) -> Option<Option<MmapBuf>> {
        if self.ready_count >= MAX_RING_SLOTS {
            return None;
        }
        for slot in &mut self.free_bufs {
            if let Some(buf) = slot.take() {
                return Some(Some(buf));
            }
        }
        if self.allocated_slots < MAX_RING_SLOTS {
            self.allocated_slots += 1;
            return Some(None);
        }
        None
    }

    fn release_reservation(&mut self) {
        if self.allocated_slots > 0 {
            self.allocated_slots -= 1;
        }
    }

    fn push_ready(&mut self, frame: ReadyFrame) -> bool {
        if self.ready_count >= MAX_RING_SLOTS {
            self.return_free_buf(frame.buf);
            return false;
        }
        self.ready[self.tail] = Some(frame);
        self.tail = (self.tail + 1) % MAX_RING_SLOTS;
        self.ready_count += 1;
        true
    }

    fn pop_ready(&mut self) -> Option<ReadyFrame> {
        if self.ready_count == 0 {
            return None;
        }
        let frame = self.ready[self.head].take();
        self.head = (self.head + 1) % MAX_RING_SLOTS;
        self.ready_count -= 1;
        frame
    }

    fn return_free_buf(&mut self, buf: MmapBuf) {
        for slot in &mut self.free_bufs {
            if slot.is_none() {
                *slot = Some(buf);
                return;
            }
        }
        // Buffer dropped (munmap) if free list is somehow full.
        if self.allocated_slots > 0 {
            self.allocated_slots -= 1;
        }
    }
}

struct SharedRecorderState {
    cfg: RecorderConfig,
    initial_width: u32,
    initial_height: u32,
    flip_y: bool,
    ffmpeg_path: StackString<256>,
    output_dir: StackString<256>,
    timestamp: StackString<32>,
    encoder_name: StackString<32>,
    stop_requested: AtomicBool,
    startup_state: AtomicU32,
    frames_dropped: AtomicU64,
    startup_error: FutexMutex<StackString<128>>,
    status: Seqlock<RecorderUiStatus>,
    stderr_ring: FutexMutex<StderrRing>,
    queue: FutexMutex<FrameQueue>,
}

impl SharedRecorderState {
    #[allow(clippy::too_many_arguments)]
    fn new(
        cfg: RecorderConfig,
        initial_width: u32,
        initial_height: u32,
        flip_y: bool,
        ffmpeg_path: StackString<256>,
        output_dir: StackString<256>,
        timestamp: StackString<32>,
        encoder_name: StackString<32>,
    ) -> Self {
        let mut init_status = RecorderUiStatus::new();
        init_status.active_encoder = encoder_name;
        Self {
            cfg,
            initial_width,
            initial_height,
            flip_y,
            ffmpeg_path,
            output_dir,
            timestamp,
            encoder_name,
            stop_requested: AtomicBool::new(false),
            startup_state: AtomicU32::new(STARTUP_PENDING),
            frames_dropped: AtomicU64::new(0),
            startup_error: FutexMutex::new(StackString::new()),
            status: Seqlock::new(init_status),
            stderr_ring: FutexMutex::new(StderrRing::new()),
            queue: FutexMutex::new(FrameQueue::new()),
        }
    }
}

/// Active host `ffmpeg` recording session backed by the `dhud_recorder` thread.
pub struct RecorderSession {
    state_mem: MmapBuf,
    thread: Option<ThreadHandle>,
    initialized: bool,
}

// SAFETY: `RecorderSession` owns its `MmapBuf`-pinned `SharedRecorderState` and `ThreadHandle`.
unsafe impl Send for RecorderSession {}

impl RecorderSession {
    #[inline]
    fn shared(&self) -> &SharedRecorderState {
        // SAFETY: `state_mem` is page-aligned (`mmap`), sized for `SharedRecorderState`, and
        // initialized for the lifetime of `RecorderSession` until `Drop`.
        unsafe { &*(self.state_mem.as_ptr() as *const SharedRecorderState) }
    }

    /// Starts a new host `ffmpeg` recording session on background thread `dhud_recorder`.
    #[allow(clippy::result_large_err)]
    pub fn start(
        cfg: &RecorderConfig,
        width: u32,
        height: u32,
        flip_y: bool,
    ) -> Result<Self, StackString<128>> {
        if width == 0 || height == 0 {
            return Err(StackString::from_str_trunc(
                "Invalid recording dimensions (width or height is 0)",
            ));
        }

        let Some(ffmpeg_path) = locate_host_ffmpeg() else {
            if is_sandboxed_env() {
                return Err(StackString::from_str_trunc(
                    "Host ffmpeg not found (sandbox detected; set DOLPHIN_HUD_FFMPEG_PATH)",
                ));
            }
            return Err(StackString::from_str_trunc(
                "Host ffmpeg not found (install ffmpeg or set DOLPHIN_HUD_FFMPEG_PATH)",
            ));
        };

        let out_dir = videos_dir();
        if !mkdir_p(out_dir.as_str()) {
            return Err(StackString::from_str_trunc(
                "Failed to create video output directory",
            ));
        }

        let encoder_str = match cfg.encoder {
            RecordEncoderPref::Auto => {
                let report = probe_host_ffmpeg();
                report
                    .encoders
                    .select(RecordEncoderPref::Auto)
                    .unwrap_or("libx264")
            }
            explicit => explicit.as_str(),
        };
        let encoder_name = StackString::<32>::from_str_trunc(encoder_str);

        let mut ts = StackString::<32>::new();
        format_utc_timestamp(realtime_sec(), &mut ts);

        const {
            assert!(core::mem::align_of::<SharedRecorderState>() <= 4096);
        }
        let state_size = core::mem::size_of::<SharedRecorderState>();
        let mut state_mem = MmapBuf::alloc_zeroed(state_size).ok_or_else(|| {
            StackString::from_str_trunc("Failed to allocate mmap state for recorder")
        })?;

        let state_ptr = state_mem.as_mut_ptr() as *mut SharedRecorderState;
        // SAFETY: `mmap` returns page-aligned memory of size >= `size_of::<SharedRecorderState>()`.
        unsafe {
            ptr::write(
                state_ptr,
                SharedRecorderState::new(
                    *cfg,
                    width,
                    height,
                    flip_y,
                    ffmpeg_path,
                    out_dir,
                    ts,
                    encoder_name,
                ),
            );
        }

        let Some(handle) = thread::spawn_named(
            b"dhud_recorder",
            recorder_thread_entry,
            state_ptr.cast::<c_void>(),
        ) else {
            // SAFETY: Thread was not spawned; drop initialized state before unmapping.
            unsafe {
                ptr::drop_in_place(state_ptr);
            }
            return Err(StackString::from_str_trunc(
                "Failed to spawn dhud_recorder thread",
            ));
        };

        let mut session = Self {
            state_mem,
            thread: Some(handle),
            initialized: true,
        };

        // Wait for `dhud_recorder` to complete its startup health check (including any video-only
        // retry on initial audio failure).
        loop {
            let st = session.shared().startup_state.load(Ordering::Acquire);
            if st == STARTUP_OK {
                return Ok(session);
            }
            if st == STARTUP_FAILED {
                let err = *session.shared().startup_error.lock();
                session.stop_and_join();
                return Err(if err.is_empty() {
                    StackString::from_str_trunc("Host ffmpeg exited immediately on startup")
                } else {
                    err
                });
            }
            thread::sleep_ms(5);
        }
    }

    /// Enqueues a BGRA frame into the zero-stall ring buffer for `dhud_recorder`.
    /// Drops the frame cleanly if the encoder is busy or recording has stopped.
    pub fn push_frame(&self, bgra: &[u8], width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        let Some(expected) = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
        else {
            return;
        };
        if bgra.len() < expected {
            return;
        }

        let state = self.shared();
        if state.stop_requested.load(Ordering::Acquire) || !state.status.read().recording {
            return;
        }

        let maybe_slot = {
            let mut q = state.queue.lock();
            q.take_free_or_reserve()
        };

        let Some(existing_buf) = maybe_slot else {
            let dropped = state.frames_dropped.fetch_add(1, Ordering::Relaxed) + 1;
            state.status.update(|st| st.frames_dropped = dropped);
            return;
        };

        let mut buf = match existing_buf {
            Some(b) if b.len() >= expected => b,
            _ => match MmapBuf::alloc_zeroed(expected) {
                Some(b) => b,
                None => {
                    state.queue.lock().release_reservation();
                    let dropped = state.frames_dropped.fetch_add(1, Ordering::Relaxed) + 1;
                    state.status.update(|st| st.frames_dropped = dropped);
                    return;
                }
            },
        };

        buf.as_mut_slice()[..expected].copy_from_slice(&bgra[..expected]);

        let pushed = {
            let mut q = state.queue.lock();
            q.push_ready(ReadyFrame {
                buf,
                width,
                height,
                len: expected,
            })
        };
        if !pushed {
            let dropped = state.frames_dropped.fetch_add(1, Ordering::Relaxed) + 1;
            state.status.update(|st| st.frames_dropped = dropped);
        }
    }

    /// Signals `dhud_recorder` to flush pending frames, finalize the output MP4, and joins it.
    pub fn stop_and_join(&mut self) {
        if !self.initialized {
            return;
        }
        self.shared().stop_requested.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }

    /// Reads the current `RecorderUiStatus` lock-free via `Seqlock`.
    pub fn status(&self) -> RecorderUiStatus {
        self.shared().status.read()
    }

    /// Copies the latest captured `ffmpeg` stderr tail (up to 4 KiB) into `out`.
    pub fn stderr_snapshot(&self, out: &mut [u8; STDERR_RING_CAP]) -> usize {
        self.shared().stderr_ring.lock().copy_to(out)
    }
}

impl Drop for RecorderSession {
    fn drop(&mut self) {
        self.stop_and_join();
        if self.initialized {
            self.initialized = false;
            let state_ptr = self.state_mem.as_mut_ptr() as *mut SharedRecorderState;
            // SAFETY: Worker thread has been joined above, so we have exclusive access to drop
            // `SharedRecorderState` (and any owned `MmapBuf` frame slots) before `state_mem` unmaps.
            unsafe {
                ptr::drop_in_place(state_ptr);
            }
        }
    }
}

fn drain_stderr_nonblock(fd: Option<RawFd>, ring: &FutexMutex<StderrRing>) -> bool {
    let Some(fd) = fd else {
        return false;
    };
    let mut tmp = [0u8; 512];
    let mut read_any = false;
    loop {
        match read_fd_nonblock(fd, &mut tmp) {
            Ok(0) => break,
            Ok(n) => {
                ring.lock().push_bytes(&tmp[..n]);
                read_any = true;
            }
            Err(EAGAIN) => break,
            Err(_) => break,
        }
    }
    read_any
}

fn push_arg(args: &mut StackVec<StackString<256>, 64>, s: &str) {
    let _ = args.push(StackString::from_str_trunc(s));
}

fn build_output_path(
    output_dir: &StackString<256>,
    timestamp: &StackString<32>,
    segment_idx: u32,
) -> StackString<256> {
    let mut path = StackString::<256>::new();
    let _ = path.push_str(output_dir.as_str().trim_end_matches('/'));
    let _ = path.push_str("/DolphinHUD_");
    let _ = path.push_str(timestamp.as_str());
    if segment_idx > 1 {
        let _ = path.push_str("_part");
        fmt_u32(&mut path, segment_idx);
    }
    let _ = path.push_str(".mp4");
    path
}

fn spawn_ffmpeg_process(
    state: &SharedRecorderState,
    env_ptrs: &[*const u8],
    width: u32,
    height: u32,
    audio_mode: RecordAudioMode,
    segment_idx: u32,
) -> Option<ChildProcess> {
    let mut args = StackVec::<StackString<256>, 64>::new();
    push_arg(&mut args, state.ffmpeg_path.as_str());
    push_arg(&mut args, "-y");
    push_arg(&mut args, "-hide_banner");
    push_arg(&mut args, "-loglevel");
    push_arg(&mut args, "warning");

    let enc = state.encoder_name.as_str();
    if enc == "h264_vaapi" {
        push_arg(&mut args, "-vaapi_device");
        push_arg(&mut args, "/dev/dri/renderD128");
    } else if enc == "h264_vulkan" {
        push_arg(&mut args, "-init_hw_device");
        push_arg(&mut args, "vulkan");
    }

    // Raw BGRA video input over stdin pipe.
    let mut size_arg = StackString::<32>::new();
    fmt_u32(&mut size_arg, width);
    let _ = size_arg.push('x');
    fmt_u32(&mut size_arg, height);

    let fps = state.cfg.fps.clamp(15, 120);
    let mut fps_arg = StackString::<16>::new();
    fmt_u32(&mut fps_arg, fps);

    push_arg(&mut args, "-f");
    push_arg(&mut args, "rawvideo");
    push_arg(&mut args, "-pix_fmt");
    push_arg(&mut args, "bgra");
    push_arg(&mut args, "-s");
    push_arg(&mut args, size_arg.as_str());
    push_arg(&mut args, "-r");
    push_arg(&mut args, fps_arg.as_str());
    push_arg(&mut args, "-i");
    push_arg(&mut args, "pipe:0");

    // Optional PipeWire-Pulse audio input(s).
    match audio_mode {
        RecordAudioMode::Off => {}
        RecordAudioMode::GameAudio => {
            push_arg(&mut args, "-f");
            push_arg(&mut args, "pulse");
            push_arg(&mut args, "-sample_rate");
            push_arg(&mut args, "48000");
            push_arg(&mut args, "-channels");
            push_arg(&mut args, "2");
            push_arg(&mut args, "-i");
            push_arg(&mut args, "@DEFAULT_MONITOR@");
        }
        RecordAudioMode::MicOnly => {
            push_arg(&mut args, "-f");
            push_arg(&mut args, "pulse");
            push_arg(&mut args, "-sample_rate");
            push_arg(&mut args, "48000");
            push_arg(&mut args, "-channels");
            push_arg(&mut args, "2");
            push_arg(&mut args, "-i");
            push_arg(&mut args, "@DEFAULT_SOURCE@");
        }
        RecordAudioMode::GameAndMic => {
            push_arg(&mut args, "-f");
            push_arg(&mut args, "pulse");
            push_arg(&mut args, "-sample_rate");
            push_arg(&mut args, "48000");
            push_arg(&mut args, "-channels");
            push_arg(&mut args, "2");
            push_arg(&mut args, "-i");
            push_arg(&mut args, "@DEFAULT_MONITOR@");

            push_arg(&mut args, "-f");
            push_arg(&mut args, "pulse");
            push_arg(&mut args, "-sample_rate");
            push_arg(&mut args, "48000");
            push_arg(&mut args, "-channels");
            push_arg(&mut args, "2");
            push_arg(&mut args, "-i");
            push_arg(&mut args, "@DEFAULT_SOURCE@");
        }
    }

    // Video filter graph (flip_y / downscale / vaapi upload).
    let mut vf = StackString::<128>::new();
    let mut append_vf = |part: &str| {
        if !vf.is_empty() {
            let _ = vf.push(',');
        }
        let _ = vf.push_str(part);
    };
    if state.flip_y {
        append_vf("vflip");
    }
    match state.cfg.resolution {
        RecordResolution::Native => {}
        RecordResolution::P1080 if height > 1080 => append_vf("scale=-2:1080"),
        RecordResolution::P720 if height > 720 => append_vf("scale=-2:720"),
        _ => {}
    }
    if enc == "h264_vaapi" || enc == "h264_vulkan" {
        append_vf("format=nv12,hwupload");
    }
    if !vf.is_empty() {
        push_arg(&mut args, "-vf");
        push_arg(&mut args, vf.as_str());
    }

    // Stream mapping and audio encoding.
    match audio_mode {
        RecordAudioMode::Off => {
            push_arg(&mut args, "-an");
        }
        RecordAudioMode::GameAudio | RecordAudioMode::MicOnly => {
            push_arg(&mut args, "-map");
            push_arg(&mut args, "0:v:0");
            push_arg(&mut args, "-map");
            push_arg(&mut args, "1:a:0");
            push_arg(&mut args, "-af");
            push_arg(&mut args, "aresample=async=1");
            push_arg(&mut args, "-c:a");
            push_arg(&mut args, "aac");
            push_arg(&mut args, "-b:a");
            push_arg(&mut args, "192k");
        }
        RecordAudioMode::GameAndMic => {
            push_arg(&mut args, "-filter_complex");
            push_arg(
                &mut args,
                "[1:a][2:a]amix=inputs=2:duration=longest:dropout_transition=0,alimiter=limit=0.95,aresample=async=1[aout]",
            );
            push_arg(&mut args, "-map");
            push_arg(&mut args, "0:v:0");
            push_arg(&mut args, "-map");
            push_arg(&mut args, "[aout]");
            push_arg(&mut args, "-c:a");
            push_arg(&mut args, "aac");
            push_arg(&mut args, "-b:a");
            push_arg(&mut args, "192k");
        }
    }

    // Video encoder settings.
    let bitrate_kbps = state.cfg.bitrate_kbps.clamp(1_000, 100_000);
    let mut bitrate_arg = StackString::<24>::new();
    fmt_u32(&mut bitrate_arg, bitrate_kbps);
    let _ = bitrate_arg.push('k');

    push_arg(&mut args, "-c:v");
    push_arg(&mut args, enc);
    match enc {
        "h264_nvenc" | "hevc_nvenc" => {
            push_arg(&mut args, "-preset");
            push_arg(&mut args, "p4");
            push_arg(&mut args, "-rc");
            push_arg(&mut args, "vbr");
            push_arg(&mut args, "-b:v");
            push_arg(&mut args, bitrate_arg.as_str());
            push_arg(&mut args, "-pix_fmt");
            push_arg(&mut args, "yuv420p");
        }
        "h264_vaapi" | "h264_vulkan" => {
            push_arg(&mut args, "-b:v");
            push_arg(&mut args, bitrate_arg.as_str());
        }
        _ => {
            push_arg(&mut args, "-preset");
            push_arg(&mut args, "veryfast");
            push_arg(&mut args, "-b:v");
            push_arg(&mut args, bitrate_arg.as_str());
            push_arg(&mut args, "-pix_fmt");
            push_arg(&mut args, "yuv420p");
        }
    }

    push_arg(&mut args, "-movflags");
    push_arg(&mut args, "+frag_keyframe+empty_moov");

    let out_path = build_output_path(&state.output_dir, &state.timestamp, segment_idx);
    push_arg(&mut args, out_path.as_str());

    let mut argv = [ptr::null::<u8>(); 65];
    for (i, item) in args.as_slice().iter().enumerate() {
        argv[i] = item.as_c_str();
    }
    let argv_slice = &argv[..=args.len()];

    // SAFETY: `argv_slice` points into `args` (NUL-terminated `StackString`s), and `env_ptrs`
    // points into the caller's sanitized NUL-terminated env strings.
    let child = unsafe { proc::spawn_piped(argv_slice, env_ptrs, true, false, true) }?;
    if let Some(in_fd) = child.stdin_fd {
        let _ = proc::set_pipe_capacity(in_fd, DEFAULT_PIPE_CAPACITY);
    }
    if let Some(err_fd) = child.stderr_fd {
        let _ = proc::set_nonblocking(err_fd, true);
    }
    Some(child)
}

/// Polls a freshly spawned `ffmpeg` child briefly to detect immediate startup failures while
/// draining non-blocking `stderr`. Returns `Ok(())` if healthy/exited-0, or `Err(exit_code)` on
/// non-zero startup exit.
fn check_startup_health(
    child: &mut ChildProcess,
    stderr_ring: &FutexMutex<StderrRing>,
    poll_iters: u32,
) -> Result<(), i32> {
    for _ in 0..poll_iters {
        let _ = drain_stderr_nonblock(child.stderr_fd, stderr_ring);
        if let Some(code) = child.try_wait() {
            // Drain any remaining stderr bytes flushed right before exit.
            for _ in 0..5 {
                if !drain_stderr_nonblock(child.stderr_fd, stderr_ring) {
                    break;
                }
                thread::sleep_ms(2);
            }
            return if code == 0 { Ok(()) } else { Err(code) };
        }
        thread::sleep_ms(10);
    }
    let _ = drain_stderr_nonblock(child.stderr_fd, stderr_ring);
    Ok(())
}

fn finalize_child(child: &mut ChildProcess, stderr_ring: &FutexMutex<StderrRing>) -> Option<i32> {
    child.close_stdin();
    let mut exit_code = None;
    for _ in 0..300 {
        let _ = drain_stderr_nonblock(child.stderr_fd, stderr_ring);
        if let Some(code) = child.try_wait() {
            exit_code = Some(code);
            break;
        }
        thread::sleep_ms(10);
    }
    if exit_code.is_none() {
        exit_code = child.kill_wait();
    }
    let _ = drain_stderr_nonblock(child.stderr_fd, stderr_ring);
    exit_code
}

extern "C" fn recorder_thread_entry(raw: *mut c_void) -> *mut c_void {
    // Block SIGPIPE on this thread only so a mid-frame ffmpeg exit returns EPIPE cleanly
    // instead of terminating the host game process.
    thread::block_sigpipe_current_thread();

    // SAFETY: `RecorderSession` keeps `SharedRecorderState` pinned in `MmapBuf` until this thread
    // is joined.
    let state = unsafe { &*(raw as *const SharedRecorderState) };

    let mut env_storage = StackVec::<StackString<512>, 128>::new();
    sanitize_child_env(&mut env_storage);
    let mut env_ptrs = [ptr::null::<u8>(); 129];
    for (i, item) in env_storage.as_slice().iter().enumerate() {
        env_ptrs[i] = item.as_c_str();
    }
    let env_slice = &env_ptrs[..=env_storage.len()];

    let mut active_w = state.initial_width;
    let mut active_h = state.initial_height;
    let mut segment_idx = 1u32;
    let mut audio_mode = state.cfg.audio_mode;
    let mut audio_fallback_warn = false;
    let mut audio_retried = false;
    let mut last_error = StackString::<256>::new();

    let Some(mut child) =
        spawn_ffmpeg_process(state, env_slice, active_w, active_h, audio_mode, segment_idx)
    else {
        *state.startup_error.lock() =
            StackString::from_str_trunc("Failed to fork/exec host ffmpeg");
        state.startup_state.store(STARTUP_FAILED, Ordering::Release);
        return ptr::null_mut();
    };

    // Review Focus #4: If audio-enabled ffmpeg fails immediately on startup, capture 4 KiB stderr,
    // record non-fatal warning, and retry ONCE in video-only mode.
    if let Err(_code) = check_startup_health(&mut child, &state.stderr_ring, 12) {
        let captured = state.stderr_ring.lock().last_nonempty_line::<256>();
        if audio_mode != RecordAudioMode::Off {
            audio_fallback_warn = true;
            audio_retried = true;
            audio_mode = RecordAudioMode::Off;
            last_error = if captured.is_empty() {
                StackString::from_str_trunc(
                    "Audio capture failed on startup; retrying video-only",
                )
            } else {
                captured
            };

            let Some(mut retry_child) = spawn_ffmpeg_process(
                state,
                env_slice,
                active_w,
                active_h,
                RecordAudioMode::Off,
                segment_idx,
            ) else {
                *state.startup_error.lock() =
                    StackString::from_str_trunc("Video-only ffmpeg retry failed to spawn");
                state.startup_state.store(STARTUP_FAILED, Ordering::Release);
                return ptr::null_mut();
            };

            if let Err(_retry_code) = check_startup_health(&mut retry_child, &state.stderr_ring, 8)
            {
                let retry_err = state.stderr_ring.lock().last_nonempty_line::<128>();
                *state.startup_error.lock() = if retry_err.is_empty() {
                    StackString::from_str_trunc("Host ffmpeg video-only retry exited with error")
                } else {
                    retry_err
                };
                state.startup_state.store(STARTUP_FAILED, Ordering::Release);
                return ptr::null_mut();
            }

            child = retry_child;
        } else {
            let err_short = StackString::<128>::from_str_trunc(if captured.is_empty() {
                "Host ffmpeg exited immediately with error"
            } else {
                captured.as_str()
            });
            *state.startup_error.lock() = err_short;
            state.startup_state.store(STARTUP_FAILED, Ordering::Release);
            return ptr::null_mut();
        }
    }

    let start_ns = monotonic_ns();
    let mut frames_written = 0u64;
    let mut child_reaped = false;

    state.status.write(RecorderUiStatus {
        recording: true,
        elapsed_sec: 0,
        frames_written: 0,
        frames_dropped: 0,
        active_encoder: state.encoder_name,
        audio_fallback_warn,
        last_error,
    });
    state.startup_state.store(STARTUP_OK, Ordering::Release);

    loop {
        let _ = drain_stderr_nonblock(child.stderr_fd, &state.stderr_ring);

        let next_frame = { state.queue.lock().pop_ready() };
        if let Some(frame) = next_frame {
            // Auto-split segment if frame dimensions changed mid-recording.
            if frame.width != active_w || frame.height != active_h {
                let _ = finalize_child(&mut child, &state.stderr_ring);
                segment_idx = segment_idx.saturating_add(1);
                active_w = frame.width;
                active_h = frame.height;
                match spawn_ffmpeg_process(
                    state,
                    env_slice,
                    active_w,
                    active_h,
                    audio_mode,
                    segment_idx,
                ) {
                    Some(new_child) => {
                        child = new_child;
                    }
                    None => {
                        last_error = StackString::from_str_trunc(
                            "Failed to start next recording segment after resize",
                        );
                        state.queue.lock().return_free_buf(frame.buf);
                        break;
                    }
                }
            }

            // Check if child exited before attempting pipe write (avoids broken-pipe SIGPIPE).
            if let Some(code) = child.try_wait() {
                let _ = drain_stderr_nonblock(child.stderr_fd, &state.stderr_ring);
                if code != 0
                    && audio_mode != RecordAudioMode::Off
                    && !audio_retried
                    && frames_written <= 2
                {
                    let captured = state.stderr_ring.lock().last_nonempty_line::<256>();
                    audio_fallback_warn = true;
                    audio_retried = true;
                    audio_mode = RecordAudioMode::Off;
                    last_error = if captured.is_empty() {
                        StackString::from_str_trunc("Audio failed; switched to video-only")
                    } else {
                        captured
                    };
                    if let Some(retry_child) = spawn_ffmpeg_process(
                        state,
                        env_slice,
                        active_w,
                        active_h,
                        RecordAudioMode::Off,
                        segment_idx,
                    ) {
                        child = retry_child;
                    } else {
                        state.queue.lock().return_free_buf(frame.buf);
                        child_reaped = true;
                        break;
                    }
                } else {
                    if code != 0 {
                        let captured = state.stderr_ring.lock().last_nonempty_line::<256>();
                        if !captured.is_empty() {
                            last_error = captured;
                        }
                    }
                    state.queue.lock().return_free_buf(frame.buf);
                    child_reaped = true;
                    break;
                }
            }

            let write_ok = if let Some(in_fd) = child.stdin_fd {
                write_all_fd(in_fd, &frame.buf.as_slice()[..frame.len])
            } else {
                false
            };

            state.queue.lock().return_free_buf(frame.buf);

            if write_ok {
                frames_written += 1;
            } else {
                let _ = drain_stderr_nonblock(child.stderr_fd, &state.stderr_ring);
                let exit_code = finalize_child(&mut child, &state.stderr_ring);
                if exit_code.unwrap_or(1) != 0
                    && audio_mode != RecordAudioMode::Off
                    && !audio_retried
                    && frames_written <= 2
                {
                    let captured = state.stderr_ring.lock().last_nonempty_line::<256>();
                    audio_fallback_warn = true;
                    audio_retried = true;
                    audio_mode = RecordAudioMode::Off;
                    last_error = if captured.is_empty() {
                        StackString::from_str_trunc("Audio failed; switched to video-only")
                    } else {
                        captured
                    };
                    if let Some(retry_child) = spawn_ffmpeg_process(
                        state,
                        env_slice,
                        active_w,
                        active_h,
                        RecordAudioMode::Off,
                        segment_idx,
                    ) {
                        child = retry_child;
                        let elapsed_sec =
                            ((monotonic_ns().saturating_sub(start_ns)) / 1_000_000_000) as u32;
                        state.status.write(RecorderUiStatus {
                            recording: true,
                            elapsed_sec,
                            frames_written,
                            frames_dropped: state.frames_dropped.load(Ordering::Relaxed),
                            active_encoder: state.encoder_name,
                            audio_fallback_warn,
                            last_error,
                        });
                        continue;
                    }
                }
                let captured = state.stderr_ring.lock().last_nonempty_line::<256>();
                if !captured.is_empty() {
                    last_error = captured;
                } else if last_error.is_empty() {
                    last_error = StackString::from_str_trunc("ffmpeg stdin pipe write failed");
                }
                child_reaped = true;
                break;
            }

            let elapsed_sec = ((monotonic_ns().saturating_sub(start_ns)) / 1_000_000_000) as u32;
            state.status.write(RecorderUiStatus {
                recording: true,
                elapsed_sec,
                frames_written,
                frames_dropped: state.frames_dropped.load(Ordering::Relaxed),
                active_encoder: state.encoder_name,
                audio_fallback_warn,
                last_error,
            });
            continue;
        }

        if state.stop_requested.load(Ordering::Acquire) {
            break;
        }

        if let Some(code) = child.try_wait() {
            let _ = drain_stderr_nonblock(child.stderr_fd, &state.stderr_ring);
            if code != 0
                && audio_mode != RecordAudioMode::Off
                && !audio_retried
                && frames_written <= 2
            {
                let captured = state.stderr_ring.lock().last_nonempty_line::<256>();
                audio_fallback_warn = true;
                audio_retried = true;
                audio_mode = RecordAudioMode::Off;
                last_error = if captured.is_empty() {
                    StackString::from_str_trunc("Audio failed; switched to video-only")
                } else {
                    captured
                };
                if let Some(retry_child) = spawn_ffmpeg_process(
                    state,
                    env_slice,
                    active_w,
                    active_h,
                    RecordAudioMode::Off,
                    segment_idx,
                ) {
                    child = retry_child;
                    let elapsed_sec =
                        ((monotonic_ns().saturating_sub(start_ns)) / 1_000_000_000) as u32;
                    state.status.write(RecorderUiStatus {
                        recording: true,
                        elapsed_sec,
                        frames_written,
                        frames_dropped: state.frames_dropped.load(Ordering::Relaxed),
                        active_encoder: state.encoder_name,
                        audio_fallback_warn,
                        last_error,
                    });
                    continue;
                }
            }
            if code != 0 {
                let captured = state.stderr_ring.lock().last_nonempty_line::<256>();
                if !captured.is_empty() {
                    last_error = captured;
                }
            }
            child_reaped = true;
            break;
        }

        let elapsed_sec = ((monotonic_ns().saturating_sub(start_ns)) / 1_000_000_000) as u32;
        state.status.write(RecorderUiStatus {
            recording: true,
            elapsed_sec,
            frames_written,
            frames_dropped: state.frames_dropped.load(Ordering::Relaxed),
            active_encoder: state.encoder_name,
            audio_fallback_warn,
            last_error,
        });
        thread::sleep_ms(2);
    }

    if !child_reaped
        && let Some(code) = finalize_child(&mut child, &state.stderr_ring)
        && code != 0
        && last_error.is_empty()
    {
        let captured = state.stderr_ring.lock().last_nonempty_line::<256>();
        if !captured.is_empty() {
            last_error = captured;
        }
    }

    let elapsed_sec = ((monotonic_ns().saturating_sub(start_ns)) / 1_000_000_000) as u32;
    state.status.write(RecorderUiStatus {
        recording: false,
        elapsed_sec,
        frames_written,
        frames_dropped: state.frames_dropped.load(Ordering::Relaxed),
        active_encoder: state.encoder_name,
        audio_fallback_warn,
        last_error,
    });

    ptr::null_mut()
}
