//! 2 Wayland ELF input interposers (`wl_proxy_add_listener` & `wl_proxy_destroy`).
//!
//! - Preserves caller `user_data` untouched so `wl_proxy_get_user_data(proxy)` in `winewayland.so`
//!   and native Wayland clients always returns the original pointer.
//! - Uses 16-slot static `.bss` proxy tables with version-gated `wl_pointer_listener` dispatch
//!   (Wayland protocol v1..=v9) to prevent out-of-bounds reads on older listener structs.
//! - Provides focus-aware Wayland hotkeys via `wl_keyboard::key` without `/dev/input` permissions.

use crate::input_filter::{
    FILTER_STATE, InterposedEvent, is_current_thread_bypassed, is_menu_blocking,
    mark_interposer_seen_game, set_window_focused,
};
use core::ffi::{CStr, c_int, c_void};
use core::mem::transmute_copy;
use core::sync::atomic::{AtomicUsize, Ordering};
use dolphin_hud_core::{MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_SUPER};
use dolphin_hud_sys::FutexMutex;
use dolphin_hud_sys::dl::dlsym_next;
use dolphin_hud_sys::evdev::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};
use dolphin_hud_sys::ffi::wayland::{
    WL_KEYBOARD_KEY_STATE_PRESSED, WL_POINTER_AXIS_VERTICAL_SCROLL,
    WL_POINTER_BUTTON_STATE_PRESSED, WlArray, WlFixed, WlInterface, WlKeyboardListener,
    WlPointerListener, WlProxy, ZwpRelativePointerV1Listener, wl_fixed_to_f32,
};

const MAX_WL_SLOTS: usize = 16;

type PfnWlProxyAddListener =
    unsafe extern "C" fn(*mut WlProxy, *mut Option<unsafe extern "C" fn()>, *mut c_void) -> c_int;
type PfnWlProxyDestroy = unsafe extern "C" fn(*mut WlProxy);
type PfnWlProxyGetInterface = unsafe extern "C" fn(*mut WlProxy) -> *const WlInterface;
type PfnWlProxyGetVersion = unsafe extern "C" fn(*mut WlProxy) -> u32;

static REAL_WL_PROXY_ADD_LISTENER: AtomicUsize = AtomicUsize::new(0);
static REAL_WL_PROXY_DESTROY: AtomicUsize = AtomicUsize::new(0);
static REAL_WL_PROXY_GET_INTERFACE: AtomicUsize = AtomicUsize::new(0);
static REAL_WL_PROXY_GET_VERSION: AtomicUsize = AtomicUsize::new(0);

