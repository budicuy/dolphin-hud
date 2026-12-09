use crate::stack::StackString;
use core::ffi::CStr;
use core::mem::MaybeUninit;
use rustix::fd::{BorrowedFd, IntoRawFd, OwnedFd};
use rustix::fs::{Access, CWD, FileType, Mode, OFlags, RawDir, access, mkdir, open, rename, stat, unlink};
use rustix::io::{Errno, pread, pwrite, read, write};
use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType, connect, socket_with};
use rustix::time::{ClockId, clock_gettime};

pub type RawFd = i32;

const MAX_PATH_BYTES: usize = 1024;

#[inline]
fn with_c_path<R>(path: &str, f: impl FnOnce(&CStr) -> R) -> Option<R> {
    let bytes = path.as_bytes();
    if bytes.is_empty() || bytes.len() >= MAX_PATH_BYTES || bytes.contains(&0) {
        return None;
    }
    let mut buf = [0u8; MAX_PATH_BYTES];
    buf[..bytes.len()].copy_from_slice(bytes);
    buf[bytes.len()] = 0;
    let cstr = CStr::from_bytes_with_nul(&buf[..=bytes.len()]).ok()?;
    Some(f(cstr))
}

/// Opens a file read-only with `O_CLOEXEC`.
pub fn open_ro(path: &str) -> Option<RawFd> {
    with_c_path(path, |cpath| {
        open(cpath, OFlags::RDONLY | OFlags::CLOEXEC, Mode::empty())
            .ok()
            .map(IntoRawFd::into_raw_fd)
    })
    .flatten()
}

