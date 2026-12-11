//! 14 X11/XInput2 ELF input & cursor interposers (`RTLD_NEXT`) modeled after OptiScaler `OptiInput`.
//!
//! - Fast-path when menu is closed: 1 atomic load (`is_menu_blocking()`) -> direct `RTLD_NEXT` call.
//! - Zero `XGrabKeyboard`/focus-steal: never injects `FocusOut` into Wine/Proton/KuroSDK.
//! - Separate `core` vs `raw` owed-release tracking (`OwedReleaseState`) + core-authoritative UI
//!   event production to prevent double-clicks when Wine registers core X11 + XI2 simultaneously.
//! - Anti-deadlock: blocking `XNextEvent`/`XWindowEvent`/`XPeekEvent` synthesize harmless
//!   `NoExpose` (`type = 14`) if the X11 queue empties after swallowing input events.

use crate::input_filter::{
    FILTER_STATE, InterposedEvent, SavedGameGrab, TidBypassGuard, clear_shared_grab_windows,
    has_pending_grab_ops, is_current_thread_bypassed, is_hud_x11_display, is_menu_blocking,
    mark_interposer_seen_game, publish_shared_grab_windows, publish_shared_window_cursor,
    set_pending_grab_ops_flag,
};
use core::ffi::{CStr, c_char, c_int, c_long, c_uint, c_void};
use core::mem::transmute_copy;
use core::sync::atomic::{AtomicUsize, Ordering};
use dolphin_hud_core::{MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_SUPER};
use dolphin_hud_sys::dl::dlsym_next;
use dolphin_hud_sys::ffi::x11::{
    BUTTON_PRESS, BUTTON_RELEASE, BUTTON1_MASK, BUTTON2_MASK, BUTTON3_MASK, Bool, CONTROL_MASK,
    CURRENT_TIME, Cursor, Display, FOCUS_IN, FOCUS_OUT, GENERIC_EVENT, GRAB_SUCCESS, KEY_PRESS,
    KEY_RELEASE, MOD1_MASK, MOTION_NOTIFY, NO_EXPOSE, SHIFT_MASK, Time, Window, XEvent,
    XGenericEventCookie, XIDeviceEvent, XIRawEvent, XI_BUTTON_PRESS, XI_BUTTON_RELEASE,
    XI_KEY_PRESS, XI_KEY_RELEASE, XI_MOTION, XI_RAW_BUTTON_PRESS, XI_RAW_BUTTON_RELEASE,
    XI_RAW_KEY_PRESS, XI_RAW_KEY_RELEASE, XI_RAW_MOTION,
};

const MAX_DRAIN_ITERS: usize = 64;

/// Decision produced by the X11/XI2 event filter for one dequeued event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventDecision {
    Pass,
    Swallow,
}

type PfnXCheckIfEvent = unsafe extern "C" fn(
    *mut Display,
    *mut XEvent,
    Option<unsafe extern "C" fn(*mut Display, *mut XEvent, *mut c_char) -> Bool>,
    *mut c_char,
) -> Bool;
type PfnXNextEvent = unsafe extern "C" fn(*mut Display, *mut XEvent) -> c_int;
type PfnXPeekEvent = unsafe extern "C" fn(*mut Display, *mut XEvent) -> c_int;
type PfnXCheckMaskEvent = unsafe extern "C" fn(*mut Display, c_long, *mut XEvent) -> Bool;
type PfnXCheckWindowEvent = unsafe extern "C" fn(*mut Display, Window, c_long, *mut XEvent) -> Bool;
type PfnXCheckTypedWindowEvent =
    unsafe extern "C" fn(*mut Display, Window, c_int, *mut XEvent) -> Bool;
type PfnXWindowEvent = unsafe extern "C" fn(*mut Display, Window, c_long, *mut XEvent) -> c_int;
type PfnXQueryPointer = unsafe extern "C" fn(
    *mut Display,
    Window,
    *mut Window,
    *mut Window,
    *mut c_int,
    *mut c_int,
    *mut c_int,
    *mut c_int,
    *mut c_uint,
) -> Bool;
type PfnXQueryKeymap = unsafe extern "C" fn(*mut Display, *mut c_char) -> c_int;
type PfnXWarpPointer = unsafe extern "C" fn(
    *mut Display,
    Window,
    Window,
    c_int,
    c_int,
    c_uint,
    c_uint,
    c_int,
    c_int,
) -> c_int;
type PfnXGrabPointer = unsafe extern "C" fn(
    *mut Display,
    Window,
    Bool,
    c_uint,
    c_int,
    c_int,
    Window,
    Cursor,
    Time,
) -> c_int;
type PfnXUngrabPointer = unsafe extern "C" fn(*mut Display, Time) -> c_int;
type PfnXDefineCursor = unsafe extern "C" fn(*mut Display, Window, Cursor) -> c_int;
type PfnXUndefineCursor = unsafe extern "C" fn(*mut Display, Window) -> c_int;
type PfnXPending = unsafe extern "C" fn(*mut Display) -> c_int;
type PfnXFlush = unsafe extern "C" fn(*mut Display) -> c_int;
type PfnXGetEventData = unsafe extern "C" fn(*mut Display, *mut XGenericEventCookie) -> Bool;
type PfnXFreeEventData = unsafe extern "C" fn(*mut Display, *mut XGenericEventCookie);

