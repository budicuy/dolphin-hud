use dolphin_hud_sys::ffi::gl::{
    self, GL_ACTIVE_TEXTURE, GL_ARRAY_BUFFER, GL_ARRAY_BUFFER_BINDING, GL_BLEND,
    GL_BLEND_DST_ALPHA, GL_BLEND_DST_RGB, GL_BLEND_EQUATION_ALPHA, GL_BLEND_EQUATION_RGB,
    GL_BLEND_SRC_ALPHA, GL_BLEND_SRC_RGB, GL_CULL_FACE, GL_CURRENT_PROGRAM, GL_DEPTH_TEST,
    GL_ELEMENT_ARRAY_BUFFER, GL_ELEMENT_ARRAY_BUFFER_BINDING, GL_FRAMEBUFFER_SRGB,
    GL_FRONT_AND_BACK, GL_POLYGON_MODE, GL_SAMPLER_BINDING, GL_SCISSOR_BOX, GL_SCISSOR_TEST,
    GL_STENCIL_TEST, GL_TEXTURE_2D, GL_TEXTURE_BINDING_2D, GL_TEXTURE0, GL_UNPACK_ALIGNMENT,
    GL_UNPACK_ROW_LENGTH, GL_VERTEX_ARRAY_BINDING, GL_VIEWPORT, GLenum, GLint, GLuint, GlFns,
};

/// Snapshot of all OpenGL pipeline state touched by HUD rendering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlStateSnapshot {
    pub program: GLuint,
    pub vao: GLuint,
    pub array_buffer: GLuint,
    pub element_array_buffer: GLuint,
    pub active_texture: GLenum,
    pub texture_2d_unit0: GLuint,
    pub sampler_unit0: GLuint,
    pub viewport: [GLint; 4],
    pub scissor_box: [GLint; 4],
    pub blend_src_rgb: GLenum,
    pub blend_dst_rgb: GLenum,
    pub blend_src_alpha: GLenum,
    pub blend_dst_alpha: GLenum,
    pub blend_eq_rgb: GLenum,
    pub blend_eq_alpha: GLenum,
    pub blend_enabled: bool,
    pub scissor_enabled: bool,
    pub depth_test_enabled: bool,
    pub cull_face_enabled: bool,
    pub stencil_test_enabled: bool,
    pub framebuffer_srgb_enabled: bool,
    pub polygon_mode: Option<[GLint; 2]>,
    pub unpack_alignment: GLint,
    pub unpack_row_length: GLint,
}

#[inline]
unsafe fn get_i32(gl: &GlFns, pname: GLenum) -> GLint {
    let mut v: GLint = 0;
    unsafe { (gl.get_integerv)(pname, &mut v) };
    v
}

#[inline]
unsafe fn set_cap(gl: &GlFns, cap: GLenum, enabled: bool) {
    if enabled {
        unsafe { (gl.enable)(cap) };
    } else {
        unsafe { (gl.disable)(cap) };
    }
}

/// RAII guard that saves the host OpenGL context's bindings/state on creation and restores every
/// single binding identically on `Drop`.
pub struct GlStateGuard<'a> {
    gl: &'a GlFns,
    saved: GlStateSnapshot,
}

