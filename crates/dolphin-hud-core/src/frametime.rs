//! Fixed-capacity 256-frame stack ring buffer for FPS, averages, and 1% / 0.1% low percentiles.

pub const FRAMETIME_RING_CAP: usize = 256;
pub const FRAMETIME_HISTORY_LEN: usize = 128;

const MIN_FRAME_MS: f32 = 0.001; // 1 microsecond floor to guarantee finite 1000/dt

/// Computed performance metrics for the current frame window.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FrameStats {
    pub fps: f32,
    pub fps_avg: f32,
    pub fps_1pct_low: f32,
    pub fps_01pct_low: f32,
    pub frametime_ms: f32,
}

/// Zero-allocation 256-frame ring buffer for frametime tracking and percentile computation.
#[derive(Debug, Clone, Copy)]
pub struct FrametimeRing {
    samples_ms: [f32; FRAMETIME_RING_CAP],
    head: usize,
    len: usize,
    last_ts_ns: u64,
    has_last: bool,
    total_frames: u64,
    total_time_ns: u64,
}

impl Default for FrametimeRing {
    fn default() -> Self {
        Self::new()
    }
}

impl FrametimeRing {
    #[inline]
    pub const fn new() -> Self {
        Self {
            samples_ms: [0.0; FRAMETIME_RING_CAP],
            head: 0,
            len: 0,
            last_ts_ns: 0,
            has_last: false,
            total_frames: 0,
            total_time_ns: 0,
        }
    }

    pub fn reset(&mut self) {
        self.head = 0;
        self.len = 0;
        self.last_ts_ns = 0;
        self.has_last = false;
        self.total_frames = 0;
        self.total_time_ns = 0;
    }

    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Records a frame presentation timestamp in monotonic nanoseconds.
    /// Zero or negative deltas are ignored so division by zero / NaN / Inf can never occur.
    pub fn push_frame_ns(&mut self, now_ns: u64) {
        if !self.has_last {
            self.last_ts_ns = now_ns;
            self.has_last = true;
            return;
        }
        if now_ns <= self.last_ts_ns {
            return;
        }

        let delta_ns = now_ns - self.last_ts_ns;
        self.last_ts_ns = now_ns;

        let raw_ms = (delta_ns as f64 / 1_000_000.0) as f32;
        if !raw_ms.is_finite() {
            return;
        }
        let dt_ms = if raw_ms < MIN_FRAME_MS {
            MIN_FRAME_MS
        } else {
            raw_ms
        };

        self.samples_ms[self.head] = dt_ms;
        self.head = (self.head + 1) % FRAMETIME_RING_CAP;
        if self.len < FRAMETIME_RING_CAP {
            self.len += 1;
        }

        self.total_frames = self.total_frames.saturating_add(1);
        self.total_time_ns = self.total_time_ns.saturating_add(delta_ns);
    }

    /// Computes windowed FPS, session average FPS, 1% low, 0.1% low, and latest frametime (ms)
    /// using an in-place insertion sort on a stack `[f32; 256]` buffer.
    pub fn stats(&self) -> FrameStats {
        if self.len == 0 {
            return FrameStats::default();
        }

        let latest_idx = (self.head + FRAMETIME_RING_CAP - 1) % FRAMETIME_RING_CAP;
        let frametime_ms = self.samples_ms[latest_idx];

        let mut sorted = [0.0f32; FRAMETIME_RING_CAP];
        let mut sum_ms = 0.0f64;

        let start = if self.len == FRAMETIME_RING_CAP {
            self.head
        } else {
            0
        };
        for (i, dst) in sorted.iter_mut().take(self.len).enumerate() {
            let v = self.samples_ms[(start + i) % FRAMETIME_RING_CAP];
            *dst = v;
            sum_ms += v as f64;
        }

        // In-place insertion sort ascending (slowest frametimes end up at the tail).
        for i in 1..self.len {
            let key = sorted[i];
            let mut j = i;
            while j > 0 && sorted[j - 1] > key {
                sorted[j] = sorted[j - 1];
                j -= 1;
            }
            sorted[j] = key;
        }

        let mean_ms = (sum_ms / (self.len as f64)) as f32;
        let fps = safe_fps_from_ms(mean_ms);

        let fps_avg = if self.total_time_ns > 0 && self.total_frames > 0 {
            let avg = (self.total_frames as f64 * 1_000_000_000.0 / self.total_time_ns as f64) as f32;
            if avg.is_finite() { avg } else { fps }
        } else {
            fps
        };

        let k_1pct = self.len.div_ceil(100).max(1);
        let k_01pct = self.len.div_ceil(1000).max(1);

        let avg_1pct_ms = tail_mean(&sorted[..self.len], k_1pct);
        let avg_01pct_ms = tail_mean(&sorted[..self.len], k_01pct);

        FrameStats {
            fps,
            fps_avg,
            fps_1pct_low: safe_fps_from_ms(avg_1pct_ms),
            fps_01pct_low: safe_fps_from_ms(avg_01pct_ms),
            frametime_ms: if frametime_ms.is_finite() {
                frametime_ms
            } else {
                0.0
            },
        }
    }

    /// Copies up to `FRAMETIME_HISTORY_LEN` (128) most recent frametimes in chronological order
    /// (oldest to newest) into `out`, returning the number of samples written.
    pub fn history(&self, out: &mut [f32; FRAMETIME_HISTORY_LEN]) -> usize {
        let count = self.len.min(FRAMETIME_HISTORY_LEN);
        if count == 0 {
            return 0;
        }
        let start = (self.head + FRAMETIME_RING_CAP - count) % FRAMETIME_RING_CAP;
        for (i, dst) in out.iter_mut().take(count).enumerate() {
            *dst = self.samples_ms[(start + i) % FRAMETIME_RING_CAP];
        }
        count
    }
}

#[inline]
fn safe_fps_from_ms(ms: f32) -> f32 {
    if !ms.is_finite() || ms < MIN_FRAME_MS {
        return 0.0;
    }
    let fps = 1000.0 / ms;
    if fps.is_finite() { fps } else { 0.0 }
}

fn tail_mean(sorted: &[f32], k: usize) -> f32 {
    let take = k.min(sorted.len()).max(1);
    let start = sorted.len() - take;
    let mut sum = 0.0f64;
    for &v in &sorted[start..] {
        sum += v as f64;
    }
    (sum / (take as f64)) as f32
}
