use crate::input_filter::{self, InterposedEvent};
use core::ffi::{c_int, c_void};
use core::ptr;
use dolphin_hud_core::math::clamp_f32;
use dolphin_hud_core::{HudConfig, KEY_ESC, Keybind, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_SUPER};
use dolphin_hud_sys::evdev::{
    self, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, EV_KEY, EV_REL, EvdevEvent, EvdevHub, KEY_DOWN,
    KEY_ENTER, KEY_LEFT, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_RIGHT, KEY_RIGHTALT,
    KEY_RIGHTCTRL, KEY_RIGHTSHIFT, KEY_SPACE, KEY_TAB, KEY_UP, REL_WHEEL, REL_X, REL_Y,
};
use dolphin_hud_sys::ffi::x11::{
    self, BUTTON1_MASK, BUTTON2_MASK, BUTTON3_MASK, NO_EXPOSE, X11Api, XC_LEFT_PTR, XEvent,
    XWindowAttributes,
};
use dolphin_hud_sys::os;
use dolphin_hud_ui::{NavKey, UiInputFrame};

const KEY_LEFTMETA: u16 = 125;
const KEY_RIGHTMETA: u16 = 126;
/// Minimum interval between synchronous `XQueryKeymap` round-trips when the in-game menu is closed
/// (~30 Hz), avoiding 60–240 Hz XWayland round-trip stalls inside `vkQueuePresentKHR`.
const KEYMAP_POLL_INTERVAL_NS: u64 = 33_000_000;
/// Maximum X11 windows whose cursor is overridden while the menu is open (target + ancestors +
/// children + cross-process Wine `clip_window`/grab windows).
const MAX_CURSOR_OVERRIDE_WINDOWS: usize = 32;

/// Non-fatal X11 error handler used only during scoped cross-window cursor override/restore calls
/// so concurrently destroyed windows or freed game Cursor XIDs can never abort the host process.
unsafe extern "C" fn ignore_x11_error(_dpy: *mut x11::Display, _err: *mut c_void) -> c_int {
    0
}

/// Edge-triggered high-level actions produced by [`InputController::poll_frame`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputActions {
    pub toggle_menu: bool,
    pub toggle_hud: bool,
    pub take_screenshot: bool,
    pub toggle_record: bool,
    pub captured_keybind: Option<Keybind>,
    pub cancelled_capture: bool,
}

/// Abstraction over X11 pointer/keymap polling and native OS cursor visibility so
/// [`InputController`] can be driven both by live `dlopen("libX11.so.6")` and deterministic tests.
pub trait X11Driver {
    fn fallback_root_window(&mut self) -> u64;
    fn query_pointer(&mut self, window: u64) -> Option<(i32, i32, u8)>;
    fn query_keymap(&mut self, out_bits: &mut [u8; 32]) -> bool;
    fn window_size(&mut self, _window: u64) -> Option<(i32, i32)> {
        None
    }
    fn force_os_cursor_visible(&mut self, _window: u64) {}
    fn restore_game_cursor(&mut self, _window: u64) {}
}

/// Live X11/XWayland driver using lazy `dlopen("libX11.so.6")` (+ optional `libXcursor.so.1`,
/// `libXfixes.so.3`, `libXi.so.6`) with zero `DT_NEEDED` dependencies.
pub struct LiveX11Driver {
    api: X11Api,
    display: *mut x11::Display,
    root: x11::Window,
    arrow_cursor: x11::Cursor,
    overridden_cursor_windows: [u64; MAX_CURSOR_OVERRIDE_WINDOWS],
    overridden_cursor_count: usize,
}

// SAFETY: Access is serialized inside `RuntimeHub`'s `FutexMutex`.
unsafe impl Send for LiveX11Driver {}