/// Opens a file read-only non-blocking with `O_CLOEXEC`.
pub fn open_ro_nonblock(path: &str) -> Option<RawFd> {
    with_c_path(path, |cpath| {
        open(
            cpath,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .ok()
        .map(IntoRawFd::into_raw_fd)
    })
    .flatten()
}

/// Creates or truncates a writable file with `O_CLOEXEC` and the specified POSIX `mode`.
pub fn open_create_trunc(path: &str, mode: u32) -> Option<RawFd> {
    with_c_path(path, |cpath| {
        open(
            cpath,
            OFlags::WRONLY | OFlags::CREATE | OFlags::TRUNC | OFlags::CLOEXEC,
            Mode::from_bits_truncate(mode),
        )
        .ok()
        .map(IntoRawFd::into_raw_fd)
    })
    .flatten()
}

/// Reads bytes from `fd` at `offset` without changing the file offset, retrying on `EINTR`.
pub fn pread_at(fd: RawFd, buf: &mut [u8], offset: u64) -> Option<usize> {
    if fd < 0 {
        return None;
    }
    // SAFETY: Caller supplies an open file descriptor.
    let bfd = unsafe { BorrowedFd::borrow_raw(fd) };
    loop {
        match pread(bfd, &mut *buf, offset) {
            Ok(n) => return Some(n),
            Err(Errno::INTR) => continue,
            Err(_) => return None,
        }
    }
}

/// Reads bytes from `fd` sequentially, retrying on `EINTR`.
pub fn read_fd(fd: RawFd, buf: &mut [u8]) -> Option<usize> {
    if fd < 0 {
        return None;
    }
    // SAFETY: Caller supplies an open file descriptor.
    let bfd = unsafe { BorrowedFd::borrow_raw(fd) };
    loop {
        match read(bfd, &mut *buf) {
            Ok(n) => return Some(n),
            Err(Errno::INTR) => continue,
            Err(_) => return None,
        }
    }
}

/// Non-blocking read returning `Ok(n)` or `Err(raw_errno)` (e.g. `libc::EAGAIN`, `libc::ENODEV`).
pub fn read_fd_nonblock(fd: RawFd, buf: &mut [u8]) -> Result<usize, i32> {
    if fd < 0 {
        return Err(libc::EBADF);
    }
    // SAFETY: Caller supplies an open file descriptor.
    let bfd = unsafe { BorrowedFd::borrow_raw(fd) };
    loop {
        match read(bfd, &mut *buf) {
            Ok(n) => return Ok(n),
            Err(Errno::INTR) => continue,
            Err(e) => return Err(e.raw_os_error()),
        }
    }
}

/// Writes all bytes in `data` at `offset`, retrying partial writes and `EINTR`.
pub fn pwrite_all(fd: RawFd, mut data: &[u8], mut offset: u64) -> bool {
    if fd < 0 {
        return false;
    }
    // SAFETY: Caller supplies an open file descriptor.
    let bfd = unsafe { BorrowedFd::borrow_raw(fd) };
    while !data.is_empty() {
        match pwrite(bfd, data, offset) {
            Ok(0) => return false,
            Ok(n) => {
                data = &data[n..];
                offset = offset.saturating_add(n as u64);
            }
            Err(Errno::INTR) => continue,
            Err(_) => return false,
        }
    }
    true
}

/// Performs a single `write` to `fd`, retrying on `EINTR`.
pub fn write_fd(fd: RawFd, data: &[u8]) -> Option<usize> {
    if fd < 0 {
        return None;
    }
    // SAFETY: Caller supplies an open file descriptor.
    let bfd = unsafe { BorrowedFd::borrow_raw(fd) };
    loop {
        match write(bfd, data) {
            Ok(n) => return Some(n),
            Err(Errno::INTR) => continue,
            Err(_) => return None,
        }
    }
}

/// Writes the entire slice `data` sequentially to `fd`, retrying partial writes and `EINTR`.
pub fn write_all_fd(fd: RawFd, mut data: &[u8]) -> bool {
    if fd < 0 {
        return false;
    }
    while !data.is_empty() {
        match write_fd(fd, data) {
            Some(0) | None => return false,
            Some(n) => data = &data[n..],
        }
    }
    true
}

/// Closes a raw file descriptor (no-op if `fd < 0`).
pub fn close_fd(fd: RawFd) {
    if fd >= 0 {
        // SAFETY: Caller transfers ownership of `fd` to close it.
        unsafe {
            rustix::io::close(fd);
        }
    }
}

/// Returns `true` if `path` exists, is a regular file, and is executable by the current process.
pub fn stat_is_exec(path: &str) -> bool {
    with_c_path(path, |cpath| {
        let Ok(st) = stat(cpath) else {
            return false;
        };
        if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile {
            return false;
        }
        access(cpath, Access::EXEC_OK).is_ok()
    })
    .unwrap_or(false)
}

/// Returns `true` if `path` exists and is a directory.
pub fn stat_is_dir(path: &str) -> bool {
    with_c_path(path, |cpath| {
        stat(cpath)
            .map(|st| FileType::from_raw_mode(st.st_mode) == FileType::Directory)
            .unwrap_or(false)
    })
    .unwrap_or(false)
}

/// Returns `true` if `path` exists and is a regular file.
pub fn stat_is_file(path: &str) -> bool {
    with_c_path(path, |cpath| {
        stat(cpath)
            .map(|st| FileType::from_raw_mode(st.st_mode) == FileType::RegularFile)
            .unwrap_or(false)
    })
    .unwrap_or(false)
}

/// Returns the size in bytes of `path` if it can be stat'd.
pub fn stat_size(path: &str) -> Option<u64> {
    with_c_path(path, |cpath| stat(cpath).ok().and_then(|st| u64::try_from(st.st_size).ok()))
        .flatten()
}

/// Returns `true` if `path` is readable (`R_OK`).
pub fn access_r(path: &str) -> bool {
    with_c_path(path, |cpath| access(cpath, Access::READ_OK).is_ok()).unwrap_or(false)
}

/// Returns `true` if `path` is writable (`W_OK`).
pub fn access_w(path: &str) -> bool {
    with_c_path(path, |cpath| access(cpath, Access::WRITE_OK).is_ok()).unwrap_or(false)
}

/// Returns `true` if `path` is executable (`X_OK`).
pub fn access_x(path: &str) -> bool {
    with_c_path(path, |cpath| access(cpath, Access::EXEC_OK).is_ok()).unwrap_or(false)
}

/// Reads the target of a symbolic link into `out`.
pub fn readlink_path(path: &str, out: &mut StackString<256>) -> bool {
    out.clear();
    with_c_path(path, |cpath| {
        let mut raw = [0u8; 255];
        // SAFETY: `cpath` is NUL-terminated; `raw` is writable for 255 bytes.
        let n = unsafe {
            libc::readlink(
                cpath.as_ptr(),
                raw.as_mut_ptr().cast::<libc::c_char>(),
                raw.len(),
            )
        };
        if n <= 0 {
            return false;
        }
        let slice = &raw[..n as usize];
        if let Ok(s) = core::str::from_utf8(slice) {
            let _ = out.push_str(s);
            true
        } else {
            false
        }
    })
    .unwrap_or(false)
}

/// Lists UTF-8 directory entry names in `path` (excluding `.` and `..`) using a fixed stack buffer.
pub fn list_dir<F: FnMut(&str)>(path: &str, mut f: F) -> bool {
    let Some(fd) = with_c_path(path, |cpath| {
        open(
            cpath,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .ok()
    })
    .flatten() else {
        return false;
    };

    let owned: OwnedFd = fd;
    let mut buf = [const { MaybeUninit::<u8>::uninit() }; 4096];
    let mut dir = RawDir::new(&owned, &mut buf);
    while let Some(entry_res) = dir.next() {
        let Ok(entry) = entry_res else {
            break;
        };
        if let Ok(name) = entry.file_name().to_str()
            && name != "."
            && name != ".."
        {
            f(name);
        }
    }
    true
}

/// Creates a directory and all missing parent components (`0o755`), like `mkdir -p`.
pub fn mkdir_p(path: &str) -> bool {
    let bytes = path.as_bytes();
    if bytes.is_empty() || bytes.len() >= MAX_PATH_BYTES || bytes.contains(&0) {
        return false;
    }
    let mut cur = [0u8; MAX_PATH_BYTES];
    let mut i = 0usize;
    while i < bytes.len() {
        cur[i] = bytes[i];
        i += 1;
        let is_sep = i < bytes.len() && bytes[i] == b'/';
        let is_end = i == bytes.len();
        if (is_sep || is_end) && !(i == 1 && cur[0] == b'/') {
            cur[i] = 0;
            let Ok(cstr) = CStr::from_bytes_with_nul(&cur[..=i]) else {
                return false;
            };
            match mkdir(cstr, Mode::from_bits_truncate(0o755)) {
                Ok(()) => {}
                Err(_) => {
                    if !stat(cstr)
                        .map(|st| FileType::from_raw_mode(st.st_mode) == FileType::Directory)
                        .unwrap_or(false)
                    {
                        return false;
                    }
                }
            }
        }
    }
    true
}

/// Atomically renames `from` to `to`.
pub fn rename_path(from: &str, to: &str) -> bool {
    with_c_path(from, |cfrom| {
        with_c_path(to, |cto| rename(cfrom, cto).is_ok()).unwrap_or(false)
    })
    .unwrap_or(false)
}

/// Unlinks (deletes) a file path.
pub fn unlink_path(path: &str) -> bool {
    with_c_path(path, |cpath| unlink(cpath).is_ok()).unwrap_or(false)
}

/// Convenience helper for one-shot reads into a fixed stack buffer (e.g. init-time sysfs/procfs).
pub fn read_file_to_stack<const N: usize>(path: &str, out: &mut [u8; N]) -> Option<usize> {
    let fd = open_ro(path)?;
    let n = pread_at(fd, out, 0);
    close_fd(fd);
    n
}

/// Returns monotonic clock time in nanoseconds.
#[inline]
pub fn monotonic_ns() -> u64 {
    let ts = clock_gettime(ClockId::Monotonic);
    (ts.tv_sec as u64)
        .saturating_mul(1_000_000_000)
        .saturating_add(ts.tv_nsec as u64)
}

/// Returns wall-clock UNIX epoch seconds.
#[inline]
pub fn realtime_sec() -> i64 {
    clock_gettime(ClockId::Realtime).tv_sec
}

/// Looks up an environment variable directly from POSIX `environ` (zero `std::env` usage).
pub fn get_env(key: &[u8]) -> Option<&'static [u8]> {
    if key.is_empty() || key.contains(&b'=') || key.contains(&0) {
        return None;
    }
    unsafe extern "C" {
        static environ: *const *const u8;
    }
    // SAFETY: `environ` is a NUL-terminated array of NUL-terminated C strings maintained by libc.
    unsafe {
        let mut p = environ;
        if p.is_null() {
            return None;
        }
        while !(*p).is_null() {
            let entry = *p;
            let mut idx = 0usize;
            while idx < key.len() && *entry.add(idx) == key[idx] {
                idx += 1;
            }
            if idx == key.len() && *entry.add(idx) == b'=' {
                let val_ptr = entry.add(idx + 1);
                let mut val_len = 0usize;
                while *val_ptr.add(val_len) != 0 {
                    val_len += 1;
                }
                return Some(core::slice::from_raw_parts(val_ptr, val_len));
            }
            p = p.add(1);
        }
    }
    None
}

/// Iterates every `(key, value)` entry in POSIX `environ`.
pub fn iter_env<F: FnMut(&[u8], &[u8])>(mut f: F) {
    unsafe extern "C" {
        static environ: *const *const u8;
    }
    // SAFETY: `environ` is a NUL-terminated array of NUL-terminated C strings maintained by libc.
    unsafe {
        let mut p = environ;
        if p.is_null() {
            return;
        }
        while !(*p).is_null() {
            let entry = *p;
            let mut total = 0usize;
            let mut eq = None;
            while *entry.add(total) != 0 {
                if eq.is_none() && *entry.add(total) == b'=' {
                    eq = Some(total);
                }
                total += 1;
            }
            if let Some(eq_idx) = eq {
                let k = core::slice::from_raw_parts(entry, eq_idx);
                let v = core::slice::from_raw_parts(entry.add(eq_idx + 1), total - eq_idx - 1);
                f(k, v);
            }
            p = p.add(1);
        }
    }
}

/// Checks whether a UNIX domain stream socket at `path` accepts connections (e.g. PipeWire-Pulse).
pub fn unix_socket_connectable(path: &str) -> bool {
    let Ok(addr) = SocketAddrUnix::new(path.as_bytes()) else {
        return false;
    };
    let Ok(sock) = socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        None,
    ) else {
        return false;
    };
    match connect(&sock, &addr) {
        Ok(()) | Err(Errno::INPROGRESS) | Err(Errno::AGAIN) => true,
        Err(_) => false,
    }
}

