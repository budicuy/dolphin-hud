use crate::dl::DynLib;
use core::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};

pub type Display = c_void;
pub type Window = c_ulong;
pub type Cursor = c_ulong;
pub type Time = c_ulong;
pub type KeySym = c_ulong;
pub type KeyCode = u8;
pub type Bool = c_int;
pub type Status = c_int;

// Grab result codes (`<X11/X.h>`)
pub const GRAB_SUCCESS: c_int = 0;
pub const ALREADY_GRABBED: c_int = 1;
pub const GRAB_INVALID_TIME: c_int = 2;
pub const GRAB_NOT_VIEWABLE: c_int = 3;
pub const GRAB_FROZEN: c_int = 4;

// Grab modes
pub const GRAB_MODE_SYNC: c_int = 0;
pub const GRAB_MODE_ASYNC: c_int = 1;
pub const CURRENT_TIME: Time = 0;

// Standard X11 cursor font glyph (`<X11/cursorfont.h>`)
pub const XC_LEFT_PTR: c_uint = 68;

// Event masks
pub const KEY_PRESS_MASK: c_long = 1 << 0;
pub const KEY_RELEASE_MASK: c_long = 1 << 1;
pub const BUTTON_PRESS_MASK: c_long = 1 << 2;
pub const BUTTON_RELEASE_MASK: c_long = 1 << 3;
pub const POINTER_MOTION_MASK: c_long = 1 << 6;

// Event types
pub const KEY_PRESS: c_int = 2;
pub const KEY_RELEASE: c_int = 3;
pub const BUTTON_PRESS: c_int = 4;
pub const BUTTON_RELEASE: c_int = 5;
pub const MOTION_NOTIFY: c_int = 6;
pub const FOCUS_IN: c_int = 9;
pub const FOCUS_OUT: c_int = 10;
pub const NO_EXPOSE: c_int = 14;
pub const GENERIC_EVENT: c_int = 35;

// XInput2 (`<X11/extensions/XInput2.h>`) event types inside `XGenericEventCookie::evtype`
pub const XI_KEY_PRESS: c_int = 2;
pub const XI_KEY_RELEASE: c_int = 3;
pub const XI_BUTTON_PRESS: c_int = 4;
pub const XI_BUTTON_RELEASE: c_int = 5;
pub const XI_MOTION: c_int = 6;
pub const XI_RAW_KEY_PRESS: c_int = 13;
pub const XI_RAW_KEY_RELEASE: c_int = 14;
pub const XI_RAW_BUTTON_PRESS: c_int = 15;
pub const XI_RAW_BUTTON_RELEASE: c_int = 16;
pub const XI_RAW_MOTION: c_int = 17;

// Common modifier masks (`state` field)
pub const SHIFT_MASK: c_uint = 1 << 0;
pub const CONTROL_MASK: c_uint = 1 << 2;
pub const MOD1_MASK: c_uint = 1 << 3;
pub const BUTTON1_MASK: c_uint = 1 << 8;
pub const BUTTON2_MASK: c_uint = 1 << 9;
pub const BUTTON3_MASK: c_uint = 1 << 10;

// Common X11 KeySyms
pub const XK_ESCAPE: KeySym = 0xFF1B;
pub const XK_TAB: KeySym = 0xFF09;
pub const XK_RETURN: KeySym = 0xFF0D;
pub const XK_SPACE: KeySym = 0x0020;
pub const XK_LEFT: KeySym = 0xFF51;
pub const XK_UP: KeySym = 0xFF52;
pub const XK_RIGHT: KeySym = 0xFF53;
pub const XK_DOWN: KeySym = 0xFF54;
pub const XK_PRINT: KeySym = 0xFF61;
pub const XK_F9: KeySym = 0xFFC6;
pub const XK_F11: KeySym = 0xFFC8;
pub const XK_F12: KeySym = 0xFFC9;

/// `XKeyEvent` C ABI layout on x86_64 Linux (`<X11/Xlib.h>`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct XKeyEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: Bool,
    pub display: *mut Display,
    pub window: Window,
    pub root: Window,
    pub subwindow: Window,
    pub time: Time,
    pub x: c_int,
    pub y: c_int,
    pub x_root: c_int,
    pub y_root: c_int,
    pub state: c_uint,
    pub keycode: c_uint,
    pub same_screen: Bool,
}

/// `XButtonEvent` C ABI layout on x86_64 Linux (`<X11/Xlib.h>`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct XButtonEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: Bool,
    pub display: *mut Display,
    pub window: Window,
    pub root: Window,
    pub subwindow: Window,
    pub time: Time,
    pub x: c_int,
    pub y: c_int,
    pub x_root: c_int,
    pub y_root: c_int,
    pub state: c_uint,
    pub button: c_uint,
    pub same_screen: Bool,
}