impl LiveX11Driver {
    /// Lazily loads `libX11.so.6` and opens the default `$DISPLAY` connection if available.
    pub fn try_open() -> Option<Self> {
        let _disp_env = os::get_env(b"DISPLAY")?;
        let api = unsafe { X11Api::load() }?;
        let display = unsafe { (api.open_display)(ptr::null()) };
        if display.is_null() {
            return None;
        }
        input_filter::register_hud_x11_display(display as usize);
        let root = unsafe { (api.default_root_window)(display) };
        // Prefer the real OS theme cursor (`libXcursor` `"left_ptr"`) with `XC_LEFT_PTR` fallback.
        let mut arrow_cursor = api
            .xcursor_library_load_cursor
            .map(|f| unsafe { f(display, c"left_ptr".as_ptr()) })
            .unwrap_or(0);
        if arrow_cursor == 0 {
            arrow_cursor = unsafe { (api.create_font_cursor)(display, XC_LEFT_PTR) };
        }
        Some(Self {
            api,
            display,
            root,
            arrow_cursor,
            overridden_cursor_windows: [0; MAX_CURSOR_OVERRIDE_WINDOWS],
            overridden_cursor_count: 0,
        })
    }

    #[inline]
    pub fn has_xinput2(&self) -> bool {
        self.api.has_xinput2()
    }

    fn push_override_window(&mut self, w: u64) {
        if w == 0 || w == self.root || self.overridden_cursor_count >= MAX_CURSOR_OVERRIDE_WINDOWS {
            return;
        }
        for &existing in &self.overridden_cursor_windows[..self.overridden_cursor_count] {
            if existing == w {
                return;
            }
        }
        self.overridden_cursor_windows[self.overridden_cursor_count] = w;
        self.overridden_cursor_count += 1;
    }

    /// Sends a harmless `NoExpose` event to the active `XGrabPointer` `grab_window`/`confine_to`
    /// window so Wine's `explorer.exe /desktop` event loop wakes up immediately and executes
    /// pending `XUngrabPointer` or `XGrabPointer` restoration without waiting for mouse motion.
    fn wake_grab_owners(&mut self) {
        let (grab_w, confine_w) = input_filter::active_grab_wake_windows();
        let mut ev = XEvent::default();
        ev.type_ = NO_EXPOSE;
        ev.xkey.display = self.display;
        if grab_w != 0 && grab_w != self.root {
            ev.xkey.window = grab_w;
            unsafe {
                let _ = (self.api.send_event)(self.display, grab_w, 0, 0, &mut ev);
            }
        }
        if confine_w != 0 && confine_w != grab_w && confine_w != self.root {
            ev.xkey.window = confine_w;
            unsafe {
                let _ = (self.api.send_event)(self.display, confine_w, 0, 0, &mut ev);
            }
        }
    }
}

impl Drop for LiveX11Driver {
    fn drop(&mut self) {
        if !self.display.is_null() {
            if self.overridden_cursor_count > 0 {
                self.restore_game_cursor(0);
            }
            if self.arrow_cursor != 0 {
                unsafe {
                    let _ = (self.api.free_cursor)(self.display, self.arrow_cursor);
                }
                self.arrow_cursor = 0;
            }
            input_filter::register_hud_x11_display(0);
            unsafe {
                let _ = (self.api.close_display)(self.display);
            }
            self.display = ptr::null_mut();
        }
    }
}

#[inline]
fn x11_buttons_from_state(state: u32) -> u8 {
    let mut mask = 0u8;
    if (state & BUTTON1_MASK) != 0 {
        mask |= 1 << 0;
    }
    if (state & BUTTON3_MASK) != 0 {
        mask |= 1 << 1;
    }
    if (state & BUTTON2_MASK) != 0 {
        mask |= 1 << 2;
    }
    mask
}

impl X11Driver for LiveX11Driver {
    fn fallback_root_window(&mut self) -> u64 {
        self.root
    }

    fn query_pointer(&mut self, window: u64) -> Option<(i32, i32, u8)> {
        let mut root_ret = 0;
        let mut child_ret = 0;
        let mut root_x = 0;
        let mut root_y = 0;
        let mut win_x = 0;
        let mut win_y = 0;
        let mut mask = 0u32;
        let ok = unsafe {
            (self.api.query_pointer)(
                self.display,
                window,
                &mut root_ret,
                &mut child_ret,
                &mut root_x,
                &mut root_y,
                &mut win_x,
                &mut win_y,
                &mut mask,
            )
        };
        if ok == 0 {
            return None;
        }
        Some((win_x, win_y, x11_buttons_from_state(mask)))
    }

    fn query_keymap(&mut self, out_bits: &mut [u8; 32]) -> bool {
        out_bits.fill(0);
        unsafe { (self.api.query_keymap)(self.display, out_bits.as_mut_ptr()) };
        true
    }

