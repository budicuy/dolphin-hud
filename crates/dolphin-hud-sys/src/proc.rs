use crate::os::{RawFd, close_fd};
use crate::thread::sleep_ms;
use core::ptr;
use rustix::fd::{BorrowedFd, IntoRawFd};
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::pipe::{PipeFlags, fcntl_setpipe_size, pipe_with};

/// Default pipe capacity requested for `ffmpeg` raw-frame stdin pipes (1 MiB).
pub const DEFAULT_PIPE_CAPACITY: usize = 1_048_576;

const MAX_EXEC_PTRS: usize = 256;

/// Child process spawned via [`spawn_piped`].
pub struct ChildProcess {
    pid: i32,
    pub stdin_fd: Option<RawFd>,
    pub stdout_fd: Option<RawFd>,
    pub stderr_fd: Option<RawFd>,
    reaped: bool,
}

impl ChildProcess {
    /// Returns the OS process ID of the child.
    #[inline]
    pub const fn pid(&self) -> i32 {
        self.pid
    }

    /// Closes the parent's write end of `stdin` (signals EOF to the child).
    pub fn close_stdin(&mut self) {
        if let Some(fd) = self.stdin_fd.take() {
            close_fd(fd);
        }
    }

    /// Closes the parent's read end of `stdout`.
    pub fn close_stdout(&mut self) {
        if let Some(fd) = self.stdout_fd.take() {
            close_fd(fd);
        }
    }

    /// Closes the parent's read end of `stderr`.
    pub fn close_stderr(&mut self) {
        if let Some(fd) = self.stderr_fd.take() {
            close_fd(fd);
        }
    }

    /// Non-blocking status check via `waitpid(WNOHANG)`.
    /// Returns `Some(exit_code)` if the child has exited, or `None` if still running or already
    /// reaped (`ECHILD`).
    pub fn try_wait(&mut self) -> Option<i32> {
        if self.reaped || self.pid <= 0 {
            return None;
        }
        let mut status: libc::c_int = 0;
        // SAFETY: Valid pid and stack-allocated status pointer.
        let rc = unsafe { libc::waitpid(self.pid, &mut status, libc::WNOHANG) };
        if rc == self.pid {
            self.reaped = true;
            Some(decode_wait_status(status))
        } else if rc < 0 {
            // SAFETY: Reading thread-local errno pointer.
            let err = unsafe { *libc::__errno_location() };
            if err == libc::ECHILD {
                self.reaped = true;
            }
            None
        } else {
            None
        }
    }

    /// Blocks until the child process exits, retrying on `EINTR`.
    pub fn wait(&mut self) -> Option<i32> {
        if self.reaped || self.pid <= 0 {
            return None;
        }
        let mut status: libc::c_int = 0;
        loop {
            // SAFETY: Valid pid and stack-allocated status pointer.
            let rc = unsafe { libc::waitpid(self.pid, &mut status, 0) };
            if rc == self.pid {
                self.reaped = true;
                return Some(decode_wait_status(status));
            }
            if rc < 0 {
                // SAFETY: Reading thread-local errno pointer.
                let err = unsafe { *libc::__errno_location() };
                if err == libc::EINTR {
                    continue;
                }
                if err == libc::ECHILD {
                    self.reaped = true;
                }
                return None;
            }
        }
    }

    /// Terminates the child (graceful `SIGTERM` briefly, then `SIGKILL`) and reaps it.
    pub fn kill_wait(&mut self) -> Option<i32> {
        self.close_stdin();
        if self.reaped || self.pid <= 0 {
            return None;
        }
        if let Some(code) = self.try_wait() {
            return Some(code);
        }
        if self.reaped {
            return None;
        }
        // SAFETY: Valid live child PID owned by `self`.
        unsafe {
            let _ = libc::kill(self.pid, libc::SIGTERM);
        }
        for _ in 0..10 {
            if let Some(code) = self.try_wait() {
                return Some(code);
            }
            if self.reaped {
                return None;
            }
            sleep_ms(10);
        }
        // SAFETY: Valid live child PID owned by `self`.
        unsafe {
            let _ = libc::kill(self.pid, libc::SIGKILL);
        }
        self.wait()
    }
}