#[inline]
unsafe fn resolve_cached<T: Copy>(slot: &AtomicUsize, name: &CStr) -> Option<T> {
    let mut ptr = slot.load(Ordering::Acquire);
    if ptr == 0 {
        let mut resolved = unsafe { dlsym_next(name) } as usize;
        if resolved == 0 {
            // Fallback when `libwayland-client.so.0` was loaded with `RTLD_LOCAL` (e.g. `vkcube`),
            // where `RTLD_NEXT` cannot see `RTLD_LOCAL` symbols.
            let handle = unsafe {
                libc::dlopen(
                    c"libwayland-client.so.0".as_ptr(),
                    libc::RTLD_LAZY | libc::RTLD_NOLOAD,
                )
            };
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

#[derive(Clone, Copy)]
struct WlSlot {
    proxy: usize,
    orig_impl: usize,
    version: u32,
}

impl WlSlot {
    const fn empty() -> Self {
        Self {
            proxy: 0,
            orig_impl: 0,
            version: 0,
        }
    }
}

struct WlSlotTable {
    pointers: [WlSlot; MAX_WL_SLOTS],
    keyboards: [WlSlot; MAX_WL_SLOTS],
    rel_pointers: [WlSlot; MAX_WL_SLOTS],
    mod_mask: u8,
}

impl WlSlotTable {
    const fn new() -> Self {
        Self {
            pointers: [WlSlot::empty(); MAX_WL_SLOTS],
            keyboards: [WlSlot::empty(); MAX_WL_SLOTS],
            rel_pointers: [WlSlot::empty(); MAX_WL_SLOTS],
            mod_mask: 0,
        }
    }

    fn insert(slots: &mut [WlSlot; MAX_WL_SLOTS], proxy: usize, orig_impl: usize, version: u32) {
        if proxy == 0 || orig_impl == 0 {
            return;
        }
        for s in slots.iter_mut() {
            if s.proxy == proxy {
                s.orig_impl = orig_impl;
                s.version = version;
                return;
            }
        }
        for s in slots.iter_mut() {
            if s.proxy == 0 {
                *s = WlSlot {
                    proxy,
                    orig_impl,
                    version,
                };
                return;
            }
        }
        // Table full: overwrite slot 0 rather than failing.
        slots[0] = WlSlot {
            proxy,
            orig_impl,
            version,
        };
    }

    fn lookup(slots: &[WlSlot; MAX_WL_SLOTS], proxy: usize) -> Option<(usize, u32)> {
        if proxy == 0 {
            return None;
        }
        for s in slots {
            if s.proxy == proxy && s.orig_impl != 0 {
                return Some((s.orig_impl, s.version));
            }
        }
        None
    }

    fn remove_all(&mut self, proxy: usize) {
        if proxy == 0 {
            return;
        }
        for s in &mut self.pointers {
            if s.proxy == proxy {
                *s = WlSlot::empty();
            }
        }
        for s in &mut self.keyboards {
            if s.proxy == proxy {
                *s = WlSlot::empty();
            }
        }
        for s in &mut self.rel_pointers {
            if s.proxy == proxy {
                *s = WlSlot::empty();
            }
        }
    }
}

static WL_TABLES: FutexMutex<WlSlotTable> = FutexMutex::new(WlSlotTable::new());

/// Returns `true` iff a Wayland proxy bound at `version` includes callbacks requiring `min_version`.
///
/// Legacy proxies created with `wl_proxy_marshal_constructor` report `version == 0`, which
/// corresponds to protocol v1.
#[inline]
pub const fn wl_pointer_version_allows(version: u32, min_version: u32) -> bool {
    let eff = if version == 0 { 1 } else { version };
    eff >= min_version
}

/// Registers an original `wl_pointer` listener slot (exposed for unit tests & live hook).
pub fn register_wl_pointer_slot(proxy: *mut WlProxy, orig_impl: *const c_void, version: u32) {
    let mut t = WL_TABLES.lock();
    WlSlotTable::insert(&mut t.pointers, proxy as usize, orig_impl as usize, version);
}

/// Registers an original `wl_keyboard` listener slot (exposed for unit tests & live hook).
pub fn register_wl_keyboard_slot(proxy: *mut WlProxy, orig_impl: *const c_void, version: u32) {
    let mut t = WL_TABLES.lock();
    WlSlotTable::insert(&mut t.keyboards, proxy as usize, orig_impl as usize, version);
}

/// Registers an original `zwp_relative_pointer_v1` listener slot (exposed for unit tests & live hook).
pub fn register_wl_rel_pointer_slot(proxy: *mut WlProxy, orig_impl: *const c_void, version: u32) {
    let mut t = WL_TABLES.lock();
    WlSlotTable::insert(
        &mut t.rel_pointers,
        proxy as usize,
        orig_impl as usize,
        version,
    );
}

/// Removes any registered listener slot for `proxy`.
pub fn unregister_wl_proxy_slot(proxy: *mut WlProxy) {
    let mut t = WL_TABLES.lock();
    t.remove_all(proxy as usize);
}

#[inline]
fn linux_btn_to_x11_and_bit(linux_btn: u32) -> (u8, u8) {
    match linux_btn as u16 {
        BTN_LEFT => (1, 1 << 0),
        BTN_RIGHT => (3, 1 << 1),
        BTN_MIDDLE => (2, 1 << 2),
        275 => (8, 1 << 3),
        276 => (9, 1 << 4),
        _ => (0, 0),
    }
}

#[inline]
fn xkb_mods_to_hud_mask(mods_depressed: u32) -> u8 {
    // Standard XKB depressed modifier bits: Shift=0, Ctrl=2, Alt(Mod1)=3, Super(Mod4)=6.
    let mut m = 0u8;
    if (mods_depressed & (1 << 0)) != 0 {
        m |= MOD_SHIFT;
    }
    if (mods_depressed & (1 << 2)) != 0 {
        m |= MOD_CTRL;
    }
    if (mods_depressed & (1 << 3)) != 0 {
        m |= MOD_ALT;
    }
    if (mods_depressed & (1 << 6)) != 0 {
        m |= MOD_SUPER;
    }
    m
}

// Reads slot `index` from a C listener table only after version-gating has guaranteed bounds.
#[inline]
unsafe fn read_listener_fn<F: Copy>(orig_impl: usize, slot_index: usize) -> Option<F> {
    let table = orig_impl as *const *const c_void;
    let fn_ptr = unsafe { *table.add(slot_index) };
    if fn_ptr.is_null() {
        None
    } else {
        Some(unsafe { transmute_copy::<*const c_void, F>(&fn_ptr) })
    }
}

// ============================================================================
// wl_pointer wrapper callbacks (v1..=v9)
// ============================================================================

unsafe extern "C" fn wl_ptr_enter(
    data: *mut c_void,
    proxy: *mut WlProxy,
    serial: u32,
    surface: *mut WlProxy,
    sx: WlFixed,
    sy: WlFixed,
) {
    set_window_focused(true);
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.pointers, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 1)
        && let Some(f) = (unsafe {
            read_listener_fn::<
                unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32, *mut WlProxy, WlFixed, WlFixed),
            >(orig, 0)
        })
    {
        unsafe { f(data, proxy, serial, surface, sx, sy) };
    }
}

unsafe extern "C" fn wl_ptr_leave(
    data: *mut c_void,
    proxy: *mut WlProxy,
    serial: u32,
    surface: *mut WlProxy,
) {
    {
        let mut st = FILTER_STATE.lock();
        st.owed.wl_held_buttons = 0;
    }
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.pointers, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 1)
        && let Some(f) = (unsafe {
            read_listener_fn::<unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32, *mut WlProxy)>(
                orig, 1,
            )
        })
    {
        unsafe { f(data, proxy, serial, surface) };
    }
}