    fn window_size(&mut self, window: u64) -> Option<(i32, i32)> {
        if window == 0 || self.display.is_null() {
            return None;
        }
        let mut attrs = unsafe { core::mem::zeroed::<XWindowAttributes>() };
        let ok = unsafe { (self.api.get_window_attributes)(self.display, window, &mut attrs) };
        if ok != 0 && attrs.width > 0 && attrs.height > 0 {
            Some((attrs.width, attrs.height))
        } else {
            None
        }
    }

    fn force_os_cursor_visible(&mut self, window: u64) {
        if self.display.is_null() || self.arrow_cursor == 0 {
            return;
        }
        let prev_err = unsafe { (self.api.set_error_handler)(Some(ignore_x11_error)) };

        // 1. Collect `window` + its ancestor chain up to `root`, plus direct children.
        let mut cur = window;
        let mut hops = 0usize;
        while cur != 0 && cur != self.root && hops < 8 {
            self.push_override_window(cur);
            let mut root_ret = 0;
            let mut parent_ret = 0;
            let mut children: *mut x11::Window = ptr::null_mut();
            let mut nchildren = 0u32;
            let ok = unsafe {
                (self.api.query_tree)(
                    self.display,
                    cur,
                    &mut root_ret,
                    &mut parent_ret,
                    &mut children,
                    &mut nchildren,
                )
            };
            if ok != 0 && !children.is_null() && hops == 0 {
                let n = (nchildren as usize).min(8);
                for i in 0..n {
                    let child = unsafe { *children.add(i) };
                    self.push_override_window(child);
                }
            }
            if !children.is_null() {
                unsafe {
                    let _ = (self.api.free)(children.cast());
                }
            }
            if ok == 0 || parent_ret == 0 || parent_ret == root_ret || parent_ret == cur {
                break;
            }
            cur = parent_ret;
            hops += 1;
        }

        // 2. Collect all cross-process & local tracked grab/cursor windows (Wine `clip_window`,
        //    `whole_window`, etc. published via `SharedBlockPage` and `FILTER_STATE`).
        let mut shared_wins = [0u64; MAX_CURSOR_OVERRIDE_WINDOWS];
        let shared_n = input_filter::collect_cursor_override_windows(&mut shared_wins);
        for &w in &shared_wins[..shared_n] {
            self.push_override_window(w);
        }

        // 3. Safety net: query the exact top-level child of `root` currently under the pointer
        //    so even a pre-existing Wine `clip_window` mapped before HUD init gets `arrow_cursor`.
        if self.root != 0 {
            let mut root_ret = 0;
            let mut child_ret = 0;
            let mut rx = 0;
            let mut ry = 0;
            let mut wx = 0;
            let mut wy = 0;
            let mut mask = 0u32;
            let ok = unsafe {
                (self.api.query_pointer)(
                    self.display,
                    self.root,
                    &mut root_ret,
                    &mut child_ret,
                    &mut rx,
                    &mut ry,
                    &mut wx,
                    &mut wy,
                    &mut mask,
                )
            };
            if ok != 0 && child_ret != 0 {
                self.push_override_window(child_ret);
            }
        }

        // 4. Apply the native OS arrow cursor to every collected window and ensure XFixes isn't
        //    hiding the cursor, then wake grab-owning Wine threads so `XUngrabPointer` runs now.
        for i in 0..self.overridden_cursor_count {
            let w = self.overridden_cursor_windows[i];
            if w != 0 {
                unsafe {
                    let _ = (self.api.define_cursor)(self.display, w, self.arrow_cursor);
                    if let Some(show_cursor) = self.api.xfixes_show_cursor {
                        show_cursor(self.display, w);
                    }
                }
            }
        }
        if self.root != 0
            && let Some(show_cursor) = self.api.xfixes_show_cursor
        {
            unsafe { show_cursor(self.display, self.root) };
        }
        self.wake_grab_owners();

        unsafe {
            let _ = (self.api.sync)(self.display, 0);
            let _ = (self.api.set_error_handler)(prev_err);
        }
    }

