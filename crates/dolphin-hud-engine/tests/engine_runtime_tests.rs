use core::ffi::c_void;
use dolphin_hud_core::{HudConfig, KEY_F12, Keybind, MOD_CTRL};
use dolphin_hud_engine::input::{InputController, X11Driver, X11GrabResult, X11PolledEvent};
use dolphin_hud_engine::opengl::{GlStateGuard, is_gl33_core_compatible};
use dolphin_hud_sys::evdev::{EvdevHub, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_TAB};
use dolphin_hud_sys::ffi::gl::{
    self, GL_ACTIVE_TEXTURE, GL_ARRAY_BUFFER, GL_ARRAY_BUFFER_BINDING, GL_BLEND,
    GL_BLEND_DST_ALPHA, GL_BLEND_DST_RGB, GL_BLEND_EQUATION_ALPHA, GL_BLEND_EQUATION_RGB,
    GL_BLEND_SRC_ALPHA, GL_BLEND_SRC_RGB, GL_CULL_FACE, GL_CURRENT_PROGRAM, GL_DEPTH_TEST,
    GL_ELEMENT_ARRAY_BUFFER, GL_ELEMENT_ARRAY_BUFFER_BINDING, GL_FALSE, GL_FILL,
    GL_FRAMEBUFFER_SRGB, GL_FUNC_ADD, GL_MAJOR_VERSION, GL_MINOR_VERSION, GL_ONE_MINUS_SRC_ALPHA,
    GL_POLYGON_MODE, GL_SAMPLER_BINDING, GL_SCISSOR_BOX, GL_SCISSOR_TEST, GL_SRC_ALPHA,
    GL_STENCIL_TEST, GL_TEXTURE_2D, GL_TEXTURE_BINDING_2D, GL_TEXTURE0, GL_TRUE,
    GL_UNPACK_ALIGNMENT, GL_UNPACK_ROW_LENGTH, GL_VERSION, GL_VERTEX_ARRAY_BINDING, GL_VIEWPORT,
    GLboolean, GLchar, GLenum, GLfloat, GLint, GLintptr, GLsizei, GLsizeiptr, GLubyte, GLuint,
    GlFns,
};
use dolphin_hud_ui::NavKey;
use std::collections::VecDeque;
use std::sync::Mutex;

struct MockX11 {
    root_window: u64,
    pointer_grab_result: X11GrabResult,
    keyboard_grab_result: X11GrabResult,
    last_grab_window: u64,
    pointer_ungrab_count: usize,
    keyboard_ungrab_count: usize,
    events: VecDeque<X11PolledEvent>,
    pointer_state: Option<(i32, i32, u8)>,
    keymap_query_count: usize,
    keymap_bits: [u8; 32],
    keymap_ok: bool,
    pointer_grab_calls: usize,
    keyboard_grab_calls: usize,
    win_size: Option<(i32, i32)>,
    force_cursor_calls: usize,
    restore_cursor_calls: usize,
    last_cursor_window: u64,
}

impl MockX11 {
    fn new(ptr_res: X11GrabResult, kbd_res: X11GrabResult) -> Self {
        Self {
            root_window: 0xDEAD_BEEF,
            pointer_grab_result: ptr_res,
            keyboard_grab_result: kbd_res,
            last_grab_window: 0,
            pointer_ungrab_count: 0,
            keyboard_ungrab_count: 0,
            events: VecDeque::new(),
            pointer_state: None,
            keymap_query_count: 0,
            keymap_bits: [0u8; 32],
            keymap_ok: false,
            pointer_grab_calls: 0,
            keyboard_grab_calls: 0,
            win_size: None,
            force_cursor_calls: 0,
            restore_cursor_calls: 0,
            last_cursor_window: 0,
        }
    }

    fn set_keymap_evdev(&mut self, evdev_code: u16, down: bool) {
        self.keymap_ok = true;
        let kc = (evdev_code as usize) + 8;
        let byte = kc / 8;
        let bit = kc % 8;
        if byte < self.keymap_bits.len() {
            if down {
                self.keymap_bits[byte] |= 1u8 << bit;
            } else {
                self.keymap_bits[byte] &= !(1u8 << bit);
            }
        }
    }
}

impl X11Driver for MockX11 {
    fn fallback_root_window(&mut self) -> u64 {
        self.root_window
    }

    fn grab_pointer(&mut self, window: u64) -> X11GrabResult {
        self.pointer_grab_calls += 1;
        self.last_grab_window = window;
        self.pointer_grab_result
    }

    fn ungrab_pointer(&mut self) {
        self.pointer_ungrab_count += 1;
    }

    fn grab_keyboard(&mut self, window: u64) -> X11GrabResult {
        self.keyboard_grab_calls += 1;
        self.last_grab_window = window;
        self.keyboard_grab_result
    }

    fn ungrab_keyboard(&mut self) {
        self.keyboard_ungrab_count += 1;
    }

