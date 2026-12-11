use crate::opengl::state::GlStateGuard;
use crate::runtime::RuntimeHub;
use crate::vulkan::color::SwapchainColorMode;
use core::ffi::CStr;
use core::ptr;
use dolphin_hud_core::ScreenshotQuality;
use dolphin_hud_sys::ffi::gl::{
    GL_BACK, GL_BGRA, GL_CLAMP_TO_EDGE, GL_COLOR_ATTACHMENT0, GL_COLOR_BUFFER_BIT,
    GL_COMPILE_STATUS, GL_DRAW_FRAMEBUFFER, GL_DRAW_FRAMEBUFFER_BINDING, GL_FRAGMENT_SHADER,
    GL_FRAMEBUFFER, GL_FRAMEBUFFER_COMPLETE, GL_LINEAR, GL_LINK_STATUS, GL_PACK_ALIGNMENT,
    GL_PACK_ROW_LENGTH, GL_PIXEL_PACK_BUFFER, GL_PIXEL_PACK_BUFFER_BINDING, GL_READ_FRAMEBUFFER,
    GL_READ_FRAMEBUFFER_BINDING, GL_READ_ONLY, GL_RGBA, GL_RGBA8, GL_STREAM_READ, GL_TEXTURE_2D,
    GL_TEXTURE_MAG_FILTER, GL_TEXTURE_MIN_FILTER, GL_TEXTURE_WRAP_S, GL_TEXTURE_WRAP_T,
    GL_TEXTURE0, GL_TRIANGLES, GL_UNSIGNED_BYTE, GL_VERTEX_SHADER, GLint, GLsizei, GLsizeiptr,
    GLuint, GlFns,
};

const PBO_SLOTS: usize = 2;
const GL_RGBA16F: GLint = 0x881A;
const GL_HALF_FLOAT: u32 = 0x140B;

const TM_VERT_GLSL330: &CStr = c"#version 330 core
out vec2 v_uv;
void main() {
    vec2 pos = vec2((gl_VertexID == 2) ? 3.0 : -1.0, (gl_VertexID == 1) ? 3.0 : -1.0);
    gl_Position = vec4(pos, 0.0, 1.0);
    v_uv = pos * 0.5 + 0.5;
}
";

const TM_FRAG_GLSL330: &CStr = c"#version 330 core
uniform sampler2D u_src;
uniform int u_color_mode;
uniform float u_paper_white_nits;
in vec2 v_uv;
out vec4 out_color;

const mat3 REC2020_TO_REC709 = mat3(
    vec3( 1.6604910, -0.1245505, -0.0181508),
    vec3(-0.5876411,  1.1328999, -0.1005789),
    vec3(-0.0728499, -0.0083494,  1.1187297)
);

vec3 pq_to_linear(vec3 pq) {
    const float m1 = 2610.0 / 16384.0;
    const float m2 = 2523.0 / 32.0;
    const float c1 = 3424.0 / 4096.0;
    const float c2 = 2413.0 / 128.0;
    const float c3 = 2392.0 / 128.0;
    vec3 p = pow(clamp(pq, 0.0, 1.0), vec3(1.0 / m2));
    return pow(max(p - c1, vec3(0.0)) / max(c2 - c3 * p, vec3(1e-6)), vec3(1.0 / m1));
}

vec3 linear_to_srgb(vec3 l) {
    vec3 c = clamp(l, 0.0, 1.0);
    return mix(c * 12.92, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), c));
}

vec3 aces_tonemap(vec3 x) {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
}

void main() {
    vec4 src = texture(u_src, v_uv);
    float pw = clamp(u_paper_white_nits, 80.0, 500.0);
    vec3 srgb;
    if (u_color_mode == 2) {
        vec3 lin709 = max(REC2020_TO_REC709 * (pq_to_linear(src.rgb) * 10000.0 / pw), vec3(0.0));
        srgb = linear_to_srgb(aces_tonemap(lin709));
    } else if (u_color_mode == 3) {
        vec3 lin709 = max(src.rgb * (80.0 / pw), vec3(0.0));
        srgb = linear_to_srgb(aces_tonemap(lin709));
    } else if (u_color_mode == 0) {
        srgb = linear_to_srgb(src.rgb);
    } else {
        srgb = clamp(src.rgb, 0.0, 1.0);
    }
    out_color = vec4(srgb, 1.0);
}
";

#[derive(Clone, Copy)]
struct PboSlot {
    pbo: GLuint,
    pending: bool,
    for_screenshot: bool,
    for_record: bool,
    quality: ScreenshotQuality,
}

