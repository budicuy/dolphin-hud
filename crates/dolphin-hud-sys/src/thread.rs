use crate::sync::FutexMutex;
use core::cell::UnsafeCell;
use core::ffi::{CStr, c_void};
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};
use rustix::thread::{NanosleepRelativeResult, Timespec, futex, nanosleep, sched_yield, set_name};

/// Handle to a POSIX thread created via [`spawn_named`].
///
/// Dropping a handle without calling [`join`](Self::join) detaches the thread cleanly.
pub struct ThreadHandle {
    tid: libc::pthread_t,
    finished: bool,
}

// SAFETY: `pthread_t` is an opaque thread identifier safe to send across threads.
unsafe impl Send for ThreadHandle {}

impl ThreadHandle {
    /// Blocks until the thread terminates and returns its exit pointer.
    pub fn join(mut self) -> *mut c_void {
        self.finished = true;
        let mut ret: *mut c_void = ptr::null_mut();
        // SAFETY: `self.tid` is a live joinable thread handle.
        unsafe {
            let _ = libc::pthread_join(self.tid, &mut ret);
        }
        ret
    }

    /// Detaches the thread so its resources are reclaimed automatically on exit.
    pub fn detach(mut self) {
        self.finished = true;
        // SAFETY: `self.tid` is a live joinable thread handle.
        unsafe {
            let _ = libc::pthread_detach(self.tid);
        }
    }
}

impl Drop for ThreadHandle {
    fn drop(&mut self) {
        if !self.finished {
            self.finished = true;
            // SAFETY: `self.tid` has not been joined or detached yet.
            unsafe {
                let _ = libc::pthread_detach(self.tid);
            }
        }
    }
}

const SLOT_IDLE: u32 = 0;
const SLOT_PENDING: u32 = 1;
const SLOT_COPIED: u32 = 2;

struct SpawnSlot {
    entry: UnsafeCell<Option<extern "C" fn(*mut c_void) -> *mut c_void>>,
    arg: UnsafeCell<*mut c_void>,
    name: UnsafeCell<[u8; 16]>,
    state: AtomicU32,
}

// SAFETY: Access to `entry`/`arg`/`name` is serialized by `SPAWN_LOCK` and synchronized via
// `state` Acquire/Release transitions; `'static` storage guarantees `futex::wake` never touches
// popped stack memory.
unsafe impl Sync for SpawnSlot {}

static SPAWN_LOCK: FutexMutex<()> = FutexMutex::new(());
static SPAWN_SLOT: SpawnSlot = SpawnSlot {
    entry: UnsafeCell::new(None),
    arg: UnsafeCell::new(ptr::null_mut()),
    name: UnsafeCell::new([0u8; 16]),
    state: AtomicU32::new(SLOT_IDLE),
};

extern "C" fn thread_trampoline(_unused: *mut c_void) -> *mut c_void {
    // Synchronize with parent's `SLOT_PENDING` release store before reading the static slot.
    while SPAWN_SLOT.state.load(Ordering::Acquire) != SLOT_PENDING {
        core::hint::spin_loop();
    }
    // SAFETY: Parent holds `SPAWN_LOCK` and will not mutate `SPAWN_SLOT` until `SLOT_COPIED`.
    let (entry, arg, name) = unsafe {
        let entry = (*SPAWN_SLOT.entry.get()).take();
        let arg = *SPAWN_SLOT.arg.get();
        let name = *SPAWN_SLOT.name.get();
        (entry, arg, name)
    };
    SPAWN_SLOT.state.store(SLOT_COPIED, Ordering::Release);
    // SAFETY: `SPAWN_SLOT` has `'static` lifetime so `futex::wake` is always valid even if the
    // parent already observed `SLOT_COPIED` and returned.
    let _ = futex::wake(&SPAWN_SLOT.state, futex::Flags::PRIVATE, 1);

    if name[0] != 0
        && let Ok(cname) = CStr::from_bytes_until_nul(&name)
    {
        let _ = set_name(cname);
    }

    match entry {
        Some(f) => f(arg),
        None => ptr::null_mut(),
    }
}