    fn query_pointer(&mut self, _window: u64) -> Option<(i32, i32, u8)> {
        self.pointer_state
    }

    fn query_keymap(&mut self, out_bits: &mut [u8; 32]) -> bool {
        self.keymap_query_count += 1;
        if self.keymap_ok {
            *out_bits = self.keymap_bits;
            true
        } else {
            false
        }
    }

    fn poll_events(&mut self, out: &mut [X11PolledEvent]) -> usize {
        let mut n = 0;
        while n < out.len() {
            let Some(ev) = self.events.pop_front() else {
                break;
            };
            out[n] = ev;
            n += 1;
        }
        n
    }

    fn window_size(&mut self, _window: u64) -> Option<(i32, i32)> {
        self.win_size
    }

    fn force_os_cursor_visible(&mut self, window: u64) {
        self.force_cursor_calls += 1;
        self.last_cursor_window = window;
    }

    fn restore_game_cursor(&mut self, window: u64) {
        self.restore_cursor_calls += 1;
        self.last_cursor_window = window;
    }
}

#[test]
fn test_x11_already_grabbed_falls_back_to_keyboard() {
    let mock = MockX11::new(X11GrabResult::AlreadyGrabbed, X11GrabResult::Success);
    let mut ctrl = InputController::with_backends(Some(mock), EvdevHub::empty());
    ctrl.set_x11_grab_enabled(true);
    let mut cfg = HudConfig {
        gui_open: true,
        ..Default::default()
    };

    // Frame 1: pointer grab returns AlreadyGrabbed; Tab key must still deliver NavKey::Tab.
    ctrl.driver_mut().unwrap().events.push_back(X11PolledEvent::KeyPress {
        evdev_code: KEY_TAB,
        mod_mask: 0,
    });
    let (_act, ui1) = ctrl.poll_frame(&mut cfg, [1920.0, 1080.0]);
    assert!(!ctrl.is_pointer_grabbed());
    assert!(ctrl.is_keyboard_fallback_active());
    assert_eq!(ui1.nav_key, Some(NavKey::Tab));
    // EGL+X11 root window fallback was used since target_window == 0.
    assert_eq!(ctrl.driver_mut().unwrap().last_grab_window, 0xDEAD_BEEF);

    // Frame 2: Down key -> NavKey::Down.
    ctrl.driver_mut().unwrap().events.push_back(X11PolledEvent::KeyPress {
        evdev_code: KEY_DOWN,
        mod_mask: 0,
    });
    let (_act, ui2) = ctrl.poll_frame(&mut cfg, [1920.0, 1080.0]);
    assert_eq!(ui2.nav_key, Some(NavKey::Down));

    // Frame 3: Enter key -> NavKey::Enter.
    ctrl.driver_mut().unwrap().events.push_back(X11PolledEvent::KeyPress {
        evdev_code: KEY_ENTER,
        mod_mask: 0,
    });
    let (_act, ui3) = ctrl.poll_frame(&mut cfg, [1920.0, 1080.0]);
    assert_eq!(ui3.nav_key, Some(NavKey::Enter));
}

#[test]
fn test_ungrab_waits_for_mouse_release() {
    let mock = MockX11::new(X11GrabResult::Success, X11GrabResult::Success);
    let mut ctrl = InputController::with_backends(Some(mock), EvdevHub::empty());
    ctrl.set_x11_grab_enabled(true);
    ctrl.set_target_window(0x1234);
    let mut cfg = HudConfig {
        gui_open: true,
        ..Default::default()
    };

    // Frame 1: menu open + left mouse button pressed.
    ctrl.driver_mut().unwrap().events.push_back(X11PolledEvent::ButtonPress {
        button: 1,
        x: 300,
        y: 200,
    });
    let (_act, ui1) = ctrl.poll_frame(&mut cfg, [1920.0, 1080.0]);
    assert!(ctrl.is_pointer_grabbed());
    assert!(ui1.left_down && ui1.left_pressed);
    assert!(!ctrl.is_pending_ungrab());

    // Frame 2: user closes menu while left mouse button is STILL held.
    cfg.gui_open = false;
    let (_act, ui2) = ctrl.poll_frame(&mut cfg, [1920.0, 1080.0]);
    assert!(ui2.left_down);
    assert!(ctrl.is_pending_ungrab());
    assert!(ctrl.is_pointer_grabbed());
    assert_eq!(ctrl.driver_mut().unwrap().pointer_ungrab_count, 0);

    // Frame 3: user releases left mouse button -> grab is finally released cleanly.
    ctrl.driver_mut().unwrap().events.push_back(X11PolledEvent::ButtonRelease {
        button: 1,
        x: 300,
        y: 200,
    });
    let (_act, ui3) = ctrl.poll_frame(&mut cfg, [1920.0, 1080.0]);
    assert!(!ui3.left_down && ui3.left_released);
    assert!(!ctrl.is_pending_ungrab());
    assert!(!ctrl.is_pointer_grabbed());
    assert_eq!(ctrl.driver_mut().unwrap().pointer_ungrab_count, 1);
    assert_eq!(ctrl.driver_mut().unwrap().keyboard_ungrab_count, 1);
}