impl PboSlot {
    const EMPTY: Self = Self {
        pbo: 0,
        pending: false,
        for_screenshot: false,
        for_record: false,
        quality: ScreenshotQuality::Balanced,
    };
}

/// Lazy double-buffered OpenGL PBO readback ring with optional FBO downscale & HDR tone-mapping.
///
/// Allocates zero VRAM while idle.
pub struct GlCaptureRing {
    pub width: u32,
    pub height: u32,
    slots: [PboSlot; PBO_SLOTS],
    cursor: usize,
    // Optional downscale / HDR tone-mapping FBO (`RGBA8`) + HDR source FBO (`RGBA16F`)
    fbo: GLuint,
    fbo_tex: GLuint,
    src_fbo: GLuint,
    src_tex: GLuint,
    src_w: i32,
    src_h: i32,
    tm_program: GLuint,
    tm_vao: GLuint,
    tm_u_src: GLint,
    tm_u_color_mode: GLint,
    tm_u_paper_white: GLint,
}

unsafe fn compile_gl_shader(gl: &GlFns, kind: u32, src: &CStr) -> Option<GLuint> {
    unsafe {
        let s = (gl.create_shader)(kind);
        if s == 0 {
            return None;
        }
        let ptrs = [src.as_ptr()];
        (gl.shader_source)(s, 1, ptrs.as_ptr(), ptr::null());
        (gl.compile_shader)(s);
        let mut ok: GLint = 0;
        (gl.get_shaderiv)(s, GL_COMPILE_STATUS, &mut ok);
        if ok == 0 {
            (gl.delete_shader)(s);
            return None;
        }
        Some(s)
    }
}

