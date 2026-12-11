//! Fixed-capacity in-game toast notification queue with monotonic expiration.

use dolphin_hud_sys::StackString;

pub const MAX_TOASTS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastLevel {
    Info,
    Success,
    Warn,
    Error,
}

#[derive(Debug, Clone, Copy)]
pub struct ToastItem {
    pub text: StackString<128>,
    pub level: ToastLevel,
    pub expires_at_ns: u64,
}

impl ToastItem {
    const EMPTY: Self = Self {
        text: StackString::new(),
        level: ToastLevel::Info,
        expires_at_ns: 0,
    };
}

/// Fixed-capacity FIFO toast queue (drops oldest toast if full).
pub struct ToastQueue {
    items: [ToastItem; MAX_TOASTS],
    len: usize,
}

impl Default for ToastQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl ToastQueue {
    #[inline]
    pub const fn new() -> Self {
        Self {
            items: [ToastItem::EMPTY; MAX_TOASTS],
            len: 0,
        }
    }

    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn active(&self) -> &[ToastItem] {
        &self.items[..self.len]
    }

    pub fn push(&mut self, text: &str, level: ToastLevel, now_ns: u64, duration_ns: u64) {
        self.prune_expired(now_ns);
        let item = ToastItem {
            text: StackString::from_str_trunc(text),
            level,
            expires_at_ns: now_ns.saturating_add(duration_ns),
        };
        if self.len < MAX_TOASTS {
            self.items[self.len] = item;
            self.len += 1;
        } else {
            for i in 1..MAX_TOASTS {
                self.items[i - 1] = self.items[i];
            }
            self.items[MAX_TOASTS - 1] = item;
        }
    }

    pub fn prune_expired(&mut self, now_ns: u64) {
        let mut write = 0usize;
        for read in 0..self.len {
            if self.items[read].expires_at_ns > now_ns {
                if write != read {
                    self.items[write] = self.items[read];
                }
                write += 1;
            }
        }
        self.len = write;
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }
}
