use crate::opengl::state::GlStateGuard;
use crate::vulkan::color::SwapchainColorMode;
use core::ffi::{CStr, c_void};
use core::mem::size_of;
use core::ptr;
use dolphin_hud_core::FontChoice;
use dolphin_hud_sys::ffi::gl::{
    self, GL_ARRAY_BUFFER, GL_BLEND, GL_CLAMP_TO_EDGE, GL_COMPILE_STATUS, GL_CULL_FACE,
    GL_DEPTH_TEST, GL_ELEMENT_ARRAY_BUFFER, GL_FALSE, GL_FILL, GL_FLOAT, GL_FRAGMENT_SHADER,
    GL_FRAMEBUFFER_SRGB, GL_FRONT_AND_BACK, GL_FUNC_ADD, GL_LINEAR, GL_LINK_STATUS,
    GL_MAJOR_VERSION, GL_MINOR_VERSION, GL_ONE_MINUS_SRC_ALPHA, GL_R8, GL_RED, GL_SCISSOR_TEST,
    GL_SRC_ALPHA, GL_STENCIL_TEST, GL_STREAM_DRAW, GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER,
    GL_TEXTURE_MIN_FILTER, GL_TEXTURE_WRAP_S, GL_TEXTURE_WRAP_T, GL_TRIANGLES, GL_TRUE,
    GL_UNPACK_ALIGNMENT, GL_UNPACK_ROW_LENGTH, GL_UNSIGNED_BYTE, GL_UNSIGNED_INT, GL_VERSION,
    GL_VERTEX_SHADER, GLchar, GLint, GLsizei, GLsizeiptr, GLuint, GlFns,
};
use dolphin_hud_ui::{DrawList, HudVertex, MAX_INDICES, MAX_VERTICES, font_atlas_r8};

const HUD_VERT_GLSL330: &CStr = c"#version 330 core
layout(location = 0) in vec2 in_pos;
layout(location = 1) in vec2 in_uv;
layout(location = 2) in vec4 in_color;

uniform vec2 u_inv_viewport;

out vec2 v_uv;
out vec4 v_color;

void main() {
    // OpenGL NDC has (-1, -1) bottom-left and (+1, +1) top-right; flip Y from screen top-left.
    vec2 ndc = vec2(
        in_pos.x * u_inv_viewport.x * 2.0 - 1.0,
        1.0 - in_pos.y * u_inv_viewport.y * 2.0
    );
    gl_Position = vec4(ndc, 0.0, 1.0);
    v_uv = in_uv;
    v_color = in_color;
}
";

const HUD_FRAG_GLSL330: &CStr = c"#version 330 core
uniform sampler2D u_atlas;
uniform int u_color_mode;
uniform float u_paper_white_nits;

in vec2 v_uv;
in vec4 v_color;

out vec4 out_color;

const mat3 REC709_TO_REC2020 = mat3(
    vec3(0.6274039, 0.0690973, 0.0163914),
    vec3(0.3292830, 0.9195404, 0.0880133),
    vec3(0.0433131, 0.0113623, 0.8955953)
);

vec3 srgb_to_linear(vec3 c) {
    vec3 low = c / 12.92;
    vec3 high = pow(max((c + 0.055) / 1.055, vec3(0.0)), vec3(2.4));
    return mix(low, high, step(vec3(0.04045), c));
}

vec3 linear_to_pq(vec3 l) {
    const float m1 = 2610.0 / 16384.0;
    const float m2 = 2523.0 / 32.0;
    const float c1 = 3424.0 / 4096.0;
    const float c2 = 2413.0 / 128.0;
    const float c3 = 2392.0 / 128.0;
    vec3 lm1 = pow(clamp(l, 0.0, 1.0), vec3(m1));
    return pow(max((c1 + c2 * lm1) / (1.0 + c3 * lm1), vec3(0.0)), vec3(m2));
}

void main() {
    float cov = texture(u_atlas, v_uv).r;
    float alpha = v_color.a * cov;
    if (alpha <= 0.0005) {
        discard;
    }

    vec3 rgb = v_color.rgb;
    float paper_white = clamp(u_paper_white_nits, 80.0, 500.0);
    if (u_color_mode == 0) {
        rgb = srgb_to_linear(rgb);
    } else if (u_color_mode == 2) {
        vec3 lin2020 = max(REC709_TO_REC2020 * srgb_to_linear(rgb), vec3(0.0));
        rgb = linear_to_pq(lin2020 * (paper_white / 10000.0));
    } else if (u_color_mode == 3) {
        rgb = srgb_to_linear(rgb) * (paper_white / 80.0);
    }

    out_color = vec4(rgb, alpha);
}
";

