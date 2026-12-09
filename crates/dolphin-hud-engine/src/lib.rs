#![cfg_attr(not(test), no_std)]

pub mod input;
pub mod input_filter;
pub mod opengl;
pub mod runtime;
pub mod vulkan;

pub use input::{
    InputActions, InputController, LiveX11Driver, X11Driver, X11GrabResult, X11PolledEvent,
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