    fn restore_game_cursor(&mut self, _window: u64) {
        if self.display.is_null() {
            self.overridden_cursor_count = 0;
            return;
        }
        let prev_err = unsafe { (self.api.set_error_handler)(Some(ignore_x11_error)) };

        for i in 0..self.overridden_cursor_count {
            let w = self.overridden_cursor_windows[i];
            if w == 0 {
                continue;
            }
            match input_filter::saved_cursor_for_window(w) {
                Some(cur) if cur != 0 => unsafe {
                    let _ = (self.api.define_cursor)(self.display, w, cur);
                },
                _ => unsafe {
                    let _ = (self.api.undefine_cursor)(self.display, w);
                },
            }
        }
        self.overridden_cursor_count = 0;
        self.wake_grab_owners();

        unsafe {
            let _ = (self.api.sync)(self.display, 0);
            let _ = (self.api.set_error_handler)(prev_err);
        }
    }
}

#[inline]
fn is_modifier_evdev(code: u16) -> bool {
    matches!(
        code,
        KEY_LEFTCTRL
            | KEY_RIGHTCTRL
            | KEY_LEFTSHIFT
            | KEY_RIGHTSHIFT
            | KEY_LEFTALT
            | KEY_RIGHTALT
            | KEY_LEFTMETA
            | KEY_RIGHTMETA
    )
}

#[inline]
fn modifier_bit_for_evdev(code: u16) -> u8 {
    match code {
        KEY_LEFTCTRL | KEY_RIGHTCTRL => MOD_CTRL,
        KEY_LEFTSHIFT | KEY_RIGHTSHIFT => MOD_SHIFT,
        KEY_LEFTALT | KEY_RIGHTALT => MOD_ALT,
        KEY_LEFTMETA | KEY_RIGHTMETA => MOD_SUPER,
        _ => 0,
    }
}

#[inline]
fn evdev_to_nav_key(code: u16) -> Option<NavKey> {
    match code {
        KEY_TAB => Some(NavKey::Tab),
        KEY_UP => Some(NavKey::Up),
        KEY_DOWN => Some(NavKey::Down),
        KEY_LEFT => Some(NavKey::Left),
        KEY_RIGHT => Some(NavKey::Right),
        KEY_ENTER | KEY_SPACE => Some(NavKey::Enter),
        KEY_ESC => Some(NavKey::Esc),
        _ => None,
    }
}

#[inline]
fn x11_keymap_has_evdev(bits: &[u8; 32], evdev_code: u16) -> bool {
    if evdev_code == 0 {
        return false;
    }
    let kc = (evdev_code as usize) + 8;
    let byte = kc / 8;
    let bit = kc % 8;
    byte < bits.len() && (bits[byte] & (1u8 << bit)) != 0
}

#[inline]
fn x11_keymap_mod_mask(bits: &[u8; 32]) -> u8 {
    let mut m = 0u8;
    if x11_keymap_has_evdev(bits, KEY_LEFTCTRL) || x11_keymap_has_evdev(bits, KEY_RIGHTCTRL) {
        m |= MOD_CTRL;
    }
    if x11_keymap_has_evdev(bits, KEY_LEFTSHIFT) || x11_keymap_has_evdev(bits, KEY_RIGHTSHIFT) {
        m |= MOD_SHIFT;
    }
    if x11_keymap_has_evdev(bits, KEY_LEFTALT) || x11_keymap_has_evdev(bits, KEY_RIGHTALT) {
        m |= MOD_ALT;
    }
    if x11_keymap_has_evdev(bits, KEY_LEFTMETA) || x11_keymap_has_evdev(bits, KEY_RIGHTMETA) {
        m |= MOD_SUPER;
    }
    m
}

/// In-process input controller driven by the ELF X11/Wayland interposer (`input_filter`),
/// authoritative X11 `XQueryPointer`/`XQueryKeymap` polling (zero focus-stealing grabs), and raw
/// Linux `evdev` fallback for pure Wayland without `LD_PRELOAD`.
pub struct InputController<X: X11Driver = LiveX11Driver> {
    x11: Option<X>,
    target_window: u64,
    evdev: EvdevHub,
    mouse_x: f32,
    mouse_y: f32,
    mouse_buttons_mask: u8,
    prev_left_down: bool,
    mod_mask: u8,
    capturing_keybind: bool,
    prev_hotkey_down: [bool; 4],
    prev_keymap: [u8; 32],
    last_keymap_poll_ns: u64,
    cursor_forced_visible: bool,
    last_cursor_windows_gen: u32,
}