impl Drop for ChildProcess {
    fn drop(&mut self) {
        self.close_stdin();
        self.close_stdout();
        self.close_stderr();
        if !self.reaped && self.pid > 0 {
            let _ = self.try_wait();
            if !self.reaped {
                // SAFETY: Prevent zombie processes on drop without signaling already-reaped PIDs.
                unsafe {
                    let _ = libc::kill(self.pid, libc::SIGKILL);
                }
                let _ = self.wait();
            }
        }
    }
}

#[inline]
fn decode_wait_status(status: libc::c_int) -> i32 {
    if libc::WIFEXITED(status) {
        libc::WEXITSTATUS(status)
    } else if libc::WIFSIGNALED(status) {
        128 + libc::WTERMSIG(status)
    } else {
        -1
    }
}

/// Adjusts a Linux pipe's kernel buffer capacity (`F_SETPIPE_SZ`).
pub fn set_pipe_capacity(fd: RawFd, bytes: usize) -> bool {
    if fd < 0 {
        return false;
    }
    // SAFETY: Caller supplies a valid pipe fd.
    let bfd = unsafe { BorrowedFd::borrow_raw(fd) };
    fcntl_setpipe_size(bfd, bytes).is_ok()
}

/// Toggles `O_NONBLOCK` on an open file descriptor.
pub fn set_nonblocking(fd: RawFd, nonblock: bool) -> bool {
    if fd < 0 {
        return false;
    }
    // SAFETY: Caller supplies a valid open fd.
    let bfd = unsafe { BorrowedFd::borrow_raw(fd) };
    let Ok(mut flags) = fcntl_getfl(bfd) else {
        return false;
    };
    if nonblock {
        flags |= OFlags::NONBLOCK;
    } else {
        flags &= !OFlags::NONBLOCK;
    }
    fcntl_setfl(bfd, flags).is_ok()
}

fn copy_null_terminated<'a>(
    src: &[*const u8],
    dst: &'a mut [*const libc::c_char; MAX_EXEC_PTRS],
) -> Option<&'a [*const libc::c_char]> {
    let mut n = 0usize;
    for &p in src {
        if p.is_null() {
            break;
        }
        if n + 1 >= MAX_EXEC_PTRS {
            return None;
        }
        dst[n] = p.cast::<libc::c_char>();
        n += 1;
    }
    dst[n] = ptr::null();
    Some(&dst[..=n])
}

fn create_cloexec_pipe() -> Option<(RawFd, RawFd)> {
    let (r, w) = pipe_with(PipeFlags::CLOEXEC).ok()?;
    Some((r.into_raw_fd(), w.into_raw_fd()))
}

#[inline]
unsafe fn relocate_above_stdio(fd: RawFd) -> RawFd {
    if fd > 2 {
        return fd;
    }
    // SAFETY: `F_DUPFD_CLOEXEC` is async-signal-safe and relocates `fd` to >= 3 with `O_CLOEXEC`.
    let new_fd = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
    if new_fd < 0 {
        unsafe { libc::_exit(127) };
    }
    new_fd
}

#[inline]
unsafe fn dup2_retry_or_exit(src: RawFd, target: RawFd) {
    loop {
        // SAFETY: `src >= 3` and `target <= 2`, so `dup2` always replaces `target` and clears
        // `FD_CLOEXEC`.
        let rc = unsafe { libc::dup2(src, target) };
        if rc >= 0 {
            return;
        }
        let err = unsafe { *libc::__errno_location() };
        if err == libc::EINTR {
            continue;
        }
        unsafe { libc::_exit(127) };
    }
}