/// Checks whether the active OpenGL context is desktop OpenGL 3.3+ (rejecting OpenGL ES and
/// legacy `< 3.3` contexts so the layer passes through safely without GL errors or crashes).
///
/// # Safety
/// An OpenGL context matching `gl` must be current on the calling thread.
pub unsafe fn is_gl33_core_compatible(gl: &GlFns) -> bool {
    unsafe {
        let ver_ptr = (gl.get_string)(GL_VERSION);
        if ver_ptr.is_null() {
            return false;
        }
        let ver_cstr = CStr::from_ptr(ver_ptr.cast::<GLchar>());
        if let Ok(ver_str) = ver_cstr.to_str()
            && ver_str.starts_with("OpenGL ES")
        {
            return false;
        }
        let mut major: GLint = 0;
        let mut minor: GLint = 0;
        (gl.get_integerv)(GL_MAJOR_VERSION, &mut major);
        (gl.get_integerv)(GL_MINOR_VERSION, &mut minor);
        // Clear any GL_INVALID_ENUM from legacy 2.x contexts that don't support GL_MAJOR_VERSION.
        let _ = (gl.get_error)();
        major > 3 || (major == 3 && minor >= 3)
    }
}

unsafe fn compile_shader(gl: &GlFns, kind: gl::GLenum, src: &CStr) -> Option<GLuint> {
    unsafe {
        let shader = (gl.create_shader)(kind);
        if shader == 0 {
            return None;
        }
        let ptrs = [src.as_ptr()];
        (gl.shader_source)(shader, 1, ptrs.as_ptr(), ptr::null());
        (gl.compile_shader)(shader);
        let mut ok: GLint = 0;
        (gl.get_shaderiv)(shader, GL_COMPILE_STATUS, &mut ok);
        if ok == 0 {
            (gl.delete_shader)(shader);
            return None;
        }
        Some(shader)
    }
}

/// Single-pipeline OpenGL 3.3 Core HUD renderer with strict [`GlStateGuard`] state isolation.
pub struct GlHudRenderer {
    program: GLuint,
    vao: GLuint,
    vbo: GLuint,
    ebo: GLuint,
    atlas_tex: GLuint,
    atlas_font: FontChoice,
    u_inv_viewport: GLint,
    u_color_mode: GLint,
    u_paper_white_nits: GLint,
    u_atlas: GLint,
}

