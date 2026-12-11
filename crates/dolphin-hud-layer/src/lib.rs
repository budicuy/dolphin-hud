#![cfg_attr(not(any(test, debug_assertions)), no_std)]

use ash::vk;
use core::ffi::{c_char, c_int, c_long, c_uint, c_void};
use dolphin_hud_engine::{
    hook_egl_get_proc_address, hook_egl_swap_buffers, hook_glx_get_proc_address,
    hook_glx_swap_buffers, hook_wl_proxy_add_listener, hook_wl_proxy_destroy,
    hook_x_check_if_event, hook_x_check_mask_event, hook_x_check_typed_window_event,
    hook_x_check_window_event, hook_x_define_cursor, hook_x_grab_pointer, hook_x_next_event,
    hook_x_peek_event, hook_x_query_keymap, hook_x_query_pointer, hook_x_undefine_cursor,
    hook_x_ungrab_pointer, hook_x_warp_pointer, hook_x_window_event, lookup_device_proc,
    lookup_instance_proc, negotiate_loader_layer_interface_version,
};
use dolphin_hud_sys::ffi::vulkan_abi::VkNegotiateLayerInterface;
use dolphin_hud_sys::ffi::wayland::WlProxy;
use dolphin_hud_sys::ffi::x11::{Bool, Cursor, Display, Time, Window, XEvent};

#[cfg(not(any(test, debug_assertions)))]
struct NoAlloc;

#[cfg(not(any(test, debug_assertions)))]
unsafe impl core::alloc::GlobalAlloc for NoAlloc {
    unsafe fn alloc(&self, _layout: core::alloc::Layout) -> *mut u8 {
        core::ptr::null_mut()
    }

    unsafe fn dealloc(&self, _ptr: *mut u8, _layout: core::alloc::Layout) {}
}

#[cfg(not(any(test, debug_assertions)))]
#[global_allocator]
static ALLOC: NoAlloc = NoAlloc;

#[cfg(not(any(test, debug_assertions)))]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    dolphin_hud_sys::os::abort()
}

/// Export 1/24: Vulkan loader implicit layer interface negotiation.
///
/// # Safety
/// Called by the Vulkan loader with a valid `VkNegotiateLayerInterface` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkNegotiateLoaderLayerInterfaceVersion(
    p_version_struct: *mut VkNegotiateLayerInterface,
) -> vk::Result {
    unsafe { negotiate_loader_layer_interface_version(p_version_struct) }
}

/// Export 2/24: Vulkan instance entrypoint resolver.
///
/// # Safety
/// Called by the Vulkan loader/application with a valid NUL-terminated function name.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetInstanceProcAddr(
    instance: vk::Instance,
    p_name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    unsafe { lookup_instance_proc(instance, p_name) }
}

/// Export 3/24: Vulkan device entrypoint resolver.
///
/// # Safety
/// Called by the Vulkan loader/application with a valid NUL-terminated function name.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetDeviceProcAddr(
    device: vk::Device,
    p_name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    unsafe { lookup_device_proc(device, p_name) }
}

/// Export 4/24: GLX swap buffers hook.
///
/// # Safety
/// Called by OpenGL applications via `LD_PRELOAD` with valid X11/GLX handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn glXSwapBuffers(dpy: *mut c_void, drawable: *mut c_void) {
    unsafe { hook_glx_swap_buffers(dpy, drawable) }
}

/// Export 5/24: GLX entrypoint resolver hook.
///
/// # Safety
/// `name` must be a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn glXGetProcAddress(name: *const u8) -> *const c_void {
    unsafe { hook_glx_get_proc_address(name, false) }
}

/// Export 6/24: GLX ARB entrypoint resolver hook.
///
/// # Safety
/// `name` must be a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn glXGetProcAddressARB(name: *const u8) -> *const c_void {
    unsafe { hook_glx_get_proc_address(name, true) }
}

/// Export 7/24: EGL swap buffers hook.
///
/// # Safety
/// Called by EGL/OpenGL applications via `LD_PRELOAD` with valid EGL handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn eglSwapBuffers(dpy: *mut c_void, surface: *mut c_void) -> u32 {
    unsafe { hook_egl_swap_buffers(dpy, surface) }
}

/// Export 8/24: EGL entrypoint resolver hook.
///
/// # Safety
/// `name` must be a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn eglGetProcAddress(name: *const c_char) -> *const c_void {
    unsafe { hook_egl_get_proc_address(name) }
}

/// Export 9/24: X11 `XCheckIfEvent` input interposer (primary Wine `winex11.so` loop).
///
/// # Safety
/// Called by Xlib applications via `LD_PRELOAD` with valid X11 pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn XCheckIfEvent(
    dpy: *mut Display,
    event_return: *mut XEvent,
    predicate: Option<unsafe extern "C" fn(*mut Display, *mut XEvent, *mut c_char) -> Bool>,
    arg: *mut c_char,
) -> Bool {
    unsafe { hook_x_check_if_event(dpy, event_return, predicate, arg) }
}

/// Export 10/24: X11 `XNextEvent` input interposer.
///
/// # Safety
/// Called by Xlib applications via `LD_PRELOAD` with valid X11 pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn XNextEvent(dpy: *mut Display, event_return: *mut XEvent) -> c_int {
    unsafe { hook_x_next_event(dpy, event_return) }
}