/// Spawns a subprocess with optional `stdin`/`stdout`/`stderr` pipes using `pipe2` + `fork` +
/// `execve` (zero heap allocation, zero `std::process`).
///
/// `argv[0]` must be the executable path (NUL-terminated). Both `argv` and `envp` may be either
/// null-terminated or plain slices of NUL-terminated C-string pointers.
///
/// # Safety
/// Every non-null pointer in `argv` and `envp` (up to the first null element, if any) must point
/// to a valid NUL-terminated C string that remains readable until this function returns.
pub unsafe fn spawn_piped(
    argv: &[*const u8],
    envp: &[*const u8],
    stdin_pipe: bool,
    stdout_pipe: bool,
    stderr_pipe: bool,
) -> Option<ChildProcess> {
    if argv.is_empty() || argv[0].is_null() {
        return None;
    }

    let mut argv_buf = [ptr::null::<libc::c_char>(); MAX_EXEC_PTRS];
    let mut envp_buf = [ptr::null::<libc::c_char>(); MAX_EXEC_PTRS];
    let argv_slice = copy_null_terminated(argv, &mut argv_buf)?;
    let envp_slice = copy_null_terminated(envp, &mut envp_buf)?;
    if argv_slice[0].is_null() {
        return None;
    }

    let in_p = if stdin_pipe {
        Some(create_cloexec_pipe()?)
    } else {
        None
    };
    let out_p = if stdout_pipe {
        match create_cloexec_pipe() {
            Some(p) => Some(p),
            None => {
                if let Some((r, w)) = in_p {
                    close_fd(r);
                    close_fd(w);
                }
                return None;
            }
        }
    } else {
        None
    };
    let err_p = if stderr_pipe {
        match create_cloexec_pipe() {
            Some(p) => Some(p),
            None => {
                if let Some((r, w)) = in_p {
                    close_fd(r);
                    close_fd(w);
                }
                if let Some((r, w)) = out_p {
                    close_fd(r);
                    close_fd(w);
                }
                return None;
            }
        }
    } else {
        None
    };

    if let Some((_, w)) = in_p {
        let _ = set_pipe_capacity(w, DEFAULT_PIPE_CAPACITY);
    }

    // SAFETY: Child only calls async-signal-safe functions (`fcntl`, `dup2`, `execve`, `_exit`).
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        if let Some((r, w)) = in_p {
            close_fd(r);
            close_fd(w);
        }
        if let Some((r, w)) = out_p {
            close_fd(r);
            close_fd(w);
        }
        if let Some((r, w)) = err_p {
            close_fd(r);
            close_fd(w);
        }
        return None;
    }

    if pid == 0 {
        // Child process: relocate any target pipe ends out of 0..=2 first so `dup2` never
        // collides and always clears `FD_CLOEXEC`; all `CLOEXEC` descriptors >= 3 close on execve.
        unsafe {
            let in_r = in_p.map(|(r, _)| relocate_above_stdio(r));
            let out_w = out_p.map(|(_, w)| relocate_above_stdio(w));
            let err_w = err_p.map(|(_, w)| relocate_above_stdio(w));

            if let Some(fd) = in_r {
                dup2_retry_or_exit(fd, 0);
            }
            if let Some(fd) = out_w {
                dup2_retry_or_exit(fd, 1);
            }
            if let Some(fd) = err_w {
                dup2_retry_or_exit(fd, 2);
            }

            // Unblock `SIGPIPE` in the child so spawned processes (e.g. host `ffmpeg`) inherit a
            // clean signal mask even when the parent recorder thread blocks `SIGPIPE`.
            let mut sigpipe_set = core::mem::MaybeUninit::<libc::sigset_t>::uninit();
            if libc::sigemptyset(sigpipe_set.as_mut_ptr()) == 0
                && libc::sigaddset(sigpipe_set.as_mut_ptr(), libc::SIGPIPE) == 0
            {
                let _ = libc::sigprocmask(
                    libc::SIG_UNBLOCK,
                    sigpipe_set.as_ptr(),
                    ptr::null_mut(),
                );
            }

            libc::execve(argv_slice[0], argv_slice.as_ptr(), envp_slice.as_ptr());
            libc::_exit(127);
        }
    }

    // Parent process: close child-side pipe ends.
    let stdin_fd = in_p.map(|(r, w)| {
        close_fd(r);
        w
    });
    let stdout_fd = out_p.map(|(r, w)| {
        close_fd(w);
        r
    });
    let stderr_fd = err_p.map(|(r, w)| {
        close_fd(w);
        r
    });

    Some(ChildProcess {
        pid,
        stdin_fd,
        stdout_fd,
        stderr_fd,
        reaped: false,
    })
}