/// Spawns a new OS thread with `pthread_create` and assigns its Linux `comm` name via
/// `prctl(PR_SET_NAME)` (truncated to at most 15 bytes) with zero heap allocations.
pub fn spawn_named(
    name_15: &[u8],
    entry: extern "C" fn(*mut c_void) -> *mut c_void,
    arg: *mut c_void,
) -> Option<ThreadHandle> {
    let mut name = [0u8; 16];
    let copy_len = name_15.len().min(15);
    for i in 0..copy_len {
        if name_15[i] == 0 {
            break;
        }
        name[i] = name_15[i];
    }

    let _guard = SPAWN_LOCK.lock();
    // SAFETY: `SPAWN_LOCK` guarantees no other spawner or previous uncopied child accesses the slot.
    unsafe {
        *SPAWN_SLOT.entry.get() = Some(entry);
        *SPAWN_SLOT.arg.get() = arg;
        *SPAWN_SLOT.name.get() = name;
    }
    SPAWN_SLOT.state.store(SLOT_PENDING, Ordering::Release);

    let mut tid: libc::pthread_t = 0;
    // SAFETY: `thread_trampoline` matches `pthread_create` ABI and reads `'static` `SPAWN_SLOT`.
    let rc = unsafe { libc::pthread_create(&mut tid, ptr::null(), thread_trampoline, ptr::null_mut()) };
    if rc != 0 {
        SPAWN_SLOT.state.store(SLOT_IDLE, Ordering::Release);
        return None;
    }

    while SPAWN_SLOT.state.load(Ordering::Acquire) == SLOT_PENDING {
        let _ = futex::wait(&SPAWN_SLOT.state, futex::Flags::PRIVATE, SLOT_PENDING, None);
    }
    SPAWN_SLOT.state.store(SLOT_IDLE, Ordering::Relaxed);

    Some(ThreadHandle {
        tid,
        finished: false,
    })
}

/// Sets the calling thread's kernel name (`PR_SET_NAME`, max 15 bytes).
pub fn set_current_thread_name(name_15: &[u8]) {
    let mut name = [0u8; 16];
    let copy_len = name_15.len().min(15);
    for i in 0..copy_len {
        if name_15[i] == 0 {
            break;
        }
        name[i] = name_15[i];
    }
    if name[0] != 0
        && let Ok(cname) = CStr::from_bytes_until_nul(&name)
    {
        let _ = set_name(cname);
    }
}

/// Sleeps the calling thread for at least `ms` milliseconds, resuming on signal interruption.
pub fn sleep_ms(ms: u32) {
    if ms == 0 {
        return;
    }
    let mut req = Timespec {
        tv_sec: i64::from(ms / 1000),
        tv_nsec: i64::from(ms % 1000) * 1_000_000,
    };
    loop {
        match nanosleep(&req) {
            NanosleepRelativeResult::Ok => return,
            NanosleepRelativeResult::Interrupted(rem) => req = rem,
            NanosleepRelativeResult::Err(_) => return,
        }
    }
}

/// Hints the kernel scheduler to yield the current thread's CPU slice.
#[inline]
pub fn yield_now() {
    sched_yield();
}

/// Blocks `SIGPIPE` on the calling thread only (leaving process-wide signal handlers untouched)
/// so broken-pipe `write()` calls return `EPIPE` instead of terminating the host process.
pub fn block_sigpipe_current_thread() {
    // SAFETY: `sigemptyset`, `sigaddset`, and `pthread_sigmask` operate on a valid stack `sigset_t`.
    unsafe {
        let mut set = core::mem::MaybeUninit::<libc::sigset_t>::uninit();
        if libc::sigemptyset(set.as_mut_ptr()) == 0
            && libc::sigaddset(set.as_mut_ptr(), libc::SIGPIPE) == 0
        {
            let _ = libc::pthread_sigmask(libc::SIG_BLOCK, set.as_ptr(), ptr::null_mut());
        }
    }
}
