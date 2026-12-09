//! OptiScaler-inspired `#![no_std]` Linux input isolation state machine & ELF interposers.
//!
//! All global state is zero-initialized (`const fn new()`) so it resides in `.bss` with zero
//! heap allocations (`NoAlloc`). When the in-game menu is closed, every interposed X11 entrypoint
//! performs a single `AtomicBool::load(Ordering::Relaxed)` fast-path pass-through.

pub mod wl_hooks;
pub mod x11_hooks;

use core::ffi::{c_int, c_uint, c_ulong};
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use dolphin_hud_sys::{FutexMutex, os};

/// Number of slots in the lock-free TID re-entrancy guard table.
const MAX_BYPASS_TIDS: usize = 16;
/// Capacity of the static `.bss` interposed event ring buffer.
pub const INTERPOSED_RING_CAP: usize = 256;
/// Maximum tracked X11 windows for game cursor save/restore (`XDefineCursor`).
pub const MAX_TRACKED_CURSORS: usize = 16;

/// Decoded input event captured by the X11/Wayland interposer for Dolphin HUD's UI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InterposedEvent {
    None,
    KeyPress {
        evdev_code: u16,
        mod_mask: u8,
    },
    KeyRelease {
        evdev_code: u16,
        mod_mask: u8,
    },
    ButtonPress {
        button: u8,
        x: i32,
        y: i32,
        has_pos: bool,
    },
    ButtonRelease {
        button: u8,
        x: i32,
        y: i32,
        has_pos: bool,
    },
    Motion {
        x: i32,
        y: i32,
    },
    RelMotion {
        dx: f32,
        dy: f32,
    },
    Scroll {
        delta_y: f32,
    },
    FocusChanged {
        focused: bool,
    },
}

/// Fixed-size zero-alloc FIFO ring buffer for interposed input events.
pub struct InterposedEventRing {
    buf: [InterposedEvent; INTERPOSED_RING_CAP],
    head: usize,
    len: usize,
}

impl Default for InterposedEventRing {
    fn default() -> Self {
        Self::new()
    }
}

impl InterposedEventRing {
    #[inline]
    pub const fn new() -> Self {
        Self {
            buf: [InterposedEvent::None; INTERPOSED_RING_CAP],
            head: 0,
            len: 0,
        }
    }

    pub fn push(&mut self, ev: InterposedEvent) {
        if matches!(ev, InterposedEvent::None) {
            return;
        }
        if self.len == INTERPOSED_RING_CAP {
            self.buf[self.head] = ev;
            self.head = (self.head + 1) % INTERPOSED_RING_CAP;
        } else {
            let tail = (self.head + self.len) % INTERPOSED_RING_CAP;
            self.buf[tail] = ev;
            self.len += 1;
        }
    }

    pub fn drain(&mut self, out: &mut [InterposedEvent]) -> usize {
        let n = self.len.min(out.len());
        for slot in out.iter_mut().take(n) {
            *slot = self.buf[self.head];
            self.buf[self.head] = InterposedEvent::None;
            self.head = (self.head + 1) % INTERPOSED_RING_CAP;
            self.len -= 1;
        }
        n
    }

    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }
}

/// Tracks keys and mouse buttons that were already held *before* the menu opened, separated across
/// core X11, XInput2 raw, and Wayland channels so releases arriving on one channel never
/// prematurely clear the owed-release bit of another (OptiScaler `BlockedDown` symmetry).
pub struct OwedReleaseState {
    pub core_owed_keys: [u8; 32],
    pub core_owed_buttons: u8,
    pub raw_owed_keys: [u8; 32],
    pub raw_owed_buttons: u8,
    pub wl_owed_keys: [u8; 32],
    pub wl_owed_buttons: u8,
    pub wl_held_keys: [u8; 32],
    pub wl_held_buttons: u8,
}

impl Default for OwedReleaseState {
    fn default() -> Self {
        Self::new()
    }
}

#[inline]
fn bit_is_set(bits: &[u8; 32], idx: usize) -> bool {
    let byte = idx / 8;
    let bit = idx % 8;
    byte < bits.len() && (bits[byte] & (1u8 << bit)) != 0
}

#[inline]
fn set_bit(bits: &mut [u8; 32], idx: usize, val: bool) {
    let byte = idx / 8;
    let bit = idx % 8;
    if byte < bits.len() {
        if val {
            bits[byte] |= 1u8 << bit;
        } else {
            bits[byte] &= !(1u8 << bit);
        }
    }
}

#[inline]
pub fn button_number_to_bit(button: u8) -> u8 {
    // X11 buttons: 1=LMB, 2=MMB, 3=RMB, 8=X1, 9=X2.
    // Our internal mask: bit0=LMB(1), bit1=RMB(3), bit2=MMB(2), bit3=X1(8), bit4=X2(9).
    match button {
        1 => 1 << 0,
        3 => 1 << 1,
        2 => 1 << 2,
        8 => 1 << 3,
        9 => 1 << 4,
        _ => 0,
    }
}

impl OwedReleaseState {
    #[inline]
    pub const fn new() -> Self {
        Self {
            core_owed_keys: [0; 32],
            core_owed_buttons: 0,
            raw_owed_keys: [0; 32],
            raw_owed_buttons: 0,
            wl_owed_keys: [0; 32],
            wl_owed_buttons: 0,
            wl_held_keys: [0; 32],
            wl_held_buttons: 0,
        }
    }

    pub fn snapshot_x11(&mut self, keymap: &[u8; 32], buttons_mask: u8) {
        self.core_owed_keys = *keymap;
        self.raw_owed_keys = *keymap;
        self.core_owed_buttons = buttons_mask;
        self.raw_owed_buttons = buttons_mask;
    }

    pub fn snapshot_wl(&mut self) {
        self.wl_owed_keys = self.wl_held_keys;
        self.wl_owed_buttons = self.wl_held_buttons;
    }