static REAL_X_CHECK_IF_EVENT: AtomicUsize = AtomicUsize::new(0);
static REAL_X_NEXT_EVENT: AtomicUsize = AtomicUsize::new(0);
static REAL_X_PEEK_EVENT: AtomicUsize = AtomicUsize::new(0);
static REAL_X_CHECK_MASK_EVENT: AtomicUsize = AtomicUsize::new(0);
static REAL_X_CHECK_WINDOW_EVENT: AtomicUsize = AtomicUsize::new(0);
static REAL_X_CHECK_TYPED_WINDOW_EVENT: AtomicUsize = AtomicUsize::new(0);
static REAL_X_WINDOW_EVENT: AtomicUsize = AtomicUsize::new(0);
static REAL_X_QUERY_POINTER: AtomicUsize = AtomicUsize::new(0);
static REAL_X_QUERY_KEYMAP: AtomicUsize = AtomicUsize::new(0);
static REAL_X_WARP_POINTER: AtomicUsize = AtomicUsize::new(0);
static REAL_X_GRAB_POINTER: AtomicUsize = AtomicUsize::new(0);
static REAL_X_UNGRAB_POINTER: AtomicUsize = AtomicUsize::new(0);
static REAL_X_DEFINE_CURSOR: AtomicUsize = AtomicUsize::new(0);
static REAL_X_UNDEFINE_CURSOR: AtomicUsize = AtomicUsize::new(0);
static REAL_X_PENDING: AtomicUsize = AtomicUsize::new(0);
static REAL_X_FLUSH: AtomicUsize = AtomicUsize::new(0);
static REAL_X_GET_EVENT_DATA: AtomicUsize = AtomicUsize::new(0);
static REAL_X_FREE_EVENT_DATA: AtomicUsize = AtomicUsize::new(0);

#[inline]
unsafe fn resolve_cached<T: Copy>(slot: &AtomicUsize, name: &CStr) -> Option<T> {
    let mut ptr = slot.load(Ordering::Acquire);
    if ptr == 0 {
        let mut resolved = unsafe { dlsym_next(name) } as usize;
        if resolved == 0 {
            // Fallback when `libX11.so.6` was loaded with `RTLD_LOCAL` (invisible to `RTLD_NEXT`).
            let handle = unsafe { libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_LAZY | libc::RTLD_NOLOAD) };
            if !handle.is_null() {
                resolved = unsafe { libc::dlsym(handle, name.as_ptr()) } as usize;
                unsafe {
                    let _ = libc::dlclose(handle);
                }
            }
        }
        if resolved == 0 {
            return None;
        }
        slot.store(resolved, Ordering::Release);
        ptr = resolved;
    }
    let raw = ptr as *mut c_void;
    Some(unsafe { transmute_copy::<*mut c_void, T>(&raw) })
}

#[inline]
fn x11_state_to_mod_mask(state: u32) -> u8 {
    let mut m = 0u8;
    if (state & CONTROL_MASK) != 0 {
        m |= MOD_CTRL;
    }
    if (state & MOD1_MASK) != 0 {
        m |= MOD_ALT;
    }
    if (state & SHIFT_MASK) != 0 {
        m |= MOD_SHIFT;
    }
    if (state & (1 << 6)) != 0 {
        m |= MOD_SUPER;
    }
    m
}

/// Constructs a harmless synthetic `NoExpose` (`type = 14`) event so blocking X11 loops
/// (`while (XPending(dpy)) XNextEvent(dpy, &ev)`) never stall when all queued input is swallowed.
#[inline]
pub fn make_no_expose_event(dpy: *mut Display) -> XEvent {
    let mut ev = XEvent::default();
    ev.type_ = NO_EXPOSE;
    // `display` sits at offset 24 in XAnyEvent/XNoExposeEvent, same as `xkey.display`.
    ev.xkey.display = dpy;
    ev
}

