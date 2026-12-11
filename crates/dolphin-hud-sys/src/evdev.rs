use crate::os::{RawFd, access_r, close_fd, open_ro_nonblock, read_fd_nonblock};
use crate::stack::StackString;
use core::fmt::Write;
use core::mem::size_of;

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_REL: u16 = 0x02;
pub const EV_ABS: u16 = 0x03;

pub const REL_X: u16 = 0x00;
pub const REL_Y: u16 = 0x01;
pub const REL_WHEEL: u16 = 0x08;

pub const KEY_ESC: u16 = 1;
pub const KEY_TAB: u16 = 15;
pub const KEY_ENTER: u16 = 28;
pub const KEY_LEFTCTRL: u16 = 29;
pub const KEY_LEFTSHIFT: u16 = 42;
pub const KEY_RIGHTSHIFT: u16 = 54;
pub const KEY_LEFTALT: u16 = 56;
pub const KEY_SPACE: u16 = 57;
pub const KEY_F9: u16 = 67;
pub const KEY_F11: u16 = 87;
pub const KEY_F12: u16 = 88;
pub const KEY_RIGHTCTRL: u16 = 97;
pub const KEY_SYSRQ: u16 = 99;
pub const KEY_RIGHTALT: u16 = 100;
pub const KEY_UP: u16 = 103;
pub const KEY_LEFT: u16 = 105;
pub const KEY_RIGHT: u16 = 106;
pub const KEY_DOWN: u16 = 108;

pub const BTN_LEFT: u16 = 0x110;
pub const BTN_RIGHT: u16 = 0x111;
pub const BTN_MIDDLE: u16 = 0x112;

/// Exact Linux `struct input_event` ABI on x86_64 (24 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputEventRaw {
    pub tv_sec: isize,
    pub tv_usec: isize,
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

/// Decoded evdev input event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvdevEvent {
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

// `_IOC(_IOC_READ, 'E', 0x20 + ev, len)` on Linux x86_64:
// _IOC_READ = 2, dir<<30 | size<<16 | type<<8 | nr
const fn eviocgbit(ev: u32, len: u32) -> libc::Ioctl {
    ((2u32 << 30) | (len << 16) | ((b'E' as u32) << 8) | (0x20 + ev)) as libc::Ioctl
}

const EVIOCGBIT_EV: libc::Ioctl = eviocgbit(0, 4);
const EVIOCGBIT_KEY: libc::Ioctl = eviocgbit(EV_KEY as u32, 96);

const MAX_EVDEV_FDS: usize = 32;

#[inline]
fn test_bit(bits: &[u8], bit: usize) -> bool {
    let byte = bit / 8;
    let mask = 1u8 << (bit % 8);
    byte < bits.len() && (bits[byte] & mask) != 0
}

fn is_keyboard_or_mouse(fd: RawFd) -> bool {
    let mut ev_bits = [0u8; 4];
    // SAFETY: `EVIOCGBIT_EV` writes at most 4 bytes into `ev_bits`.
    let rc = unsafe { libc::ioctl(fd, EVIOCGBIT_EV, ev_bits.as_mut_ptr()) };
    if rc < 0 {
        return false;
    }
    let has_rel = test_bit(&ev_bits, EV_REL as usize);
    let has_key = test_bit(&ev_bits, EV_KEY as usize);
    if has_rel {
        return true;
    }
    if !has_key {
        return false;
    }

    let mut key_bits = [0u8; 96];
    // SAFETY: `EVIOCGBIT_KEY` writes at most 96 bytes into `key_bits`.
    let rc2 = unsafe { libc::ioctl(fd, EVIOCGBIT_KEY, key_bits.as_mut_ptr()) };
    if rc2 < 0 {
        return false;
    }
    // Filter out power buttons / audio jacks by requiring standard keyboard keys or mouse buttons.
    test_bit(&key_bits, KEY_ESC as usize)
        || test_bit(&key_bits, KEY_ENTER as usize)
        || test_bit(&key_bits, KEY_F12 as usize)
        || test_bit(&key_bits, BTN_LEFT as usize)
}

