#![cfg_attr(not(any(test, debug_assertions)), no_std)]

use ash::vk;
use core::ffi::{c_char, c_void};
use dolphin_hud_engine::{
    hook_egl_get_proc_address, hook_egl_swap_buffers, hook_glx_get_proc_address,
    hook_glx_swap_buffers, lookup_device_proc, lookup_instance_proc,
    negotiate_loader_layer_interface_version,
};
use dolphin_hud_sys::ffi::vulkan_abi::VkNegotiateLayerInterface;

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

/// Export 1/8: Vulkan loader implicit layer interface negotiation.
///
/// # Safety
/// Called by the Vulkan loader with a valid `VkNegotiateLayerInterface` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkNegotiateLoaderLayerInterfaceVersion(
    p_version_struct: *mut VkNegotiateLayerInterface,
) -> vk::Result {
    unsafe { negotiate_loader_layer_interface_version(p_version_struct) }
}

/// Export 2/8: Vulkan instance entrypoint resolver.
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

/// Export 3/8: Vulkan device entrypoint resolver.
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

/// Export 4/8: GLX swap buffers hook.
///
/// # Safety
/// Called by OpenGL applications via `LD_PRELOAD` with valid X11/GLX handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn glXSwapBuffers(dpy: *mut c_void, drawable: *mut c_void) {
    unsafe { hook_glx_swap_buffers(dpy, drawable) }
}

/// Export 5/8: GLX entrypoint resolver hook.
///
/// # Safety
/// `name` must be a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn glXGetProcAddress(name: *const u8) -> *const c_void {
    unsafe { hook_glx_get_proc_address(name, false) }
}

/// Export 6/8: GLX ARB entrypoint resolver hook.
///
/// # Safety
/// `name` must be a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn glXGetProcAddressARB(name: *const u8) -> *const c_void {
    unsafe { hook_glx_get_proc_address(name, true) }
}

/// Export 7/8: EGL swap buffers hook.
///
/// # Safety
/// Called by EGL/OpenGL applications via `LD_PRELOAD` with valid EGL handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn eglSwapBuffers(dpy: *mut c_void, surface: *mut c_void) -> u32 {
    unsafe { hook_egl_swap_buffers(dpy, surface) }
}

/// Export 8/8: EGL entrypoint resolver hook.
///
/// # Safety
/// `name` must be a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn eglGetProcAddress(name: *const c_char) -> *const c_void {
    unsafe { hook_egl_get_proc_address(name) }
}