    pub fn note_wl_key(&mut self, evdev_code: u16, pressed: bool) {
        if (evdev_code as usize) < 256 {
            set_bit(&mut self.wl_held_keys, evdev_code as usize, pressed);
        }
    }

    pub fn note_wl_button(&mut self, button_mask_bit: u8, pressed: bool) {
        if pressed {
            self.wl_held_buttons |= button_mask_bit;
        } else {
            self.wl_held_buttons &= !button_mask_bit;
        }
    }

    pub fn clear_wl_held(&mut self) {
        self.wl_held_keys = [0; 32];
        self.wl_held_buttons = 0;
    }

    pub fn check_and_clear_core_key(&mut self, x11_keycode: u8) -> bool {
        let idx = x11_keycode as usize;
        let owed = bit_is_set(&self.core_owed_keys, idx);
        if owed {
            set_bit(&mut self.core_owed_keys, idx, false);
        }
        owed
    }

    pub fn check_and_clear_raw_key(&mut self, x11_keycode: u8) -> bool {
        let idx = x11_keycode as usize;
        let owed = bit_is_set(&self.raw_owed_keys, idx);
        if owed {
            set_bit(&mut self.raw_owed_keys, idx, false);
        }
        owed
    }

    pub fn check_and_clear_wl_key(&mut self, evdev_code: u16) -> bool {
        let idx = evdev_code as usize;
        let owed = bit_is_set(&self.wl_owed_keys, idx);
        if owed {
            set_bit(&mut self.wl_owed_keys, idx, false);
        }
        owed
    }

    pub fn check_and_clear_core_button(&mut self, x11_button: u8) -> bool {
        let bit = button_number_to_bit(x11_button);
        if bit == 0 {
            return false;
        }
        let owed = (self.core_owed_buttons & bit) != 0;
        if owed {
            self.core_owed_buttons &= !bit;
        }
        owed
    }

    pub fn check_and_clear_raw_button(&mut self, x11_button: u8) -> bool {
        let bit = button_number_to_bit(x11_button);
        if bit == 0 {
            return false;
        }
        let owed = (self.raw_owed_buttons & bit) != 0;
        if owed {
            self.raw_owed_buttons &= !bit;
        }
        owed
    }

    pub fn check_and_clear_wl_button(&mut self, button_mask_bit: u8) -> bool {
        if button_mask_bit == 0 {
            return false;
        }
        let owed = (self.wl_owed_buttons & button_mask_bit) != 0;
        if owed {
            self.wl_owed_buttons &= !button_mask_bit;
        }
        owed
    }

    pub fn clear_all_owed(&mut self) {
        self.core_owed_keys = [0; 32];
        self.core_owed_buttons = 0;
        self.raw_owed_keys = [0; 32];
        self.raw_owed_buttons = 0;
        self.wl_owed_keys = [0; 32];
        self.wl_owed_buttons = 0;
    }
}

/// Captured parameters of the game's active `XGrabPointer` call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SavedGameGrab {
    pub active: bool,
    pub display: usize,
    pub grab_window: c_ulong,
    pub owner_events: c_int,
    pub event_mask: c_uint,
    pub pointer_mode: c_int,
    pub keyboard_mode: c_int,
    pub confine_to: c_ulong,
    pub cursor: c_ulong,
}

impl SavedGameGrab {
    #[inline]
    pub const fn empty() -> Self {
        Self {
            active: false,
            display: 0,
            grab_window: 0,
            owner_events: 0,
            event_mask: 0,
            pointer_mode: 0,
            keyboard_mode: 0,
            confine_to: 0,
            cursor: 0,
        }
    }
}

/// Captured cursor state for an X11 window modified by the game via `XDefineCursor`/`XUndefineCursor`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrackedWindowCursor {
    pub window: c_ulong,
    pub saved_cursor: c_ulong,
    pub deferred_cursor: c_ulong,
    pub has_deferred: bool,
}

impl TrackedWindowCursor {
    #[inline]
    pub const fn empty() -> Self {
        Self {
            window: 0,
            saved_cursor: 0,
            deferred_cursor: 0,
            has_deferred: false,
        }
    }
}

/// Manages game pointer confinement (`XGrabPointer` / `XUngrabPointer`), window cursor overrides
/// (`XDefineCursor` / `XUndefineCursor`), and frozen cursor coordinates while the Dolphin HUD
/// menu is open (OptiScaler `ClipCursor` + `ShowCursor`/`SetCursor` equivalent).
pub struct CursorBlockState {
    saved_grab: SavedGameGrab,
    deferred_grab: SavedGameGrab,
    has_deferred_grab: bool,
    deferred_explicit_ungrab: bool,
    grab_released_for_menu: bool,
    pending_ungrab_display: usize,
    pending_regrab: SavedGameGrab,
    tracked_cursors: [TrackedWindowCursor; MAX_TRACKED_CURSORS],
    frozen_root_x: i32,
    frozen_root_y: i32,
    frozen_win_x: i32,
    frozen_win_y: i32,
    has_frozen_cursor: bool,
    seen_abs_motion_while_open: bool,
}

impl Default for CursorBlockState {
    fn default() -> Self {
        Self::new()
    }
}

impl CursorBlockState {
    #[inline]
    pub const fn new() -> Self {
        Self {
            saved_grab: SavedGameGrab::empty(),
            deferred_grab: SavedGameGrab::empty(),
            has_deferred_grab: false,
            deferred_explicit_ungrab: false,
            grab_released_for_menu: false,
            pending_ungrab_display: 0,
            pending_regrab: SavedGameGrab::empty(),
            tracked_cursors: [TrackedWindowCursor::empty(); MAX_TRACKED_CURSORS],
            frozen_root_x: 0,
            frozen_root_y: 0,
            frozen_win_x: 0,
            frozen_win_y: 0,
            has_frozen_cursor: false,
            seen_abs_motion_while_open: false,
        }
    }