/// Pure core-X11 event classifier used both by live hooks and deterministic unit tests.
pub fn filter_x11_core_event(ev: &XEvent) -> EventDecision {
    let kind = unsafe { ev.type_ };
    match kind {
        // Always pass FocusIn/FocusOut through without latching `WINDOW_UNFOCUSED`:
        // Wine/Proton dispatches FocusOut on child/helper/IME/SDK windows, which would
        // permanently disable blocking once hooks return to the closed fast-path.
        FOCUS_IN | FOCUS_OUT => EventDecision::Pass,
        KEY_PRESS => {
            let k = unsafe { ev.xkey };
            let evdev_code = k.keycode.saturating_sub(8) as u16;
            let mod_mask = x11_state_to_mod_mask(k.state);
            let mut st = FILTER_STATE.lock();
            st.ring.push(InterposedEvent::KeyPress {
                evdev_code,
                mod_mask,
            });
            EventDecision::Swallow
        }
        KEY_RELEASE => {
            let k = unsafe { ev.xkey };
            let evdev_code = k.keycode.saturating_sub(8) as u16;
            let mod_mask = x11_state_to_mod_mask(k.state);
            let mut st = FILTER_STATE.lock();
            st.ring.push(InterposedEvent::KeyRelease {
                evdev_code,
                mod_mask,
            });
            if st.owed.check_and_clear_core_key(k.keycode as u8) {
                EventDecision::Pass
            } else {
                EventDecision::Swallow
            }
        }
        BUTTON_PRESS => {
            let b = unsafe { ev.xbutton };
            let mut st = FILTER_STATE.lock();
            st.cursor.note_abs_motion_while_open();
            match b.button {
                4 => st.ring.push(InterposedEvent::Scroll { delta_y: 1.0 }),
                5 => st.ring.push(InterposedEvent::Scroll { delta_y: -1.0 }),
                btn if btn <= 9 => st.ring.push(InterposedEvent::ButtonPress {
                    button: btn as u8,
                    x: b.x,
                    y: b.y,
                    has_pos: true,
                }),
                _ => {}
            }
            EventDecision::Swallow
        }
        BUTTON_RELEASE => {
            let b = unsafe { ev.xbutton };
            let mut st = FILTER_STATE.lock();
            st.cursor.note_abs_motion_while_open();
            if b.button != 4 && b.button != 5 && b.button <= 9 {
                st.ring.push(InterposedEvent::ButtonRelease {
                    button: b.button as u8,
                    x: b.x,
                    y: b.y,
                    has_pos: true,
                });
            }
            if b.button <= 9 && st.owed.check_and_clear_core_button(b.button as u8) {
                EventDecision::Pass
            } else {
                EventDecision::Swallow
            }
        }
        MOTION_NOTIFY => {
            let m = unsafe { ev.xmotion };
            let mut st = FILTER_STATE.lock();
            st.cursor.note_abs_motion_while_open();
            st.ring.push(InterposedEvent::Motion { x: m.x, y: m.y });
            EventDecision::Swallow
        }
        _ => EventDecision::Pass,
    }
}

/// Pure XInput2 raw-event classifier (`XI_Raw*`) — swallows from game with separate `raw_owed_*`
/// tracking, and NEVER duplicates clicks/keys into HUD UI (core X11 is authoritative).
pub fn filter_xi2_raw_event(evtype: c_int, detail: c_int, dx: f32, dy: f32) -> EventDecision {
    match evtype {
        XI_RAW_KEY_PRESS | XI_KEY_PRESS => EventDecision::Swallow,
        XI_RAW_KEY_RELEASE | XI_KEY_RELEASE => {
            let mut st = FILTER_STATE.lock();
            if st.owed.check_and_clear_raw_key(detail as u8) {
                EventDecision::Pass
            } else {
                EventDecision::Swallow
            }
        }
        XI_RAW_BUTTON_PRESS | XI_BUTTON_PRESS => EventDecision::Swallow,
        XI_RAW_BUTTON_RELEASE | XI_BUTTON_RELEASE => {
            let mut st = FILTER_STATE.lock();
            if (0..=9).contains(&detail) && st.owed.check_and_clear_raw_button(detail as u8) {
                EventDecision::Pass
            } else {
                EventDecision::Swallow
            }
        }
        XI_RAW_MOTION | XI_MOTION => {
            if dx != 0.0 || dy != 0.0 {
                let mut st = FILTER_STATE.lock();
                if !st.cursor.has_abs_motion_while_open() {
                    st.ring.push(InterposedEvent::RelMotion { dx, dy });
                }
            }
            EventDecision::Swallow
        }
        _ => EventDecision::Pass,
    }
}

/// Extracts `(dx, dy)` from an `XIRawEvent`'s valuator array (axes 0 and 1) if present.
unsafe fn extract_xi_raw_motion_delta(raw: &XIRawEvent) -> (f32, f32) {
    if raw.valuators.mask.is_null() || raw.raw_values.is_null() || raw.valuators.mask_len <= 0 {
        return (0.0, 0.0);
    }
    let mask_byte = unsafe { *raw.valuators.mask };
    let mut val_idx = 0usize;
    let mut dx = 0.0f32;
    let mut dy = 0.0f32;
    if (mask_byte & (1 << 0)) != 0 {
        dx = unsafe { *raw.raw_values.add(val_idx) } as f32;
        val_idx += 1;
    }
    if (mask_byte & (1 << 1)) != 0 {
        dy = unsafe { *raw.raw_values.add(val_idx) } as f32;
    }
    (dx, dy)
}

/// Evaluates an event (core X11 or `GenericEvent` XInput2) on `dpy`. If `GenericEvent` is
/// swallowed after `XGetEventData`, frees its cookie data cleanly via `XFreeEventData`.
unsafe fn filter_x11_event_live(dpy: *mut Display, ev: &mut XEvent) -> EventDecision {
    let kind = unsafe { ev.type_ };
    if kind != GENERIC_EVENT {
        return filter_x11_core_event(ev);
    }

    let Some(get_data) = (unsafe { resolve_cached::<PfnXGetEventData>(&REAL_X_GET_EVENT_DATA, c"XGetEventData") }) else {
        return EventDecision::Pass;
    };
    let Some(free_data) = (unsafe { resolve_cached::<PfnXFreeEventData>(&REAL_X_FREE_EVENT_DATA, c"XFreeEventData") }) else {
        return EventDecision::Pass;
    };

    let _bypass = TidBypassGuard::enter();
    let got = unsafe { get_data(dpy, &mut ev.xcookie) };
    if got == 0 {
        return EventDecision::Pass;
    }

    let evtype = unsafe { ev.xcookie.evtype };
    let data_ptr = unsafe { ev.xcookie.data };
    let decision = if data_ptr.is_null() {
        EventDecision::Pass
    } else {
        match evtype {
            XI_RAW_KEY_PRESS
            | XI_RAW_KEY_RELEASE
            | XI_RAW_BUTTON_PRESS
            | XI_RAW_BUTTON_RELEASE
            | XI_RAW_MOTION => {
                let raw = unsafe { &*(data_ptr as *const XIRawEvent) };
                let (dx, dy) = if evtype == XI_RAW_MOTION {
                    unsafe { extract_xi_raw_motion_delta(raw) }
                } else {
                    (0.0, 0.0)
                };
                filter_xi2_raw_event(evtype, raw.detail, dx, dy)
            }
            XI_KEY_PRESS | XI_KEY_RELEASE | XI_BUTTON_PRESS | XI_BUTTON_RELEASE | XI_MOTION => {
                let dev = unsafe { &*(data_ptr as *const XIDeviceEvent) };
                filter_xi2_raw_event(evtype, dev.detail, 0.0, 0.0)
            }
            _ => EventDecision::Pass,
        }
    };

    // Free the cookie only when swallowing the event; when passing it through (e.g. owed release
    // or non-input generic event), leave Xlib's cookie intact so Wine/game can call `XGetEventData`.
    if decision == EventDecision::Swallow {
        unsafe { free_data(dpy, &mut ev.xcookie) };
    }
    decision
}