impl GlCaptureRing {
    /// Lazily allocates 2 PBOs + optional downscale/tonemap FBO for `(width, height)`.
    ///
    /// # Safety
    /// A valid OpenGL 3.3+ context matching `gl` must be current.
    pub unsafe fn create(gl: &GlFns, width: u32, height: u32, is_hdr: bool) -> Option<Self> {
        if width == 0 || height == 0 || gl.map_buffer.is_none() || gl.unmap_buffer.is_none() {
            return None;
        }
        let _guard = unsafe { GlStateGuard::save(gl) };
        let frame_bytes = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;

        let mut pbos = [0u32; PBO_SLOTS];
        let mut prev_pbo: GLint = 0;
        unsafe {
            (gl.get_integerv)(GL_PIXEL_PACK_BUFFER_BINDING, &mut prev_pbo);
            (gl.gen_buffers)(PBO_SLOTS as GLsizei, pbos.as_mut_ptr());
            for &pbo in &pbos {
                (gl.bind_buffer)(GL_PIXEL_PACK_BUFFER, pbo);
                (gl.buffer_data)(
                    GL_PIXEL_PACK_BUFFER,
                    frame_bytes as GLsizeiptr,
                    ptr::null(),
                    GL_STREAM_READ,
                );
            }
            (gl.bind_buffer)(GL_PIXEL_PACK_BUFFER, prev_pbo as GLuint);
        }

        let mut fbo: GLuint = 0;
        let mut fbo_tex: GLuint = 0;
        let mut src_fbo: GLuint = 0;
        let mut src_tex: GLuint = 0;
        let mut tm_program: GLuint = 0;
        let mut tm_vao: GLuint = 0;
        let mut tm_u_src: GLint = -1;
        let mut tm_u_color_mode: GLint = -1;
        let mut tm_u_paper_white: GLint = -1;

        // Create intermediate RGBA8 FBO for downscaling or HDR tone-mapping.
        let mut prev_draw_fb: GLint = 0;
        let mut prev_read_fb: GLint = 0;
        unsafe {
            (gl.get_integerv)(GL_DRAW_FRAMEBUFFER_BINDING, &mut prev_draw_fb);
            (gl.get_integerv)(GL_READ_FRAMEBUFFER_BINDING, &mut prev_read_fb);
            (gl.gen_framebuffers)(1, &mut fbo);
            (gl.gen_textures)(1, &mut fbo_tex);
            (gl.active_texture)(GL_TEXTURE0);
            (gl.bind_texture)(GL_TEXTURE_2D, fbo_tex);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            (gl.tex_image_2d)(
                GL_TEXTURE_2D,
                0,
                GL_RGBA8,
                width as GLsizei,
                height as GLsizei,
                0,
                GL_RGBA,
                GL_UNSIGNED_BYTE,
                ptr::null(),
            );
            (gl.bind_framebuffer)(GL_FRAMEBUFFER, fbo);
            (gl.framebuffer_texture_2d)(
                GL_FRAMEBUFFER,
                GL_COLOR_ATTACHMENT0,
                GL_TEXTURE_2D,
                fbo_tex,
                0,
            );
            let complete = (gl.check_framebuffer_status)(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE;
            (gl.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, prev_draw_fb as GLuint);
            (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, prev_read_fb as GLuint);
            if !complete {
                (gl.delete_framebuffers)(1, &fbo);
                (gl.delete_textures)(1, &fbo_tex);
                fbo = 0;
                fbo_tex = 0;
            }
        }

        if is_hdr
            && fbo != 0
            && let Some(vs) = unsafe { compile_gl_shader(gl, GL_VERTEX_SHADER, TM_VERT_GLSL330) }
        {
            if let Some(fs) = unsafe { compile_gl_shader(gl, GL_FRAGMENT_SHADER, TM_FRAG_GLSL330) }
            {
                let prog = unsafe { (gl.create_program)() };
                if prog != 0 {
                    unsafe {
                        (gl.attach_shader)(prog, vs);
                        (gl.attach_shader)(prog, fs);
                        (gl.link_program)(prog);
                        let mut linked: GLint = 0;
                        (gl.get_programiv)(prog, GL_LINK_STATUS, &mut linked);
                        if linked != 0 {
                            tm_program = prog;
                            tm_u_src = (gl.get_uniform_location)(prog, c"u_src".as_ptr());
                            tm_u_color_mode =
                                (gl.get_uniform_location)(prog, c"u_color_mode".as_ptr());
                            tm_u_paper_white =
                                (gl.get_uniform_location)(prog, c"u_paper_white_nits".as_ptr());
                            (gl.gen_vertex_arrays)(1, &mut tm_vao);
                            (gl.gen_framebuffers)(1, &mut src_fbo);
                            (gl.gen_textures)(1, &mut src_tex);
                            (gl.active_texture)(GL_TEXTURE0);
                            (gl.bind_texture)(GL_TEXTURE_2D, src_tex);
                            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
                            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
                            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
                            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
                        } else {
                            (gl.delete_program)(prog);
                        }
                    }
                }
                unsafe { (gl.delete_shader)(fs) };
            }
            unsafe { (gl.delete_shader)(vs) };
        }

        let mut slots = [PboSlot::EMPTY; PBO_SLOTS];
        for i in 0..PBO_SLOTS {
            slots[i].pbo = pbos[i];
        }

        Some(Self {
            width,
            height,
            slots,
            cursor: 0,
            fbo,
            fbo_tex,
            src_fbo,
            src_tex,
            src_w: 0,
            src_h: 0,
            tm_program,
            tm_vao,
            tm_u_src,
            tm_u_color_mode,
            tm_u_paper_white,
        })
    }

    #[inline]
    pub fn has_pending(&self) -> bool {
        self.slots.iter().any(|s| s.pending)
    }

    /// Maps and delivers any remaining pending PBO slots so capture shutdown never drops the
    /// final frame or leaks VRAM.
    ///
    /// # Safety
    /// The OpenGL context that created `self` must be current.
    pub unsafe fn drain_pending(&mut self, gl: &GlFns) {
        if !self.has_pending() {
            return;
        }
        let (Some(map_buf), Some(unmap_buf)) = (gl.map_buffer, gl.unmap_buffer) else {
            for slot in &mut self.slots {
                slot.pending = false;
            }
            return;
        };
        let frame_bytes = (self.width as usize)
            .saturating_mul(self.height as usize)
            .saturating_mul(4);
        let mut prev_pbo: GLint = 0;
        unsafe {
            (gl.get_integerv)(GL_PIXEL_PACK_BUFFER_BINDING, &mut prev_pbo);
            for offset in 0..PBO_SLOTS {
                let idx = (self.cursor + 1 + offset) % PBO_SLOTS;
                if self.slots[idx].pending {
                    let s = self.slots[idx];
                    (gl.bind_buffer)(GL_PIXEL_PACK_BUFFER, s.pbo);
                    let ptr = map_buf(GL_PIXEL_PACK_BUFFER, GL_READ_ONLY);
                    if !ptr.is_null() {
                        let pixels = core::slice::from_raw_parts(ptr.cast::<u8>(), frame_bytes);
                        RuntimeHub::deliver_captured_frame(
                            pixels,
                            self.width,
                            self.height,
                            true,
                            true,
                            s.for_screenshot,
                            s.for_record,
                            s.quality,
                        );
                        let _ = unmap_buf(GL_PIXEL_PACK_BUFFER);
                    }
                    self.slots[idx].pending = false;
                }
            }
            (gl.bind_buffer)(GL_PIXEL_PACK_BUFFER, prev_pbo as GLuint);
        }
    }

    /// Reads back the oldest pending PBO slot (if any) and schedules a new async readback into
    /// the current PBO slot without stalling the pipeline.
    ///
    /// # Safety
    /// The OpenGL context that created `self` must be current.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn capture_frame(
        &mut self,
        gl: &GlFns,
        src_w: i32,
        src_h: i32,
        color_mode: SwapchainColorMode,
        paper_white_nits: f32,
        for_screenshot: bool,
        for_record: bool,
        quality: ScreenshotQuality,
    ) {
        let (Some(map_buf), Some(unmap_buf)) = (gl.map_buffer, gl.unmap_buffer) else {
            return;
        };
        let _guard = unsafe { GlStateGuard::save(gl) };
        let frame_bytes = (self.width as usize)
            .saturating_mul(self.height as usize)
            .saturating_mul(4);

        let cur = self.cursor;
        let prev = (cur + 1) % PBO_SLOTS;
        self.cursor = prev;

        let mut prev_pbo: GLint = 0;
        let mut prev_pack_align: GLint = 4;
        let mut prev_pack_row: GLint = 0;
        let mut prev_draw_fb: GLint = 0;
        let mut prev_read_fb: GLint = 0;

        unsafe {
            (gl.get_integerv)(GL_PIXEL_PACK_BUFFER_BINDING, &mut prev_pbo);
            (gl.get_integerv)(GL_PACK_ALIGNMENT, &mut prev_pack_align);
            (gl.get_integerv)(GL_PACK_ROW_LENGTH, &mut prev_pack_row);
            (gl.get_integerv)(GL_DRAW_FRAMEBUFFER_BINDING, &mut prev_draw_fb);
            (gl.get_integerv)(GL_READ_FRAMEBUFFER_BINDING, &mut prev_read_fb);

            // 1. Drain the previously queued PBO slot (now ready from last frame).
            if self.slots[prev].pending {
                let s = self.slots[prev];
                (gl.bind_buffer)(GL_PIXEL_PACK_BUFFER, s.pbo);
                let ptr = map_buf(GL_PIXEL_PACK_BUFFER, GL_READ_ONLY);
                if !ptr.is_null() {
                    let pixels = core::slice::from_raw_parts(ptr.cast::<u8>(), frame_bytes);
                    RuntimeHub::deliver_captured_frame(
                        pixels,
                        self.width,
                        self.height,
                        true,
                        true, // OpenGL glReadPixels is bottom-up; flip for PNG (ffmpeg uses flip_y=true)
                        s.for_screenshot,
                        s.for_record,
                        s.quality,
                    );
                    let _ = unmap_buf(GL_PIXEL_PACK_BUFFER);
                }
                self.slots[prev].pending = false;
            }

            // 2. Schedule async GPU -> PBO readback into `cur`.
            let need_fbo = self.fbo != 0
                && (src_w as u32 != self.width
                    || src_h as u32 != self.height
                    || (color_mode.is_hdr() && self.tm_program != 0));
            if need_fbo {
                if color_mode.is_hdr()
                    && self.tm_program != 0
                    && self.src_fbo != 0
                    && self.src_tex != 0
                    && let Some(blit) = gl.blit_framebuffer
                {
                    // Populate RGBA16F `src_tex` from default framebuffer before sampling in `tm_program`.
                    if self.src_w != src_w || self.src_h != src_h {
                        (gl.active_texture)(GL_TEXTURE0);
                        (gl.bind_texture)(GL_TEXTURE_2D, self.src_tex);
                        (gl.tex_image_2d)(
                            GL_TEXTURE_2D,
                            0,
                            GL_RGBA16F,
                            src_w as GLsizei,
                            src_h as GLsizei,
                            0,
                            GL_RGBA,
                            GL_HALF_FLOAT,
                            ptr::null(),
                        );
                        (gl.bind_framebuffer)(GL_FRAMEBUFFER, self.src_fbo);
                        (gl.framebuffer_texture_2d)(
                            GL_FRAMEBUFFER,
                            GL_COLOR_ATTACHMENT0,
                            GL_TEXTURE_2D,
                            self.src_tex,
                            0,
                        );
                        self.src_w = src_w;
                        self.src_h = src_h;
                    }
                    (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, 0);
                    (gl.read_buffer)(GL_BACK);
                    (gl.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, self.src_fbo);
                    blit(
                        0,
                        0,
                        src_w,
                        src_h,
                        0,
                        0,
                        src_w,
                        src_h,
                        GL_COLOR_BUFFER_BIT,
                        GL_LINEAR as u32,
                    );

                    // Render fullscreen ACES tonemap from `src_tex` into RGBA8 `self.fbo`.
                    (gl.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, self.fbo);
                    (gl.viewport)(0, 0, self.width as GLsizei, self.height as GLsizei);
                    (gl.use_program)(self.tm_program);
                    (gl.bind_vertex_array)(self.tm_vao);
                    (gl.active_texture)(GL_TEXTURE0);
                    (gl.bind_texture)(GL_TEXTURE_2D, self.src_tex);
                    (gl.uniform1i)(self.tm_u_src, 0);
                    (gl.uniform1i)(self.tm_u_color_mode, color_mode.as_u32() as GLint);
                    (gl.uniform1f)(self.tm_u_paper_white, paper_white_nits);
                    (gl.draw_arrays)(GL_TRIANGLES, 0, 3);
                } else if let Some(blit) = gl.blit_framebuffer {
                    (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, 0);
                    (gl.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, self.fbo);
                    blit(
                        0,
                        0,
                        src_w,
                        src_h,
                        0,
                        0,
                        self.width as GLint,
                        self.height as GLint,
                        GL_COLOR_BUFFER_BIT,
                        GL_LINEAR as u32,
                    );
                }
                (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, self.fbo);
                (gl.read_buffer)(GL_COLOR_ATTACHMENT0);
            } else {
                (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, 0);
                (gl.read_buffer)(GL_BACK);
            }

            (gl.pixel_storei)(GL_PACK_ALIGNMENT, 1);
            (gl.pixel_storei)(GL_PACK_ROW_LENGTH, 0);
            (gl.bind_buffer)(GL_PIXEL_PACK_BUFFER, self.slots[cur].pbo);
            (gl.read_pixels)(
                0,
                0,
                self.width as GLsizei,
                self.height as GLsizei,
                GL_BGRA,
                GL_UNSIGNED_BYTE,
                ptr::null_mut(),
            );

            self.slots[cur].pending = true;
            self.slots[cur].for_screenshot = for_screenshot;
            self.slots[cur].for_record = for_record;
            self.slots[cur].quality = quality;

            // If this is a one-shot screenshot (not continuous recording), read it immediately
            // so the user doesn't wait another frame.
            if for_screenshot && !for_record {
                let ptr = map_buf(GL_PIXEL_PACK_BUFFER, GL_READ_ONLY);
                if !ptr.is_null() {
                    let pixels = core::slice::from_raw_parts(ptr.cast::<u8>(), frame_bytes);
                    RuntimeHub::deliver_captured_frame(
                        pixels,
                        self.width,
                        self.height,
                        true,
                        true,
                        true,
                        false,
                        quality,
                    );
                    let _ = unmap_buf(GL_PIXEL_PACK_BUFFER);
                }
                self.slots[cur].pending = false;
            }

            (gl.pixel_storei)(GL_PACK_ALIGNMENT, prev_pack_align);
            (gl.pixel_storei)(GL_PACK_ROW_LENGTH, prev_pack_row);
            (gl.bind_buffer)(GL_PIXEL_PACK_BUFFER, prev_pbo as GLuint);
            (gl.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, prev_draw_fb as GLuint);
            (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, prev_read_fb as GLuint);
        }
    }