unsafe extern "C" fn wl_ptr_motion(
    data: *mut c_void,
    proxy: *mut WlProxy,
    time: u32,
    sx: WlFixed,
    sy: WlFixed,
) {
    if is_menu_blocking() {
        let x = wl_fixed_to_f32(sx) as i32;
        let y = wl_fixed_to_f32(sy) as i32;
        let mut st = FILTER_STATE.lock();
        st.cursor.note_abs_motion_while_open();
        st.ring.push(InterposedEvent::Motion { x, y });
        return;
    }
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.pointers, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 1)
        && let Some(f) = (unsafe {
            read_listener_fn::<unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32, WlFixed, WlFixed)>(
                orig, 2,
            )
        })
    {
        unsafe { f(data, proxy, time, sx, sy) };
    }
}

unsafe extern "C" fn wl_ptr_button(
    data: *mut c_void,
    proxy: *mut WlProxy,
    serial: u32,
    time: u32,
    button: u32,
    state: u32,
) {
    let pressed = state == WL_POINTER_BUTTON_STATE_PRESSED;
    let (x11_btn, btn_bit) = linux_btn_to_x11_and_bit(button);

    let pass_to_game = if is_menu_blocking() {
        let mut st = FILTER_STATE.lock();
        st.owed.note_wl_button(btn_bit, pressed);
        if x11_btn != 0 {
            if pressed {
                st.ring.push(InterposedEvent::ButtonPress {
                    button: x11_btn,
                    x: 0,
                    y: 0,
                    has_pos: false,
                });
                false
            } else {
                st.ring.push(InterposedEvent::ButtonRelease {
                    button: x11_btn,
                    x: 0,
                    y: 0,
                    has_pos: false,
                });
                st.owed.check_and_clear_wl_button(btn_bit)
            }
        } else {
            false
        }
    } else {
        let mut st = FILTER_STATE.lock();
        st.owed.note_wl_button(btn_bit, pressed);
        true
    };

    if !pass_to_game {
        return;
    }
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.pointers, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 1)
        && let Some(f) = (unsafe {
            read_listener_fn::<unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32, u32, u32, u32)>(
                orig, 3,
            )
        })
    {
        unsafe { f(data, proxy, serial, time, button, state) };
    }
}

unsafe extern "C" fn wl_ptr_axis(
    data: *mut c_void,
    proxy: *mut WlProxy,
    time: u32,
    axis: u32,
    value: WlFixed,
) {
    if is_menu_blocking() {
        if axis == WL_POINTER_AXIS_VERTICAL_SCROLL {
            let v = wl_fixed_to_f32(value);
            if v != 0.0 {
                let mut st = FILTER_STATE.lock();
                st.ring.push(InterposedEvent::Scroll {
                    delta_y: if v < 0.0 { 1.0 } else { -1.0 },
                });
            }
        }
        return;
    }
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.pointers, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 1)
        && let Some(f) = (unsafe {
            read_listener_fn::<unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32, u32, WlFixed)>(
                orig, 4,
            )
        })
    {
        unsafe { f(data, proxy, time, axis, value) };
    }
}