#[test]
fn test_input_keybind_capture_and_cancel() {
    let mock = MockX11::new(X11GrabResult::Success, X11GrabResult::Success);
    let mut ctrl = InputController::with_backends(Some(mock), EvdevHub::empty());
    let mut cfg = HudConfig {
        gui_open: true,
        ..Default::default()
    };

    // Start capture, press ESC -> cancelled.
    ctrl.set_keybind_capture(true);
    ctrl.driver_mut().unwrap().events.push_back(X11PolledEvent::KeyPress {
        evdev_code: KEY_ESC,
        mod_mask: 0,
    });
    let (act1, _) = ctrl.poll_frame(&mut cfg, [1280.0, 720.0]);
    assert!(act1.cancelled_capture);
    assert!(act1.captured_keybind.is_none());

    // Start capture again, press Ctrl+F12 -> captured.
    ctrl.set_keybind_capture(true);
    ctrl.driver_mut().unwrap().events.push_back(X11PolledEvent::KeyPress {
        evdev_code: KEY_F12,
        mod_mask: MOD_CTRL,
    });
    let (act2, _) = ctrl.poll_frame(&mut cfg, [1280.0, 720.0]);
    assert_eq!(act2.captured_keybind, Some(Keybind::new(MOD_CTRL, KEY_F12)));
}

#[test]
fn test_clear_target_window_prevents_stale_x11_window_grab() {
    let mock = MockX11::new(X11GrabResult::Success, X11GrabResult::Success);
    let mut ctrl = InputController::with_backends(Some(mock), EvdevHub::empty());
    ctrl.set_x11_grab_enabled(true);
    ctrl.set_target_window(0xCAFE);
    // Unrelated window destroy must not clear active window.
    ctrl.clear_target_window_if_matches(0x9999);
    // Matching window destroy clears target_window back to root fallback.
    ctrl.clear_target_window_if_matches(0xCAFE);

    let mut cfg = HudConfig {
        gui_open: true,
        ..Default::default()
    };
    let _ = ctrl.poll_frame(&mut cfg, [1920.0, 1080.0]);
    assert_eq!(ctrl.driver_mut().unwrap().last_grab_window, 0xDEAD_BEEF);
}

#[test]
fn test_x11_keymap_polling_throttled_when_menu_closed() {
    let mock = MockX11::new(X11GrabResult::Success, X11GrabResult::Success);
    let mut ctrl = InputController::with_backends(Some(mock), EvdevHub::empty());
    let mut cfg = HudConfig {
        gui_open: false,
        ..Default::default()
    };

    // Rapid 120fps frames (8ms apart) with menu closed should throttle XQueryKeymap to ~30Hz.
    let base_ns = 1_000_000_000u64;
    for i in 0..4u64 {
        let _ = ctrl.poll_frame_at(&mut cfg, [1920.0, 1080.0], base_ns + i * 8_000_000);
    }
    assert_eq!(ctrl.driver_mut().unwrap().keymap_query_count, 1);

    // After >= 33ms, next frame polls keymap again.
    let _ = ctrl.poll_frame_at(&mut cfg, [1920.0, 1080.0], base_ns + 40_000_000);
    assert_eq!(ctrl.driver_mut().unwrap().keymap_query_count, 2);
}

#[test]
fn test_default_passive_x11_mode_never_grabs_and_supports_mouse_and_keybind_capture() {
    let mock = MockX11::new(X11GrabResult::Success, X11GrabResult::Success);
    let mut ctrl = InputController::with_backends(Some(mock), EvdevHub::empty());
    ctrl.set_target_window(0x1234);
    assert!(!ctrl.is_x11_grab_enabled());

    let mut cfg = HudConfig {
        gui_open: true,
        ..Default::default()
    };

    // Frame 1: mouse click polled via XQueryPointer without ever calling XGrabPointer/XGrabKeyboard.
    ctrl.driver_mut().unwrap().pointer_state = Some((420, 310, 1));
    let (_act, ui) = ctrl.poll_frame(&mut cfg, [1920.0, 1080.0]);
    assert_eq!(ctrl.driver_mut().unwrap().pointer_grab_calls, 0);
    assert_eq!(ctrl.driver_mut().unwrap().keyboard_grab_calls, 0);
    assert!(!ctrl.is_pointer_grabbed());
    assert!(!ctrl.is_keyboard_grabbed());
    assert_eq!(ui.mouse_x, 420.0);
    assert_eq!(ui.mouse_y, 310.0);
    assert!(ui.left_down && ui.left_pressed);

    // Frame 2: passive XQueryKeymap supports keybind capture without keyboard grab.
    ctrl.set_keybind_capture(true);
    ctrl.driver_mut().unwrap().set_keymap_evdev(KEY_F12, true);
    let (act2, _) = ctrl.poll_frame(&mut cfg, [1920.0, 1080.0]);
    assert_eq!(act2.captured_keybind, Some(Keybind::new(0, KEY_F12)));
    assert_eq!(ctrl.driver_mut().unwrap().keyboard_grab_calls, 0);
}

