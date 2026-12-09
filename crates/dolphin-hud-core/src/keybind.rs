//! Hotkey definitions, Linux evdev key names, and zero-alloc keybind formatting.

use crate::format::fmt_u32;
use dolphin_hud_sys::StackString;

pub const MOD_NONE: u8 = 0;
pub const MOD_CTRL: u8 = 1 << 0;
pub const MOD_ALT: u8 = 1 << 1;
pub const MOD_SHIFT: u8 = 1 << 2;
pub const MOD_SUPER: u8 = 1 << 3;
pub const MOD_ALL_MASK: u8 = MOD_CTRL | MOD_ALT | MOD_SHIFT | MOD_SUPER;

// Standard Linux evdev keycodes (`linux/input-event-codes.h`)
pub const KEY_ESC: u16 = 1;
pub const KEY_F9: u16 = 67;
pub const KEY_F10: u16 = 68;
pub const KEY_F11: u16 = 87;
pub const KEY_F12: u16 = 88;
pub const KEY_SYSRQ: u16 = 99;

/// Hotkey chord represented as a modifier bitmask (`MOD_*`) plus a Linux evdev keycode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Keybind {
    pub mod_mask: u8,
    pub evdev_code: u16,
}

impl Keybind {
    #[inline]
    pub const fn new(mod_mask: u8, evdev_code: u16) -> Self {
        Self {
            mod_mask: mod_mask & MOD_ALL_MASK,
            evdev_code,
        }
    }

    #[inline]
    pub const fn unbound() -> Self {
        Self {
            mod_mask: MOD_NONE,
            evdev_code: 0,
        }
    }

    #[inline]
    pub const fn is_unbound(self) -> bool {
        self.evdev_code == 0
    }

    #[inline]
    pub const fn default_toggle_menu() -> Self {
        Self::new(MOD_NONE, KEY_F12)
    }

    #[inline]
    pub const fn default_toggle_hud() -> Self {
        Self::new(MOD_NONE, KEY_F11)
    }

    #[inline]
    pub const fn default_screenshot() -> Self {
        Self::new(MOD_NONE, KEY_SYSRQ)
    }

    #[inline]
    pub const fn default_record() -> Self {
        Self::new(MOD_SHIFT, KEY_F9)
    }

    /// Returns `true` when `mod_mask` and `evdev_code` match this keybind.
    #[inline]
    pub const fn matches(self, mod_mask: u8, evdev_code: u16) -> bool {
        !self.is_unbound()
            && self.evdev_code == evdev_code
            && (mod_mask & MOD_ALL_MASK) == (self.mod_mask & MOD_ALL_MASK)
    }

    /// Formats this keybind into `out` (e.g. `"Shift + F9"`, `"F12"`, `"None"`).
    #[inline]
    pub fn format_into<const N: usize>(self, out: &mut StackString<N>) {
        format_keybind(self, out);
    }
}

/// Converts a raw v0.1.0 modifier field (either bitmask `0..=15` or legacy evdev modifier code)
/// into a normalized `MOD_*` bitmask.
#[inline]
pub const fn normalize_mod_mask(raw: u32) -> u8 {
    if raw <= (MOD_ALL_MASK as u32) {
        return raw as u8;
    }
    match raw {
        29 | 97 => MOD_CTRL,
        42 | 54 => MOD_SHIFT,
        56 | 100 => MOD_ALT,
        125 | 126 => MOD_SUPER,
        _ => MOD_NONE,
    }
}

/// Maps Linux evdev keycodes (`linux/input-event-codes.h`) to concise UI key names.
#[must_use]
pub const fn evdev_key_name(code: u16) -> &'static str {
    match code {
        0 => "None",
        1 => "ESC",
        2 => "1",
        3 => "2",
        4 => "3",
        5 => "4",
        6 => "5",
        7 => "6",
        8 => "7",
        9 => "8",
        10 => "9",
        11 => "0",
        12 => "-",
        13 => "=",
        14 => "Backspace",
        15 => "Tab",
        16 => "Q",
        17 => "W",
        18 => "E",
        19 => "R",
        20 => "T",
        21 => "Y",
        22 => "U",
        23 => "I",
        24 => "O",
        25 => "P",
        26 => "[",
        27 => "]",
        28 => "Enter",
        29 | 97 => "Ctrl",
        30 => "A",
        31 => "S",
        32 => "D",
        33 => "F",
        34 => "G",
        35 => "H",
        36 => "J",
        37 => "K",
        38 => "L",
        39 => ";",
        40 => "'",
        41 => "`",
        42 | 54 => "Shift",
        43 => "\\",
        44 => "Z",
        45 => "X",
        46 => "C",
        47 => "V",
        48 => "B",
        49 => "N",
        50 => "M",
        51 => ",",
        52 => ".",
        53 => "/",
        55 => "KP*",
        56 | 100 => "Alt",
        57 => "Space",
        58 => "CapsLock",
        59 => "F1",
        60 => "F2",
        61 => "F3",
        62 => "F4",
        63 => "F5",
        64 => "F6",
        65 => "F7",
        66 => "F8",
        67 => "F9",
        68 => "F10",
        69 => "NumLock",
        70 => "ScrollLock",
        87 => "F11",
        88 => "F12",
        99 => "PrintScr",
        102 => "Home",
        103 => "Up",
        104 => "PageUp",
        105 => "Left",
        106 => "Right",
        107 => "End",
        108 => "Down",
        109 => "PageDown",
        110 => "Insert",
        111 => "Delete",
        119 => "Pause",
        125 | 126 => "Super",
        _ => "Key",
    }
}

fn push_single_keycode<const N: usize>(code: u16, out: &mut StackString<N>) {
    let name = evdev_key_name(code);
    if name == "Key" {
        let _ = out.push_str("Key#");
        fmt_u32(out, code as u32);
    } else {
        let _ = out.push_str(name);
    }
}

/// Formats `kb` into human-readable shortcut notation (e.g. `"Shift + F9"`, `"F12"`, `"None"`).
pub fn format_keybind<const N: usize>(kb: Keybind, out: &mut StackString<N>) {
    if kb.evdev_code == 0 {
        let _ = out.push_str("None");
        return;
    }

    let mask = kb.mod_mask & MOD_ALL_MASK;
    if (mask & MOD_CTRL) != 0 {
        let _ = out.push_str("Ctrl + ");
    }
    if (mask & MOD_ALT) != 0 {
        let _ = out.push_str("Alt + ");
    }
    if (mask & MOD_SHIFT) != 0 {
        let _ = out.push_str("Shift + ");
    }
    if (mask & MOD_SUPER) != 0 {
        let _ = out.push_str("Super + ");
    }
    push_single_keycode(kb.evdev_code, out);
}
