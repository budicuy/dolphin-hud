use crate::dl::dlsym_next;
use core::ffi::{CStr, c_char, c_void};
use core::mem::transmute_copy;

pub type GLenum = u32;
pub type GLbitfield = u32;
pub type GLuint = u32;
pub type GLint = i32;
pub type GLsizei = i32;
pub type GLboolean = u8;
pub type GLfloat = f32;
pub type GLchar = c_char;
pub type GLsizeiptr = isize;
pub type GLintptr = isize;
pub type GLubyte = u8;

pub type EGLBoolean = u32;
pub type EGLint = i32;
pub type EGLDisplay = *mut c_void;
pub type EGLSurface = *mut c_void;
pub type EGLContext = *mut c_void;

pub const GL_FALSE: GLboolean = 0;
pub const GL_TRUE: GLboolean = 1;
pub const GL_NO_ERROR: GLenum = 0;

// Version & strings
pub const GL_VENDOR: GLenum = 0x1F00;
pub const GL_RENDERER: GLenum = 0x1F01;
pub const GL_VERSION: GLenum = 0x1F02;
pub const GL_MAJOR_VERSION: GLenum = 0x821B;
pub const GL_MINOR_VERSION: GLenum = 0x821C;

// Primitives & types
pub const GL_TRIANGLES: GLenum = 0x0004;
pub const GL_UNSIGNED_BYTE: GLenum = 0x1401;
pub const GL_UNSIGNED_INT: GLenum = 0x1405;
pub const GL_FLOAT: GLenum = 0x1406;
pub const GL_HALF_FLOAT: GLenum = 0x140B;

// Shaders
pub const GL_FRAGMENT_SHADER: GLenum = 0x8B30;
pub const GL_VERTEX_SHADER: GLenum = 0x8B31;
pub const GL_COMPILE_STATUS: GLenum = 0x8B81;
pub const GL_LINK_STATUS: GLenum = 0x8B82;
pub const GL_INFO_LOG_LENGTH: GLenum = 0x8B84;

// Buffers
pub const GL_ARRAY_BUFFER: GLenum = 0x8892;
pub const GL_ELEMENT_ARRAY_BUFFER: GLenum = 0x8893;
pub const GL_PIXEL_PACK_BUFFER: GLenum = 0x88EB;
pub const GL_STREAM_DRAW: GLenum = 0x88E0;
pub const GL_STREAM_READ: GLenum = 0x88E1;
pub const GL_DYNAMIC_DRAW: GLenum = 0x88E8;
pub const GL_READ_ONLY: GLenum = 0x88B8;
pub const GL_WRITE_ONLY: GLenum = 0x88B9;

// Textures & pixel store
pub const GL_TEXTURE_2D: GLenum = 0x0DE1;
pub const GL_TEXTURE0: GLenum = 0x84C0;
pub const GL_TEXTURE_MAG_FILTER: GLenum = 0x2800;
pub const GL_TEXTURE_MIN_FILTER: GLenum = 0x2801;
pub const GL_TEXTURE_WRAP_S: GLenum = 0x2802;
pub const GL_TEXTURE_WRAP_T: GLenum = 0x2803;
pub const GL_NEAREST: GLint = 0x2600;
pub const GL_LINEAR: GLint = 0x2601;
pub const GL_CLAMP_TO_EDGE: GLint = 0x812F;
pub const GL_RED: GLenum = 0x1903;
pub const GL_RGB: GLenum = 0x1907;
pub const GL_RGBA: GLenum = 0x1908;
pub const GL_BGRA: GLenum = 0x80E1;
pub const GL_R8: GLint = 0x8229;
pub const GL_RGBA8: GLint = 0x8058;
pub const GL_PACK_ROW_LENGTH: GLenum = 0x0D02;
pub const GL_PACK_ALIGNMENT: GLenum = 0x0D05;
pub const GL_UNPACK_ROW_LENGTH: GLenum = 0x0CF2;
pub const GL_UNPACK_ALIGNMENT: GLenum = 0x0CF5;