/// `XMotionEvent` C ABI layout on x86_64 Linux (`<X11/Xlib.h>`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct XMotionEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: Bool,
    pub display: *mut Display,
    pub window: Window,
    pub root: Window,
    pub subwindow: Window,
    pub time: Time,
    pub x: c_int,
    pub y: c_int,
    pub x_root: c_int,
    pub y_root: c_int,
    pub state: c_uint,
    pub is_hint: c_char,
    pub same_screen: Bool,
}

/// `XGenericEventCookie` C ABI layout on x86_64 Linux (`<X11/Xlib.h>`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct XGenericEventCookie {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: Bool,
    pub display: *mut Display,
    pub extension: c_int,
    pub evtype: c_int,
    pub cookie: c_uint,
    pub data: *mut c_void,
}

/// `XIValuatorState` C ABI layout (`<X11/extensions/XInput2.h>`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct XIValuatorState {
    pub mask_len: c_int,
    pub mask: *mut u8,
    pub values: *mut f64,
}

/// Prefix of `XIDeviceEvent` C ABI layout (`<X11/extensions/XInput2.h>`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct XIDeviceEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: Bool,
    pub display: *mut Display,
    pub extension: c_int,
    pub evtype: c_int,
    pub time: Time,
    pub deviceid: c_int,
    pub sourceid: c_int,
    pub detail: c_int,
    pub root: Window,
    pub event: Window,
    pub child: Window,
    pub root_x: f64,
    pub root_y: f64,
    pub event_x: f64,
    pub event_y: f64,
    pub flags: c_int,
}

/// `XIRawEvent` C ABI layout (`<X11/extensions/XInput2.h>`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct XIRawEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: Bool,
    pub display: *mut Display,
    pub extension: c_int,
    pub evtype: c_int,
    pub time: Time,
    pub deviceid: c_int,
    pub sourceid: c_int,
    pub detail: c_int,
    pub flags: c_int,
    pub valuators: XIValuatorState,
    pub raw_values: *mut f64,
}

/// `XEvent` union on x86_64 Linux (exact size = `24 * sizeof(long)` = 192 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
pub union XEvent {
    pub type_: c_int,
    pub xkey: XKeyEvent,
    pub xbutton: XButtonEvent,
    pub xmotion: XMotionEvent,
    pub xcookie: XGenericEventCookie,
    pub pad: [c_long; 24],
}

impl Default for XEvent {
    #[inline]
    fn default() -> Self {
        Self { pad: [0; 24] }
    }
}

/// `XWindowAttributes` C ABI layout on x86_64 Linux (`<X11/Xlib.h>`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct XWindowAttributes {
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
    pub border_width: c_int,
    pub depth: c_int,
    pub visual: *mut c_void,
    pub root: Window,
    pub class: c_int,
    pub bit_gravity: c_int,
    pub win_gravity: c_int,
    pub backing_store: c_int,
    pub backing_planes: c_ulong,
    pub backing_pixel: c_ulong,
    pub save_under: Bool,
    pub colormap: c_ulong,
    pub map_installed: Bool,
    pub map_state: c_int,
    pub all_event_masks: c_long,
    pub your_event_mask: c_long,
    pub do_not_propagate_mask: c_long,
    pub override_redirect: Bool,
    pub screen: *mut c_void,
}