impl InputController<LiveX11Driver> {
    /// Creates a live controller lazily probing `libX11.so.6` and `/dev/input/event*`.
    pub fn init_live() -> Self {
        let x11 = LiveX11Driver::try_open();
        let evdev = EvdevHub::scan_open();
        Self::with_backends(x11, evdev)
    }
}

impl<X: X11Driver> InputController<X> {
    /// Creates an `InputController` with explicit backends (used by tests & live init).
    pub fn with_backends(x11: Option<X>, evdev: EvdevHub) -> Self {
        Self {
            x11,
            target_window: 0,
            evdev,
            mouse_x: 120.0,
            mouse_y: 120.0,
            mouse_buttons_mask: 0,
            prev_left_down: false,
            mod_mask: 0,
            capturing_keybind: false,
            prev_hotkey_down: [false; 4],
            prev_keymap: [0u8; 32],
            last_keymap_poll_ns: 0,
            cursor_forced_visible: false,
            last_cursor_windows_gen: 0,
        }
    }

    /// Returns `true` when the ELF X11/Wayland interposer (`LD_PRELOAD`) has intercepted game
    /// input in this process (full OptiScaler-style input isolation active).
    #[inline]
    pub fn is_interposer_active(&self) -> bool {
        input_filter::is_interposer_active()
    }

    /// Synchronizes the ELF input interposer blocking policy with `gui_open`, snapshotting
    /// currently held X11 keys/buttons and cursor position on open for owed-release symmetry,
    /// and forcing the native OS arrow cursor visible across all game & Wine `clip_window`s.
    pub fn sync_blocking_state(&mut self, gui_open: bool) {
        if gui_open {
            let mut km = [0u8; 32];
            let mut has_km = false;
            let mut cursor_snap = None;
            let win = self.resolve_target_window().unwrap_or(0);
            if let Some(drv) = self.x11.as_mut() {
                has_km = drv.query_keymap(&mut km);
                if win != 0
                    && let Some((wx, wy, btn_mask)) = drv.query_pointer(win)
                {
                    cursor_snap = Some((wx, wy, wx, wy, btn_mask));
                }
            }
            input_filter::set_menu_blocking(true, has_km.then_some(&km), cursor_snap);
            if let Some(drv) = self.x11.as_mut() {
                drv.force_os_cursor_visible(win);
                self.cursor_forced_visible = true;
                self.last_cursor_windows_gen = input_filter::cursor_windows_generation();
            }
        } else {
            input_filter::set_menu_blocking(false, None, None);
            if self.cursor_forced_visible {
                let win = self.target_window;
                if let Some(drv) = self.x11.as_mut() {
                    drv.restore_game_cursor(win);
                }
                self.cursor_forced_visible = false;
            }
        }
    }

    #[inline]
    pub fn set_target_window(&mut self, window: u64) {
        self.target_window = window;
    }

    /// Clears `target_window` if `window` matches the destroyed X11 surface so future
    /// `XQueryPointer` / cursor calls never target a stale Window ID.
    pub fn clear_target_window_if_matches(&mut self, window: u64) {
        if window != 0 && self.target_window == window {
            if self.cursor_forced_visible {
                if let Some(drv) = self.x11.as_mut() {
                    drv.restore_game_cursor(window);
                }
                self.cursor_forced_visible = false;
            }
            self.target_window = 0;
        }
    }

    #[inline]
    pub fn set_keybind_capture(&mut self, active: bool) {
        self.capturing_keybind = active;
    }

    #[inline]
    pub fn driver_mut(&mut self) -> Option<&mut X> {
        self.x11.as_mut()
    }

    fn resolve_target_window(&mut self) -> Option<u64> {
        let drv = self.x11.as_mut()?;
        if self.target_window != 0 {
            Some(self.target_window)
        } else {
            let root = drv.fallback_root_window();
            (root != 0).then_some(root)
        }
    }