// --- Mock OpenGL state machine for testing GlStateGuard and version gate ---

#[derive(Clone)]
struct MockGlState {
    version_str: &'static [u8],
    major: GLint,
    minor: GLint,
    program: GLuint,
    vao: GLuint,
    vbo: GLuint,
    ebo: GLuint,
    active_texture: GLenum,
    tex_unit0: GLuint,
    tex_unit3: GLuint,
    sampler_unit0: GLuint,
    viewport: [GLint; 4],
    scissor_box: [GLint; 4],
    blend_src_rgb: GLenum,
    blend_dst_rgb: GLenum,
    blend_src_alpha: GLenum,
    blend_dst_alpha: GLenum,
    blend_eq_rgb: GLenum,
    blend_eq_alpha: GLenum,
    blend: bool,
    scissor_test: bool,
    depth_test: bool,
    cull_face: bool,
    stencil_test: bool,
    framebuffer_srgb: bool,
    polygon_mode: GLenum,
    unpack_alignment: GLint,
    unpack_row_length: GLint,
}

impl Default for MockGlState {
    fn default() -> Self {
        Self {
            version_str: b"4.6.0 Mesa 24.2\0",
            major: 4,
            minor: 6,
            program: 42,
            vao: 7,
            vbo: 11,
            ebo: 13,
            active_texture: GL_TEXTURE0 + 3,
            tex_unit0: 100,
            tex_unit3: 300,
            sampler_unit0: 55,
            viewport: [10, 20, 1900, 1040],
            scissor_box: [1, 2, 300, 400],
            blend_src_rgb: 0x0306,
            blend_dst_rgb: 0x0307,
            blend_src_alpha: 0x0300,
            blend_dst_alpha: 0x0301,
            blend_eq_rgb: 0x800A,
            blend_eq_alpha: 0x800B,
            blend: false,
            scissor_test: false,
            depth_test: true,
            cull_face: true,
            stencil_test: true,
            framebuffer_srgb: true,
            polygon_mode: 0x1B01, // GL_LINE
            unpack_alignment: 4,
            unpack_row_length: 128,
        }
    }
}

static MOCK_GL: Mutex<Option<MockGlState>> = Mutex::new(None);

fn with_gl<R>(f: impl FnOnce(&mut MockGlState) -> R) -> R {
    let mut guard = MOCK_GL.lock().unwrap();
    f(guard.as_mut().expect("MOCK_GL initialized"))
}

unsafe extern "C" fn mock_get_integerv(pname: GLenum, data: *mut GLint) {
    with_gl(|st| unsafe {
        match pname {
            GL_MAJOR_VERSION => *data = st.major,
            GL_MINOR_VERSION => *data = st.minor,
            GL_CURRENT_PROGRAM => *data = st.program as GLint,
            GL_VERTEX_ARRAY_BINDING => *data = st.vao as GLint,
            GL_ARRAY_BUFFER_BINDING => *data = st.vbo as GLint,
            GL_ELEMENT_ARRAY_BUFFER_BINDING => *data = st.ebo as GLint,
            GL_ACTIVE_TEXTURE => *data = st.active_texture as GLint,
            GL_TEXTURE_BINDING_2D => {
                *data = if st.active_texture == GL_TEXTURE0 {
                    st.tex_unit0 as GLint
                } else {
                    st.tex_unit3 as GLint
                };
            }
            GL_SAMPLER_BINDING => *data = st.sampler_unit0 as GLint,
            GL_VIEWPORT => core::ptr::copy_nonoverlapping(st.viewport.as_ptr(), data, 4),
            GL_SCISSOR_BOX => core::ptr::copy_nonoverlapping(st.scissor_box.as_ptr(), data, 4),
            GL_BLEND_SRC_RGB => *data = st.blend_src_rgb as GLint,
            GL_BLEND_DST_RGB => *data = st.blend_dst_rgb as GLint,
            GL_BLEND_SRC_ALPHA => *data = st.blend_src_alpha as GLint,
            GL_BLEND_DST_ALPHA => *data = st.blend_dst_alpha as GLint,
            GL_BLEND_EQUATION_RGB => *data = st.blend_eq_rgb as GLint,
            GL_BLEND_EQUATION_ALPHA => *data = st.blend_eq_alpha as GLint,
            GL_POLYGON_MODE => {
                *data = st.polygon_mode as GLint;
                *data.add(1) = st.polygon_mode as GLint;
            }
            GL_UNPACK_ALIGNMENT => *data = st.unpack_alignment,
            GL_UNPACK_ROW_LENGTH => *data = st.unpack_row_length,
            _ => *data = 0,
        }
    });
}