// Framebuffers
pub const GL_FRAMEBUFFER: GLenum = 0x8D40;
pub const GL_READ_FRAMEBUFFER: GLenum = 0x8CA8;
pub const GL_DRAW_FRAMEBUFFER: GLenum = 0x8CA9;
pub const GL_COLOR_ATTACHMENT0: GLenum = 0x8CE0;
pub const GL_FRAMEBUFFER_COMPLETE: GLenum = 0x8CD5;
pub const GL_COLOR_BUFFER_BIT: GLbitfield = 0x0000_4000;
pub const GL_BACK: GLenum = 0x0405;
pub const GL_FRONT_AND_BACK: GLenum = 0x0408;
pub const GL_FILL: GLenum = 0x1B02;

// Pipeline state & queries
pub const GL_BLEND: GLenum = 0x0BE2;
pub const GL_SCISSOR_TEST: GLenum = 0x0C11;
pub const GL_DEPTH_TEST: GLenum = 0x0B71;
pub const GL_CULL_FACE: GLenum = 0x0B44;
pub const GL_STENCIL_TEST: GLenum = 0x0B90;
pub const GL_FRAMEBUFFER_SRGB: GLenum = 0x8DB9;
pub const GL_SRC_ALPHA: GLenum = 0x0302;
pub const GL_ONE_MINUS_SRC_ALPHA: GLenum = 0x0303;
pub const GL_FUNC_ADD: GLenum = 0x8006;

pub const GL_POLYGON_MODE: GLenum = 0x0B40;
pub const GL_VIEWPORT: GLenum = 0x0BA2;
pub const GL_SCISSOR_BOX: GLenum = 0x0C10;
pub const GL_BLEND_DST_RGB: GLenum = 0x80C8;
pub const GL_BLEND_SRC_RGB: GLenum = 0x80C9;
pub const GL_BLEND_DST_ALPHA: GLenum = 0x80CA;
pub const GL_BLEND_SRC_ALPHA: GLenum = 0x80CB;
pub const GL_BLEND_EQUATION_RGB: GLenum = 0x8009;
pub const GL_BLEND_EQUATION_ALPHA: GLenum = 0x883D;
pub const GL_ACTIVE_TEXTURE: GLenum = 0x84E0;
pub const GL_TEXTURE_BINDING_2D: GLenum = 0x8069;
pub const GL_VERTEX_ARRAY_BINDING: GLenum = 0x85B5;
pub const GL_ARRAY_BUFFER_BINDING: GLenum = 0x8894;
pub const GL_ELEMENT_ARRAY_BUFFER_BINDING: GLenum = 0x8895;
pub const GL_PIXEL_PACK_BUFFER_BINDING: GLenum = 0x88ED;
pub const GL_SAMPLER_BINDING: GLenum = 0x8919;
pub const GL_CURRENT_PROGRAM: GLenum = 0x8B8D;
pub const GL_DRAW_FRAMEBUFFER_BINDING: GLenum = 0x8CA6;
pub const GL_READ_FRAMEBUFFER_BINDING: GLenum = 0x8CAA;
pub const GL_FRAMEBUFFER_ATTACHMENT_COLOR_ENCODING: GLenum = 0x8210;
pub const GL_FRAMEBUFFER_ATTACHMENT_COMPONENT_TYPE: GLenum = 0x8211;
pub const GL_SRGB: GLint = 0x8C40;

// GLX / EGL constants
pub const GLX_WIDTH: i32 = 0x801D;
pub const GLX_HEIGHT: i32 = 0x801E;
pub const EGL_FALSE: EGLBoolean = 0;
pub const EGL_TRUE: EGLBoolean = 1;
pub const EGL_HEIGHT: EGLint = 0x3056;
pub const EGL_WIDTH: EGLint = 0x3057;
pub const EGL_GL_COLORSPACE: EGLint = 0x309D;
pub const EGL_GL_COLORSPACE_SRGB: EGLint = 0x3089;
pub const EGL_GL_COLORSPACE_LINEAR: EGLint = 0x308A;
pub const EGL_GL_COLORSPACE_BT2020_PQ_EXT: EGLint = 0x3340;
pub const EGL_GL_COLORSPACE_SCRGB_LINEAR_EXT: EGLint = 0x3350;