unsafe extern "C" fn wl_ptr_frame(data: *mut c_void, proxy: *mut WlProxy) {
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.pointers, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 5)
        && let Some(f) =
            (unsafe { read_listener_fn::<unsafe extern "C" fn(*mut c_void, *mut WlProxy)>(orig, 5) })
    {
        unsafe { f(data, proxy) };
    }
}

unsafe extern "C" fn wl_ptr_axis_source(data: *mut c_void, proxy: *mut WlProxy, src: u32) {
    if is_menu_blocking() {
        return;
    }
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.pointers, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 5)
        && let Some(f) = (unsafe {
            read_listener_fn::<unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32)>(orig, 6)
        })
    {
        unsafe { f(data, proxy, src) };
    }
}

unsafe extern "C" fn wl_ptr_axis_stop(data: *mut c_void, proxy: *mut WlProxy, time: u32, axis: u32) {
    if is_menu_blocking() {
        return;
    }
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.pointers, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 5)
        && let Some(f) = (unsafe {
            read_listener_fn::<unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32, u32)>(orig, 7)
        })
    {
        unsafe { f(data, proxy, time, axis) };
    }
}

unsafe extern "C" fn wl_ptr_axis_discrete(
    data: *mut c_void,
    proxy: *mut WlProxy,
    axis: u32,
    discrete: i32,
) {
    if is_menu_blocking() {
        return;
    }
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.pointers, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 5)
        && let Some(f) = (unsafe {
            read_listener_fn::<unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32, i32)>(orig, 8)
        })
    {
        unsafe { f(data, proxy, axis, discrete) };
    }
}

unsafe extern "C" fn wl_ptr_axis_value120(
    data: *mut c_void,
    proxy: *mut WlProxy,
    axis: u32,
    value120: i32,
) {
    if is_menu_blocking() {
        return;
    }
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.pointers, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 8)
        && let Some(f) = (unsafe {
            read_listener_fn::<unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32, i32)>(orig, 9)
        })
    {
        unsafe { f(data, proxy, axis, value120) };
    }
}

unsafe extern "C" fn wl_ptr_axis_relative_direction(
    data: *mut c_void,
    proxy: *mut WlProxy,
    axis: u32,
    direction: u32,
) {
    if is_menu_blocking() {
        return;
    }
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.pointers, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 9)
        && let Some(f) = (unsafe {
            read_listener_fn::<unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32, u32)>(orig, 10)
        })
    {
        unsafe { f(data, proxy, axis, direction) };
    }
}

pub static WL_POINTER_WRAPPER_IMPL: WlPointerListener = WlPointerListener {
    enter: Some(wl_ptr_enter),
    leave: Some(wl_ptr_leave),
    motion: Some(wl_ptr_motion),
    button: Some(wl_ptr_button),
    axis: Some(wl_ptr_axis),
    frame: Some(wl_ptr_frame),
    axis_source: Some(wl_ptr_axis_source),
    axis_stop: Some(wl_ptr_axis_stop),
    axis_discrete: Some(wl_ptr_axis_discrete),
    axis_value120: Some(wl_ptr_axis_value120),
    axis_relative_direction: Some(wl_ptr_axis_relative_direction),
};

// ============================================================================
// wl_keyboard wrapper callbacks (v1..=v4)
// ============================================================================

unsafe extern "C" fn wl_kbd_keymap(
    data: *mut c_void,
    proxy: *mut WlProxy,
    format: u32,
    fd: i32,
    size: u32,
) {
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.keyboards, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 1)
        && let Some(f) = (unsafe {
            read_listener_fn::<unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32, i32, u32)>(
                orig, 0,
            )
        })
    {
        unsafe { f(data, proxy, format, fd, size) };
    }
}

unsafe extern "C" fn wl_kbd_enter(
    data: *mut c_void,
    proxy: *mut WlProxy,
    serial: u32,
    surface: *mut WlProxy,
    keys: *mut WlArray,
) {
    set_window_focused(true);
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.keyboards, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 1)
        && let Some(f) = (unsafe {
            read_listener_fn::<
                unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32, *mut WlProxy, *mut WlArray),
            >(orig, 1)
        })
    {
        unsafe { f(data, proxy, serial, surface, keys) };
    }
}