/// Lazy `dlopen("libX11.so.6")` (+ optional `libXi.so.6`) wrapper for X11/XWayland menu input
/// and pointer/keyboard grabs.
pub struct X11Api {
    _xi_lib: Option<DynLib>,
    _lib: DynLib,
    pub open_display: unsafe extern "C" fn(display_name: *const c_char) -> *mut Display,
    pub close_display: unsafe extern "C" fn(display: *mut Display) -> c_int,
    pub default_root_window: unsafe extern "C" fn(display: *mut Display) -> Window,
    pub grab_pointer: unsafe extern "C" fn(
        display: *mut Display,
        grab_window: Window,
        owner_events: Bool,
        event_mask: c_uint,
        pointer_mode: c_int,
        keyboard_mode: c_int,
        confine_to: Window,
        cursor: Cursor,
        time: Time,
    ) -> c_int,
    pub ungrab_pointer: unsafe extern "C" fn(display: *mut Display, time: Time) -> c_int,
    pub grab_keyboard: unsafe extern "C" fn(
        display: *mut Display,
        grab_window: Window,
        owner_events: Bool,
        pointer_mode: c_int,
        keyboard_mode: c_int,
        time: Time,
    ) -> c_int,
    pub ungrab_keyboard: unsafe extern "C" fn(display: *mut Display, time: Time) -> c_int,
    pub query_pointer: unsafe extern "C" fn(
        display: *mut Display,
        w: Window,
        root_return: *mut Window,
        child_return: *mut Window,
        root_x_return: *mut c_int,
        root_y_return: *mut c_int,
        win_x_return: *mut c_int,
        win_y_return: *mut c_int,
        mask_return: *mut c_uint,
    ) -> Bool,
    pub query_keymap: unsafe extern "C" fn(display: *mut Display, keys_return: *mut u8) -> c_int,
    pub pending: unsafe extern "C" fn(display: *mut Display) -> c_int,
    pub next_event: unsafe extern "C" fn(display: *mut Display, event_return: *mut XEvent) -> c_int,
    pub check_mask_event: unsafe extern "C" fn(
        display: *mut Display,
        event_mask: c_long,
        event_return: *mut XEvent,
    ) -> Bool,
    pub flush: unsafe extern "C" fn(display: *mut Display) -> c_int,
    pub sync: unsafe extern "C" fn(display: *mut Display, discard: Bool) -> c_int,
    pub get_input_focus: unsafe extern "C" fn(
        display: *mut Display,
        focus_return: *mut Window,
        revert_to_return: *mut c_int,
    ) -> c_int,
    pub get_window_attributes: unsafe extern "C" fn(
        display: *mut Display,
        w: Window,
        attrs: *mut XWindowAttributes,
    ) -> Status,
    pub keysym_to_keycode:
        unsafe extern "C" fn(display: *mut Display, keysym: KeySym) -> KeyCode,
    pub create_font_cursor: unsafe extern "C" fn(display: *mut Display, shape: c_uint) -> Cursor,
    pub free_cursor: unsafe extern "C" fn(display: *mut Display, cursor: Cursor) -> c_int,
    pub define_cursor:
        unsafe extern "C" fn(display: *mut Display, w: Window, cursor: Cursor) -> c_int,
    pub undefine_cursor: unsafe extern "C" fn(display: *mut Display, w: Window) -> c_int,
    pub query_tree: unsafe extern "C" fn(
        display: *mut Display,
        w: Window,
        root_return: *mut Window,
        parent_return: *mut Window,
        children_return: *mut *mut Window,
        nchildren_return: *mut c_uint,
    ) -> Status,
    pub free: unsafe extern "C" fn(data: *mut c_void) -> c_int,
    pub xi_query_version: Option<
        unsafe extern "C" fn(
            display: *mut Display,
            major: *mut c_int,
            minor: *mut c_int,
        ) -> Status,
    >,
}

impl X11Api {
    /// Lazily opens `libX11.so.6` (and optionally `libXi.so.6`) without adding `DT_NEEDED`.
    ///
    /// # Safety
    /// Dynamically loads Xlib shared objects into the process.
    pub unsafe fn load() -> Option<Self> {
        let lib = unsafe { DynLib::open(c"libX11.so.6") }?;
        let xi_lib = unsafe { DynLib::open(c"libXi.so.6") };
        let xi_query_version = xi_lib
            .as_ref()
            .and_then(|xi| unsafe { xi.symbol(c"XIQueryVersion") });

        unsafe {
            Some(Self {
                open_display: lib.symbol(c"XOpenDisplay")?,
                close_display: lib.symbol(c"XCloseDisplay")?,
                default_root_window: lib.symbol(c"XDefaultRootWindow")?,
                grab_pointer: lib.symbol(c"XGrabPointer")?,
                ungrab_pointer: lib.symbol(c"XUngrabPointer")?,
                grab_keyboard: lib.symbol(c"XGrabKeyboard")?,
                ungrab_keyboard: lib.symbol(c"XUngrabKeyboard")?,
                query_pointer: lib.symbol(c"XQueryPointer")?,
                query_keymap: lib.symbol(c"XQueryKeymap")?,
                pending: lib.symbol(c"XPending")?,
                next_event: lib.symbol(c"XNextEvent")?,
                check_mask_event: lib.symbol(c"XCheckMaskEvent")?,
                flush: lib.symbol(c"XFlush")?,
                sync: lib.symbol(c"XSync")?,
                get_input_focus: lib.symbol(c"XGetInputFocus")?,
                get_window_attributes: lib.symbol(c"XGetWindowAttributes")?,
                keysym_to_keycode: lib.symbol(c"XKeysymToKeycode")?,
                create_font_cursor: lib.symbol(c"XCreateFontCursor")?,
                free_cursor: lib.symbol(c"XFreeCursor")?,
                define_cursor: lib.symbol(c"XDefineCursor")?,
                undefine_cursor: lib.symbol(c"XUndefineCursor")?,
                query_tree: lib.symbol(c"XQueryTree")?,
                free: lib.symbol(c"XFree")?,
                xi_query_version,
                _xi_lib: xi_lib,
                _lib: lib,
            })
        }
    }

    #[inline]
    pub fn has_xinput2(&self) -> bool {
        self.xi_query_version.is_some()
    }
}