/// Applies pending game `XUngrabPointer` or `XGrabPointer` restoration ONLY when called on the
/// exact live `Display*` that originally owned the grab (prevents cross-thread races & UAF).
unsafe fn service_pending_grab_ops(dpy: *mut Display) {
    if !has_pending_grab_ops() || dpy.is_null() {
        return;
    }
    let dpy_key = dpy as usize;
    let (do_ungrab, do_regrab) = {
        let mut st = FILTER_STATE.lock();
        let u = st.cursor.take_pending_ungrab_for_display(dpy_key);
        let r = st.cursor.take_pending_regrab_for_display(dpy_key);
        let still_pending = st.cursor.has_pending_grab_ops();
        set_pending_grab_ops_flag(still_pending);
        (u, r)
    };

    if do_ungrab {
        let _bypass = TidBypassGuard::enter();
        if let Some(ungrab) =
            unsafe { resolve_cached::<PfnXUngrabPointer>(&REAL_X_UNGRAB_POINTER, c"XUngrabPointer") }
        {
            unsafe {
                let _ = ungrab(dpy, CURRENT_TIME);
            }
        }
        if let Some(flush) = unsafe { resolve_cached::<PfnXFlush>(&REAL_X_FLUSH, c"XFlush") } {
            unsafe {
                let _ = flush(dpy);
            }
        }
    }

    if let Some(g) = do_regrab {
        let _bypass = TidBypassGuard::enter();
        if let Some(grab) =
            unsafe { resolve_cached::<PfnXGrabPointer>(&REAL_X_GRAB_POINTER, c"XGrabPointer") }
        {
            unsafe {
                let _ = grab(
                    dpy,
                    g.grab_window,
                    g.owner_events,
                    g.event_mask,
                    g.pointer_mode,
                    g.keyboard_mode,
                    g.confine_to,
                    g.cursor,
                    CURRENT_TIME,
                );
            }
        }
        if let Some(flush) = unsafe { resolve_cached::<PfnXFlush>(&REAL_X_FLUSH, c"XFlush") } {
            unsafe {
                let _ = flush(dpy);
            }
        }
    }
}

/// Masks `XQueryPointer` outputs for the game while menu blocking is active.
pub fn mask_query_pointer_for_game(
    root_x: &mut c_int,
    root_y: &mut c_int,
    win_x: &mut c_int,
    win_y: &mut c_int,
    mask: &mut c_uint,
) {
    let mut st = FILTER_STATE.lock();
    st.cursor
        .set_frozen_cursor_if_unset(*root_x, *root_y, *win_x, *win_y);
    let (frx, fry, fwx, fwy) = st.cursor.frozen_cursor();
    *root_x = frx;
    *root_y = fry;
    *win_x = fwx;
    *win_y = fwy;

    let owed = st.owed.core_owed_buttons;
    let mut allowed_x11_mask = 0u32;
    if (owed & (1 << 0)) != 0 {
        allowed_x11_mask |= BUTTON1_MASK;
    }
    if (owed & (1 << 1)) != 0 {
        allowed_x11_mask |= BUTTON3_MASK;
    }
    if (owed & (1 << 2)) != 0 {
        allowed_x11_mask |= BUTTON2_MASK;
    }
    // Preserve non-button modifier bits; strip mouse buttons except owed releases.
    const ALL_BTN_MASK: u32 = BUTTON1_MASK | BUTTON2_MASK | BUTTON3_MASK | (1 << 11) | (1 << 12);
    *mask = (*mask & !ALL_BTN_MASK) | (*mask & allowed_x11_mask);
}

/// Masks `XQueryKeymap` 32-byte bitmask for the game while menu blocking is active.
pub fn mask_query_keymap_for_game(keys_return: &mut [u8; 32]) {
    let st = FILTER_STATE.lock();
    for (dst, &owed) in keys_return.iter_mut().zip(st.owed.core_owed_keys.iter()) {
        *dst &= owed;
    }
}

#[inline]
fn should_intercept(dpy: *mut Display) -> bool {
    if dpy.is_null() || is_hud_x11_display(dpy as usize) || is_current_thread_bypassed() {
        return false;
    }
    mark_interposer_seen_game();
    true
}

