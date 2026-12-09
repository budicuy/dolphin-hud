#![cfg_attr(not(test), no_std)]

pub mod input;
pub mod input_filter;
pub mod opengl;
pub mod runtime;
pub mod vulkan;

pub use input::{
    InputActions, InputController, LiveX11Driver, X11Driver, X11GrabResult, X11PolledEvent,
};
pub use input_filter::wl_hooks::{hook_wl_proxy_add_listener, hook_wl_proxy_destroy};
pub use input_filter::x11_hooks::{
    hook_x_check_if_event, hook_x_check_mask_event, hook_x_check_typed_window_event,
    hook_x_check_window_event, hook_x_define_cursor, hook_x_grab_pointer, hook_x_next_event,
    hook_x_peek_event, hook_x_query_keymap, hook_x_query_pointer, hook_x_undefine_cursor,
    hook_x_ungrab_pointer, hook_x_warp_pointer, hook_x_window_event,
};
pub use opengl::{
    GlCaptureRing, GlHudRenderer, GlStateGuard, GlStateSnapshot, hook_egl_get_proc_address,
    hook_egl_swap_buffers, hook_glx_get_proc_address, hook_glx_swap_buffers,
    is_gl33_core_compatible,
};
pub use runtime::{FramePlan, RuntimeHub, compute_capture_dims, is_hud_enabled_by_env};
pub use vulkan::{
    SwapchainColorMode, VulkanCaptureRing, VulkanHudRenderer, VulkanRegistry,
    classify_swapchain_color_mode, lookup_device_proc, lookup_instance_proc,
    negotiate_loader_layer_interface_version,
};
