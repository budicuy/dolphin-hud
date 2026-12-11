pub mod capture;
pub mod egl;
pub mod glx;
pub mod renderer;
pub mod state;

pub use capture::GlCaptureRing;
pub use egl::{hook_egl_get_proc_address, hook_egl_swap_buffers};
pub use glx::{hook_glx_get_proc_address, hook_glx_swap_buffers};
pub use renderer::{GlHudRenderer, is_gl33_core_compatible};
pub use state::{GlStateGuard, GlStateSnapshot};