    fn handle_key_press(
        &mut self,
        cfg: &HudConfig,
        code: u16,
        mod_mask: u8,
        actions: &mut InputActions,
        ui_nav: &mut Option<NavKey>,
    ) {
        if code == 0 {
            return;
        }
        if self.capturing_keybind {
            if code == KEY_ESC {
                actions.cancelled_capture = true;
                self.capturing_keybind = false;
            } else if !is_modifier_evdev(code) {
                actions.captured_keybind = Some(Keybind::new(mod_mask, code));
                self.capturing_keybind = false;
            }
            return;
        }

        if cfg.key_toggle_menu.matches(mod_mask, code) {
            actions.toggle_menu = true;
            return;
        }
        if cfg.key_toggle_hud.matches(mod_mask, code) {
            actions.toggle_hud = true;
            return;
        }
        if cfg.key_screenshot.matches(mod_mask, code) {
            actions.take_screenshot = true;
            return;
        }
        if cfg.key_record.matches(mod_mask, code) {
            actions.toggle_record = true;
            return;
        }

        if cfg.gui_open && ui_nav.is_none() {
            *ui_nav = evdev_to_nav_key(code);
        }
    }

    /// Polls X11/interposer/evdev input for one frame using the live monotonic clock.
    pub fn poll_frame(
        &mut self,
        cfg: &mut HudConfig,
        viewport: [f32; 2],
    ) -> (InputActions, UiInputFrame) {
        self.poll_frame_at(cfg, viewport, os::monotonic_ns())
    }