/// Returns the current process ID.
#[inline]
pub fn getpid() -> i32 {
    rustix::process::getpid().as_raw_nonzero().get()
}

/// Returns the current Linux thread ID (`gettid`).
#[inline]
pub fn gettid() -> i32 {
    rustix::thread::gettid().as_raw_nonzero().get()
}

/// Sets an environment variable in the current process (`setenv(key, val, 1)`).
///
/// # Safety
/// Must only be called in single-threaded contexts (e.g. CLI wrapper before `execvp`).
#[inline]
pub unsafe fn set_env_c(key: &CStr, val: &CStr) -> bool {
    unsafe { libc::setenv(key.as_ptr(), val.as_ptr(), 1) == 0 }
}

/// Replaces the current process image with `file` and NUL-terminated `argv` via `execvp`.
///
/// Returns only on failure (returning `-1`).
///
/// # Safety
/// `argv` must be a valid NUL-terminated array of NUL-terminated C strings.
#[inline]
pub unsafe fn execvp_c(file: &CStr, argv: &[*const libc::c_char]) -> i32 {
    unsafe { libc::execvp(file.as_ptr(), argv.as_ptr()) }
}

/// Returns the current real user ID.
#[inline]
pub fn getuid() -> u32 {
    rustix::process::getuid().as_raw()
}

/// Returns the current real group ID.
#[inline]
pub fn getgid() -> u32 {
    rustix::process::getgid().as_raw()
}

/// Returns the current directory sentinel (`AT_FDCWD`) for callers needing `openat` semantics.
#[inline]
pub fn cwd() -> BorrowedFd<'static> {
    CWD
}

/// Immediately aborts the process without unwinding.
#[inline]
pub fn abort() -> ! {
    // SAFETY: `libc::abort` terminates the process immediately.
    unsafe { libc::abort() }
}
