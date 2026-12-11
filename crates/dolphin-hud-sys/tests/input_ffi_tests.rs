use core::mem::size_of;
use dolphin_hud_sys::ffi::wayland::{
    WL_KEYBOARD_KEY_STATE_PRESSED, WL_KEYBOARD_KEY_STATE_RELEASED, WL_POINTER_AXIS_VERTICAL_SCROLL,
    WL_POINTER_BUTTON_STATE_PRESSED, WL_POINTER_BUTTON_STATE_RELEASED, WlKeyboardListener,
    WlPointerListener, ZwpRelativePointerV1Listener, wl_fixed_to_f32,
};
use dolphin_hud_sys::ffi::x11::{
    FOCUS_IN, FOCUS_OUT, GENERIC_EVENT, NO_EXPOSE, XI_BUTTON_PRESS, XI_BUTTON_RELEASE,
    XI_KEY_PRESS, XI_KEY_RELEASE, XI_MOTION, XI_RAW_BUTTON_PRESS, XI_RAW_BUTTON_RELEASE,
    XI_RAW_KEY_PRESS, XI_RAW_KEY_RELEASE, XI_RAW_MOTION, XEvent, XGenericEventCookie,
};
use dolphin_hud_sys::os;

#[test]
fn test_x11_xi2_abi_layouts_and_constants() {
    assert_eq!(size_of::<XEvent>(), 192);
    assert!(size_of::<XGenericEventCookie>() <= 192);
    assert_eq!(FOCUS_IN, 9);
    assert_eq!(FOCUS_OUT, 10);
    assert_eq!(NO_EXPOSE, 14);
    assert_eq!(GENERIC_EVENT, 35);
    assert_eq!(XI_KEY_PRESS, 2);
    assert_eq!(XI_KEY_RELEASE, 3);
    assert_eq!(XI_BUTTON_PRESS, 4);
    assert_eq!(XI_BUTTON_RELEASE, 5);
    assert_eq!(XI_MOTION, 6);
    assert_eq!(XI_RAW_KEY_PRESS, 13);
    assert_eq!(XI_RAW_KEY_RELEASE, 14);
    assert_eq!(XI_RAW_BUTTON_PRESS, 15);
    assert_eq!(XI_RAW_BUTTON_RELEASE, 16);
    assert_eq!(XI_RAW_MOTION, 17);
}

#[test]
fn test_wayland_listener_abi_sizes_and_fixed_conversion() {
    assert_eq!(size_of::<WlPointerListener>(), 11 * size_of::<usize>());
    assert_eq!(size_of::<WlKeyboardListener>(), 6 * size_of::<usize>());
    assert_eq!(size_of::<ZwpRelativePointerV1Listener>(), size_of::<usize>());
    assert_eq!(WL_POINTER_BUTTON_STATE_RELEASED, 0);
    assert_eq!(WL_POINTER_BUTTON_STATE_PRESSED, 1);
    assert_eq!(WL_KEYBOARD_KEY_STATE_RELEASED, 0);
    assert_eq!(WL_KEYBOARD_KEY_STATE_PRESSED, 1);
    assert_eq!(WL_POINTER_AXIS_VERTICAL_SCROLL, 0);
    assert!((wl_fixed_to_f32(256 * 120 + 128) - 120.5).abs() < 1e-4);
    assert!((wl_fixed_to_f32(-256) - (-1.0)).abs() < 1e-4);
}

#[test]
fn test_os_gettid_is_positive() {
    assert!(os::gettid() > 0);
}
