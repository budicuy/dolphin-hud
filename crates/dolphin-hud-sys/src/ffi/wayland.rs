//! Pure-Rust C ABI definitions for `libwayland-client.so.0` proxy & input listeners
//! (`wl_pointer` v1–v9, `wl_keyboard` v1–v4, `zwp_relative_pointer_v1` v1).

use core::ffi::{c_char, c_int, c_void};

pub type WlProxy = c_void;
pub type WlFixed = i32;

pub const WL_POINTER_BUTTON_STATE_RELEASED: u32 = 0;
pub const WL_POINTER_BUTTON_STATE_PRESSED: u32 = 1;
pub const WL_POINTER_AXIS_VERTICAL_SCROLL: u32 = 0;
pub const WL_POINTER_AXIS_HORIZONTAL_SCROLL: u32 = 1;

pub const WL_KEYBOARD_KEY_STATE_RELEASED: u32 = 0;
pub const WL_KEYBOARD_KEY_STATE_PRESSED: u32 = 1;

/// Converts Wayland 24.8 fixed-point (`wl_fixed_t`) to `f32`.
#[inline]
pub const fn wl_fixed_to_f32(fixed: WlFixed) -> f32 {
    (fixed as f32) / 256.0
}

/// Prefix of `struct wl_interface` (`<wayland-util.h>`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WlInterface {
    pub name: *const c_char,
    pub version: c_int,
    pub method_count: c_int,
    pub methods: *const c_void,
    pub event_count: c_int,
    pub events: *const c_void,
}

/// `struct wl_array` (`<wayland-util.h>`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WlArray {
    pub size: usize,
    pub alloc: usize,
    pub data: *mut c_void,
}

/// `struct wl_pointer_listener` C ABI layout (Wayland protocol versions 1..=9, 11 callbacks).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WlPointerListener {
    pub enter: Option<
        unsafe extern "C" fn(
            data: *mut c_void,
            wl_pointer: *mut WlProxy,
            serial: u32,
            surface: *mut WlProxy,
            surface_x: WlFixed,
            surface_y: WlFixed,
        ),
    >,
    pub leave: Option<
        unsafe extern "C" fn(
            data: *mut c_void,
            wl_pointer: *mut WlProxy,
            serial: u32,
            surface: *mut WlProxy,
        ),
    >,
    pub motion: Option<
        unsafe extern "C" fn(
            data: *mut c_void,
            wl_pointer: *mut WlProxy,
            time: u32,
            surface_x: WlFixed,
            surface_y: WlFixed,
        ),
    >,
    pub button: Option<
        unsafe extern "C" fn(
            data: *mut c_void,
            wl_pointer: *mut WlProxy,
            serial: u32,
            time: u32,
            button: u32,
            state: u32,
        ),
    >,
    pub axis: Option<
        unsafe extern "C" fn(
            data: *mut c_void,
            wl_pointer: *mut WlProxy,
            time: u32,
            axis: u32,
            value: WlFixed,
        ),
    >,
    // v5+
    pub frame: Option<unsafe extern "C" fn(data: *mut c_void, wl_pointer: *mut WlProxy)>,
    pub axis_source:
        Option<unsafe extern "C" fn(data: *mut c_void, wl_pointer: *mut WlProxy, axis_source: u32)>,
    pub axis_stop: Option<
        unsafe extern "C" fn(data: *mut c_void, wl_pointer: *mut WlProxy, time: u32, axis: u32),
    >,
    pub axis_discrete: Option<
        unsafe extern "C" fn(data: *mut c_void, wl_pointer: *mut WlProxy, axis: u32, discrete: i32),
    >,
    // v8+
    pub axis_value120: Option<
        unsafe extern "C" fn(data: *mut c_void, wl_pointer: *mut WlProxy, axis: u32, value120: i32),
    >,
    // v9+
    pub axis_relative_direction: Option<
        unsafe extern "C" fn(
            data: *mut c_void,
            wl_pointer: *mut WlProxy,
            axis: u32,
            direction: u32,
        ),
    >,
}

/// `struct wl_keyboard_listener` C ABI layout (Wayland protocol versions 1..=4, 6 callbacks).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WlKeyboardListener {
    pub keymap: Option<
        unsafe extern "C" fn(
            data: *mut c_void,
            wl_keyboard: *mut WlProxy,
            format: u32,
            fd: i32,
            size: u32,
        ),
    >,
    pub enter: Option<
        unsafe extern "C" fn(
            data: *mut c_void,
            wl_keyboard: *mut WlProxy,
            serial: u32,
            surface: *mut WlProxy,
            keys: *mut WlArray,
        ),
    >,
    pub leave: Option<
        unsafe extern "C" fn(
            data: *mut c_void,
            wl_keyboard: *mut WlProxy,
            serial: u32,
            surface: *mut WlProxy,
        ),
    >,
    pub key: Option<
        unsafe extern "C" fn(
            data: *mut c_void,
            wl_keyboard: *mut WlProxy,
            serial: u32,
            time: u32,
            key: u32,
            state: u32,
        ),
    >,
    pub modifiers: Option<
        unsafe extern "C" fn(
            data: *mut c_void,
            wl_keyboard: *mut WlProxy,
            serial: u32,
            mods_depressed: u32,
            mods_latched: u32,
            mods_locked: u32,
            group: u32,
        ),
    >,
    // v4+
    pub repeat_info: Option<
        unsafe extern "C" fn(data: *mut c_void, wl_keyboard: *mut WlProxy, rate: i32, delay: i32),
    >,
}

/// `struct zwp_relative_pointer_v1_listener` C ABI layout (1 callback).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ZwpRelativePointerV1Listener {
    pub relative_motion: Option<
        unsafe extern "C" fn(
            data: *mut c_void,
            zwp_relative_pointer_v1: *mut WlProxy,
            utime_hi: u32,
            utime_lo: u32,
            dx: WlFixed,
            dy: WlFixed,
            dx_unaccel: WlFixed,
            dy_unaccel: WlFixed,
        ),
    >,
}
