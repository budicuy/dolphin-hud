//! OptiScaler-inspired `#![no_std]` Linux input isolation state machine & ELF interposers.
//!
//! All global state is zero-initialized (`const fn new()`) so it resides in `.bss` with zero
//! heap allocations (`NoAlloc`). When the in-game menu is closed, every interposed X11 entrypoint
//! performs a single `AtomicBool::load(Ordering::Relaxed)` fast-path pass-through.

pub mod wl_hooks;
pub mod x11_hooks;

use core::ffi::{c_int, c_uint, c_ulong};
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};
use dolphin_hud_sys::{FutexMutex, os};

/// Number of slots in the lock-free TID re-entrancy guard table.
const MAX_BYPASS_TIDS: usize = 16;
/// Capacity of the static `.bss` interposed event ring buffer.
pub const INTERPOSED_RING_CAP: usize = 256;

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

/// Manages game pointer confinement (`XGrabPointer` / `XUngrabPointer`) and frozen cursor
/// coordinates while the Dolphin HUD menu is open (OptiScaler `ClipCursor` equivalent).
pub struct CursorBlockState {
    saved_grab: SavedGameGrab,
    deferred_grab: SavedGameGrab,
    has_deferred_grab: bool,
    deferred_explicit_ungrab: bool,
    grab_released_for_menu: bool,
    pending_ungrab_display: usize,
    pending_regrab: SavedGameGrab,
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
    MENU_BLOCKING.load(Ordering::Relaxed)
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

/// Clears all blocking flags and restores pending state cleanly during `RuntimeHub::shutdown_all`.
pub fn reset_on_shutdown() {
    MENU_OPEN_REQUESTED.store(false, Ordering::Release);
    WINDOW_UNFOCUSED.store(false, Ordering::Release);
    MENU_BLOCKING.store(false, Ordering::Release);
    INTERPOSER_SEEN_GAME.store(false, Ordering::Release);
    HUD_X11_DISPLAY.store(0, Ordering::Release);
    let mut st = FILTER_STATE.lock();
    st.ring.clear();
    st.owed.clear_all_owed();
    st.owed.clear_wl_held();
    st.cursor.on_menu_close();
    PENDING_GRAB_OPS.store(st.cursor.pending_regrab.active, Ordering::Release);
}
