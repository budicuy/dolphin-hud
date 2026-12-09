use crate::input_filter::{self, InterposedEvent};
use core::ptr;
use dolphin_hud_core::math::clamp_f32;
use dolphin_hud_core::{HudConfig, KEY_ESC, Keybind, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_SUPER};
use dolphin_hud_sys::evdev::{
    self, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, EV_KEY, EV_REL, EvdevEvent, EvdevHub, KEY_DOWN,
    KEY_ENTER, KEY_LEFT, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_RIGHT, KEY_RIGHTALT,
    KEY_RIGHTCTRL, KEY_RIGHTSHIFT, KEY_SPACE, KEY_TAB, KEY_UP, REL_WHEEL, REL_X, REL_Y,
};
use dolphin_hud_sys::ffi::x11::{
    self, ALREADY_GRABBED, BUTTON_PRESS, BUTTON_PRESS_MASK, BUTTON_RELEASE, BUTTON_RELEASE_MASK,
    BUTTON1_MASK, BUTTON2_MASK, BUTTON3_MASK, CONTROL_MASK, CURRENT_TIME, GRAB_MODE_ASYNC,
    GRAB_SUCCESS, KEY_PRESS, KEY_PRESS_MASK, KEY_RELEASE, KEY_RELEASE_MASK, MOD1_MASK,
    MOTION_NOTIFY, POINTER_MOTION_MASK, SHIFT_MASK, X11Api, XC_LEFT_PTR, XEvent,
    XWindowAttributes,
};
use dolphin_hud_sys::os;
use dolphin_hud_ui::{NavKey, UiInputFrame};

const KEY_LEFTMETA: u16 = 125;
const KEY_RIGHTMETA: u16 = 126;
/// Minimum interval between synchronous `XQueryKeymap` round-trips when the in-game menu is closed
/// (~30 Hz), avoiding 60–240 Hz XWayland round-trip stalls inside `vkQueuePresentKHR`.
const KEYMAP_POLL_INTERVAL_NS: u64 = 33_000_000;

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

/// Result of attempting an X11 pointer or keyboard grab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum X11GrabResult {
    Success,
    AlreadyGrabbed,
    Failed,
}

/// Decoded X11 input event delivered by [`X11Driver`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum X11PolledEvent {
    KeyPress { evdev_code: u16, mod_mask: u8 },
    KeyRelease { evdev_code: u16, mod_mask: u8 },
    ButtonPress { button: u32, x: i32, y: i32 },
    ButtonRelease { button: u32, x: i32, y: i32 },
    Motion { x: i32, y: i32 },
}

/// Abstraction over X11 grab/event calls so [`InputController`] can be driven both by live
/// `dlopen("libX11.so.6")` and deterministic unit tests.
pub trait X11Driver {
    fn fallback_root_window(&mut self) -> u64;
    fn grab_pointer(&mut self, window: u64) -> X11GrabResult;
    fn ungrab_pointer(&mut self);
    fn grab_keyboard(&mut self, window: u64) -> X11GrabResult;
    fn ungrab_keyboard(&mut self);
    fn query_pointer(&mut self, window: u64) -> Option<(i32, i32, u8)>;
    fn query_keymap(&mut self, out_bits: &mut [u8; 32]) -> bool;
    fn poll_events(&mut self, out: &mut [X11PolledEvent]) -> usize;
    fn window_size(&mut self, _window: u64) -> Option<(i32, i32)> {
        None
    }
    fn force_os_cursor_visible(&mut self, _window: u64) {}
    fn restore_game_cursor(&mut self, _window: u64) {}
}