/// Non-blocking Linux `evdev` reader hub scanning `/dev/input/event0..31`.
pub struct EvdevHub {
    fds: [RawFd; MAX_EVDEV_FDS],
    count: usize,
}

impl EvdevHub {
    /// Creates an empty hub without opening any devices.
    #[inline]
    pub const fn empty() -> Self {
        Self {
            fds: [-1; MAX_EVDEV_FDS],
            count: 0,
        }
    }

    /// Scans `/dev/input/event0..31` and opens all readable keyboard/mouse devices non-blocking.
    pub fn scan_open() -> Self {
        let mut hub = Self::empty();
        let mut path = StackString::<32>::new();
        for idx in 0..MAX_EVDEV_FDS {
            path.clear();
            let _ = write!(path, "/dev/input/event{idx}");
            let Some(fd) = open_ro_nonblock(path.as_str()) else {
                continue;
            };
            if is_keyboard_or_mouse(fd) {
                hub.fds[hub.count] = fd;
                hub.count += 1;
            } else {
                close_fd(fd);
            }
        }
        hub
    }

    /// Counts how many `/dev/input/event0..31` nodes are readable by the current user (for `doctor`).
    pub fn probe_readable_count() -> usize {
        let mut readable = 0usize;
        let mut path = StackString::<32>::new();
        for idx in 0..MAX_EVDEV_FDS {
            path.clear();
            let _ = write!(path, "/dev/input/event{idx}");
            if access_r(path.as_str()) {
                readable += 1;
            }
        }
        readable
    }

    #[inline]
    pub const fn open_count(&self) -> usize {
        self.count
    }

    /// Polls pending events from all opened devices into `out`, skipping `EV_SYN`.
    /// Returns the number of events written.
    pub fn poll_events(&mut self, out: &mut [EvdevEvent]) -> usize {
        if out.is_empty() || self.count == 0 {
            return 0;
        }
        let mut written = 0usize;
        let mut raw_buf = [0u8; size_of::<InputEventRaw>() * 16];
        let mut i = 0usize;
        while i < self.count && written < out.len() {
            let fd = self.fds[i];
            let mut disconnected = false;
            loop {
                if written >= out.len() {
                    break;
                }
                let ev_size = size_of::<InputEventRaw>();
                let max_events = (out.len() - written).min(16);
                let max_bytes = max_events * ev_size;
                match read_fd_nonblock(fd, &mut raw_buf[..max_bytes]) {
                    Ok(0) => break,
                    Ok(n) => {
                        let count = n / ev_size;
                        for k in 0..count {
                            if written >= out.len() {
                                break;
                            }
                            let offset = k * ev_size;
                            // SAFETY: `offset + ev_size <= raw_buf.len()` and `InputEventRaw` is POD.
                            let ev = unsafe {
                                core::ptr::read_unaligned(
                                    raw_buf.as_ptr().add(offset).cast::<InputEventRaw>(),
                                )
                            };
                            if ev.kind != EV_SYN {
                                out[written] = EvdevEvent {
                                    kind: ev.kind,
                                    code: ev.code,
                                    value: ev.value,
                                };
                                written += 1;
                            }
                        }
                        if n < max_bytes {
                            break;
                        }
                    }
                    Err(e) if e == libc::EAGAIN || e == libc::EWOULDBLOCK => break,
                    Err(e) if e == libc::ENODEV || e == libc::EBADF => {
                        disconnected = true;
                        break;
                    }
                    Err(_) => break,
                }
            }
            if disconnected {
                close_fd(fd);
                self.count -= 1;
                self.fds[i] = self.fds[self.count];
                self.fds[self.count] = -1;
            } else {
                i += 1;
            }
        }
        written
    }
}

impl Drop for EvdevHub {
    fn drop(&mut self) {
        for i in 0..self.count {
            close_fd(self.fds[i]);
            self.fds[i] = -1;
        }
        self.count = 0;
    }
}