unsafe extern "C" fn mock_is_enabled(cap: GLenum) -> GLboolean {
    with_gl(|st| {
        let b = match cap {
            GL_BLEND => st.blend,
            GL_SCISSOR_TEST => st.scissor_test,
            GL_DEPTH_TEST => st.depth_test,
            GL_CULL_FACE => st.cull_face,
            GL_STENCIL_TEST => st.stencil_test,
            GL_FRAMEBUFFER_SRGB => st.framebuffer_srgb,
            _ => false,
        };
        if b { GL_TRUE } else { GL_FALSE }
    })
}

unsafe extern "C" fn mock_enable(cap: GLenum) {
    with_gl(|st| match cap {
        GL_BLEND => st.blend = true,
        GL_SCISSOR_TEST => st.scissor_test = true,
        GL_DEPTH_TEST => st.depth_test = true,
        GL_CULL_FACE => st.cull_face = true,
        GL_STENCIL_TEST => st.stencil_test = true,
        GL_FRAMEBUFFER_SRGB => st.framebuffer_srgb = true,
        _ => {}
    });
}

unsafe extern "C" fn mock_disable(cap: GLenum) {
    with_gl(|st| match cap {
        GL_BLEND => st.blend = false,
        GL_SCISSOR_TEST => st.scissor_test = false,
        GL_DEPTH_TEST => st.depth_test = false,
        GL_CULL_FACE => st.cull_face = false,
        GL_STENCIL_TEST => st.stencil_test = false,
        GL_FRAMEBUFFER_SRGB => st.framebuffer_srgb = false,
        _ => {}
    });
}

unsafe extern "C" fn mock_get_string(name: GLenum) -> *const GLubyte {
    with_gl(|st| {
        if name == GL_VERSION {
            st.version_str.as_ptr()
        } else {
            core::ptr::null()
        }
    })
}

unsafe extern "C" fn mock_get_error() -> GLenum {
    gl::GL_NO_ERROR
}

unsafe extern "C" fn mock_viewport(x: GLint, y: GLint, w: GLsizei, h: GLsizei) {
    with_gl(|st| st.viewport = [x, y, w, h]);
}

unsafe extern "C" fn mock_scissor(x: GLint, y: GLint, w: GLsizei, h: GLsizei) {
    with_gl(|st| st.scissor_box = [x, y, w, h]);
}

unsafe extern "C" fn mock_blend_func_sep(sr: GLenum, dr: GLenum, sa: GLenum, da: GLenum) {
    with_gl(|st| {
        st.blend_src_rgb = sr;
        st.blend_dst_rgb = dr;
        st.blend_src_alpha = sa;
        st.blend_dst_alpha = da;
    });
}

unsafe extern "C" fn mock_blend_eq_sep(mr: GLenum, ma: GLenum) {
    with_gl(|st| {
        st.blend_eq_rgb = mr;
        st.blend_eq_alpha = ma;
    });
}

unsafe extern "C" fn mock_polygon_mode(_face: GLenum, mode: GLenum) {
    with_gl(|st| st.polygon_mode = mode);
}

unsafe extern "C" fn mock_pixel_storei(pname: GLenum, param: GLint) {
    with_gl(|st| match pname {
        GL_UNPACK_ALIGNMENT => st.unpack_alignment = param,
        GL_UNPACK_ROW_LENGTH => st.unpack_row_length = param,
        _ => {}
    });
}

unsafe extern "C" fn mock_use_program(p: GLuint) {
    with_gl(|st| st.program = p);
}

unsafe extern "C" fn mock_bind_vao(v: GLuint) {
    with_gl(|st| st.vao = v);
}

unsafe extern "C" fn mock_bind_buffer(target: GLenum, b: GLuint) {
    with_gl(|st| match target {
        GL_ARRAY_BUFFER => st.vbo = b,
        GL_ELEMENT_ARRAY_BUFFER => st.ebo = b,
        _ => {}
    });
}

unsafe extern "C" fn mock_active_texture(tex: GLenum) {
    with_gl(|st| st.active_texture = tex);
}

unsafe extern "C" fn mock_bind_texture(target: GLenum, tex: GLuint) {
    with_gl(|st| {
        if target == GL_TEXTURE_2D {
            if st.active_texture == GL_TEXTURE0 {
                st.tex_unit0 = tex;
            } else {
                st.tex_unit3 = tex;
            }
        }
    });
}

unsafe extern "C" fn mock_bind_sampler(unit: GLuint, sampler: GLuint) {
    with_gl(|st| {
        if unit == 0 {
            st.sampler_unit0 = sampler;
        }
    });
}

