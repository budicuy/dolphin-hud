//! Fixed-size `Copy` sensor diagnostic report for the in-game Health tab and `dolphin-hud doctor`.

use dolphin_hud_sys::StackString;

/// Maximum number of diagnostic entries stored in [`SensorDiagnosticReport`].
pub const MAX_DIAG_ITEMS: usize = 16;

/// Health status of an individual sensor probe or subsystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DiagStatus {
    Ok = 0,
    Warn = 1,
    Fail = 2,
}

impl DiagStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }
}

/// Single diagnostic check item stored inline on the stack.
#[derive(Debug, Clone, Copy)]
pub struct DiagItem {
    pub id: StackString<32>,
    pub label: StackString<32>,
    pub status: DiagStatus,
    pub detail: StackString<128>,
    pub hint: StackString<128>,
}

impl DiagItem {
    pub const fn empty() -> Self {
        Self {
            id: StackString::new(),
            label: StackString::new(),
            status: DiagStatus::Ok,
            detail: StackString::new(),
            hint: StackString::new(),
        }
    }
}

/// Fixed-size, `Copy` collection of sensor health checks.
#[derive(Debug, Clone, Copy)]
pub struct SensorDiagnosticReport {
    items: [DiagItem; MAX_DIAG_ITEMS],
    len: usize,
}

impl Default for SensorDiagnosticReport {
    fn default() -> Self {
        Self::new()
    }
}

impl SensorDiagnosticReport {
    pub const fn new() -> Self {
        Self {
            items: [DiagItem::empty(); MAX_DIAG_ITEMS],
            len: 0,
        }
    }

    /// Appends a diagnostic item. Returns `false` if the report is full.
    pub fn push(
        &mut self,
        id: &str,
        label: &str,
        status: DiagStatus,
        detail: &str,
        hint: &str,
    ) -> bool {
        if self.len >= MAX_DIAG_ITEMS {
            return false;
        }
        self.items[self.len] = DiagItem {
            id: StackString::from_str_trunc(id),
            label: StackString::from_str_trunc(label),
            status,
            detail: StackString::from_str_trunc(detail),
            hint: StackString::from_str_trunc(hint),
        };
        self.len += 1;
        true
    }

    #[inline]
    pub fn items(&self) -> &[DiagItem] {
        &self.items[..self.len]
    }

    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn count_status(&self, status: DiagStatus) -> usize {
        let mut count = 0usize;
        for item in self.items() {
            if item.status == status {
                count += 1;
            }
        }
        count
    }

    pub fn overall_status(&self) -> DiagStatus {
        let mut worst = DiagStatus::Ok;
        for item in self.items() {
            match item.status {
                DiagStatus::Fail => return DiagStatus::Fail,
                DiagStatus::Warn => worst = DiagStatus::Warn,
                DiagStatus::Ok => {}
            }
        }
        worst
    }
}