    pub fn record_game_grab(&mut self, grab: SavedGameGrab, menu_blocking: bool) {
        if menu_blocking {
            self.deferred_grab = grab;
            self.deferred_grab.active = true;
            self.has_deferred_grab = true;
            self.deferred_explicit_ungrab = false;
        } else {
            self.saved_grab = grab;
            self.saved_grab.active = true;
        }
    }

    pub fn record_game_ungrab(&mut self, menu_blocking: bool) {
        if menu_blocking {
            self.deferred_grab = SavedGameGrab::empty();
            self.has_deferred_grab = true;
            self.deferred_explicit_ungrab = true;
        } else {
            self.saved_grab = SavedGameGrab::empty();
        }
    }

    /// Records a game `XDefineCursor(w, cursor)` or `XUndefineCursor(w)` (`cursor = 0`).
    /// While the menu is open, the requested cursor is stored as deferred so it cannot hide the
    /// native OS cursor and is restored automatically when the menu closes.
    pub fn record_window_cursor(&mut self, window: c_ulong, cursor: c_ulong, menu_blocking: bool) {
        if window == 0 {
            return;
        }
        let mut target_idx = None;
        for (i, slot) in self.tracked_cursors.iter().enumerate() {
            if slot.window == window {
                target_idx = Some(i);
                break;
            }
        }
        let idx = target_idx.unwrap_or_else(|| {
            self.tracked_cursors
                .iter()
                .position(|s| s.window == 0)
                .unwrap_or(0)
        });
        let slot = &mut self.tracked_cursors[idx];
        if slot.window != window {
            *slot = TrackedWindowCursor::empty();
            slot.window = window;
        }
        if menu_blocking {
            slot.deferred_cursor = cursor;
            slot.has_deferred = true;
        } else {
            slot.saved_cursor = cursor;
            slot.has_deferred = false;
        }
    }

    /// Returns the game's tracked X11 cursor XID for `window` (`0` = `None`/`XUndefineCursor`).
    pub fn saved_cursor_for_window(&self, window: c_ulong) -> Option<c_ulong> {
        if window == 0 {
            return None;
        }
        for slot in &self.tracked_cursors {
            if slot.window == window {
                return Some(if slot.has_deferred {
                    slot.deferred_cursor
                } else {
                    slot.saved_cursor
                });
            }
        }
        None
    }

    pub fn on_menu_open(&mut self, frozen_cursor: Option<(i32, i32, i32, i32)>) {
        if let Some((rx, ry, wx, wy)) = frozen_cursor {
            self.frozen_root_x = rx;
            self.frozen_root_y = ry;
            self.frozen_win_x = wx;
            self.frozen_win_y = wy;
            self.has_frozen_cursor = true;
        }
        self.seen_abs_motion_while_open = false;
        self.has_deferred_grab = false;
        self.deferred_explicit_ungrab = false;
        self.deferred_grab = SavedGameGrab::empty();
        self.pending_regrab = SavedGameGrab::empty();
        for slot in &mut self.tracked_cursors {
            slot.has_deferred = false;
        }

        if self.saved_grab.active && self.saved_grab.display != 0 && !self.grab_released_for_menu {
            self.grab_released_for_menu = true;
            self.pending_ungrab_display = self.saved_grab.display;
        }
    }

    pub fn on_menu_close(&mut self) {
        self.pending_ungrab_display = 0;
        self.has_frozen_cursor = false;
        self.seen_abs_motion_while_open = false;

        if self.grab_released_for_menu || self.has_deferred_grab {
            let restore = if self.has_deferred_grab {
                if self.deferred_explicit_ungrab {
                    self.saved_grab = SavedGameGrab::empty();
                    SavedGameGrab::empty()
                } else {
                    self.saved_grab = self.deferred_grab;
                    self.deferred_grab
                }
            } else if self.saved_grab.active {
                self.saved_grab
            } else {
                SavedGameGrab::empty()
            };
            self.pending_regrab = restore;
        }
        self.grab_released_for_menu = false;
        self.has_deferred_grab = false;
        self.deferred_explicit_ungrab = false;
        self.deferred_grab = SavedGameGrab::empty();
        for slot in &mut self.tracked_cursors {
            if slot.has_deferred {
                slot.saved_cursor = slot.deferred_cursor;
                slot.has_deferred = false;
            }
        }
    }

    /// Returns `true` iff `dpy` matches the display whose game grab must be released now.
    pub fn take_pending_ungrab_for_display(&mut self, dpy: usize) -> bool {
        if dpy != 0 && self.pending_ungrab_display == dpy {
            self.pending_ungrab_display = 0;
            true
        } else {
            false
        }
    }

    /// Returns `Some(grab)` iff `dpy` matches the display whose game grab must be restored now.
    pub fn take_pending_regrab_for_display(&mut self, dpy: usize) -> Option<SavedGameGrab> {
        if dpy != 0 && self.pending_regrab.active && self.pending_regrab.display == dpy {
            let g = self.pending_regrab;
            self.pending_regrab = SavedGameGrab::empty();
            Some(g)
        } else {
            None
        }
    }

    #[inline]
    pub const fn frozen_cursor(&self) -> (i32, i32, i32, i32) {
        (
            self.frozen_root_x,
            self.frozen_root_y,
            self.frozen_win_x,
            self.frozen_win_y,
        )
    }

    #[inline]
    pub const fn has_frozen_cursor(&self) -> bool {
        self.has_frozen_cursor
    }

    #[inline]
    pub fn set_frozen_cursor_if_unset(&mut self, rx: i32, ry: i32, wx: i32, wy: i32) {
        if !self.has_frozen_cursor {
            self.frozen_root_x = rx;
            self.frozen_root_y = ry;
            self.frozen_win_x = wx;
            self.frozen_win_y = wy;
            self.has_frozen_cursor = true;
        }
    }

    #[inline]
    pub fn note_abs_motion_while_open(&mut self) {
        self.seen_abs_motion_while_open = true;
    }