/// Dynamically loaded OpenGL 3.3 Core function pointer table.
#[derive(Clone, Copy)]
pub struct GlFns {
    // State query / save / restore
    pub get_integerv: unsafe extern "C" fn(pname: GLenum, data: *mut GLint),
    pub is_enabled: unsafe extern "C" fn(cap: GLenum) -> GLboolean,
    pub enable: unsafe extern "C" fn(cap: GLenum),
    pub disable: unsafe extern "C" fn(cap: GLenum),
    pub get_string: unsafe extern "C" fn(name: GLenum) -> *const GLubyte,
    pub get_error: unsafe extern "C" fn() -> GLenum,
    pub viewport: unsafe extern "C" fn(x: GLint, y: GLint, width: GLsizei, height: GLsizei),
    pub scissor: unsafe extern "C" fn(x: GLint, y: GLint, width: GLsizei, height: GLsizei),
    pub blend_func_separate: unsafe extern "C" fn(
        sfactor_rgb: GLenum,
        dfactor_rgb: GLenum,
        sfactor_alpha: GLenum,
        dfactor_alpha: GLenum,
    ),
    pub blend_equation_separate: unsafe extern "C" fn(mode_rgb: GLenum, mode_alpha: GLenum),
    pub polygon_mode: Option<unsafe extern "C" fn(face: GLenum, mode: GLenum)>,
    pub pixel_storei: unsafe extern "C" fn(pname: GLenum, param: GLint),

    // Shaders & uniforms
    pub create_shader: unsafe extern "C" fn(shader_type: GLenum) -> GLuint,
    pub shader_source: unsafe extern "C" fn(
        shader: GLuint,
        count: GLsizei,
        string: *const *const GLchar,
        length: *const GLint,
    ),
    pub compile_shader: unsafe extern "C" fn(shader: GLuint),
    pub get_shaderiv: unsafe extern "C" fn(shader: GLuint, pname: GLenum, params: *mut GLint),
    pub delete_shader: unsafe extern "C" fn(shader: GLuint),
    pub create_program: unsafe extern "C" fn() -> GLuint,
    pub attach_shader: unsafe extern "C" fn(program: GLuint, shader: GLuint),
    pub link_program: unsafe extern "C" fn(program: GLuint),
    pub get_programiv: unsafe extern "C" fn(program: GLuint, pname: GLenum, params: *mut GLint),
    pub delete_program: unsafe extern "C" fn(program: GLuint),
    pub use_program: unsafe extern "C" fn(program: GLuint),
    pub get_uniform_location:
        unsafe extern "C" fn(program: GLuint, name: *const GLchar) -> GLint,
    pub uniform1i: unsafe extern "C" fn(location: GLint, v0: GLint),
    pub uniform1ui: Option<unsafe extern "C" fn(location: GLint, v0: GLuint)>,
    pub uniform1f: unsafe extern "C" fn(location: GLint, v0: GLfloat),
    pub uniform2f: unsafe extern "C" fn(location: GLint, v0: GLfloat, v1: GLfloat),

    // VAOs & buffers
    pub gen_vertex_arrays: unsafe extern "C" fn(n: GLsizei, arrays: *mut GLuint),
    pub delete_vertex_arrays: unsafe extern "C" fn(n: GLsizei, arrays: *const GLuint),
    pub bind_vertex_array: unsafe extern "C" fn(array: GLuint),
    pub gen_buffers: unsafe extern "C" fn(n: GLsizei, buffers: *mut GLuint),
    pub delete_buffers: unsafe extern "C" fn(n: GLsizei, buffers: *const GLuint),
    pub bind_buffer: unsafe extern "C" fn(target: GLenum, buffer: GLuint),
    pub buffer_data: unsafe extern "C" fn(
        target: GLenum,
        size: GLsizeiptr,
        data: *const c_void,
        usage: GLenum,
    ),
    pub buffer_sub_data: unsafe extern "C" fn(
        target: GLenum,
        offset: GLintptr,
        size: GLsizeiptr,
        data: *const c_void,
    ),
    pub enable_vertex_attrib_array: unsafe extern "C" fn(index: GLuint),
    pub vertex_attrib_pointer: unsafe extern "C" fn(
        index: GLuint,
        size: GLint,
        type_: GLenum,
        normalized: GLboolean,
        stride: GLsizei,
        pointer: *const c_void,
    ),
    pub map_buffer: Option<unsafe extern "C" fn(target: GLenum, access: GLenum) -> *mut c_void>,
    pub unmap_buffer: Option<unsafe extern "C" fn(target: GLenum) -> GLboolean>,