// ============================================================================
// 12 Exported X11 Interposer Hooks
// ============================================================================

/// Hook 1/12: `XCheckIfEvent` (primary event loop of Wine `winex11.so`).
///
/// # Safety
/// Must only be called with valid Xlib `Display`, `XEvent`, and predicate arguments.
pub unsafe fn hook_x_check_if_event(
    dpy: *mut Display,
    event_return: *mut XEvent,
    predicate: Option<unsafe extern "C" fn(*mut Display, *mut XEvent, *mut c_char) -> Bool>,
    arg: *mut c_char,
) -> Bool {
    let Some(real_fn) =
        (unsafe { resolve_cached::<PfnXCheckIfEvent>(&REAL_X_CHECK_IF_EVENT, c"XCheckIfEvent") })
    else {
        return 0;
    };
    if !should_intercept(dpy) {
        return unsafe { real_fn(dpy, event_return, predicate, arg) };
    }
    let blocking = is_menu_blocking();
    unsafe { service_pending_grab_ops(dpy) };
    if !blocking || event_return.is_null() {
        return unsafe { real_fn(dpy, event_return, predicate, arg) };
    }

    for _ in 0..MAX_DRAIN_ITERS {
        let got = {
            let _bypass = TidBypassGuard::enter();
            unsafe { real_fn(dpy, event_return, predicate, arg) }
        };
        if got == 0 {
            return 0;
        }
        let ev = unsafe { &mut *event_return };
        if unsafe { filter_x11_event_live(dpy, ev) } == EventDecision::Pass {
            return 1;
        }
    }
    0
}

/// Hook 2/12: `XNextEvent` (anti-deadlock: returns synthetic `NoExpose` if queue drains).
///
/// # Safety
/// Must only be called with valid Xlib `Display` and `XEvent` pointers.
pub unsafe fn hook_x_next_event(dpy: *mut Display, event_return: *mut XEvent) -> c_int {
    let Some(real_fn) =
        (unsafe { resolve_cached::<PfnXNextEvent>(&REAL_X_NEXT_EVENT, c"XNextEvent") })
    else {
        return 0;
    };
    if !should_intercept(dpy) {
        return unsafe { real_fn(dpy, event_return) };
    }
    let blocking = is_menu_blocking();
    unsafe { service_pending_grab_ops(dpy) };
    if !blocking || event_return.is_null() {
        return unsafe { real_fn(dpy, event_return) };
    }

    let pending_fn = unsafe { resolve_cached::<PfnXPending>(&REAL_X_PENDING, c"XPending") };
    for iter in 0..MAX_DRAIN_ITERS {
        if iter > 0 {
            let has_more = pending_fn
                .map(|f| {
                    let _b = TidBypassGuard::enter();
                    unsafe { f(dpy) > 0 }
                })
                .unwrap_or(false);
            if !has_more {
                unsafe { *event_return = make_no_expose_event(dpy) };
                return 0;
            }
        }
        let rc = {
            let _b = TidBypassGuard::enter();
            unsafe { real_fn(dpy, event_return) }
        };
        let ev = unsafe { &mut *event_return };
        if unsafe { filter_x11_event_live(dpy, ev) } == EventDecision::Pass {
            return rc;
        }
    }
    unsafe { *event_return = make_no_expose_event(dpy) };
    0
}

/// Hook 3/12: `XPeekEvent` (drops swallowed head events; synthesizes `NoExpose` if empty).
///
/// # Safety
/// Must only be called with valid Xlib `Display` and `XEvent` pointers.
pub unsafe fn hook_x_peek_event(dpy: *mut Display, event_return: *mut XEvent) -> c_int {
    let Some(real_peek) =
        (unsafe { resolve_cached::<PfnXPeekEvent>(&REAL_X_PEEK_EVENT, c"XPeekEvent") })
    else {
        return 0;
    };
    if !should_intercept(dpy) {
        return unsafe { real_peek(dpy, event_return) };
    }
    let blocking = is_menu_blocking();
    unsafe { service_pending_grab_ops(dpy) };
    if !blocking || event_return.is_null() {
        return unsafe { real_peek(dpy, event_return) };
    }

    let next_fn = unsafe { resolve_cached::<PfnXNextEvent>(&REAL_X_NEXT_EVENT, c"XNextEvent") };
    let pending_fn = unsafe { resolve_cached::<PfnXPending>(&REAL_X_PENDING, c"XPending") };
    for iter in 0..MAX_DRAIN_ITERS {
        if iter > 0 {
            let has_more = pending_fn
                .map(|f| {
                    let _b = TidBypassGuard::enter();
                    unsafe { f(dpy) > 0 }
                })
                .unwrap_or(false);
            if !has_more {
                unsafe { *event_return = make_no_expose_event(dpy) };
                return 0;
            }
        }
        let rc = {
            let _b = TidBypassGuard::enter();
            unsafe { real_peek(dpy, event_return) }
        };
        let ev = unsafe { &mut *event_return };
        if unsafe { filter_x11_event_live(dpy, ev) } == EventDecision::Pass {
            return rc;
        }
        if let Some(nf) = next_fn {
            let mut discard = XEvent::default();
            let _b = TidBypassGuard::enter();
            let _ = unsafe { nf(dpy, &mut discard) };
        }
    }
    unsafe { *event_return = make_no_expose_event(dpy) };
    0
}