// Stubs for unused GL entrypoints in GlFns
unsafe extern "C" fn stub_u32_1(_: GLenum) -> GLuint { 0 }
unsafe extern "C" fn stub_shader_src(_: GLuint, _: GLsizei, _: *const *const GLchar, _: *const GLint) {}
unsafe extern "C" fn stub_u32_void(_: GLuint) {}
unsafe extern "C" fn stub_get_iv(_: GLuint, _: GLenum, _: *mut GLint) {}
unsafe extern "C" fn stub_u32_0() -> GLuint { 0 }
unsafe extern "C" fn stub_u32_2(_: GLuint, _: GLuint) {}
unsafe extern "C" fn stub_get_uloc(_: GLuint, _: *const GLchar) -> GLint { -1 }
unsafe extern "C" fn stub_u1i(_: GLint, _: GLint) {}
unsafe extern "C" fn stub_u1f(_: GLint, _: GLfloat) {}
unsafe extern "C" fn stub_u2f(_: GLint, _: GLfloat, _: GLfloat) {}
unsafe extern "C" fn stub_gen(_: GLsizei, _: *mut GLuint) {}
unsafe extern "C" fn stub_del(_: GLsizei, _: *const GLuint) {}
unsafe extern "C" fn stub_buf_data(_: GLenum, _: GLsizeiptr, _: *const c_void, _: GLenum) {}
unsafe extern "C" fn stub_buf_sub(_: GLenum, _: GLintptr, _: GLsizeiptr, _: *const c_void) {}
unsafe extern "C" fn stub_vap(_: GLuint, _: GLint, _: GLenum, _: GLboolean, _: GLsizei, _: *const c_void) {}
unsafe extern "C" fn stub_tex2d(_: GLenum, _: GLint, _: GLint, _: GLsizei, _: GLsizei, _: GLint, _: GLenum, _: GLenum, _: *const c_void) {}
unsafe extern "C" fn stub_texp(_: GLenum, _: GLenum, _: GLint) {}
unsafe extern "C" fn stub_draw_el(_: GLenum, _: GLsizei, _: GLenum, _: *const c_void) {}
unsafe extern "C" fn stub_draw_arr(_: GLenum, _: GLint, _: GLsizei) {}
unsafe extern "C" fn stub_fb_tex(_: GLenum, _: GLenum, _: GLenum, _: GLuint, _: GLint) {}
unsafe extern "C" fn stub_check_fb(_: GLenum) -> GLenum { 0 }
unsafe extern "C" fn stub_read_buf(_: GLenum) {}
unsafe extern "C" fn stub_read_px(_: GLint, _: GLint, _: GLsizei, _: GLsizei, _: GLenum, _: GLenum, _: *mut c_void) {}

fn make_mock_gl_fns() -> GlFns {
    GlFns {
        get_integerv: mock_get_integerv,
        is_enabled: mock_is_enabled,
        enable: mock_enable,
        disable: mock_disable,
        get_string: mock_get_string,
        get_error: mock_get_error,
        viewport: mock_viewport,
        scissor: mock_scissor,
        blend_func_separate: mock_blend_func_sep,
        blend_equation_separate: mock_blend_eq_sep,
        polygon_mode: Some(mock_polygon_mode),
        pixel_storei: mock_pixel_storei,
        create_shader: stub_u32_1,
        shader_source: stub_shader_src,
        compile_shader: stub_u32_void,
        get_shaderiv: stub_get_iv,
        delete_shader: stub_u32_void,
        create_program: stub_u32_0,
        attach_shader: stub_u32_2,
        link_program: stub_u32_void,
        get_programiv: stub_get_iv,
        delete_program: stub_u32_void,
        use_program: mock_use_program,
        get_uniform_location: stub_get_uloc,
        uniform1i: stub_u1i,
        uniform1ui: None,
        uniform1f: stub_u1f,
        uniform2f: stub_u2f,
        gen_vertex_arrays: stub_gen,
        delete_vertex_arrays: stub_del,
        bind_vertex_array: mock_bind_vao,
        gen_buffers: stub_gen,
        delete_buffers: stub_del,
        bind_buffer: mock_bind_buffer,
        buffer_data: stub_buf_data,
        buffer_sub_data: stub_buf_sub,
        enable_vertex_attrib_array: stub_u32_void,
        vertex_attrib_pointer: stub_vap,
        map_buffer: None,
        unmap_buffer: None,
        gen_textures: stub_gen,
        delete_textures: stub_del,
        active_texture: mock_active_texture,
        bind_texture: mock_bind_texture,
        tex_image_2d: stub_tex2d,
        tex_parameteri: stub_texp,
        bind_sampler: Some(mock_bind_sampler),
        draw_elements: stub_draw_el,
        draw_arrays: stub_draw_arr,
        gen_framebuffers: stub_gen,
        delete_framebuffers: stub_del,
        bind_framebuffer: mock_bind_buffer,
        framebuffer_texture_2d: stub_fb_tex,
        check_framebuffer_status: stub_check_fb,
        blit_framebuffer: None,
        read_buffer: stub_read_buf,
        read_pixels: stub_read_px,
        get_framebuffer_attachment_parameteriv: None,
    }
}