    // Textures & samplers
    pub gen_textures: unsafe extern "C" fn(n: GLsizei, textures: *mut GLuint),
    pub delete_textures: unsafe extern "C" fn(n: GLsizei, textures: *const GLuint),
    pub active_texture: unsafe extern "C" fn(texture: GLenum),
    pub bind_texture: unsafe extern "C" fn(target: GLenum, texture: GLuint),
    pub tex_image_2d: unsafe extern "C" fn(
        target: GLenum,
        level: GLint,
        internalformat: GLint,
        width: GLsizei,
        height: GLsizei,
        border: GLint,
        format: GLenum,
        type_: GLenum,
        pixels: *const c_void,
    ),
    pub tex_parameteri: unsafe extern "C" fn(target: GLenum, pname: GLenum, param: GLint),
    pub bind_sampler: Option<unsafe extern "C" fn(unit: GLuint, sampler: GLuint)>,

    // Draw calls
    pub draw_elements: unsafe extern "C" fn(
        mode: GLenum,
        count: GLsizei,
        type_: GLenum,
        indices: *const c_void,
    ),
    pub draw_arrays: unsafe extern "C" fn(mode: GLenum, first: GLint, count: GLsizei),

    // Framebuffers & readback
    pub gen_framebuffers: unsafe extern "C" fn(n: GLsizei, framebuffers: *mut GLuint),
    pub delete_framebuffers: unsafe extern "C" fn(n: GLsizei, framebuffers: *const GLuint),
    pub bind_framebuffer: unsafe extern "C" fn(target: GLenum, framebuffer: GLuint),
    pub framebuffer_texture_2d: unsafe extern "C" fn(
        target: GLenum,
        attachment: GLenum,
        textarget: GLenum,
        texture: GLuint,
        level: GLint,
    ),
    pub check_framebuffer_status: unsafe extern "C" fn(target: GLenum) -> GLenum,
    pub blit_framebuffer: Option<
        unsafe extern "C" fn(
            src_x0: GLint,
            src_y0: GLint,
            src_x1: GLint,
            src_y1: GLint,
            dst_x0: GLint,
            dst_y0: GLint,
            dst_x1: GLint,
            dst_y1: GLint,
            mask: GLbitfield,
            filter: GLenum,
        ),
    >,
    pub read_buffer: unsafe extern "C" fn(src: GLenum),
    pub read_pixels: unsafe extern "C" fn(
        x: GLint,
        y: GLint,
        width: GLsizei,
        height: GLsizei,
        format: GLenum,
        type_: GLenum,
        pixels: *mut c_void,
    ),
    pub get_framebuffer_attachment_parameteriv: Option<
        unsafe extern "C" fn(
            target: GLenum,
            attachment: GLenum,
            pname: GLenum,
            params: *mut GLint,
        ),
    >,
}

#[inline]
unsafe fn load_fn<T: Copy>(loader: &mut impl FnMut(&CStr) -> *const c_void, name: &CStr) -> Option<T> {
    let ptr = loader(name);
    if ptr.is_null() {
        return None;
    }
    Some(unsafe { transmute_copy::<*const c_void, T>(&ptr) })
}