/// Hook 4/12: `XCheckMaskEvent`.
///
/// # Safety
/// Must only be called with valid Xlib `Display` and `XEvent` pointers.
pub unsafe fn hook_x_check_mask_event(
    dpy: *mut Display,
    event_mask: c_long,
    event_return: *mut XEvent,
) -> Bool {
    let Some(real_fn) = (unsafe {
        resolve_cached::<PfnXCheckMaskEvent>(&REAL_X_CHECK_MASK_EVENT, c"XCheckMaskEvent")
    }) else {
        return 0;
    };
    if !should_intercept(dpy) {
        return unsafe { real_fn(dpy, event_mask, event_return) };
    }
    let blocking = is_menu_blocking();
    unsafe { service_pending_grab_ops(dpy) };
    if !blocking || event_return.is_null() {
        return unsafe { real_fn(dpy, event_mask, event_return) };
    }
    for _ in 0..MAX_DRAIN_ITERS {
        let got = {
            let _b = TidBypassGuard::enter();
            unsafe { real_fn(dpy, event_mask, event_return) }
        };
        if got == 0 {
            return 0;
        }
        let ev = unsafe { &mut *event_return };
        if unsafe { filter_x11_event_live(dpy, ev) } == EventDecision::Pass {
            return 1;
        }
    }
    0
}

/// Hook 5/12: `XCheckWindowEvent`.
///
/// # Safety
/// Must only be called with valid Xlib `Display` and `XEvent` pointers.
pub unsafe fn hook_x_check_window_event(
    dpy: *mut Display,
    w: Window,
    event_mask: c_long,
    event_return: *mut XEvent,
) -> Bool {
    let Some(real_fn) = (unsafe {
        resolve_cached::<PfnXCheckWindowEvent>(&REAL_X_CHECK_WINDOW_EVENT, c"XCheckWindowEvent")
    }) else {
        return 0;
    };
    if !should_intercept(dpy) {
        return unsafe { real_fn(dpy, w, event_mask, event_return) };
    }
    let blocking = is_menu_blocking();
    unsafe { service_pending_grab_ops(dpy) };
    if !blocking || event_return.is_null() {
        return unsafe { real_fn(dpy, w, event_mask, event_return) };
    }
    for _ in 0..MAX_DRAIN_ITERS {
        let got = {
            let _b = TidBypassGuard::enter();
            unsafe { real_fn(dpy, w, event_mask, event_return) }
        };
        if got == 0 {
            return 0;
        }
        let ev = unsafe { &mut *event_return };
        if unsafe { filter_x11_event_live(dpy, ev) } == EventDecision::Pass {
            return 1;
        }
    }
    0
}

/// Hook 6/12: `XCheckTypedWindowEvent`.
///
/// # Safety
/// Must only be called with valid Xlib `Display` and `XEvent` pointers.
pub unsafe fn hook_x_check_typed_window_event(
    dpy: *mut Display,
    w: Window,
    event_type: c_int,
    event_return: *mut XEvent,
) -> Bool {
    let Some(real_fn) = (unsafe {
        resolve_cached::<PfnXCheckTypedWindowEvent>(
            &REAL_X_CHECK_TYPED_WINDOW_EVENT,
            c"XCheckTypedWindowEvent",
        )
    }) else {
        return 0;
    };
    if !should_intercept(dpy) {
        return unsafe { real_fn(dpy, w, event_type, event_return) };
    }
    let blocking = is_menu_blocking();
    unsafe { service_pending_grab_ops(dpy) };
    if !blocking || event_return.is_null() {
        return unsafe { real_fn(dpy, w, event_type, event_return) };
    }
    for _ in 0..MAX_DRAIN_ITERS {
        let got = {
            let _b = TidBypassGuard::enter();
            unsafe { real_fn(dpy, w, event_type, event_return) }
        };
        if got == 0 {
            return 0;
        }
        let ev = unsafe { &mut *event_return };
        if unsafe { filter_x11_event_live(dpy, ev) } == EventDecision::Pass {
            return 1;
        }
    }
    0
}

/// Hook 7/12: `XWindowEvent` (anti-deadlock: synthesizes `NoExpose` if queue drains).
///
/// # Safety
/// Must only be called with valid Xlib `Display` and `XEvent` pointers.
pub unsafe fn hook_x_window_event(
    dpy: *mut Display,
    w: Window,
    event_mask: c_long,
    event_return: *mut XEvent,
) -> c_int {
    let Some(real_fn) =
        (unsafe { resolve_cached::<PfnXWindowEvent>(&REAL_X_WINDOW_EVENT, c"XWindowEvent") })
    else {
        return 0;
    };
    if !should_intercept(dpy) {
        return unsafe { real_fn(dpy, w, event_mask, event_return) };
    }
    let blocking = is_menu_blocking();
    unsafe { service_pending_grab_ops(dpy) };
    if !blocking || event_return.is_null() {
        return unsafe { real_fn(dpy, w, event_mask, event_return) };
    }
    let pending_fn = unsafe { resolve_cached::<PfnXPending>(&REAL_X_PENDING, c"XPending") };
    for iter in 0..MAX_DRAIN_ITERS {
        if iter > 0 {
            let has_more = pending_fn
                .map(|f| {
                    let _b = TidBypassGuard::enter();
                    unsafe { f(dpy) > 0 }
                })
                .unwrap_or(false);
            if !has_more {
                unsafe { *event_return = make_no_expose_event(dpy) };
                return 0;
            }
        }
        let rc = {
            let _b = TidBypassGuard::enter();
            unsafe { real_fn(dpy, w, event_mask, event_return) }
        };
        let ev = unsafe { &mut *event_return };
        if unsafe { filter_x11_event_live(dpy, ev) } == EventDecision::Pass {
            return rc;
        }
    }
    unsafe { *event_return = make_no_expose_event(dpy) };
    0
}