    #[inline]
    pub const fn has_abs_motion_while_open(&self) -> bool {
        self.seen_abs_motion_while_open
    }

    #[inline]
    pub const fn has_pending_grab_ops(&self) -> bool {
        self.pending_ungrab_display != 0 || self.pending_regrab.active
    }
}

// ============================================================================
// Lock-free TID-based re-entrancy guard (no TLS relocations in #![no_std])
// ============================================================================

struct TidBypassSlot {
    tid: AtomicI32,
    depth: AtomicU32,
}

impl TidBypassSlot {
    const fn empty() -> Self {
        Self {
            tid: AtomicI32::new(0),
            depth: AtomicU32::new(0),
        }
    }
}

static BYPASS_SLOTS: [TidBypassSlot; MAX_BYPASS_TIDS] =
    [const { TidBypassSlot::empty() }; MAX_BYPASS_TIDS];

/// RAII re-entrancy guard ensuring internal `real_*` calls inside interposers are never
/// intercepted recursively, without using `#[thread_local]`.
pub struct TidBypassGuard {
    slot_idx: Option<usize>,
}

impl TidBypassGuard {
    pub fn enter() -> Self {
        let tid = os::gettid();
        if tid <= 0 {
            return Self { slot_idx: None };
        }
        // First check if this thread already owns a slot (nested bypass).
        for (i, slot) in BYPASS_SLOTS.iter().enumerate() {
            if slot.tid.load(Ordering::Relaxed) == tid {
                slot.depth.fetch_add(1, Ordering::Relaxed);
                return Self { slot_idx: Some(i) };
            }
        }
        // Claim a free slot.
        for (i, slot) in BYPASS_SLOTS.iter().enumerate() {
            if slot
                .tid
                .compare_exchange(0, tid, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
            {
                slot.depth.store(1, Ordering::Relaxed);
                return Self { slot_idx: Some(i) };
            }
        }
        Self { slot_idx: None }
    }
}

impl Drop for TidBypassGuard {
    fn drop(&mut self) {
        if let Some(i) = self.slot_idx {
            let slot = &BYPASS_SLOTS[i];
            let prev = slot.depth.fetch_sub(1, Ordering::Relaxed);
            if prev <= 1 {
                slot.depth.store(0, Ordering::Relaxed);
                slot.tid.store(0, Ordering::Release);
            }
        }
    }
}

/// Returns `true` if the calling thread is currently inside a [`TidBypassGuard`].
#[inline]
pub fn is_current_thread_bypassed() -> bool {
    let tid = os::gettid();
    if tid <= 0 {
        return false;
    }
    for slot in &BYPASS_SLOTS {
        if slot.tid.load(Ordering::Relaxed) == tid && slot.depth.load(Ordering::Relaxed) > 0 {
            return true;
        }
    }
    false
}

// ============================================================================
// Process-wide `.bss` state shared between interposers and InputController
// ============================================================================

static INTERPOSER_SEEN_GAME: AtomicBool = AtomicBool::new(false);
static HUD_X11_DISPLAY: AtomicUsize = AtomicUsize::new(0);
static MENU_OPEN_REQUESTED: AtomicBool = AtomicBool::new(false);
/// Stored inverted (`false` = focused) so initial value is zero (`.bss`).
static WINDOW_UNFOCUSED: AtomicBool = AtomicBool::new(false);
static MENU_BLOCKING: AtomicBool = AtomicBool::new(false);
static PENDING_GRAB_OPS: AtomicBool = AtomicBool::new(false);
static BLOCK_GENERATION: AtomicU32 = AtomicU32::new(0);

// ============================================================================
// Cross-process shared atomic block & cursor-window page (Wine explorer.exe sync)
// ============================================================================

const SHM_BLOCK_MAGIC: u32 = 0x4448_4942; // "DHIB"
const SHM_BLOCK_VERSION: u32 = 2;
/// Maximum cross-process tracked X11 windows whose cursor was modified by the game/Wine.
pub const MAX_SHARED_CURSOR_WINDOWS: usize = 16;
/// If the owner process crashes while menu is open, peers automatically expire the lock after 3 s.
const SHM_HEARTBEAT_STALE_NS: u64 = 3_000_000_000;
const SHM_HEARTBEAT_REFRESH_NS: u64 = 500_000_000;

/// One cross-process tracked X11 window cursor slot in [`SharedBlockPage`].
#[repr(C)]
pub struct SharedCursorWindowSlot {
    pub window: AtomicU64,
    pub game_cursor: AtomicU64,
    pub deferred_cursor: AtomicU64,
    pub has_deferred: AtomicU32,
    pub _pad: AtomicU32,
}

impl SharedCursorWindowSlot {
    pub const fn empty() -> Self {
        Self {
            window: AtomicU64::new(0),
            game_cursor: AtomicU64::new(0),
            deferred_cursor: AtomicU64::new(0),
            has_deferred: AtomicU32::new(0),
            _pad: AtomicU32::new(0),
        }
    }
}

/// Shared atomic header + cross-process cursor/clip-window table mapped at
/// `$XDG_RUNTIME_DIR/dolphin_hud_block.shm` (fallback `/dev/shm/dolphin_hud_block_<uid>`), so
/// Wine helper processes (`explorer.exe /desktop`) that preload `libdolphin_hud.so` synchronize
/// `F12` blocking, `XGrabPointer` `clip_window` release, and native OS cursor overrides cleanly.
#[repr(C, align(64))]
pub struct SharedBlockPage {
    pub magic: AtomicU32,
    pub version: AtomicU32,
    pub menu_blocking: AtomicU32,
    pub owner_pid: AtomicI32,
    pub generation: AtomicU32,
    pub cursor_generation: AtomicU32,
    pub heartbeat_ns: AtomicU64,
    pub grab_window: AtomicU64,
    pub confine_window: AtomicU64,
    pub cursor_windows: [SharedCursorWindowSlot; MAX_SHARED_CURSOR_WINDOWS],
}

impl SharedBlockPage {
    pub const fn new_zeroed() -> Self {
        Self {
            magic: AtomicU32::new(SHM_BLOCK_MAGIC),
            version: AtomicU32::new(SHM_BLOCK_VERSION),
            menu_blocking: AtomicU32::new(0),
            owner_pid: AtomicI32::new(0),
            generation: AtomicU32::new(0),
            cursor_generation: AtomicU32::new(0),
            heartbeat_ns: AtomicU64::new(0),
            grab_window: AtomicU64::new(0),
            confine_window: AtomicU64::new(0),
            cursor_windows: [const { SharedCursorWindowSlot::empty() }; MAX_SHARED_CURSOR_WINDOWS],
        }
    }