#[test]
fn test_gl_state_snapshot_restores_all_bindings() {
    let gl = make_mock_gl_fns();
    let initial = MockGlState::default();
    *MOCK_GL.lock().unwrap() = Some(initial.clone());

    assert!(unsafe { is_gl33_core_compatible(&gl) });

    {
        let _guard = unsafe { GlStateGuard::save(&gl) };

        // Clobber every single binding and capability as HUD rendering does.
        unsafe {
            (gl.use_program)(999);
            (gl.bind_vertex_array)(888);
            (gl.bind_buffer)(GL_ARRAY_BUFFER, 777);
            (gl.bind_buffer)(GL_ELEMENT_ARRAY_BUFFER, 666);
            (gl.active_texture)(GL_TEXTURE0);
            (gl.bind_texture)(GL_TEXTURE_2D, 555);
            (gl.bind_sampler.unwrap())(0, 0);
            (gl.viewport)(0, 0, 1920, 1080);
            (gl.scissor)(0, 0, 1920, 1080);
            (gl.blend_func_separate)(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA, 1, GL_ONE_MINUS_SRC_ALPHA);
            (gl.blend_equation_separate)(GL_FUNC_ADD, GL_FUNC_ADD);
            (gl.enable)(GL_BLEND);
            (gl.enable)(GL_SCISSOR_TEST);
            (gl.disable)(GL_DEPTH_TEST);
            (gl.disable)(GL_CULL_FACE);
            (gl.disable)(GL_STENCIL_TEST);
            (gl.disable)(GL_FRAMEBUFFER_SRGB);
            (gl.polygon_mode.unwrap())(gl::GL_FRONT_AND_BACK, GL_FILL);
            (gl.pixel_storei)(GL_UNPACK_ALIGNMENT, 1);
            (gl.pixel_storei)(GL_UNPACK_ROW_LENGTH, 0);
        }
    }

    // After GlStateGuard::drop, every single binding & capability matches the initial state.
    let restored = MOCK_GL.lock().unwrap().clone().unwrap();
    assert_eq!(restored.program, initial.program);
    assert_eq!(restored.vao, initial.vao);
    assert_eq!(restored.vbo, initial.vbo);
    assert_eq!(restored.ebo, initial.ebo);
    assert_eq!(restored.active_texture, initial.active_texture);
    assert_eq!(restored.tex_unit0, initial.tex_unit0);
    assert_eq!(restored.tex_unit3, initial.tex_unit3);
    assert_eq!(restored.sampler_unit0, initial.sampler_unit0);
    assert_eq!(restored.viewport, initial.viewport);
    assert_eq!(restored.scissor_box, initial.scissor_box);
    assert_eq!(restored.blend_src_rgb, initial.blend_src_rgb);
    assert_eq!(restored.blend_dst_rgb, initial.blend_dst_rgb);
    assert_eq!(restored.blend_src_alpha, initial.blend_src_alpha);
    assert_eq!(restored.blend_dst_alpha, initial.blend_dst_alpha);
    assert_eq!(restored.blend_eq_rgb, initial.blend_eq_rgb);
    assert_eq!(restored.blend_eq_alpha, initial.blend_eq_alpha);
    assert_eq!(restored.blend, initial.blend);
    assert_eq!(restored.scissor_test, initial.scissor_test);
    assert_eq!(restored.depth_test, initial.depth_test);
    assert_eq!(restored.cull_face, initial.cull_face);
    assert_eq!(restored.stencil_test, initial.stencil_test);
    assert_eq!(restored.framebuffer_srgb, initial.framebuffer_srgb);
    assert_eq!(restored.polygon_mode, initial.polygon_mode);
    assert_eq!(restored.unpack_alignment, initial.unpack_alignment);
    assert_eq!(restored.unpack_row_length, initial.unpack_row_length);

    // Also verify GLES and OpenGL < 3.3 are safely rejected for passthrough.
    {
        let mut g = MOCK_GL.lock().unwrap();
        let st = g.as_mut().unwrap();
        st.version_str = b"OpenGL ES 3.2 Mesa\0";
        st.major = 3;
        st.minor = 2;
    }
    assert!(!unsafe { is_gl33_core_compatible(&gl) });

    {
        let mut g = MOCK_GL.lock().unwrap();
        let st = g.as_mut().unwrap();
        st.version_str = b"3.0 Mesa 24.2\0";
        st.major = 3;
        st.minor = 0;
    }
    assert!(!unsafe { is_gl33_core_compatible(&gl) });
}