impl GlHudRenderer {
    /// Initializes OpenGL 3.3 Core resources (program, VAO/VBO/EBO, R8 font atlas) while
    /// preserving all host GL state. Returns `None` on GLES or OpenGL < 3.3.
    ///
    /// # Safety
    /// A valid OpenGL context matching `gl` must be current on the calling thread.
    pub unsafe fn create(gl: &GlFns, initial_font: FontChoice) -> Option<Self> {
        if !unsafe { is_gl33_core_compatible(gl) } {
            return None;
        }
        let _guard = unsafe { GlStateGuard::save(gl) };

        let vs = unsafe { compile_shader(gl, GL_VERTEX_SHADER, HUD_VERT_GLSL330) }?;
        let fs = match unsafe { compile_shader(gl, GL_FRAGMENT_SHADER, HUD_FRAG_GLSL330) } {
            Some(s) => s,
            None => {
                unsafe { (gl.delete_shader)(vs) };
                return None;
            }
        };

        let program = unsafe { (gl.create_program)() };
        if program == 0 {
            unsafe {
                (gl.delete_shader)(vs);
                (gl.delete_shader)(fs);
            }
            return None;
        }
        unsafe {
            (gl.attach_shader)(program, vs);
            (gl.attach_shader)(program, fs);
            (gl.link_program)(program);
            (gl.delete_shader)(vs);
            (gl.delete_shader)(fs);
        }
        let mut linked: GLint = 0;
        unsafe { (gl.get_programiv)(program, GL_LINK_STATUS, &mut linked) };
        if linked == 0 {
            unsafe { (gl.delete_program)(program) };
            return None;
        }

        let u_inv_viewport = unsafe { (gl.get_uniform_location)(program, c"u_inv_viewport".as_ptr()) };
        let u_color_mode = unsafe { (gl.get_uniform_location)(program, c"u_color_mode".as_ptr()) };
        let u_paper_white_nits =
            unsafe { (gl.get_uniform_location)(program, c"u_paper_white_nits".as_ptr()) };
        let u_atlas = unsafe { (gl.get_uniform_location)(program, c"u_atlas".as_ptr()) };

        let mut vao: GLuint = 0;
        let mut vbo: GLuint = 0;
        let mut ebo: GLuint = 0;
        let mut atlas_tex: GLuint = 0;
        unsafe {
            (gl.gen_vertex_arrays)(1, &mut vao);
            (gl.gen_buffers)(1, &mut vbo);
            (gl.gen_buffers)(1, &mut ebo);
            (gl.gen_textures)(1, &mut atlas_tex);

            (gl.bind_vertex_array)(vao);
            (gl.bind_buffer)(GL_ARRAY_BUFFER, vbo);
            (gl.buffer_data)(
                GL_ARRAY_BUFFER,
                (MAX_VERTICES * size_of::<HudVertex>()) as GLsizeiptr,
                ptr::null(),
                GL_STREAM_DRAW,
            );
            (gl.bind_buffer)(GL_ELEMENT_ARRAY_BUFFER, ebo);
            (gl.buffer_data)(
                GL_ELEMENT_ARRAY_BUFFER,
                (MAX_INDICES * size_of::<u32>()) as GLsizeiptr,
                ptr::null(),
                GL_STREAM_DRAW,
            );

            let stride = size_of::<HudVertex>() as GLsizei;
            (gl.enable_vertex_attrib_array)(0);
            (gl.vertex_attrib_pointer)(0, 2, GL_FLOAT, GL_FALSE, stride, ptr::null());
            (gl.enable_vertex_attrib_array)(1);
            (gl.vertex_attrib_pointer)(1, 2, GL_FLOAT, GL_FALSE, stride, 8usize as *const c_void);
            (gl.enable_vertex_attrib_array)(2);
            (gl.vertex_attrib_pointer)(
                2,
                4,
                GL_UNSIGNED_BYTE,
                GL_TRUE,
                stride,
                16usize as *const c_void,
            );
        }

        let mut this = Self {
            program,
            vao,
            vbo,
            ebo,
            atlas_tex,
            atlas_font: initial_font,
            u_inv_viewport,
            u_color_mode,
            u_paper_white_nits,
            u_atlas,
        };
        unsafe { this.upload_atlas(gl, initial_font) };
        Some(this)
    }

    unsafe fn upload_atlas(&mut self, gl: &GlFns, font: FontChoice) {
        let atlas = font_atlas_r8(font);
        unsafe {
            (gl.active_texture)(gl::GL_TEXTURE0);
            (gl.bind_texture)(GL_TEXTURE_2D, self.atlas_tex);
            (gl.pixel_storei)(GL_UNPACK_ALIGNMENT, 1);
            (gl.pixel_storei)(GL_UNPACK_ROW_LENGTH, 0);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            (gl.tex_image_2d)(
                GL_TEXTURE_2D,
                0,
                GL_R8,
                atlas.width as GLsizei,
                atlas.height as GLsizei,
                0,
                GL_RED,
                GL_UNSIGNED_BYTE,
                atlas.pixels_r8.as_ptr().cast::<c_void>(),
            );
        }
        self.atlas_font = font;
    }

