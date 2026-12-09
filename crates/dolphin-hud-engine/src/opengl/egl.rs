use crate::opengl::capture::GlCaptureRing;
use crate::opengl::renderer::GlHudRenderer;
use crate::runtime::{RuntimeHub, is_hud_enabled_by_env};
use crate::vulkan::color::SwapchainColorMode;
use core::ffi::{CStr, c_char, c_void};
use dolphin_hud_core::FontChoice;
use dolphin_hud_sys::ffi::gl::{
    EGL_FALSE, EGL_GL_COLORSPACE, EGL_GL_COLORSPACE_BT2020_PQ_EXT,
    EGL_GL_COLORSPACE_SCRGB_LINEAR_EXT, EGL_HEIGHT, EGL_WIDTH, EglFns, GL_FALSE,
    GL_FRAMEBUFFER_SRGB, GL_VIEWPORT, GlFns,
};
use dolphin_hud_sys::{FixedPool, FutexMutex};

const MAX_EGL_CONTEXTS: usize = 8;

struct EglCtxEntry {
    gl: GlFns,
    renderer: Option<GlHudRenderer>,
    capture: Option<GlCaptureRing>,
    unsupported: bool,
}

// SAFETY: Access is serialized by `EGL_CTXS` mutex on the thread owning the EGL context.
unsafe impl Send for EglCtxEntry {}

static EGL_FNS: FutexMutex<Option<EglFns>> = FutexMutex::new(None);
static EGL_CTXS: FutexMutex<FixedPool<EglCtxEntry, MAX_EGL_CONTEXTS>> =
    FutexMutex::new(FixedPool::new());

fn get_egl_fns() -> EglFns {
    let mut guard = EGL_FNS.lock();
    *guard.get_or_insert_with(|| unsafe { EglFns::resolve_next() })
}

/// Intercepted `eglGetProcAddress`.
///
/// # Safety
/// `name` must be a valid NUL-terminated C string.
pub unsafe fn hook_egl_get_proc_address(name: *const c_char) -> *const c_void {
    if name.is_null() {
        return core::ptr::null();
    }
    let bytes = unsafe { CStr::from_ptr(name) }.to_bytes();
    match bytes {
        b"eglSwapBuffers" => return egl_swap_buffers_trampoline as *const c_void,
        b"eglGetProcAddress" => return egl_get_proc_trampoline as *const c_void,
        _ => {}
    }

    let fns = get_egl_fns();
    if let Some(f) = fns.get_proc_address {
        unsafe { f(name) }
    } else {
        core::ptr::null()
    }
}

unsafe extern "C" fn egl_swap_buffers_trampoline(dpy: *mut c_void, surface: *mut c_void) -> u32 {
    unsafe { hook_egl_swap_buffers(dpy, surface) }
}

unsafe extern "C" fn egl_get_proc_trampoline(name: *const c_char) -> *const c_void {
    unsafe { hook_egl_get_proc_address(name) }
}

/// Intercepted `eglSwapBuffers`. Supports SDR and EGL HDR10/scRGB surfaces on desktop OpenGL 3.3+
/// contexts, passing through safely on GLES or `< 3.3` contexts.
///
/// # Safety
/// `dpy` and `surface` must be valid EGL handles from the calling OpenGL application.
pub unsafe fn hook_egl_swap_buffers(dpy: *mut c_void, surface: *mut c_void) -> u32 {
    let egl = get_egl_fns();
    let Some(real_swap) = egl.swap_buffers else {
        return EGL_FALSE;
    };

    if !is_hud_enabled_by_env() || dpy.is_null() || surface.is_null() {
        return unsafe { real_swap(dpy, surface) };
    }

    let ctx_ptr = egl
        .get_current_context
        .map(|f| unsafe { f() })
        .unwrap_or(core::ptr::null_mut());
    if ctx_ptr.is_null() {
        return unsafe { real_swap(dpy, surface) };
    }
    let ctx_key = ctx_ptr as usize as u64;

    let mut w: i32 = 0;
    let mut h: i32 = 0;
    let mut cs: i32 = 0;
    if let Some(qs) = egl.query_surface {
        unsafe {
            let _ = qs(dpy, surface, EGL_WIDTH, &mut w);
            let _ = qs(dpy, surface, EGL_HEIGHT, &mut h);
            let _ = qs(dpy, surface, EGL_GL_COLORSPACE, &mut cs);
        }
    }

    {
        let mut pool = EGL_CTXS.lock();
        if pool.get(ctx_key).is_none() {
            let entry = if let Some(gpa) = egl.get_proc_address {
                if let Some(gl) = unsafe { GlFns::load_with(|name| gpa(name.as_ptr())) } {
                    let renderer = unsafe { GlHudRenderer::create(&gl, FontChoice::JetBrainsMono) };
                    let unsupported = renderer.is_none();
                    EglCtxEntry {
                        gl,
                        renderer,
                        capture: None,
                        unsupported,
                    }
                } else {
                    return unsafe { real_swap(dpy, surface) };
                }
            } else {
                return unsafe { real_swap(dpy, surface) };
            };
            let _ = pool.insert(ctx_key, entry);
        }

        if let Some(entry) = pool.get_mut(ctx_key)
            && !entry.unsupported
        {
            if w <= 0 || h <= 0 {
                let mut vp = [0i32; 4];
                unsafe { (entry.gl.get_integerv)(GL_VIEWPORT, vp.as_mut_ptr()) };
                w = vp[2];
                h = vp[3];
            }
            if w > 0 && h > 0 {
                let color_mode = if cs == EGL_GL_COLORSPACE_BT2020_PQ_EXT {
                    SwapchainColorMode::Hdr10PqBt2020
                } else if cs == EGL_GL_COLORSPACE_SCRGB_LINEAR_EXT {
                    SwapchainColorMode::ScRgbLinear
                } else if unsafe { (entry.gl.is_enabled)(GL_FRAMEBUFFER_SRGB) != GL_FALSE } {
                    SwapchainColorMode::SrgbSwapchain
                } else {
                    SwapchainColorMode::UnormSdr
                };

                // EGL does not expose an X11 window ID; passing 0 triggers root-window fallback in
                // InputController when running on EGL+X11.
                let plan = RuntimeHub::prepare_frame("OPENGL", w as u32, h as u32, true, 0);

                if plan.any_capture_active() {
                    let (tw, th) = if plan.capture_record_before || plan.capture_record_after {
                        plan.record_target_dims
                    } else {
                        (w as u32, h as u32)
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
                            w,
                            h,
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
                            w,
                            h,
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
                            w,
                            h,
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

    unsafe { real_swap(dpy, surface) }
}