/// Export 11/24: X11 `XPeekEvent` input interposer.
///
/// # Safety
/// Called by Xlib applications via `LD_PRELOAD` with valid X11 pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn XPeekEvent(dpy: *mut Display, event_return: *mut XEvent) -> c_int {
    unsafe { hook_x_peek_event(dpy, event_return) }
}

/// Export 12/24: X11 `XCheckMaskEvent` input interposer.
///
/// # Safety
/// Called by Xlib applications via `LD_PRELOAD` with valid X11 pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn XCheckMaskEvent(
    dpy: *mut Display,
    event_mask: c_long,
    event_return: *mut XEvent,
) -> Bool {
    unsafe { hook_x_check_mask_event(dpy, event_mask, event_return) }
}

/// Export 13/24: X11 `XCheckWindowEvent` input interposer.
///
/// # Safety
/// Called by Xlib applications via `LD_PRELOAD` with valid X11 pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn XCheckWindowEvent(
    dpy: *mut Display,
    w: Window,
    event_mask: c_long,
    event_return: *mut XEvent,
) -> Bool {
    unsafe { hook_x_check_window_event(dpy, w, event_mask, event_return) }
}

/// Export 14/24: X11 `XCheckTypedWindowEvent` input interposer.
///
/// # Safety
/// Called by Xlib applications via `LD_PRELOAD` with valid X11 pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn XCheckTypedWindowEvent(
    dpy: *mut Display,
    w: Window,
    event_type: c_int,
    event_return: *mut XEvent,
) -> Bool {
    unsafe { hook_x_check_typed_window_event(dpy, w, event_type, event_return) }
}

/// Export 15/24: X11 `XWindowEvent` input interposer.
///
/// # Safety
/// Called by Xlib applications via `LD_PRELOAD` with valid X11 pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn XWindowEvent(
    dpy: *mut Display,
    w: Window,
    event_mask: c_long,
    event_return: *mut XEvent,
) -> c_int {
    unsafe { hook_x_window_event(dpy, w, event_mask, event_return) }
}

/// Export 16/24: X11 `XQueryPointer` input interposer.
///
/// # Safety
/// Called by Xlib applications via `LD_PRELOAD` with valid X11 pointers.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn XQueryPointer(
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
    unsafe {
        hook_x_query_pointer(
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
}

/// Export 17/24: X11 `XQueryKeymap` input interposer.
///
/// # Safety
/// Called by Xlib applications via `LD_PRELOAD` with a valid 32-byte keymap buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn XQueryKeymap(dpy: *mut Display, keys_return: *mut c_char) -> c_int {
    unsafe { hook_x_query_keymap(dpy, keys_return) }
}

/// Export 18/24: X11 `XWarpPointer` input interposer.
///
/// # Safety
/// Called by Xlib applications via `LD_PRELOAD` with valid X11 handles.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn XWarpPointer(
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
    unsafe {
        hook_x_warp_pointer(
            dpy, src_w, dest_w, src_x, src_y, src_width, src_height, dest_x, dest_y,
        )
    }
}

/// Export 19/24: X11 `XGrabPointer` input interposer.
///
/// # Safety
/// Called by Xlib applications via `LD_PRELOAD` with valid X11 handles.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn XGrabPointer(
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
    unsafe {
        hook_x_grab_pointer(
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
}

/// Export 20/24: X11 `XUngrabPointer` input interposer.
///
/// # Safety
/// Called by Xlib applications via `LD_PRELOAD` with a valid X11 `Display`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn XUngrabPointer(dpy: *mut Display, time: Time) -> c_int {
    unsafe { hook_x_ungrab_pointer(dpy, time) }
}

/// Export 21/24: X11 `XDefineCursor` cursor-visibility interposer (keeps native OS cursor visible
/// while the Dolphin HUD menu is open and restores the game's cursor on close).
///
/// # Safety
/// Called by Xlib applications via `LD_PRELOAD` with valid X11 handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn XDefineCursor(dpy: *mut Display, w: Window, cursor: Cursor) -> c_int {
    unsafe { hook_x_define_cursor(dpy, w, cursor) }
}

/// Export 22/24: X11 `XUndefineCursor` cursor-visibility interposer.
///
/// # Safety
/// Called by Xlib applications via `LD_PRELOAD` with valid X11 handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn XUndefineCursor(dpy: *mut Display, w: Window) -> c_int {
    unsafe { hook_x_undefine_cursor(dpy, w) }
}

/// Export 23/24: Wayland `wl_proxy_add_listener` input interposer.
///
/// # Safety
/// Called by Wayland clients via `LD_PRELOAD` with valid proxy and listener pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wl_proxy_add_listener(
    proxy: *mut WlProxy,
    implementation: *mut Option<unsafe extern "C" fn()>,
    data: *mut c_void,
) -> c_int {
    unsafe { hook_wl_proxy_add_listener(proxy, implementation, data) }
}

/// Export 24/24: Wayland `wl_proxy_destroy` slot cleanup interposer.
///
/// # Safety
/// Called by Wayland clients via `LD_PRELOAD` with a valid `wl_proxy` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wl_proxy_destroy(proxy: *mut WlProxy) {
    unsafe { hook_wl_proxy_destroy(proxy) }
}