unsafe extern "C" fn wl_kbd_leave(
    data: *mut c_void,
    proxy: *mut WlProxy,
    serial: u32,
    surface: *mut WlProxy,
) {
    {
        let mut st = FILTER_STATE.lock();
        st.owed.clear_wl_held();
    }
    set_window_focused(false);
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.keyboards, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 1)
        && let Some(f) = (unsafe {
            read_listener_fn::<unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32, *mut WlProxy)>(
                orig, 2,
            )
        })
    {
        unsafe { f(data, proxy, serial, surface) };
    }
}

unsafe extern "C" fn wl_kbd_key(
    data: *mut c_void,
    proxy: *mut WlProxy,
    serial: u32,
    time: u32,
    key: u32,
    state: u32,
) {
    let pressed = state == WL_KEYBOARD_KEY_STATE_PRESSED;
    let evdev_code = key as u16;
    let mod_mask = { WL_TABLES.lock().mod_mask };

    let pass_to_game = {
        let mut st = FILTER_STATE.lock();
        st.owed.note_wl_key(evdev_code, pressed);
        if pressed {
            st.ring.push(InterposedEvent::KeyPress {
                evdev_code,
                mod_mask,
            });
        } else {
            st.ring.push(InterposedEvent::KeyRelease {
                evdev_code,
                mod_mask,
            });
        }
        if is_menu_blocking() {
            if pressed {
                false
            } else {
                st.owed.check_and_clear_wl_key(evdev_code)
            }
        } else {
            true
        }
    };

    if !pass_to_game {
        return;
    }
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.keyboards, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 1)
        && let Some(f) = (unsafe {
            read_listener_fn::<unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32, u32, u32, u32)>(
                orig, 3,
            )
        })
    {
        unsafe { f(data, proxy, serial, time, key, state) };
    }
}

unsafe extern "C" fn wl_kbd_modifiers(
    data: *mut c_void,
    proxy: *mut WlProxy,
    serial: u32,
    mods_depressed: u32,
    mods_latched: u32,
    mods_locked: u32,
    group: u32,
) {
    let found = {
        let mut t = WL_TABLES.lock();
        t.mod_mask = xkb_mods_to_hud_mask(mods_depressed);
        WlSlotTable::lookup(&t.keyboards, proxy as usize)
    };
    if is_menu_blocking() {
        return;
    }
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 1)
        && let Some(f) = (unsafe {
            read_listener_fn::<
                unsafe extern "C" fn(*mut c_void, *mut WlProxy, u32, u32, u32, u32, u32),
            >(orig, 4)
        })
    {
        unsafe {
            f(
                data,
                proxy,
                serial,
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
            )
        };
    }
}

unsafe extern "C" fn wl_kbd_repeat_info(
    data: *mut c_void,
    proxy: *mut WlProxy,
    rate: i32,
    delay: i32,
) {
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.keyboards, proxy as usize)
    };
    if let Some((orig, ver)) = found
        && wl_pointer_version_allows(ver, 4)
        && let Some(f) = (unsafe {
            read_listener_fn::<unsafe extern "C" fn(*mut c_void, *mut WlProxy, i32, i32)>(orig, 5)
        })
    {
        unsafe { f(data, proxy, rate, delay) };
    }
}

pub static WL_KEYBOARD_WRAPPER_IMPL: WlKeyboardListener = WlKeyboardListener {
    keymap: Some(wl_kbd_keymap),
    enter: Some(wl_kbd_enter),
    leave: Some(wl_kbd_leave),
    key: Some(wl_kbd_key),
    modifiers: Some(wl_kbd_modifiers),
    repeat_info: Some(wl_kbd_repeat_info),
};

// ============================================================================
// zwp_relative_pointer_v1 wrapper callback
// ============================================================================

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn wl_rel_ptr_motion(
    data: *mut c_void,
    proxy: *mut WlProxy,
    utime_hi: u32,
    utime_lo: u32,
    dx: WlFixed,
    dy: WlFixed,
    dx_unaccel: WlFixed,
    dy_unaccel: WlFixed,
) {
    if is_menu_blocking() {
        let mut st = FILTER_STATE.lock();
        if !st.cursor.has_abs_motion_while_open() {
            st.ring.push(InterposedEvent::RelMotion {
                dx: wl_fixed_to_f32(dx),
                dy: wl_fixed_to_f32(dy),
            });
        }
        return;
    }
    let found = {
        let t = WL_TABLES.lock();
        WlSlotTable::lookup(&t.rel_pointers, proxy as usize)
    };
    if let Some((orig, _ver)) = found
        && let Some(f) = (unsafe {
            read_listener_fn::<
                unsafe extern "C" fn(
                    *mut c_void,
                    *mut WlProxy,
                    u32,
                    u32,
                    WlFixed,
                    WlFixed,
                    WlFixed,
                    WlFixed,
                ),
            >(orig, 0)
        })
    {
        unsafe { f(data, proxy, utime_hi, utime_lo, dx, dy, dx_unaccel, dy_unaccel) };
    }
}