/// Hook 8/12: `XQueryPointer` (freezes cursor coordinates & strips non-owed buttons while open).
///
/// # Safety
/// Must only be called with valid Xlib `Display` and return pointers.
#[allow(clippy::too_many_arguments)]
pub unsafe fn hook_x_query_pointer(
    dpy: *mut Display,
    w: Window,
    root_return: *mut Window,
    child_return: *mut Window,
    root_x_return: *mut c_int,
    root_y_return: *mut c_int,
    win_x_return: *mut c_int,
    win_y_return: *mut c_int,
    mask_return: *mut c_uint,
) -> Bool {
    let Some(real_fn) =
        (unsafe { resolve_cached::<PfnXQueryPointer>(&REAL_X_QUERY_POINTER, c"XQueryPointer") })
    else {
        return 0;
    };
    if !should_intercept(dpy) {
        return unsafe {
            real_fn(
                dpy,
                w,
                root_return,
                child_return,
                root_x_return,
                root_y_return,
                win_x_return,
                win_y_return,
                mask_return,
            )
        };
    }
    let blocking = is_menu_blocking();
    unsafe { service_pending_grab_ops(dpy) };
    let ok = {
        let _b = TidBypassGuard::enter();
        unsafe {
            real_fn(
                dpy,
                w,
                root_return,
                child_return,
                root_x_return,
                root_y_return,
                win_x_return,
                win_y_return,
                mask_return,
            )
        }
    };
    if ok != 0 && blocking {
        let mut rx = if !root_x_return.is_null() {
            unsafe { *root_x_return }
        } else {
            0
        };
        let mut ry = if !root_y_return.is_null() {
            unsafe { *root_y_return }
        } else {
            0
        };
        let mut wx = if !win_x_return.is_null() {
            unsafe { *win_x_return }
        } else {
            0
        };
        let mut wy = if !win_y_return.is_null() {
            unsafe { *win_y_return }
        } else {
            0
        };
        let mut mask = if !mask_return.is_null() {
            unsafe { *mask_return }
        } else {
            0
        };
        mask_query_pointer_for_game(&mut rx, &mut ry, &mut wx, &mut wy, &mut mask);
        if !root_x_return.is_null() {
            unsafe { *root_x_return = rx };
        }
        if !root_y_return.is_null() {
            unsafe { *root_y_return = ry };
        }
        if !win_x_return.is_null() {
            unsafe { *win_x_return = wx };
        }
        if !win_y_return.is_null() {
            unsafe { *win_y_return = wy };
        }
        if !mask_return.is_null() {
            unsafe { *mask_return = mask };
        }
    }
    ok
}

/// Hook 9/12: `XQueryKeymap` (masks out all keys except owed releases while menu is open).
///
/// # Safety
/// `keys_return` must point to a writable 32-byte array.
pub unsafe fn hook_x_query_keymap(dpy: *mut Display, keys_return: *mut c_char) -> c_int {
    let Some(real_fn) =
        (unsafe { resolve_cached::<PfnXQueryKeymap>(&REAL_X_QUERY_KEYMAP, c"XQueryKeymap") })
    else {
        return 0;
    };
    if !should_intercept(dpy) {
        return unsafe { real_fn(dpy, keys_return) };
    }
    let blocking = is_menu_blocking();
    unsafe { service_pending_grab_ops(dpy) };
    let rc = {
        let _b = TidBypassGuard::enter();
        unsafe { real_fn(dpy, keys_return) }
    };
    if blocking && !keys_return.is_null() {
        let bits = unsafe { &mut *(keys_return as *mut [u8; 32]) };
        mask_query_keymap_for_game(bits);
    }
    rc
}

/// Hook 10/12: `XWarpPointer` (no-op while menu is open to stop FPS/TPS camera recentering).
///
/// # Safety
/// Must only be called with valid Xlib `Display` and window arguments.
#[allow(clippy::too_many_arguments)]
pub unsafe fn hook_x_warp_pointer(
    dpy: *mut Display,
    src_w: Window,
    dest_w: Window,
    src_x: c_int,
    src_y: c_int,
    src_width: c_uint,
    src_height: c_uint,
    dest_x: c_int,
    dest_y: c_int,
) -> c_int {
    let Some(real_fn) =
        (unsafe { resolve_cached::<PfnXWarpPointer>(&REAL_X_WARP_POINTER, c"XWarpPointer") })
    else {
        return 1;
    };
    if !should_intercept(dpy) {
        return unsafe {
            real_fn(
                dpy, src_w, dest_w, src_x, src_y, src_width, src_height, dest_x, dest_y,
            )
        };
    }
    let blocking = is_menu_blocking();
    unsafe { service_pending_grab_ops(dpy) };
    if blocking {
        return 1;
    }
    unsafe {
        real_fn(
            dpy, src_w, dest_w, src_x, src_y, src_width, src_height, dest_x, dest_y,
        )
    }
}