    /// Renders `draw_list` over the current OpenGL framebuffer and restores all host GL state.
    ///
    /// # Safety
    /// The OpenGL context that created `self` must be current on the calling thread.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn draw(
        &mut self,
        gl: &GlFns,
        draw_list: &DrawList,
        viewport_w: i32,
        viewport_h: i32,
        font: FontChoice,
        color_mode: SwapchainColorMode,
        paper_white_nits: f32,
    ) {
        if viewport_w <= 0
            || viewport_h <= 0
            || draw_list.indices().is_empty()
            || draw_list.cmds().is_empty()
        {
            return;
        }

        let _guard = unsafe { GlStateGuard::save(gl) };

        if font != self.atlas_font {
            unsafe { self.upload_atlas(gl, font) };
        }

        unsafe {
            (gl.use_program)(self.program);
            (gl.bind_vertex_array)(self.vao);
            (gl.bind_buffer)(GL_ARRAY_BUFFER, self.vbo);
            (gl.bind_buffer)(GL_ELEMENT_ARRAY_BUFFER, self.ebo);

            let verts = draw_list.vertices();
            let inds = draw_list.indices();
            (gl.buffer_sub_data)(
                GL_ARRAY_BUFFER,
                0,
                core::mem::size_of_val(verts) as GLsizeiptr,
                verts.as_ptr().cast::<c_void>(),
            );
            (gl.buffer_sub_data)(
                GL_ELEMENT_ARRAY_BUFFER,
                0,
                core::mem::size_of_val(inds) as GLsizeiptr,
                inds.as_ptr().cast::<c_void>(),
            );

            (gl.active_texture)(gl::GL_TEXTURE0);
            (gl.bind_texture)(GL_TEXTURE_2D, self.atlas_tex);
            if let Some(bind_sampler) = gl.bind_sampler {
                bind_sampler(0, 0);
            }

            (gl.uniform2f)(
                self.u_inv_viewport,
                1.0 / (viewport_w as f32),
                1.0 / (viewport_h as f32),
            );
            (gl.uniform1i)(self.u_color_mode, color_mode.as_u32() as GLint);
            (gl.uniform1f)(self.u_paper_white_nits, paper_white_nits);
            (gl.uniform1i)(self.u_atlas, 0);

            (gl.viewport)(0, 0, viewport_w, viewport_h);
            (gl.enable)(GL_BLEND);
            (gl.blend_func_separate)(
                GL_SRC_ALPHA,
                GL_ONE_MINUS_SRC_ALPHA,
                gl::GL_TRUE as u32, // GL_ONE = 1
                GL_ONE_MINUS_SRC_ALPHA,
            );
            (gl.blend_equation_separate)(GL_FUNC_ADD, GL_FUNC_ADD);
            (gl.enable)(GL_SCISSOR_TEST);
            (gl.disable)(GL_DEPTH_TEST);
            (gl.disable)(GL_CULL_FACE);
            (gl.disable)(GL_STENCIL_TEST);
            if color_mode == SwapchainColorMode::SrgbSwapchain {
                (gl.enable)(GL_FRAMEBUFFER_SRGB);
            } else {
                (gl.disable)(GL_FRAMEBUFFER_SRGB);
            }
            if let Some(pm_fn) = gl.polygon_mode {
                pm_fn(GL_FRONT_AND_BACK, GL_FILL);
            }

            for cmd in draw_list.cmds() {
                if cmd.index_count == 0 {
                    continue;
                }
                let x = cmd.scissor[0].clamp(0, viewport_w);
                let y_top = cmd.scissor[1].clamp(0, viewport_h);
                let w = cmd.scissor[2].clamp(0, viewport_w - x);
                let h = cmd.scissor[3].clamp(0, viewport_h - y_top);
                if w <= 0 || h <= 0 {
                    continue;
                }
                // Convert top-left scissor Y to OpenGL bottom-left origin.
                let y_gl = (viewport_h - (y_top + h)).max(0);
                (gl.scissor)(x, y_gl, w, h);
                (gl.draw_elements)(
                    GL_TRIANGLES,
                    cmd.index_count as GLsizei,
                    GL_UNSIGNED_INT,
                    (cmd.index_offset as usize * size_of::<u32>()) as *const c_void,
                );
            }
        }
    }

    /// Releases all OpenGL objects owned by this renderer.
    ///
    /// # Safety
    /// The OpenGL context that created `self` must be current on the calling thread.
    pub unsafe fn destroy(&mut self, gl: &GlFns) {
        unsafe {
            if self.atlas_tex != 0 {
                (gl.delete_textures)(1, &self.atlas_tex);
                self.atlas_tex = 0;
            }
            if self.ebo != 0 {
                (gl.delete_buffers)(1, &self.ebo);
                self.ebo = 0;
            }
            if self.vbo != 0 {
                (gl.delete_buffers)(1, &self.vbo);
                self.vbo = 0;
            }
            if self.vao != 0 {
                (gl.delete_vertex_arrays)(1, &self.vao);
                self.vao = 0;
            }
            if self.program != 0 {
                (gl.delete_program)(self.program);
                self.program = 0;
            }
        }
    }
}