impl GlFns {
    /// Loads all required OpenGL 3.3 Core entrypoints using `loader` (e.g. `glXGetProcAddress` or
    /// `eglGetProcAddress`). Returns `None` if any required Core 3.3 function is unavailable.
    ///
    /// # Safety
    /// `loader` must return valid function pointers matching the OpenGL C ABI.
    pub unsafe fn load_with<F: FnMut(&CStr) -> *const c_void>(mut loader: F) -> Option<Self> {
        unsafe {
            Some(Self {
                get_integerv: load_fn(&mut loader, c"glGetIntegerv")?,
                is_enabled: load_fn(&mut loader, c"glIsEnabled")?,
                enable: load_fn(&mut loader, c"glEnable")?,
                disable: load_fn(&mut loader, c"glDisable")?,
                get_string: load_fn(&mut loader, c"glGetString")?,
                get_error: load_fn(&mut loader, c"glGetError")?,
                viewport: load_fn(&mut loader, c"glViewport")?,
                scissor: load_fn(&mut loader, c"glScissor")?,
                blend_func_separate: load_fn(&mut loader, c"glBlendFuncSeparate")?,
                blend_equation_separate: load_fn(&mut loader, c"glBlendEquationSeparate")?,
                polygon_mode: load_fn(&mut loader, c"glPolygonMode"),
                pixel_storei: load_fn(&mut loader, c"glPixelStorei")?,

                create_shader: load_fn(&mut loader, c"glCreateShader")?,
                shader_source: load_fn(&mut loader, c"glShaderSource")?,
                compile_shader: load_fn(&mut loader, c"glCompileShader")?,
                get_shaderiv: load_fn(&mut loader, c"glGetShaderiv")?,
                delete_shader: load_fn(&mut loader, c"glDeleteShader")?,
                create_program: load_fn(&mut loader, c"glCreateProgram")?,
                attach_shader: load_fn(&mut loader, c"glAttachShader")?,
                link_program: load_fn(&mut loader, c"glLinkProgram")?,
                get_programiv: load_fn(&mut loader, c"glGetProgramiv")?,
                delete_program: load_fn(&mut loader, c"glDeleteProgram")?,
                use_program: load_fn(&mut loader, c"glUseProgram")?,
                get_uniform_location: load_fn(&mut loader, c"glGetUniformLocation")?,
                uniform1i: load_fn(&mut loader, c"glUniform1i")?,
                uniform1ui: load_fn(&mut loader, c"glUniform1ui"),
                uniform1f: load_fn(&mut loader, c"glUniform1f")?,
                uniform2f: load_fn(&mut loader, c"glUniform2f")?,

                gen_vertex_arrays: load_fn(&mut loader, c"glGenVertexArrays")?,
                delete_vertex_arrays: load_fn(&mut loader, c"glDeleteVertexArrays")?,
                bind_vertex_array: load_fn(&mut loader, c"glBindVertexArray")?,
                gen_buffers: load_fn(&mut loader, c"glGenBuffers")?,
                delete_buffers: load_fn(&mut loader, c"glDeleteBuffers")?,
                bind_buffer: load_fn(&mut loader, c"glBindBuffer")?,
                buffer_data: load_fn(&mut loader, c"glBufferData")?,
                buffer_sub_data: load_fn(&mut loader, c"glBufferSubData")?,
                enable_vertex_attrib_array: load_fn(&mut loader, c"glEnableVertexAttribArray")?,
                vertex_attrib_pointer: load_fn(&mut loader, c"glVertexAttribPointer")?,
                map_buffer: load_fn(&mut loader, c"glMapBuffer"),
                unmap_buffer: load_fn(&mut loader, c"glUnmapBuffer"),

                gen_textures: load_fn(&mut loader, c"glGenTextures")?,
                delete_textures: load_fn(&mut loader, c"glDeleteTextures")?,
                active_texture: load_fn(&mut loader, c"glActiveTexture")?,
                bind_texture: load_fn(&mut loader, c"glBindTexture")?,
                tex_image_2d: load_fn(&mut loader, c"glTexImage2D")?,
                tex_parameteri: load_fn(&mut loader, c"glTexParameteri")?,
                bind_sampler: load_fn(&mut loader, c"glBindSampler"),

                draw_elements: load_fn(&mut loader, c"glDrawElements")?,
                draw_arrays: load_fn(&mut loader, c"glDrawArrays")?,

                gen_framebuffers: load_fn(&mut loader, c"glGenFramebuffers")?,
                delete_framebuffers: load_fn(&mut loader, c"glDeleteFramebuffers")?,
                bind_framebuffer: load_fn(&mut loader, c"glBindFramebuffer")?,
                framebuffer_texture_2d: load_fn(&mut loader, c"glFramebufferTexture2D")?,
                check_framebuffer_status: load_fn(&mut loader, c"glCheckFramebufferStatus")?,
                blit_framebuffer: load_fn(&mut loader, c"glBlitFramebuffer"),
                read_buffer: load_fn(&mut loader, c"glReadBuffer")?,
                read_pixels: load_fn(&mut loader, c"glReadPixels")?,
                get_framebuffer_attachment_parameteriv: load_fn(
                    &mut loader,
                    c"glGetFramebufferAttachmentParameteriv",
                ),
            })
        }
    }
}