    /// Records the active game `XGrabPointer` target/confinement windows (e.g. Wine `clip_window`).
    pub fn record_grab_windows(&self, grab_w: u64, confine_w: u64) {
        let prev_g = self.grab_window.swap(grab_w, Ordering::AcqRel);
        let prev_c = self.confine_window.swap(confine_w, Ordering::AcqRel);
        if prev_g != grab_w || prev_c != confine_w {
            self.cursor_generation.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Clears the recorded active `XGrabPointer` windows when the game explicitly ungrabs.
    pub fn clear_grab_windows(&self) {
        self.record_grab_windows(0, 0);
    }

    /// Records a game `XDefineCursor(w, cursor)` or `XUndefineCursor(w)` (`cursor = 0`) across
    /// processes so the HUD can force the native OS cursor on `w` (including `clip_window`) and
    /// restore the game's cursor when the menu closes.
    pub fn record_window_cursor(&self, window: u64, cursor: u64, menu_blocking: bool) {
        if window == 0 {
            return;
        }
        for slot in &self.cursor_windows {
            if slot.window.load(Ordering::Acquire) == window {
                if menu_blocking {
                    slot.deferred_cursor.store(cursor, Ordering::Release);
                    slot.has_deferred.store(1, Ordering::Release);
                } else {
                    slot.game_cursor.store(cursor, Ordering::Release);
                    slot.has_deferred.store(0, Ordering::Release);
                }
                return;
            }
        }
        for slot in &self.cursor_windows {
            if slot
                .window
                .compare_exchange(0, window, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                if menu_blocking {
                    slot.deferred_cursor.store(cursor, Ordering::Release);
                    slot.has_deferred.store(1, Ordering::Release);
                } else {
                    slot.game_cursor.store(cursor, Ordering::Release);
                    slot.has_deferred.store(0, Ordering::Release);
                }
                self.cursor_generation.fetch_add(1, Ordering::AcqRel);
                return;
            }
        }
        let slot = &self.cursor_windows[0];
        slot.window.store(window, Ordering::Release);
        if menu_blocking {
            slot.deferred_cursor.store(cursor, Ordering::Release);
            slot.has_deferred.store(1, Ordering::Release);
        } else {
            slot.game_cursor.store(cursor, Ordering::Release);
            slot.has_deferred.store(0, Ordering::Release);
        }
        self.cursor_generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Commits deferred cursor updates into `game_cursor` when the menu closes.
    pub fn commit_deferred_cursors(&self) {
        for slot in &self.cursor_windows {
            if slot.window.load(Ordering::Acquire) != 0
                && slot.has_deferred.swap(0, Ordering::AcqRel) != 0
            {
                let cur = slot.deferred_cursor.load(Ordering::Acquire);
                slot.game_cursor.store(cur, Ordering::Release);
            }
        }
    }

    /// Looks up the saved/deferred game cursor XID for `window`.
    pub fn saved_cursor_for_window(&self, window: u64) -> Option<u64> {
        if window == 0 {
            return None;
        }
        for slot in &self.cursor_windows {
            if slot.window.load(Ordering::Acquire) == window {
                return Some(if slot.has_deferred.load(Ordering::Acquire) != 0 {
                    slot.deferred_cursor.load(Ordering::Acquire)
                } else {
                    slot.game_cursor.load(Ordering::Acquire)
                });
            }
        }
        None
    }

    /// Collects all unique non-zero tracked X11 windows (`grab_window`, `confine_window`, and
    /// `cursor_windows`) into `out`, returning the count written.
    pub fn collect_windows(&self, out: &mut [u64]) -> usize {
        let mut count = 0usize;
        let mut push_unique = |w: u64| {
            if w == 0 || count >= out.len() {
                return;
            }
            for &existing in &out[..count] {
                if existing == w {
                    return;
                }
            }
            out[count] = w;
            count += 1;
        };
        push_unique(self.grab_window.load(Ordering::Acquire));
        push_unique(self.confine_window.load(Ordering::Acquire));
        for slot in &self.cursor_windows {
            push_unique(slot.window.load(Ordering::Acquire));
        }
        count
    }
}

/// Process-local cursor-window generation counter (bumped even when cross-process SHM is absent,
/// e.g. in unit tests or read-only sandboxes).
static LOCAL_CURSOR_GEN: AtomicU32 = AtomicU32::new(0);

/// 0 = uninitialized, 1 = failed/disabled, otherwise valid `*mut SharedBlockPage`.
static SHARED_BLOCK_PTR: AtomicUsize = AtomicUsize::new(0);
static LAST_HEARTBEAT_WRITE_NS: AtomicU64 = AtomicU64::new(0);
static PEER_WAS_BLOCKING: AtomicBool = AtomicBool::new(false);

fn build_shared_block_path(buf: &mut [u8; 128]) -> Option<usize> {
    let mut len = 0usize;
    let push_bytes = |dst: &mut [u8; 128], cur: &mut usize, src: &[u8]| -> bool {
        if *cur + src.len() >= dst.len() {
            return false;
        }
        dst[*cur..*cur + src.len()].copy_from_slice(src);
        *cur += src.len();
        true
    };

    if let Some(dir) = os::get_env(b"XDG_RUNTIME_DIR")
        && !dir.is_empty()
        && push_bytes(buf, &mut len, dir)
        && push_bytes(buf, &mut len, b"/dolphin_hud_block.shm")
    {
        buf[len] = 0;
        return Some(len);
    }

    len = 0;
    if !push_bytes(buf, &mut len, b"/dev/shm/dolphin_hud_block_") {
        return None;
    }
    let uid = unsafe { libc::getuid() };
    let mut digits = [0u8; 16];
    let mut n = 0usize;
    let mut v = uid;
    loop {
        digits[n] = b'0' + (v % 10) as u8;
        n += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    while n > 0 {
        n -= 1;
        if !push_bytes(buf, &mut len, &digits[n..=n]) {
            return None;
        }
    }
    buf[len] = 0;
    Some(len)
}

fn shared_block_page() -> Option<&'static SharedBlockPage> {
    let raw = SHARED_BLOCK_PTR.load(Ordering::Acquire);
    if raw > 1 {
        return Some(unsafe { &*(raw as *const SharedBlockPage) });
    }
    if raw == 1 {
        return None;
    }

    // Disable cross-process shm during `cargo test` unless explicitly enabled, so parallel tests
    // never interfere with each other or with a live game on the same host.
    if cfg!(test) {
        SHARED_BLOCK_PTR.store(1, Ordering::Release);
        return None;
    }

    let mut path_buf = [0u8; 128];
    let Some(_) = build_shared_block_path(&mut path_buf) else {
        SHARED_BLOCK_PTR.store(1, Ordering::Release);
        return None;
    };

    let fd = unsafe {
        libc::open(
            path_buf.as_ptr().cast(),
            libc::O_RDWR | libc::O_CREAT | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o600 as libc::c_uint,
        )
    };
    if fd < 0 {
        SHARED_BLOCK_PTR.store(1, Ordering::Release);
        return None;
    }

    let page_sz = core::mem::size_of::<SharedBlockPage>();
    if unsafe { libc::ftruncate(fd, page_sz as libc::off_t) } != 0 {
        unsafe {
            libc::close(fd);
        }
        SHARED_BLOCK_PTR.store(1, Ordering::Release);
        return None;
    }

    let mapped = unsafe {
        libc::mmap(
            core::ptr::null_mut(),
            page_sz,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd,
            0,
        )
    };
    unsafe {
        libc::close(fd);
    }
    if mapped == libc::MAP_FAILED || mapped.is_null() {
        SHARED_BLOCK_PTR.store(1, Ordering::Release);
        return None;
    }

    let addr = mapped as usize;
    match SHARED_BLOCK_PTR.compare_exchange(0, addr, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => {
            let page = unsafe { &*(addr as *const SharedBlockPage) };
            let prev_ver = page.version.load(Ordering::Acquire);
            if page.magic.load(Ordering::Acquire) != SHM_BLOCK_MAGIC
                || prev_ver != SHM_BLOCK_VERSION
            {
                // Cleanly initialize or upgrade an older v1 shm file layout.
                unsafe {
                    core::ptr::write_bytes(addr as *mut u8, 0, page_sz);
                }
                page.magic.store(SHM_BLOCK_MAGIC, Ordering::Release);
                page.version.store(SHM_BLOCK_VERSION, Ordering::Release);
            }
            Some(page)
        }
        Err(existing) => {
            unsafe {
                let _ = libc::munmap(mapped, page_sz);
            }
            if existing > 1 {
                Some(unsafe { &*(existing as *const SharedBlockPage) })
            } else {
                None
            }
        }
    }
}

fn publish_shared_blocking(active: bool) {
    let Some(page) = shared_block_page() else {
        return;
    };
    let my_pid = unsafe { libc::getpid() };
    let now_ns = os::monotonic_ns();
    if active {
        page.owner_pid.store(my_pid, Ordering::Release);
        page.heartbeat_ns.store(now_ns, Ordering::Release);
        page.generation.fetch_add(1, Ordering::AcqRel);
        page.menu_blocking.store(1, Ordering::Release);
        LAST_HEARTBEAT_WRITE_NS.store(now_ns, Ordering::Relaxed);
    } else if page.owner_pid.load(Ordering::Acquire) == my_pid {
        page.menu_blocking.store(0, Ordering::Release);
        page.owner_pid.store(0, Ordering::Release);
        page.generation.fetch_add(1, Ordering::AcqRel);
    }
}

/// Refreshes the cross-process shared blocking heartbeat while the menu remains open.
pub fn refresh_shared_blocking_heartbeat(now_ns: u64) {
    if !MENU_BLOCKING.load(Ordering::Relaxed) {
        return;
    }
    let last = LAST_HEARTBEAT_WRITE_NS.load(Ordering::Relaxed);
    if now_ns.saturating_sub(last) < SHM_HEARTBEAT_REFRESH_NS {
        return;
    }
    if let Some(page) = shared_block_page() {
        let my_pid = unsafe { libc::getpid() };
        if page.owner_pid.load(Ordering::Relaxed) == my_pid {
            page.heartbeat_ns.store(now_ns, Ordering::Release);
            LAST_HEARTBEAT_WRITE_NS.store(now_ns, Ordering::Relaxed);
        }
    }
}

/// Evaluates whether a peer process (e.g. Wine `explorer.exe /desktop`) should block input based
/// on the shared atomic page, expiring stale locks automatically if the owner crashed.
pub fn evaluate_shared_peer_blocking(page: &SharedBlockPage, my_pid: i32, now_ns: u64) -> bool {
    if page.magic.load(Ordering::Acquire) != SHM_BLOCK_MAGIC
        || page.version.load(Ordering::Acquire) != SHM_BLOCK_VERSION
        || page.menu_blocking.load(Ordering::Acquire) == 0
    {
        return false;
    }
    let owner = page.owner_pid.load(Ordering::Acquire);
    if owner <= 0 || owner == my_pid {
        return false;
    }
    let hb = page.heartbeat_ns.load(Ordering::Acquire);
    if hb != 0 && now_ns.saturating_sub(hb) > SHM_HEARTBEAT_STALE_NS {
        // Stale heartbeat (owner crashed/froze): auto-clear so input never stays stuck.
        let _ = page
            .menu_blocking
            .compare_exchange(1, 0, Ordering::AcqRel, Ordering::Relaxed);
        return false;
    }
    true
}

fn sync_peer_grab_transition(peer_blocking: bool) {
    let was = PEER_WAS_BLOCKING.swap(peer_blocking, Ordering::AcqRel);
    if was == peer_blocking {
        return;
    }
    let mut st = FILTER_STATE.lock();
    if peer_blocking {
        st.cursor.on_menu_open(None);
        if st.cursor.pending_ungrab_display != 0 {
            PENDING_GRAB_OPS.store(true, Ordering::Release);
        }
    } else {
        st.owed.clear_all_owed();
        st.cursor.on_menu_close();
        if st.cursor.pending_regrab.active {
            PENDING_GRAB_OPS.store(true, Ordering::Release);
        }
    }
}

pub(crate) struct FilterState {
    pub ring: InterposedEventRing,
    pub owed: OwedReleaseState,
    pub cursor: CursorBlockState,
}

impl FilterState {
    const fn new() -> Self {
        Self {
            ring: InterposedEventRing::new(),
            owed: OwedReleaseState::new(),
            cursor: CursorBlockState::new(),
        }
    }
}

pub(crate) static FILTER_STATE: FutexMutex<FilterState> = FutexMutex::new(FilterState::new());

#[inline]
fn recompute_blocking_flag() {
    let active =
        MENU_OPEN_REQUESTED.load(Ordering::Relaxed) && !WINDOW_UNFOCUSED.load(Ordering::Relaxed);
    MENU_BLOCKING.store(active, Ordering::Release);
    publish_shared_blocking(active);
}

#[inline]
pub fn register_hud_x11_display(dpy: usize) {
    HUD_X11_DISPLAY.store(dpy, Ordering::Release);
}

#[inline]
pub fn is_hud_x11_display(dpy: usize) -> bool {
    let hud = HUD_X11_DISPLAY.load(Ordering::Relaxed);
    hud != 0 && dpy == hud
}

#[inline]
pub fn mark_interposer_seen_game() {
    if !INTERPOSER_SEEN_GAME.load(Ordering::Relaxed) {
        INTERPOSER_SEEN_GAME.store(true, Ordering::Release);
    }
}

#[inline]
pub fn is_interposer_active() -> bool {
    INTERPOSER_SEEN_GAME.load(Ordering::Acquire)
}

#[inline]
pub fn is_menu_blocking() -> bool {
    if MENU_BLOCKING.load(Ordering::Relaxed) {
        return true;
    }
    let Some(page) = shared_block_page() else {
        return false;
    };
    if page.menu_blocking.load(Ordering::Acquire) == 0 {
        if PEER_WAS_BLOCKING.load(Ordering::Relaxed) {
            sync_peer_grab_transition(false);
        }
        return false;
    }
    let my_pid = unsafe { libc::getpid() };
    let now_ns = os::monotonic_ns();
    let active = evaluate_shared_peer_blocking(page, my_pid, now_ns);
    sync_peer_grab_transition(active);
    active
}

#[inline]
pub fn has_pending_grab_ops() -> bool {
    PENDING_GRAB_OPS.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn set_pending_grab_ops_flag(val: bool) {
    PENDING_GRAB_OPS.store(val, Ordering::Release);
}

#[inline]
pub fn block_generation() -> u32 {
    BLOCK_GENERATION.load(Ordering::Relaxed)
}

/// Updates menu blocking state on `gui_open` transitions.
///
/// `keymap` and `cursor = (root_x, root_y, win_x, win_y, buttons_mask)` are optional X11
/// snapshots taken right as the menu opens to seed `OwedReleaseState` and frozen cursor position.
pub fn set_menu_blocking(
    open: bool,
    keymap: Option<&[u8; 32]>,
    cursor: Option<(i32, i32, i32, i32, u8)>,
) {
    let was_open = MENU_OPEN_REQUESTED.swap(open, Ordering::AcqRel);
    if was_open == open {
        return;
    }
    BLOCK_GENERATION.fetch_add(1, Ordering::Relaxed);

    let mut st = FILTER_STATE.lock();
    if open {
        if let Some(km) = keymap {
            let btns = cursor.map(|c| c.4).unwrap_or(0);
            st.owed.snapshot_x11(km, btns);
        }
        st.owed.snapshot_wl();
        let frozen = cursor.map(|(rx, ry, wx, wy, _)| (rx, ry, wx, wy));
        st.cursor.on_menu_open(frozen);
        if st.cursor.pending_ungrab_display != 0 {
            PENDING_GRAB_OPS.store(true, Ordering::Release);
        }
    } else {
        st.owed.clear_all_owed();
        st.cursor.on_menu_close();
        if st.cursor.pending_regrab.active {
            PENDING_GRAB_OPS.store(true, Ordering::Release);
        }
        if let Some(page) = shared_block_page() {
            page.commit_deferred_cursors();
        }
    }
    drop(st);
    recompute_blocking_flag();
}

/// Updates window focus state observed from X11 `FocusIn`/`FocusOut` or Wayland `enter`/`leave`.
pub fn set_window_focused(focused: bool) {
    let was_unfocused = WINDOW_UNFOCUSED.swap(!focused, Ordering::AcqRel);
    if was_unfocused == !focused {
        return;
    }
    if MENU_OPEN_REQUESTED.load(Ordering::Relaxed) {
        let mut st = FILTER_STATE.lock();
        if !focused {
            st.owed.clear_all_owed();
            st.cursor.on_menu_close();
            if st.cursor.pending_regrab.active {
                PENDING_GRAB_OPS.store(true, Ordering::Release);
            }
        } else {
            st.owed.snapshot_wl();
            st.cursor.on_menu_open(None);
            if st.cursor.pending_ungrab_display != 0 {
                PENDING_GRAB_OPS.store(true, Ordering::Release);
            }
        }
    }
    recompute_blocking_flag();
}

pub fn push_event(ev: InterposedEvent) {
    let mut st = FILTER_STATE.lock();
    st.ring.push(ev);
}

pub fn drain_events(out: &mut [InterposedEvent]) -> usize {
    let mut st = FILTER_STATE.lock();
    st.ring.drain(out)
}

/// Records active game `XGrabPointer` windows into the cross-process SHM page so the HUD can
/// override `clip_window`'s cursor and wake the grab owner immediately on `F12`.
pub fn publish_shared_grab_windows(grab_window: u64, confine_to: u64) {
    LOCAL_CURSOR_GEN.fetch_add(1, Ordering::Relaxed);
    if let Some(page) = shared_block_page() {
        page.record_grab_windows(grab_window, confine_to);
    }
}

/// Clears active game `XGrabPointer` windows in the cross-process SHM page on explicit ungrab.
pub fn clear_shared_grab_windows() {
    LOCAL_CURSOR_GEN.fetch_add(1, Ordering::Relaxed);
    if let Some(page) = shared_block_page() {
        page.clear_grab_windows();
    }
}

/// Publishes a game `XDefineCursor`/`XUndefineCursor` call into the cross-process SHM page.
pub fn publish_shared_window_cursor(window: u64, cursor: u64, menu_blocking: bool) {
    LOCAL_CURSOR_GEN.fetch_add(1, Ordering::Relaxed);
    if let Some(page) = shared_block_page() {
        page.record_window_cursor(window, cursor, menu_blocking);
    }
}

/// Returns a monotonic generation counter that advances whenever any local or peer process
/// registers a new `clip_window`/`grab_window` or cursor-overridden window.
#[inline]
pub fn cursor_windows_generation() -> u32 {
    let local = LOCAL_CURSOR_GEN.load(Ordering::Acquire);
    let shared = shared_block_page()
        .map(|p| p.cursor_generation.load(Ordering::Acquire))
        .unwrap_or(0);
    local.wrapping_add(shared)
}

/// Returns `(grab_window, confine_window)` currently tracked in local or cross-process state,
/// used to send a harmless `NoExpose` wake-up so `explorer.exe` releases/restores `XGrabPointer`
/// immediately without waiting for mouse motion.
pub fn active_grab_wake_windows() -> (u64, u64) {
    if let Some(page) = shared_block_page() {
        let g = page.grab_window.load(Ordering::Acquire);
        let c = page.confine_window.load(Ordering::Acquire);
        if g != 0 || c != 0 {
            return (g, c);
        }
    }
    let st = FILTER_STATE.lock();
    let g = if st.cursor.saved_grab.active {
        st.cursor.saved_grab.grab_window
    } else if st.cursor.pending_regrab.active {
        st.cursor.pending_regrab.grab_window
    } else {
        0
    };
    let c = if st.cursor.saved_grab.active {
        st.cursor.saved_grab.confine_to
    } else if st.cursor.pending_regrab.active {
        st.cursor.pending_regrab.confine_to
    } else {
        0
    };
    (g, c)
}

/// Collects all unique non-zero X11 windows tracked across BOTH local `.bss` and cross-process
/// SHM (`clip_window`, `grab_window`, `confine_window`, and `XDefineCursor` windows).
pub fn collect_cursor_override_windows(out: &mut [u64]) -> usize {
    let mut count = 0usize;
    let mut push_unique = |w: u64| {
        if w == 0 || count >= out.len() {
            return;
        }
        for &existing in &out[..count] {
            if existing == w {
                return;
            }
        }
        out[count] = w;
        count += 1;
    };

    if let Some(page) = shared_block_page() {
        let mut shared_buf = [0u64; MAX_SHARED_CURSOR_WINDOWS + 2];
        let n = page.collect_windows(&mut shared_buf);
        for &w in &shared_buf[..n] {
            push_unique(w);
        }
    }

    let st = FILTER_STATE.lock();
    if st.cursor.saved_grab.active {
        push_unique(st.cursor.saved_grab.grab_window);
        push_unique(st.cursor.saved_grab.confine_to);
    }
    if st.cursor.deferred_grab.active {
        push_unique(st.cursor.deferred_grab.grab_window);
        push_unique(st.cursor.deferred_grab.confine_to);
    }
    for slot in &st.cursor.tracked_cursors {
        push_unique(slot.window);
    }
    count
}

/// Returns the tracked game X11 cursor for `window` (checking both local and cross-process SHM
/// tables), used by `LiveX11Driver` to restore the game's cursor when closing the in-game menu.
pub fn saved_cursor_for_window(window: u64) -> Option<u64> {
    if let Some(cur) = FILTER_STATE
        .lock()
        .cursor
        .saved_cursor_for_window(window as c_ulong)
    {
        return Some(cur);
    }
    shared_block_page().and_then(|p| p.saved_cursor_for_window(window))
}

/// Clears all blocking flags and restores pending state cleanly during `RuntimeHub::shutdown_all`.
pub fn reset_on_shutdown() {
    MENU_OPEN_REQUESTED.store(false, Ordering::Release);
    WINDOW_UNFOCUSED.store(false, Ordering::Release);
    MENU_BLOCKING.store(false, Ordering::Release);
    publish_shared_blocking(false);
    INTERPOSER_SEEN_GAME.store(false, Ordering::Release);
    HUD_X11_DISPLAY.store(0, Ordering::Release);
    let mut st = FILTER_STATE.lock();
    st.ring.clear();
    st.owed.clear_all_owed();
    st.owed.clear_wl_held();
    st.cursor.on_menu_close();
    PENDING_GRAB_OPS.store(st.cursor.pending_regrab.active, Ordering::Release);
}