static INTERPOSER_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn test_input_controller_consumes_interposed_events_when_interposer_active() {
    use dolphin_hud_engine::input_filter::{
        InterposedEvent, mark_interposer_seen_game, push_event, reset_on_shutdown,
    };
    use dolphin_hud_sys::evdev::KEY_DOWN;

    let _guard = INTERPOSER_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_on_shutdown();
    mark_interposer_seen_game();

    let mock = MockX11::new(X11GrabResult::Success, X11GrabResult::Success);
    let mut ctrl = InputController::with_backends(Some(mock), EvdevHub::empty());
    assert!(ctrl.is_interposer_active());

    let mut cfg = HudConfig {
        gui_open: true,
        ..Default::default()
    };
    ctrl.sync_blocking_state(true);

    push_event(InterposedEvent::Motion { x: 640, y: 360 });
    push_event(InterposedEvent::ButtonPress {
        button: 1,
        x: 640,
        y: 360,
        has_pos: true,
    });
    push_event(InterposedEvent::Scroll { delta_y: 1.0 });
    push_event(InterposedEvent::KeyPress {
        evdev_code: KEY_DOWN,
        mod_mask: 0,
    });

    let (_act, ui) = ctrl.poll_frame(&mut cfg, [1920.0, 1080.0]);
    assert_eq!(ui.mouse_x, 640.0);
    assert_eq!(ui.mouse_y, 360.0);
    assert!(ui.left_down && ui.left_pressed);
    assert_eq!(ui.scroll_y, 1.0);
    assert_eq!(ui.nav_key, Some(NavKey::Down));
    // Must never trigger XGrabPointer/XGrabKeyboard
    assert_eq!(ctrl.driver_mut().unwrap().pointer_grab_calls, 0);
    assert_eq!(ctrl.driver_mut().unwrap().keyboard_grab_calls, 0);

    ctrl.sync_blocking_state(false);
    reset_on_shutdown();
}

#[test]
fn test_x11_query_pointer_overrides_interposed_subwindow_and_raw_motion() {
    use dolphin_hud_engine::input_filter::{
        InterposedEvent, mark_interposer_seen_game, push_event, reset_on_shutdown,
    };

    let _guard = INTERPOSER_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_on_shutdown();
    mark_interposer_seen_game();

    let mut mock = MockX11::new(X11GrabResult::Success, X11GrabResult::Success);
    mock.pointer_state = Some((500, 320, 0));
    let mut ctrl = InputController::with_backends(Some(mock), EvdevHub::empty());
    ctrl.set_target_window(0x1234);

    let mut cfg = HudConfig {
        gui_open: true,
        ..Default::default()
    };
    ctrl.sync_blocking_state(true);

    // Interposed child-window Motion + unscaled XI2 RelMotion must NOT pull cursor away from XQueryPointer.
    push_event(InterposedEvent::Motion { x: 12, y: 18 });
    push_event(InterposedEvent::RelMotion { dx: 95.0, dy: -60.0 });
    push_event(InterposedEvent::ButtonPress {
        button: 1,
        x: 12,
        y: 18,
        has_pos: true,
    });

    let (_act, ui) = ctrl.poll_frame(&mut cfg, [1920.0, 1080.0]);
    assert_eq!(ui.mouse_x, 500.0);
    assert_eq!(ui.mouse_y, 320.0);
    assert!(ui.left_down && ui.left_pressed);
    assert_eq!(ctrl.driver_mut().unwrap().force_cursor_calls, 1);
    assert_eq!(ctrl.driver_mut().unwrap().last_cursor_window, 0x1234);

    ctrl.sync_blocking_state(false);
    assert_eq!(ctrl.driver_mut().unwrap().restore_cursor_calls, 1);
    reset_on_shutdown();
}

#[test]
fn test_x11_hidpi_window_size_scales_pointer_to_swapchain_viewport() {
    let mut mock = MockX11::new(X11GrabResult::Success, X11GrabResult::Success);
    mock.pointer_state = Some((480, 270, 0));
    mock.win_size = Some((960, 540)); // e.g. 200% logical window size for 1920x1080 swapchain
    let mut ctrl = InputController::with_backends(Some(mock), EvdevHub::empty());
    ctrl.set_target_window(0x4321);
    let mut cfg = HudConfig {
        gui_open: true,
        ..Default::default()
    };

    let (_act, ui) = ctrl.poll_frame(&mut cfg, [1920.0, 1080.0]);
    assert_eq!(ui.mouse_x, 960.0);
    assert_eq!(ui.mouse_y, 540.0);
}

#[test]
fn test_input_controller_wayland_interposed_hotkey_toggles_menu_when_closed() {
    use dolphin_hud_engine::input_filter::{
        InterposedEvent, mark_interposer_seen_game, push_event, reset_on_shutdown,
    };

    let _guard = INTERPOSER_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_on_shutdown();
    mark_interposer_seen_game();

    let mut ctrl = InputController::<MockX11>::with_backends(None, EvdevHub::empty());
    let mut cfg = HudConfig {
        gui_open: false,
        ..Default::default()
    };

    push_event(InterposedEvent::KeyPress {
        evdev_code: KEY_F12,
        mod_mask: 0,
    });
    let (act, _ui) = ctrl.poll_frame(&mut cfg, [1920.0, 1080.0]);
    assert!(act.toggle_menu);

    reset_on_shutdown();
}
