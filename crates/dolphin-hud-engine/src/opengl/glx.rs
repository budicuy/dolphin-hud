use crate::opengl::capture::GlCaptureRing;
use crate::opengl::renderer::GlHudRenderer;
use crate::runtime::{RuntimeHub, is_hud_enabled_by_env};
use crate::vulkan::color::SwapchainColorMode;
use core::ffi::{CStr, c_char, c_void};
use dolphin_hud_core::FontChoice;
use dolphin_hud_sys::ffi::gl::{
    GL_FALSE, GL_FRAMEBUFFER_SRGB, GL_VIEWPORT, GLX_HEIGHT, GLX_WIDTH, GlFns, GlxFns,
};
use dolphin_hud_sys::{FixedPool, FutexMutex};

const MAX_GL_CONTEXTS: usize = 8;

struct GlxCtxEntry {
    gl: GlFns,
    renderer: Option<GlHudRenderer>,
    capture: Option<GlCaptureRing>,
    unsupported: bool,
}

// SAFETY: Access is serialized by `GLX_CTXS` mutex on the thread owning the GL context.
unsafe impl Send for GlxCtxEntry {}

static GLX_FNS: FutexMutex<Option<GlxFns>> = FutexMutex::new(None);
static GLX_CTXS: FutexMutex<FixedPool<GlxCtxEntry, MAX_GL_CONTEXTS>> =
    FutexMutex::new(FixedPool::new());

fn get_glx_fns() -> GlxFns {
    let mut guard = GLX_FNS.lock();
    *guard.get_or_insert_with(|| unsafe { GlxFns::resolve_next() })
}

/// Intercepted `glXGetProcAddress` / `glXGetProcAddressARB`.
///
/// # Safety
/// `name` must be a valid NUL-terminated C string.
pub unsafe fn hook_glx_get_proc_address(name: *const u8, arb: bool) -> *const c_void {
    if name.is_null() {
        return core::ptr::null();
    }
    let bytes = unsafe { CStr::from_ptr(name.cast::<c_char>()) }.to_bytes();
    match bytes {
        b"glXSwapBuffers" => return glx_swap_buffers_trampoline as *const c_void,
        b"glXGetProcAddress" => return glx_get_proc_trampoline as *const c_void,
        b"glXGetProcAddressARB" => return glx_get_proc_arb_trampoline as *const c_void,
        _ => {}
    }

    let fns = get_glx_fns();
    if arb {
        if let Some(f) = fns.get_proc_address_arb.or(fns.get_proc_address) {
            return unsafe { f(name) };
        }
    } else if let Some(f) = fns.get_proc_address.or(fns.get_proc_address_arb) {
        return unsafe { f(name) };
    }
    core::ptr::null()
}

unsafe extern "C" fn glx_swap_buffers_trampoline(dpy: *mut c_void, drawable: *mut c_void) {
    unsafe { hook_glx_swap_buffers(dpy, drawable) }
}

unsafe extern "C" fn glx_get_proc_trampoline(name: *const u8) -> *const c_void {
    unsafe { hook_glx_get_proc_address(name, false) }
}

unsafe extern "C" fn glx_get_proc_arb_trampoline(name: *const u8) -> *const c_void {
    unsafe { hook_glx_get_proc_address(name, true) }
}