/// Real GLX entrypoints resolved lazily via `dlsym(RTLD_NEXT)`.
#[derive(Clone, Copy)]
pub struct GlxFns {
    pub swap_buffers: Option<unsafe extern "C" fn(dpy: *mut c_void, drawable: *mut c_void)>,
    pub get_proc_address: Option<unsafe extern "C" fn(name: *const u8) -> *const c_void>,
    pub get_proc_address_arb: Option<unsafe extern "C" fn(name: *const u8) -> *const c_void>,
    pub get_current_context: Option<unsafe extern "C" fn() -> *mut c_void>,
    pub get_current_drawable: Option<unsafe extern "C" fn() -> *mut c_void>,
    pub query_drawable: Option<
        unsafe extern "C" fn(dpy: *mut c_void, draw: *mut c_void, attr: i32, value: *mut u32),
    >,
}

impl GlxFns {
    /// Resolves real GLX symbols via `RTLD_NEXT`.
    ///
    /// # Safety
    /// Calls `dlsym(RTLD_NEXT, ...)` in the current process.
    pub unsafe fn resolve_next() -> Self {
        let mut loader = |name: &CStr| unsafe { dlsym_next(name) as *const c_void };
        unsafe {
            Self {
                swap_buffers: load_fn(&mut loader, c"glXSwapBuffers"),
                get_proc_address: load_fn(&mut loader, c"glXGetProcAddress"),
                get_proc_address_arb: load_fn(&mut loader, c"glXGetProcAddressARB"),
                get_current_context: load_fn(&mut loader, c"glXGetCurrentContext"),
                get_current_drawable: load_fn(&mut loader, c"glXGetCurrentDrawable"),
                query_drawable: load_fn(&mut loader, c"glXQueryDrawable"),
            }
        }
    }
}

/// Real EGL entrypoints resolved lazily via `dlsym(RTLD_NEXT)`.
#[derive(Clone, Copy)]
pub struct EglFns {
    pub swap_buffers: Option<unsafe extern "C" fn(dpy: EGLDisplay, surface: EGLSurface) -> EGLBoolean>,
    pub get_proc_address: Option<unsafe extern "C" fn(name: *const c_char) -> *const c_void>,
    pub get_current_context: Option<unsafe extern "C" fn() -> EGLContext>,
    pub query_surface: Option<
        unsafe extern "C" fn(
            dpy: EGLDisplay,
            surface: EGLSurface,
            attr: EGLint,
            value: *mut EGLint,
        ) -> EGLBoolean,
    >,
}

impl EglFns {
    /// Resolves real EGL symbols via `RTLD_NEXT`.
    ///
    /// # Safety
    /// Calls `dlsym(RTLD_NEXT, ...)` in the current process.
    pub unsafe fn resolve_next() -> Self {
        let mut loader = |name: &CStr| unsafe { dlsym_next(name) as *const c_void };
        unsafe {
            Self {
                swap_buffers: load_fn(&mut loader, c"eglSwapBuffers"),
                get_proc_address: load_fn(&mut loader, c"eglGetProcAddress"),
                get_current_context: load_fn(&mut loader, c"eglGetCurrentContext"),
                query_surface: load_fn(&mut loader, c"eglQuerySurface"),
            }
        }
    }
}