    /// Polls X11/interposer/evdev input for one frame at monotonic timestamp `now_ns`, keeps
    /// cross-process blocking & native OS cursor overrides synchronized, and returns
    /// `(InputActions, UiInputFrame)`.
    pub fn poll_frame_at(
        &mut self,
        cfg: &mut HudConfig,
        viewport: [f32; 2],
        now_ns: u64,
    ) -> (InputActions, UiInputFrame) {
        let mut actions = InputActions::default();
        let mut ui = UiInputFrame {
            mouse_x: self.mouse_x,
            mouse_y: self.mouse_y,
            ..Default::default()
        };

        // 0. Drain events captured directly by the ELF X11/Wayland input interposer (if active).
        let mut interposed = [InterposedEvent::None; 64];
        let interposed_count = input_filter::drain_events(&mut interposed);
        let mut had_interposed_btn = false;
        let mut had_interposed_key = false;
        for &ev in &interposed[..interposed_count] {
            match ev {
                InterposedEvent::None | InterposedEvent::FocusChanged { .. } => {}
                InterposedEvent::KeyPress {
                    evdev_code,
                    mod_mask,
                } => {
                    had_interposed_key = true;
                    self.mod_mask = mod_mask;
                    self.handle_key_press(cfg, evdev_code, mod_mask, &mut actions, &mut ui.nav_key);
                }
                InterposedEvent::KeyRelease {
                    evdev_code,
                    mod_mask,
                } => {
                    had_interposed_key = true;
                    self.mod_mask = mod_mask;
                    let bit = modifier_bit_for_evdev(evdev_code);
                    self.mod_mask &= !bit;
                }
                InterposedEvent::ButtonPress {
                    button,
                    x,
                    y,
                    has_pos,
                } => {
                    had_interposed_btn = true;
                    if has_pos {
                        self.mouse_x = clamp_f32(x as f32, 0.0, viewport[0].max(1.0));
                        self.mouse_y = clamp_f32(y as f32, 0.0, viewport[1].max(1.0));
                    }
                    match button {
                        1 => self.mouse_buttons_mask |= 1 << 0,
                        3 => self.mouse_buttons_mask |= 1 << 1,
                        2 => self.mouse_buttons_mask |= 1 << 2,
                        _ => {}
                    }
                }
                InterposedEvent::ButtonRelease {
                    button,
                    x,
                    y,
                    has_pos,
                } => {
                    had_interposed_btn = true;
                    if has_pos {
                        self.mouse_x = clamp_f32(x as f32, 0.0, viewport[0].max(1.0));
                        self.mouse_y = clamp_f32(y as f32, 0.0, viewport[1].max(1.0));
                    }
                    match button {
                        1 => self.mouse_buttons_mask &= !(1 << 0),
                        3 => self.mouse_buttons_mask &= !(1 << 1),
                        2 => self.mouse_buttons_mask &= !(1 << 2),
                        _ => {}
                    }
                }
                InterposedEvent::Motion { x, y } => {
                    self.mouse_x = clamp_f32(x as f32, 0.0, viewport[0].max(1.0));
                    self.mouse_y = clamp_f32(y as f32, 0.0, viewport[1].max(1.0));
                }
                InterposedEvent::RelMotion { dx, dy } => {
                    self.mouse_x = clamp_f32(self.mouse_x + dx, 0.0, viewport[0].max(1.0));
                    self.mouse_y = clamp_f32(self.mouse_y + dy, 0.0, viewport[1].max(1.0));
                }
                InterposedEvent::Scroll { delta_y } => {
                    ui.scroll_y += delta_y;
                }
            }
        }

        // 1. Poll authoritative X11 pointer coordinates & keymap if an X11 driver is present.
        let mut x11_polled_ptr = None;
        let mut x11_win_size = None;
        let mut x11_keymap = [0u8; 32];
        let mut has_keymap = false;

        let should_poll_keymap = cfg.gui_open
            || self.last_keymap_poll_ns == 0
            || now_ns.saturating_sub(self.last_keymap_poll_ns) >= KEYMAP_POLL_INTERVAL_NS;

        if self.x11.is_some() {
            let win = self.resolve_target_window().unwrap_or(0);
            if let Some(drv) = self.x11.as_mut() {
                if win != 0 && cfg.gui_open {
                    x11_polled_ptr = drv.query_pointer(win);
                    x11_win_size = drv.window_size(win);
                }
                if should_poll_keymap {
                    has_keymap = drv.query_keymap(&mut x11_keymap);
                    self.last_keymap_poll_ns = now_ns;
                }
                // If a peer process (e.g. Wine `explorer.exe`) mapped or updated a `clip_window`
                // while the menu is open, immediately re-apply the native OS arrow cursor to it.
                if cfg.gui_open {
                    let cur_gen = input_filter::cursor_windows_generation();
                    if !self.cursor_forced_visible || cur_gen != self.last_cursor_windows_gen {
                        drv.force_os_cursor_visible(win);
                        self.cursor_forced_visible = true;
                        self.last_cursor_windows_gen = cur_gen;
                    }
                }
            }
        }

        if let Some((px, py, btn_mask)) = x11_polled_ptr {
            // On X11/XWayland, `XQueryPointer(target_window)` is the single authoritative cursor
            // position in target-window coordinates (1:1 with the native OS cursor). When the X11
            // window dimensions differ from the Vulkan swapchain viewport (e.g. HiDPI fractional
            // scaling), scale cleanly into swapchain pixel space.
            let (sx, sy) = match x11_win_size {
                Some((ww, wh)) if ww > 0 && wh > 0 => (
                    (px as f32) * (viewport[0] / (ww as f32)),
                    (py as f32) * (viewport[1] / (wh as f32)),
                ),
                _ => (px as f32, py as f32),
            };
            self.mouse_x = clamp_f32(sx, 0.0, viewport[0].max(1.0));
            self.mouse_y = clamp_f32(sy, 0.0, viewport[1].max(1.0));
            if !had_interposed_btn {
                self.mouse_buttons_mask = btn_mask;
            }
        }

        // X11 keymap polling detects global hotkeys when menu is closed and drives keyboard
        // navigation / keybind capture cleanly without ever grabbing the keyboard.
        if has_keymap && !had_interposed_key {
            let km_mods = x11_keymap_mod_mask(&x11_keymap);
            if self.capturing_keybind {
                for code in 1u16..=247u16 {
                    if is_modifier_evdev(code) {
                        continue;
                    }
                    let down = x11_keymap_has_evdev(&x11_keymap, code);
                    let was_down = x11_keymap_has_evdev(&self.prev_keymap, code);
                    if down && !was_down {
                        self.handle_key_press(cfg, code, km_mods, &mut actions, &mut ui.nav_key);
                        break;
                    }
                }
            } else {
                let binds = [
                    cfg.key_toggle_menu,
                    cfg.key_toggle_hud,
                    cfg.key_screenshot,
                    cfg.key_record,
                ];
                for (i, kb) in binds.iter().enumerate() {
                    let down = !kb.is_unbound()
                        && x11_keymap_has_evdev(&x11_keymap, kb.evdev_code)
                        && kb.matches(km_mods, kb.evdev_code);
                    if down && !self.prev_hotkey_down[i] {
                        match i {
                            0 => actions.toggle_menu = true,
                            1 => actions.toggle_hud = true,
                            2 => actions.take_screenshot = true,
                            3 => actions.toggle_record = true,
                            _ => {}
                        }
                    }
                    self.prev_hotkey_down[i] = down;
                }

                if cfg.gui_open && ui.nav_key.is_none() {
                    const NAV_CODES: [u16; 8] = [
                        KEY_TAB, KEY_UP, KEY_DOWN, KEY_LEFT, KEY_RIGHT, KEY_ENTER, KEY_SPACE,
                        KEY_ESC,
                    ];
                    for &code in &NAV_CODES {
                        let down = x11_keymap_has_evdev(&x11_keymap, code);
                        let was_down = x11_keymap_has_evdev(&self.prev_keymap, code);
                        if down && !was_down {
                            ui.nav_key = evdev_to_nav_key(code);
                            break;
                        }
                    }
                }
            }
            self.prev_keymap = x11_keymap;
        }

        // 2. Poll raw Linux evdev fallback (pure Wayland when X11 is absent).
        if self.x11.is_none() {
            let mut ev_buf = [EvdevEvent::default(); 32];
            let n = self.evdev.poll_events(&mut ev_buf);
            for &ev in &ev_buf[..n] {
                match ev.kind {
                    EV_KEY => {
                        let bit = modifier_bit_for_evdev(ev.code);
                        if bit != 0 {
                            if ev.value != 0 {
                                self.mod_mask |= bit;
                            } else {
                                self.mod_mask &= !bit;
                            }
                            continue;
                        }
                        match ev.code {
                            BTN_LEFT => {
                                if ev.value != 0 {
                                    self.mouse_buttons_mask |= 1 << 0;
                                } else {
                                    self.mouse_buttons_mask &= !(1 << 0);
                                }
                            }
                            BTN_RIGHT => {
                                if ev.value != 0 {
                                    self.mouse_buttons_mask |= 1 << 1;
                                } else {
                                    self.mouse_buttons_mask &= !(1 << 1);
                                }
                            }
                            BTN_MIDDLE => {
                                if ev.value != 0 {
                                    self.mouse_buttons_mask |= 1 << 2;
                                } else {
                                    self.mouse_buttons_mask &= !(1 << 2);
                                }
                            }
                            code if ev.value == 1 => {
                                self.handle_key_press(
                                    cfg,
                                    code,
                                    self.mod_mask,
                                    &mut actions,
                                    &mut ui.nav_key,
                                );
                            }
                            _ => {}
                        }
                    }
                    EV_REL => match ev.code {
                        REL_X => {
                            self.mouse_x =
                                clamp_f32(self.mouse_x + (ev.value as f32), 0.0, viewport[0].max(1.0));
                        }
                        REL_Y => {
                            self.mouse_y =
                                clamp_f32(self.mouse_y + (ev.value as f32), 0.0, viewport[1].max(1.0));
                        }
                        REL_WHEEL => {
                            ui.scroll_y += ev.value as f32;
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
        }

        // 3. Keep the cross-process shared blocking heartbeat fresh for Wine helper processes.
        if cfg.gui_open {
            input_filter::refresh_shared_blocking_heartbeat(now_ns);
        }

        // 4. Finalize mouse button edge transitions.
        let left_down = (self.mouse_buttons_mask & 1) != 0;
        ui.mouse_x = self.mouse_x;
        ui.mouse_y = self.mouse_y;
        ui.left_down = left_down;
        ui.left_pressed = left_down && !self.prev_left_down;
        ui.left_released = !left_down && self.prev_left_down;
        self.prev_left_down = left_down;

        (actions, ui)
    }
}

impl<X: X11Driver> Drop for InputController<X> {
    fn drop(&mut self) {
        if self.cursor_forced_visible {
            let win = self.target_window;
            if let Some(drv) = self.x11.as_mut() {
                drv.restore_game_cursor(win);
            }
            self.cursor_forced_visible = false;
        }
    }
}

// Keep evdev module referenced cleanly for downstream callers.
pub use evdev::{KEY_F9, KEY_F11, KEY_F12, KEY_SYSRQ};