    /// Destroys PBOs and optional FBO/tonemap resources.
    ///
    /// # Safety
    /// The OpenGL context that created `self` must be current.
    pub unsafe fn destroy(&mut self, gl: &GlFns) {
        unsafe {
            let mut pbos = [0u32; PBO_SLOTS];
            for i in 0..PBO_SLOTS {
                pbos[i] = self.slots[i].pbo;
                self.slots[i] = PboSlot::EMPTY;
            }
            (gl.delete_buffers)(PBO_SLOTS as GLsizei, pbos.as_ptr());
            if self.tm_program != 0 {
                (gl.delete_program)(self.tm_program);
                self.tm_program = 0;
            }
            if self.tm_vao != 0 {
                (gl.delete_vertex_arrays)(1, &self.tm_vao);
                self.tm_vao = 0;
            }
            if self.src_tex != 0 {
                (gl.delete_textures)(1, &self.src_tex);
                self.src_tex = 0;
            }
            if self.src_fbo != 0 {
                (gl.delete_framebuffers)(1, &self.src_fbo);
                self.src_fbo = 0;
            }
            if self.fbo_tex != 0 {
                (gl.delete_textures)(1, &self.fbo_tex);
                self.fbo_tex = 0;
            }
            if self.fbo != 0 {
                (gl.delete_framebuffers)(1, &self.fbo);
                self.fbo = 0;
            }
        }
    }
}