/// Hook 11/12: `XGrabPointer` (tracks game pointer confinement; defers while menu is open).
///
/// # Safety
/// Must only be called with valid Xlib `Display` and grab arguments.
#[allow(clippy::too_many_arguments)]
pub unsafe fn hook_x_grab_pointer(
    dpy: *mut Display,
    grab_window: Window,
    owner_events: Bool,
    event_mask: c_uint,
    pointer_mode: c_int,
    keyboard_mode: c_int,
    confine_to: Window,
    cursor: Cursor,
    time: Time,
) -> c_int {
    let Some(real_fn) =
        (unsafe { resolve_cached::<PfnXGrabPointer>(&REAL_X_GRAB_POINTER, c"XGrabPointer") })
    else {
        return GRAB_SUCCESS;
    };
    if !should_intercept(dpy) {
        return unsafe {
            real_fn(
                dpy,
                grab_window,
                owner_events,
                event_mask,
                pointer_mode,
                keyboard_mode,
                confine_to,
                cursor,
                time,
            )
        };
    }
    let grab = SavedGameGrab {
        active: true,
        display: dpy as usize,
        grab_window,
        owner_events,
        event_mask,
        pointer_mode,
        keyboard_mode,
        confine_to,
        cursor,
    };
    if is_menu_blocking() {
        {
            let mut st = FILTER_STATE.lock();
            st.cursor.record_game_grab(grab, true);
        }
        publish_shared_grab_windows(grab_window, confine_to);
        return GRAB_SUCCESS;
    }
    let rc = {
        let _b = TidBypassGuard::enter();
        unsafe {
            real_fn(
                dpy,
                grab_window,
                owner_events,
                event_mask,
                pointer_mode,
                keyboard_mode,
                confine_to,
                cursor,
                time,
            )
        }
    };
    if rc == GRAB_SUCCESS {
        {
            let mut st = FILTER_STATE.lock();
            st.cursor.record_game_grab(grab, false);
        }
        publish_shared_grab_windows(grab_window, confine_to);
    }
    rc
}

/// Hook 12/12: `XUngrabPointer` (clears tracked or deferred game grab).
///
/// # Safety
/// Must only be called with a valid Xlib `Display`.
pub unsafe fn hook_x_ungrab_pointer(dpy: *mut Display, time: Time) -> c_int {
    let Some(real_fn) =
        (unsafe { resolve_cached::<PfnXUngrabPointer>(&REAL_X_UNGRAB_POINTER, c"XUngrabPointer") })
    else {
        return 1;
    };
    if !should_intercept(dpy) {
        return unsafe { real_fn(dpy, time) };
    }
    if is_menu_blocking() {
        {
            let mut st = FILTER_STATE.lock();
            st.cursor.record_game_ungrab(true);
        }
        clear_shared_grab_windows();
        return 1;
    }
    {
        let mut st = FILTER_STATE.lock();
        st.cursor.record_game_ungrab(false);
    }
    clear_shared_grab_windows();
    let _b = TidBypassGuard::enter();
    unsafe { real_fn(dpy, time) }
}

/// Hook 13/14: `XDefineCursor` (tracks game cursor per window; blocks hiding/changing cursor
/// while the Dolphin HUD menu is open so the native OS arrow cursor stays visible).
///
/// # Safety
/// Must only be called with valid Xlib `Display`, `Window`, and `Cursor` handles.
pub unsafe fn hook_x_define_cursor(dpy: *mut Display, w: Window, cursor: Cursor) -> c_int {
    let Some(real_fn) =
        (unsafe { resolve_cached::<PfnXDefineCursor>(&REAL_X_DEFINE_CURSOR, c"XDefineCursor") })
    else {
        return 1;
    };
    if !should_intercept(dpy) {
        return unsafe { real_fn(dpy, w, cursor) };
    }
    let blocking = is_menu_blocking();
    unsafe { service_pending_grab_ops(dpy) };
    {
        let mut st = FILTER_STATE.lock();
        st.cursor.record_window_cursor(w, cursor, blocking);
    }
    publish_shared_window_cursor(w, cursor, blocking);
    if blocking {
        return 1;
    }
    let _b = TidBypassGuard::enter();
    unsafe { real_fn(dpy, w, cursor) }
}

/// Hook 14/14: `XUndefineCursor` (tracks game cursor reset; defers while menu is open).
///
/// # Safety
/// Must only be called with valid Xlib `Display` and `Window` handles.
pub unsafe fn hook_x_undefine_cursor(dpy: *mut Display, w: Window) -> c_int {
    let Some(real_fn) = (unsafe {
        resolve_cached::<PfnXUndefineCursor>(&REAL_X_UNDEFINE_CURSOR, c"XUndefineCursor")
    }) else {
        return 1;
    };
    if !should_intercept(dpy) {
        return unsafe { real_fn(dpy, w) };
    }
    let blocking = is_menu_blocking();
    unsafe { service_pending_grab_ops(dpy) };
    {
        let mut st = FILTER_STATE.lock();
        st.cursor.record_window_cursor(w, 0, blocking);
    }
    publish_shared_window_cursor(w, 0, blocking);
    if blocking {
        return 1;
    }
    let _b = TidBypassGuard::enter();
    unsafe { real_fn(dpy, w) }
}