impl<'a> GlStateGuard<'a> {
    /// Captures all OpenGL state modified during HUD rendering.
    ///
    /// # Safety
    /// A valid OpenGL context matching `gl` must be current on the calling thread.
    pub unsafe fn save(gl: &'a GlFns) -> Self {
        unsafe {
            let program = get_i32(gl, GL_CURRENT_PROGRAM) as GLuint;
            let vao = get_i32(gl, GL_VERTEX_ARRAY_BINDING) as GLuint;
            let array_buffer = get_i32(gl, GL_ARRAY_BUFFER_BINDING) as GLuint;
            let element_array_buffer = get_i32(gl, GL_ELEMENT_ARRAY_BUFFER_BINDING) as GLuint;
            let active_texture = get_i32(gl, GL_ACTIVE_TEXTURE) as GLenum;

            // Query unit 0 texture & sampler bindings specifically, then restore active texture.
            (gl.active_texture)(GL_TEXTURE0);
            let texture_2d_unit0 = get_i32(gl, GL_TEXTURE_BINDING_2D) as GLuint;
            let sampler_unit0 = if gl.bind_sampler.is_some() {
                get_i32(gl, GL_SAMPLER_BINDING) as GLuint
            } else {
                0
            };
            (gl.active_texture)(active_texture);

            let mut viewport = [0i32; 4];
            (gl.get_integerv)(GL_VIEWPORT, viewport.as_mut_ptr());
            let mut scissor_box = [0i32; 4];
            (gl.get_integerv)(GL_SCISSOR_BOX, scissor_box.as_mut_ptr());

            let blend_src_rgb = get_i32(gl, GL_BLEND_SRC_RGB) as GLenum;
            let blend_dst_rgb = get_i32(gl, GL_BLEND_DST_RGB) as GLenum;
            let blend_src_alpha = get_i32(gl, GL_BLEND_SRC_ALPHA) as GLenum;
            let blend_dst_alpha = get_i32(gl, GL_BLEND_DST_ALPHA) as GLenum;
            let blend_eq_rgb = get_i32(gl, GL_BLEND_EQUATION_RGB) as GLenum;
            let blend_eq_alpha = get_i32(gl, GL_BLEND_EQUATION_ALPHA) as GLenum;

            let blend_enabled = (gl.is_enabled)(GL_BLEND) != gl::GL_FALSE;
            let scissor_enabled = (gl.is_enabled)(GL_SCISSOR_TEST) != gl::GL_FALSE;
            let depth_test_enabled = (gl.is_enabled)(GL_DEPTH_TEST) != gl::GL_FALSE;
            let cull_face_enabled = (gl.is_enabled)(GL_CULL_FACE) != gl::GL_FALSE;
            let stencil_test_enabled = (gl.is_enabled)(GL_STENCIL_TEST) != gl::GL_FALSE;
            let framebuffer_srgb_enabled = (gl.is_enabled)(GL_FRAMEBUFFER_SRGB) != gl::GL_FALSE;

            let polygon_mode = if gl.polygon_mode.is_some() {
                let mut pm = [gl::GL_FILL as GLint; 2];
                (gl.get_integerv)(GL_POLYGON_MODE, pm.as_mut_ptr());
                Some(pm)
            } else {
                None
            };

            let unpack_alignment = get_i32(gl, GL_UNPACK_ALIGNMENT);
            let unpack_row_length = get_i32(gl, GL_UNPACK_ROW_LENGTH);

            Self {
                gl,
                saved: GlStateSnapshot {
                    program,
                    vao,
                    array_buffer,
                    element_array_buffer,
                    active_texture,
                    texture_2d_unit0,
                    sampler_unit0,
                    viewport,
                    scissor_box,
                    blend_src_rgb,
                    blend_dst_rgb,
                    blend_src_alpha,
                    blend_dst_alpha,
                    blend_eq_rgb,
                    blend_eq_alpha,
                    blend_enabled,
                    scissor_enabled,
                    depth_test_enabled,
                    cull_face_enabled,
                    stencil_test_enabled,
                    framebuffer_srgb_enabled,
                    polygon_mode,
                    unpack_alignment,
                    unpack_row_length,
                },
            }
        }
    }

    #[inline]
    pub const fn snapshot(&self) -> &GlStateSnapshot {
        &self.saved
    }
}

impl Drop for GlStateGuard<'_> {
    fn drop(&mut self) {
        let gl = self.gl;
        let s = self.saved;
        unsafe {
            (gl.use_program)(s.program);
            // Bind VAO first so subsequent ELEMENT_ARRAY_BUFFER binding attaches to the host VAO.
            (gl.bind_vertex_array)(s.vao);
            (gl.bind_buffer)(GL_ARRAY_BUFFER, s.array_buffer);
            (gl.bind_buffer)(GL_ELEMENT_ARRAY_BUFFER, s.element_array_buffer);

            (gl.active_texture)(GL_TEXTURE0);
            (gl.bind_texture)(GL_TEXTURE_2D, s.texture_2d_unit0);
            if let Some(bind_sampler) = gl.bind_sampler {
                bind_sampler(0, s.sampler_unit0);
            }
            (gl.active_texture)(s.active_texture);

            (gl.viewport)(s.viewport[0], s.viewport[1], s.viewport[2], s.viewport[3]);
            (gl.scissor)(
                s.scissor_box[0],
                s.scissor_box[1],
                s.scissor_box[2],
                s.scissor_box[3],
            );
            (gl.blend_func_separate)(
                s.blend_src_rgb,
                s.blend_dst_rgb,
                s.blend_src_alpha,
                s.blend_dst_alpha,
            );
            (gl.blend_equation_separate)(s.blend_eq_rgb, s.blend_eq_alpha);

            set_cap(gl, GL_BLEND, s.blend_enabled);
            set_cap(gl, GL_SCISSOR_TEST, s.scissor_enabled);
            set_cap(gl, GL_DEPTH_TEST, s.depth_test_enabled);
            set_cap(gl, GL_CULL_FACE, s.cull_face_enabled);
            set_cap(gl, GL_STENCIL_TEST, s.stencil_test_enabled);
            set_cap(gl, GL_FRAMEBUFFER_SRGB, s.framebuffer_srgb_enabled);

            if let (Some(pm_fn), Some(pm)) = (gl.polygon_mode, s.polygon_mode) {
                pm_fn(GL_FRONT_AND_BACK, pm[0] as GLenum);
            }

            (gl.pixel_storei)(GL_UNPACK_ALIGNMENT, s.unpack_alignment);
            (gl.pixel_storei)(GL_UNPACK_ROW_LENGTH, s.unpack_row_length);
        }
    }
}