/// Live X11/XWayland driver using lazy `dlopen("libX11.so.6")` (+ optional `libXi.so.6`).
pub struct LiveX11Driver {
    api: X11Api,
    display: *mut x11::Display,
    root: x11::Window,
    arrow_cursor: x11::Cursor,
    overridden_cursor_windows: [u64; 4],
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
        let arrow_cursor = unsafe { (api.create_font_cursor)(display, XC_LEFT_PTR) };
        Some(Self {
            api,
            display,
            root,
            arrow_cursor,
            overridden_cursor_windows: [0; 4],
            overridden_cursor_count: 0,
        })
    }

    #[inline]
    pub fn has_xinput2(&self) -> bool {
        self.api.has_xinput2()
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
fn x11_state_to_mod_mask(state: u32) -> u8 {
    let mut m = 0u8;
    if (state & CONTROL_MASK) != 0 {
        m |= MOD_CTRL;
    }
    if (state & MOD1_MASK) != 0 {
        m |= MOD_ALT;
    }
    if (state & SHIFT_MASK) != 0 {
        m |= MOD_SHIFT;
    }
    // Mod4Mask (Super) = 1 << 6
    if (state & (1 << 6)) != 0 {
        m |= MOD_SUPER;
    }
    m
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

#[inline]
fn x11_keycode_to_evdev(kc: u32) -> u16 {
    // Standard Linux Xorg/XWayland evdev keycode mapping: x11_keycode = evdev_code + 8.
    kc.saturating_sub(8) as u16
}

impl X11Driver for LiveX11Driver {
    fn fallback_root_window(&mut self) -> u64 {
        self.root
    }

    fn grab_pointer(&mut self, window: u64) -> X11GrabResult {
        let mask = (BUTTON_PRESS_MASK | BUTTON_RELEASE_MASK | POINTER_MOTION_MASK) as u32;
        let rc = unsafe {
            (self.api.grab_pointer)(
                self.display,
                window,
                0,
                mask,
                GRAB_MODE_ASYNC,
                GRAB_MODE_ASYNC,
                0,
                0,
                CURRENT_TIME,
            )
        };
        unsafe { (self.api.flush)(self.display) };
        match rc {
            GRAB_SUCCESS => X11GrabResult::Success,
            ALREADY_GRABBED => X11GrabResult::AlreadyGrabbed,
            _ => X11GrabResult::Failed,
        }
    }

    fn ungrab_pointer(&mut self) {
        unsafe {
            let _ = (self.api.ungrab_pointer)(self.display, CURRENT_TIME);
            let _ = (self.api.flush)(self.display);
        }
    }

    fn grab_keyboard(&mut self, window: u64) -> X11GrabResult {
        let rc = unsafe {
            (self.api.grab_keyboard)(
                self.display,
                window,
                0,
                GRAB_MODE_ASYNC,
                GRAB_MODE_ASYNC,
                CURRENT_TIME,
            )
        };
        unsafe { (self.api.flush)(self.display) };
        match rc {
            GRAB_SUCCESS => X11GrabResult::Success,
            ALREADY_GRABBED => X11GrabResult::AlreadyGrabbed,
            _ => X11GrabResult::Failed,
        }
    }

    fn ungrab_keyboard(&mut self) {
        unsafe {
            let _ = (self.api.ungrab_keyboard)(self.display, CURRENT_TIME);
            let _ = (self.api.flush)(self.display);
        }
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

    fn poll_events(&mut self, out: &mut [X11PolledEvent]) -> usize {
        let mask = KEY_PRESS_MASK
            | KEY_RELEASE_MASK
            | BUTTON_PRESS_MASK
            | BUTTON_RELEASE_MASK
            | POINTER_MOTION_MASK;
        let mut count = 0usize;
        while count < out.len() {
            let mut ev = XEvent::default();
            let got = unsafe { (self.api.check_mask_event)(self.display, mask, &mut ev) };
            if got == 0 {
                break;
            }
            let kind = unsafe { ev.type_ };
            let decoded = match kind {
                KEY_PRESS => {
                    let k = unsafe { ev.xkey };
                    Some(X11PolledEvent::KeyPress {
                        evdev_code: x11_keycode_to_evdev(k.keycode),
                        mod_mask: x11_state_to_mod_mask(k.state),
                    })
                }
                KEY_RELEASE => {
                    let k = unsafe { ev.xkey };
                    Some(X11PolledEvent::KeyRelease {
                        evdev_code: x11_keycode_to_evdev(k.keycode),
                        mod_mask: x11_state_to_mod_mask(k.state),
                    })
                }
                BUTTON_PRESS => {
                    let b = unsafe { ev.xbutton };
                    Some(X11PolledEvent::ButtonPress {
                        button: b.button,
                        x: b.x,
                        y: b.y,
                    })
                }
                BUTTON_RELEASE => {
                    let b = unsafe { ev.xbutton };
                    Some(X11PolledEvent::ButtonRelease {
                        button: b.button,
                        x: b.x,
                        y: b.y,
                    })
                }
                MOTION_NOTIFY => {
                    let m = unsafe { ev.xmotion };
                    Some(X11PolledEvent::Motion { x: m.x, y: m.y })
                }
                _ => None,
            };
            if let Some(d) = decoded {
                out[count] = d;
                count += 1;
            }
        }
        count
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
        if window == 0 || self.display.is_null() || self.arrow_cursor == 0 {
            return;
        }
        self.overridden_cursor_count = 0;
        let mut cur = window;
        while cur != 0 && cur != self.root && self.overridden_cursor_count < self.overridden_cursor_windows.len() {
            self.overridden_cursor_windows[self.overridden_cursor_count] = cur;
            self.overridden_cursor_count += 1;
            unsafe {
                let _ = (self.api.define_cursor)(self.display, cur, self.arrow_cursor);
            }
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
            if !children.is_null() {
                unsafe {
                    let _ = (self.api.free)(children.cast());
                }
            }
            if ok == 0 || parent_ret == 0 || parent_ret == root_ret || parent_ret == cur {
                break;
            }
            cur = parent_ret;
        }
        unsafe {
            let _ = (self.api.flush)(self.display);
        }
    }

    fn restore_game_cursor(&mut self, _window: u64) {
        if self.display.is_null() || self.overridden_cursor_count == 0 {
            self.overridden_cursor_count = 0;
            return;
        }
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
        unsafe {
            let _ = (self.api.flush)(self.display);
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

/// In-process input controller combining passive non-grab X11/XWayland pointer+keymap polling
/// (default, preventing Wine/Proton/KuroSDK focus deadlocks), opt-in X11 grab (`DOLPHIN_HUD_X11_GRAB=1`),
/// and raw Linux `evdev` fallback for pure Wayland.
pub struct InputController<X: X11Driver = LiveX11Driver> {
    x11: Option<X>,
    target_window: u64,
    evdev: EvdevHub,
    allow_x11_grab: bool,
    pointer_grabbed: bool,
    keyboard_grabbed: bool,
    pointer_already_grabbed: bool,
    pending_ungrab: bool,
    grab_retry_frames: u8,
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
}

impl InputController<LiveX11Driver> {
    /// Creates a live controller lazily probing `libX11.so.6` and `/dev/input/event*`.
    ///
    /// Uses passive non-grab X11 polling (`XQueryPointer` + `XQueryKeymap`) by default so opening
    /// the in-game menu never steals X11 focus from Wine/Proton/SDK webviews; set
    /// `DOLPHIN_HUD_X11_GRAB=1` to opt into active X11 pointer/keyboard grabs.
    pub fn init_live() -> Self {
        let x11 = LiveX11Driver::try_open();
        let evdev = EvdevHub::scan_open();
        let mut ctrl = Self::with_backends(x11, evdev);
        ctrl.allow_x11_grab = matches!(os::get_env(b"DOLPHIN_HUD_X11_GRAB"), Some(b"1"));
        ctrl
    }
}

impl<X: X11Driver> InputController<X> {
    /// Creates an `InputController` with explicit backends (used by tests & live init).
    pub fn with_backends(x11: Option<X>, evdev: EvdevHub) -> Self {
        Self {
            x11,
            target_window: 0,
            evdev,
            allow_x11_grab: false,
            pointer_grabbed: false,
            keyboard_grabbed: false,
            pointer_already_grabbed: false,
            pending_ungrab: false,
            grab_retry_frames: 0,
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
        }
    }

    /// Enables or disables active X11 server-side `XGrabPointer`/`XGrabKeyboard` when the menu is
    /// open. Disabled by default to avoid Wine/Proton/XWayland focus-steal deadlocks.
    #[inline]
    pub fn set_x11_grab_enabled(&mut self, enabled: bool) {
        self.allow_x11_grab = enabled;
        if !enabled {
            self.release_grabs();
        }
    }

    #[inline]
    pub const fn is_x11_grab_enabled(&self) -> bool {
        self.allow_x11_grab
    }

    /// Returns `true` when the ELF X11/Wayland interposer (`LD_PRELOAD`) has intercepted game
    /// input in this process (full OptiScaler-style input isolation active).
    #[inline]
    pub fn is_interposer_active(&self) -> bool {
        input_filter::is_interposer_active()
    }

    /// Synchronizes the ELF input interposer blocking policy with `gui_open`, snapshotting
    /// currently held X11 keys/buttons and cursor position on open for owed-release symmetry,
    /// and forcing the native OS arrow cursor visible while the menu is open (OptiScaler parity).
    pub fn sync_blocking_state(&mut self, gui_open: bool) {
        if gui_open {
            let mut km = [0u8; 32];
            let mut has_km = false;
            let mut cursor_snap = None;
            let win = if self.x11.is_some() {
                self.resolve_grab_window().unwrap_or(0)
            } else {
                0
            };
            if let Some(drv) = self.x11.as_mut() {
                has_km = drv.query_keymap(&mut km);
                if win != 0
                    && let Some((wx, wy, btn_mask)) = drv.query_pointer(win)
                {
                    cursor_snap = Some((wx, wy, wx, wy, btn_mask));
                }
            }
            input_filter::set_menu_blocking(true, has_km.then_some(&km), cursor_snap);
            if !self.cursor_forced_visible
                && win != 0
                && let Some(drv) = self.x11.as_mut()
            {
                drv.force_os_cursor_visible(win);
                self.cursor_forced_visible = true;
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

    /// Clears `target_window` (and releases any active grabs) if `window` matches the destroyed
    /// X11 surface so future `XQueryPointer`/`XGrabPointer` calls never target a stale Window ID.
    pub fn clear_target_window_if_matches(&mut self, window: u64) {
        if window != 0 && self.target_window == window {
            self.release_grabs();
            self.target_window = 0;
        }
    }

    #[inline]
    pub fn set_keybind_capture(&mut self, active: bool) {
        self.capturing_keybind = active;
    }

    /// Returns `true` when the menu closed while a mouse button was still held and ungrab is
    /// deferred until all mouse buttons are released (Review Focus #3).
    #[inline]
    pub const fn is_pending_ungrab(&self) -> bool {
        self.pending_ungrab
    }

    #[inline]
    pub const fn is_pointer_grabbed(&self) -> bool {
        self.pointer_grabbed
    }

    #[inline]
    pub const fn is_keyboard_grabbed(&self) -> bool {
        self.keyboard_grabbed
    }

    /// Returns `true` when `XGrabPointer` returned `AlreadyGrabbed` and the controller fell back
    /// to keyboard navigation.
    #[inline]
    pub const fn is_keyboard_fallback_active(&self) -> bool {
        self.pointer_already_grabbed
    }

    #[inline]
    pub fn driver_mut(&mut self) -> Option<&mut X> {
        self.x11.as_mut()
    }

    fn resolve_grab_window(&mut self) -> Option<u64> {
        let drv = self.x11.as_mut()?;
        if self.target_window != 0 {
            Some(self.target_window)
        } else {
            let root = drv.fallback_root_window();
            (root != 0).then_some(root)
        }
    }

    fn sync_grab_state(&mut self, gui_open: bool) {
        if !self.allow_x11_grab {
            if self.pointer_grabbed || self.keyboard_grabbed {
                self.release_grabs();
            }
            return;
        }
        if gui_open {
            self.pending_ungrab = false;
            let Some(win) = self.resolve_grab_window() else {
                return;
            };
            let need_ptr = !self.pointer_grabbed;
            let need_kbd = !self.keyboard_grabbed;
            if !need_ptr && !need_kbd {
                return;
            }
            if self.grab_retry_frames > 0 {
                self.grab_retry_frames -= 1;
                return;
            }
            if let Some(drv) = self.x11.as_mut() {
                if need_ptr {
                    match drv.grab_pointer(win) {
                        X11GrabResult::Success => {
                            self.pointer_grabbed = true;
                            self.pointer_already_grabbed = false;
                        }
                        X11GrabResult::AlreadyGrabbed => {
                            self.pointer_grabbed = false;
                            self.pointer_already_grabbed = true;
                            self.grab_retry_frames = 15;
                        }
                        X11GrabResult::Failed => {
                            self.pointer_grabbed = false;
                            self.grab_retry_frames = 15;
                        }
                    }
                }
                if need_kbd {
                    match drv.grab_keyboard(win) {
                        X11GrabResult::Success => {
                            self.keyboard_grabbed = true;
                        }
                        X11GrabResult::AlreadyGrabbed | X11GrabResult::Failed => {
                            self.keyboard_grabbed = false;
                            self.grab_retry_frames = 15;
                        }
                    }
                }
            }
        } else if self.pointer_grabbed || self.keyboard_grabbed {
            if self.mouse_buttons_mask != 0 {
                // Review Focus #3: keep grab active until all mouse buttons are released so the
                // mouse click/release never leaks into the game.
                self.pending_ungrab = true;
            } else {
                self.release_grabs();
            }
        } else {
            self.pending_ungrab = false;
            self.pointer_already_grabbed = false;
            self.grab_retry_frames = 0;
        }
    }

    fn release_grabs(&mut self) {
        if let Some(drv) = self.x11.as_mut() {
            if self.pointer_grabbed {
                drv.ungrab_pointer();
            }
            if self.keyboard_grabbed {
                drv.ungrab_keyboard();
            }
        }
        self.pointer_grabbed = false;
        self.keyboard_grabbed = false;
        self.pointer_already_grabbed = false;
        self.pending_ungrab = false;
        self.grab_retry_frames = 0;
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

    /// Polls X11 and/or `evdev` input for one frame using the live monotonic clock.
    pub fn poll_frame(
        &mut self,
        cfg: &mut HudConfig,
        viewport: [f32; 2],
    ) -> (InputActions, UiInputFrame) {
        self.poll_frame_at(cfg, viewport, os::monotonic_ns())
    }

    /// Polls X11 and/or `evdev` input for one frame at monotonic timestamp `now_ns`, manages
    /// grab/pending-ungrab state, and returns `(InputActions, UiInputFrame)`.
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

        // 1. Poll X11 events & pointer/keymap if an X11 driver is present.
        let mut x11_events = [X11PolledEvent::Motion { x: 0, y: 0 }; 32];
        let mut x11_count = 0usize;
        let mut x11_polled_ptr = None;
        let mut x11_win_size = None;
        let mut x11_keymap = [0u8; 32];
        let mut has_keymap = false;

        let should_poll_keymap = cfg.gui_open
            || self.last_keymap_poll_ns == 0
            || now_ns.saturating_sub(self.last_keymap_poll_ns) >= KEYMAP_POLL_INTERVAL_NS;

        if self.x11.is_some() {
            let win = self.resolve_grab_window().unwrap_or(0);
            if let Some(drv) = self.x11.as_mut() {
                x11_count = drv.poll_events(&mut x11_events);
                if win != 0 && (cfg.gui_open || self.pending_ungrab) {
                    x11_polled_ptr = drv.query_pointer(win);
                    x11_win_size = drv.window_size(win);
                }
                if should_poll_keymap {
                    has_keymap = drv.query_keymap(&mut x11_keymap);
                    self.last_keymap_poll_ns = now_ns;
                }
            }
        }

        for &ev in &x11_events[..x11_count] {
            match ev {
                X11PolledEvent::KeyPress {
                    evdev_code,
                    mod_mask,
                } => {
                    self.mod_mask = mod_mask;
                    self.handle_key_press(cfg, evdev_code, mod_mask, &mut actions, &mut ui.nav_key);
                }
                X11PolledEvent::KeyRelease {
                    evdev_code,
                    mod_mask,
                } => {
                    self.mod_mask = mod_mask;
                    let bit = modifier_bit_for_evdev(evdev_code);
                    self.mod_mask &= !bit;
                }
                X11PolledEvent::ButtonPress { button, x, y } => {
                    self.mouse_x = clamp_f32(x as f32, 0.0, viewport[0].max(1.0));
                    self.mouse_y = clamp_f32(y as f32, 0.0, viewport[1].max(1.0));
                    match button {
                        1 => self.mouse_buttons_mask |= 1 << 0,
                        3 => self.mouse_buttons_mask |= 1 << 1,
                        2 => self.mouse_buttons_mask |= 1 << 2,
                        4 => ui.scroll_y += 1.0,
                        5 => ui.scroll_y -= 1.0,
                        _ => {}
                    }
                }
                X11PolledEvent::ButtonRelease { button, x, y } => {
                    self.mouse_x = clamp_f32(x as f32, 0.0, viewport[0].max(1.0));
                    self.mouse_y = clamp_f32(y as f32, 0.0, viewport[1].max(1.0));
                    match button {
                        1 => self.mouse_buttons_mask &= !(1 << 0),
                        3 => self.mouse_buttons_mask &= !(1 << 1),
                        2 => self.mouse_buttons_mask &= !(1 << 2),
                        _ => {}
                    }
                }
                X11PolledEvent::Motion { x, y } => {
                    self.mouse_x = clamp_f32(x as f32, 0.0, viewport[0].max(1.0));
                    self.mouse_y = clamp_f32(y as f32, 0.0, viewport[1].max(1.0));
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
            // Only overwrite button state from query_pointer when no explicit button event
            // (from interposed X11 or grabbed queue) already updated it this frame.
            let had_btn_event = had_interposed_btn
                || x11_events[..x11_count].iter().any(|e| {
                    matches!(
                        e,
                        X11PolledEvent::ButtonPress { .. } | X11PolledEvent::ButtonRelease { .. }
                    )
                });
            if !had_btn_event {
                self.mouse_buttons_mask = btn_mask;
            }
        }

        // X11 keymap polling detects global hotkeys even when menu is closed & not grabbed,
        // and drives keyboard navigation fallback when pointer/keyboard grab is denied.
        let had_key_event = had_interposed_key
            || x11_events[..x11_count].iter().any(|e| {
                matches!(
                    e,
                    X11PolledEvent::KeyPress { .. } | X11PolledEvent::KeyRelease { .. }
                )
            });
        if has_keymap && !had_key_event {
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

        // 2. Poll raw Linux evdev (used on pure Wayland or when X11 is absent/ungrabbed).
        if self.x11.is_none() || self.pointer_already_grabbed {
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

        // 3. Synchronize X11 grab / deferred pending-ungrab state with `cfg.gui_open`, and keep the
        // cross-process shared blocking heartbeat fresh for Wine helper processes (`explorer.exe`).
        self.sync_grab_state(cfg.gui_open);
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
        self.release_grabs();
    }
}

// Keep evdev module referenced cleanly for downstream callers.
pub use evdev::{KEY_F9, KEY_F11, KEY_F12, KEY_SYSRQ};