pub static WL_REL_POINTER_WRAPPER_IMPL: ZwpRelativePointerV1Listener =
    ZwpRelativePointerV1Listener {
        relative_motion: Some(wl_rel_ptr_motion),
    };

// ============================================================================
// 2 Exported Wayland Interposer Hooks
// ============================================================================

/// Hook 1/2: `wl_proxy_add_listener` (wraps pointer/keyboard/relative-pointer while keeping `data` untouched).
///
/// # Safety
/// Must only be called by `libwayland-client` callers with valid proxy and listener pointers.
pub unsafe fn hook_wl_proxy_add_listener(
    proxy: *mut WlProxy,
    implementation: *mut Option<unsafe extern "C" fn()>,
    data: *mut c_void,
) -> c_int {
    let Some(real_add) = (unsafe {
        resolve_cached::<PfnWlProxyAddListener>(&REAL_WL_PROXY_ADD_LISTENER, c"wl_proxy_add_listener")
    }) else {
        return -1;
    };
    if proxy.is_null() || implementation.is_null() || is_current_thread_bypassed() {
        return unsafe { real_add(proxy, implementation, data) };
    }

    let iface_ptr = unsafe {
        resolve_cached::<PfnWlProxyGetInterface>(&REAL_WL_PROXY_GET_INTERFACE, c"wl_proxy_get_interface")
            .map(|f| f(proxy))
            .unwrap_or(core::ptr::null())
    };
    if iface_ptr.is_null() {
        return unsafe { real_add(proxy, implementation, data) };
    }
    let name_ptr = unsafe { (*iface_ptr).name };
    if name_ptr.is_null() {
        return unsafe { real_add(proxy, implementation, data) };
    }
    let name_bytes = unsafe { CStr::from_ptr(name_ptr) }.to_bytes();
    let version = unsafe {
        resolve_cached::<PfnWlProxyGetVersion>(&REAL_WL_PROXY_GET_VERSION, c"wl_proxy_get_version")
            .map(|f| f(proxy))
            .unwrap_or(1)
    };

    match name_bytes {
        b"wl_pointer" => {
            mark_interposer_seen_game();
            register_wl_pointer_slot(proxy, implementation.cast(), version);
            let wrapper = (&WL_POINTER_WRAPPER_IMPL as *const WlPointerListener)
                .cast_mut()
                .cast::<Option<unsafe extern "C" fn()>>();
            unsafe { real_add(proxy, wrapper, data) }
        }
        b"wl_keyboard" => {
            mark_interposer_seen_game();
            register_wl_keyboard_slot(proxy, implementation.cast(), version);
            let wrapper = (&WL_KEYBOARD_WRAPPER_IMPL as *const WlKeyboardListener)
                .cast_mut()
                .cast::<Option<unsafe extern "C" fn()>>();
            unsafe { real_add(proxy, wrapper, data) }
        }
        b"zwp_relative_pointer_v1" => {
            mark_interposer_seen_game();
            register_wl_rel_pointer_slot(proxy, implementation.cast(), version);
            let wrapper = (&WL_REL_POINTER_WRAPPER_IMPL as *const ZwpRelativePointerV1Listener)
                .cast_mut()
                .cast::<Option<unsafe extern "C" fn()>>();
            unsafe { real_add(proxy, wrapper, data) }
        }
        _ => unsafe { real_add(proxy, implementation, data) },
    }
}

/// Hook 2/2: `wl_proxy_destroy` (cleans up any registered listener slot for `proxy`).
///
/// # Safety
/// Must only be called with a valid `wl_proxy` pointer.
pub unsafe fn hook_wl_proxy_destroy(proxy: *mut WlProxy) {
    if !proxy.is_null() {
        unregister_wl_proxy_slot(proxy);
    }
    if let Some(real_destroy) =
        unsafe { resolve_cached::<PfnWlProxyDestroy>(&REAL_WL_PROXY_DESTROY, c"wl_proxy_destroy") }
    {
        unsafe { real_destroy(proxy) };
    }
}