/// Intercepted `glXSwapBuffers`. Draws HUD + optional capture on OpenGL 3.3+ contexts, or passes
/// through cleanly if HUD is disabled or context is unsupported.
///
/// # Safety
/// `dpy` and `drawable` must be valid X11/GLX handles from the calling OpenGL application.
pub unsafe fn hook_glx_swap_buffers(dpy: *mut c_void, drawable: *mut c_void) {
    let glx = get_glx_fns();
    let Some(real_swap) = glx.swap_buffers else {
        return;
    };

    if !is_hud_enabled_by_env() || dpy.is_null() || drawable.is_null() {
        unsafe { real_swap(dpy, drawable) };
        return;
    }

    let ctx_ptr = glx
        .get_current_context
        .map(|f| unsafe { f() })
        .unwrap_or(core::ptr::null_mut());
    if ctx_ptr.is_null() {
        unsafe { real_swap(dpy, drawable) };
        return;
    }
    let ctx_key = ctx_ptr as usize as u64;

    // Query drawable dimensions via glXQueryDrawable (fallback to GL_VIEWPORT below).
    let mut w: u32 = 0;
    let mut h: u32 = 0;
    if let Some(qd) = glx.query_drawable {
        unsafe {
            qd(dpy, drawable, GLX_WIDTH, &mut w);
            qd(dpy, drawable, GLX_HEIGHT, &mut h);
        }
    }

    {
        let mut pool = GLX_CTXS.lock();
        if pool.get(ctx_key).is_none() {
            let loader = glx.get_proc_address_arb.or(glx.get_proc_address);
            let entry = if let Some(gpa) = loader {
                if let Some(gl) =
                    unsafe { GlFns::load_with(|name| gpa(name.as_ptr().cast::<u8>())) }
                {
                    let renderer = unsafe { GlHudRenderer::create(&gl, FontChoice::JetBrainsMono) };
                    let unsupported = renderer.is_none();
                    GlxCtxEntry {
                        gl,
                        renderer,
                        capture: None,
                        unsupported,
                    }
                } else {
                    unsafe { real_swap(dpy, drawable) };
                    return;
                }
            } else {
                unsafe { real_swap(dpy, drawable) };
                return;
            };
            let _ = pool.insert(ctx_key, entry);
        }

        if let Some(entry) = pool.get_mut(ctx_key)
            && !entry.unsupported
        {
            if w == 0 || h == 0 {
                let mut vp = [0i32; 4];
                unsafe { (entry.gl.get_integerv)(GL_VIEWPORT, vp.as_mut_ptr()) };
                w = vp[2].max(0) as u32;
                h = vp[3].max(0) as u32;
            }
            if w > 0 && h > 0 {
                let srgb = unsafe { (entry.gl.is_enabled)(GL_FRAMEBUFFER_SRGB) != GL_FALSE };
                let color_mode = if srgb {
                    SwapchainColorMode::SrgbSwapchain
                } else {
                    SwapchainColorMode::UnormSdr
                };

                let plan =
                    RuntimeHub::prepare_frame("OPENGL", w, h, true, drawable as usize as u64);

                // Manage lazy PBO capture ring lifecycle.
                if plan.any_capture_active() {
                    let (tw, th) = if plan.capture_record_before || plan.capture_record_after {
                        plan.record_target_dims
                    } else {
                        (w, h)
                    };
                    let need_new = match entry.capture.as_ref() {
                        Some(c) => c.width != tw || c.height != th,
                        None => true,
                    };
                    if need_new {
                        if let Some(mut old) = entry.capture.take() {
                            unsafe { old.destroy(&entry.gl) };
                        }
                        entry.capture =
                            unsafe { GlCaptureRing::create(&entry.gl, tw, th, color_mode.is_hdr()) };
                    }
                } else if let Some(mut old) = entry.capture.take() {
                    unsafe {
                        old.drain_pending(&entry.gl);
                        old.destroy(&entry.gl);
                    }
                }

                if plan.need_capture_before_hud()
                    && let Some(ref mut cap) = entry.capture
                {
                    unsafe {
                        cap.capture_frame(
                            &entry.gl,
                            w as i32,
                            h as i32,
                            color_mode,
                            plan.paper_white_nits,
                            plan.capture_screenshot_before,
                            plan.capture_record_before,
                            plan.screenshot_quality,
                        );
                    }
                }

                if plan.draw_hud
                    && let Some(ref mut ren) = entry.renderer
                {
                    let _ = RuntimeHub::with_draw_list(|dl| unsafe {
                        ren.draw(
                            &entry.gl,
                            dl,
                            w as i32,
                            h as i32,
                            plan.font,
                            color_mode,
                            plan.paper_white_nits,
                        );
                    });
                }

                if plan.need_capture_after_hud()
                    && let Some(ref mut cap) = entry.capture
                {
                    unsafe {
                        cap.capture_frame(
                            &entry.gl,
                            w as i32,
                            h as i32,
                            color_mode,
                            plan.paper_white_nits,
                            plan.capture_screenshot_after,
                            plan.capture_record_after,
                            plan.screenshot_quality,
                        );
                    }
                }
            }
        }
    }

    unsafe { real_swap(dpy, drawable) };
}
