use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::mem::{MaybeUninit, size_of};
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering, fence};
use rustix::thread::futex;

const UNLOCKED: u32 = 0;
const LOCKED_UNCONTENDED: u32 = 1;
const LOCKED_CONTENDED: u32 = 2;

/// 3-state Linux futex-backed mutex usable in `no_std` static contexts.
pub struct FutexMutex<T> {
    state: AtomicU32,
    data: UnsafeCell<T>,
}

// SAFETY: `FutexMutex<T>` synchronizes all access to `T`.
unsafe impl<T: Send> Sync for FutexMutex<T> {}
// SAFETY: Moving `FutexMutex<T>` moves `T`.
unsafe impl<T: Send> Send for FutexMutex<T> {}

impl<T> FutexMutex<T> {
    #[inline]
    pub const fn new(val: T) -> Self {
        Self {
            state: AtomicU32::new(UNLOCKED),
            data: UnsafeCell::new(val),
        }
    }

    #[inline]
    pub fn try_lock(&self) -> Option<FutexGuard<'_, T>> {
        if self
            .state
            .compare_exchange(
                UNLOCKED,
                LOCKED_UNCONTENDED,
                Ordering::Acquire,
                Ordering::Relaxed,
            )
            .is_ok()
        {
            Some(FutexGuard {
                mutex: self,
                _not_send: PhantomData,
            })
        } else {
            None
        }
    }

    #[inline]
    pub fn lock(&self) -> FutexGuard<'_, T> {
        if self
            .state
            .compare_exchange(
                UNLOCKED,
                LOCKED_UNCONTENDED,
                Ordering::Acquire,
                Ordering::Relaxed,
            )
            .is_err()
        {
            self.lock_contended();
        }
        FutexGuard {
            mutex: self,
            _not_send: PhantomData,
        }
    }

    #[cold]
    fn lock_contended(&self) {
        let mut s = self.state.load(Ordering::Relaxed);
        loop {
            if s == UNLOCKED {
                match self.state.compare_exchange_weak(
                    UNLOCKED,
                    LOCKED_UNCONTENDED,
                    Ordering::Acquire,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => return,
                    Err(cur) => s = cur,
                }
            }

            let mut spin = 0u32;
            while s == LOCKED_UNCONTENDED && spin < 40 {
                core::hint::spin_loop();
                s = self.state.load(Ordering::Relaxed);
                spin += 1;
            }
            if s == UNLOCKED {
                continue;
            }

            while self.state.swap(LOCKED_CONTENDED, Ordering::Acquire) != UNLOCKED {
                let _ = futex::wait(&self.state, futex::Flags::PRIVATE, LOCKED_CONTENDED, None);
            }
            return;
        }
    }

    #[inline]
    pub fn get_mut(&mut self) -> &mut T {
        self.data.get_mut()
    }

    #[inline]
    pub fn into_inner(self) -> T {
        self.data.into_inner()
    }
}

/// RAII guard for [`FutexMutex`].
///
/// Matches `std::sync::MutexGuard`: `!Send`, and `Sync` if and only if `T: Sync`.
pub struct FutexGuard<'a, T> {
    mutex: &'a FutexMutex<T>,
    _not_send: PhantomData<*mut ()>,
}

// SAFETY: Sharing `&FutexGuard<'_, T>` only exposes `&T`, which is sound iff `T: Sync`.
unsafe impl<T: Sync> Sync for FutexGuard<'_, T> {}

impl<T> Deref for FutexGuard<'_, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        // SAFETY: The guard holds exclusive lock ownership.
        unsafe { &*self.mutex.data.get() }
    }
}

impl<T> DerefMut for FutexGuard<'_, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: The guard holds exclusive lock ownership.
        unsafe { &mut *self.mutex.data.get() }
    }
}

impl<T> Drop for FutexGuard<'_, T> {
    #[inline]
    fn drop(&mut self) {
        if self.mutex.state.swap(UNLOCKED, Ordering::Release) == LOCKED_CONTENDED {
            let _ = futex::wake(&self.mutex.state, futex::Flags::PRIVATE, 1);
        }
    }
}

/// 8-byte aligned wrapper so `Seqlock<T>` can perform atomic `u64` + `u8` chunk copies without
/// non-atomic data races or prematurely materializing invalid bit patterns of `T`.
#[repr(C, align(8))]
struct Aligned8<T>(T);

/// Lock-free reader / serialized writer sequence lock for `Copy` telemetry snapshots.
///
/// Uses a 64-bit sequence counter and relaxed `AtomicU64`/`AtomicU8` word-wise transfers into
/// `MaybeUninit<T>`, calling `assume_init()` only after verifying an atomic `Acquire` fence and
/// matching even sequence numbers. Safe for arbitrary `T: Copy` including `bool` and `enum` fields.
pub struct Seqlock<T: Copy> {
    seq: AtomicU64,
    write_lock: FutexMutex<()>,
    data: Aligned8<UnsafeCell<T>>,
}

// SAFETY: Writers are mutually excluded by `write_lock`; all payload accesses are atomic and
// readers discard any torn copy before calling `assume_init()`.
unsafe impl<T: Copy + Send> Sync for Seqlock<T> {}
// SAFETY: Moving `Seqlock<T>` moves `T`.
unsafe impl<T: Copy + Send> Send for Seqlock<T> {}

impl<T: Copy> Seqlock<T> {
    #[inline]
    pub const fn new(val: T) -> Self {
        Self {
            seq: AtomicU64::new(0),
            write_lock: FutexMutex::new(()),
            data: Aligned8(UnsafeCell::new(val)),
        }
    }

    #[inline]
    unsafe fn write_payload_atomic(&self, val: T) {
        // Zero-initialize a stack staging buffer first so padding bytes of `T` are initialized.
        let mut src = Aligned8(MaybeUninit::<T>::zeroed());
        src.0.write(val);

        let src_base = (&raw const src.0).cast::<u8>();
        let dst_base = self.data.0.get().cast::<u8>();
        let total = size_of::<T>();
        let words = total / 8;

        for i in 0..words {
            // SAFETY: Both `src` and `self.data` are `align(8)` and `i * 8 + 8 <= size_of::<T>()`.
            let word = unsafe { src_base.add(i * 8).cast::<u64>().read() };
            let dst_atom = unsafe { &*dst_base.add(i * 8).cast::<AtomicU64>() };
            dst_atom.store(word, Ordering::Relaxed);
        }
        for i in (words * 8)..total {
            // SAFETY: `i < size_of::<T>()`.
            let byte = unsafe { src_base.add(i).read() };
            let dst_atom = unsafe { &*dst_base.add(i).cast::<AtomicU8>() };
            dst_atom.store(byte, Ordering::Relaxed);
        }
    }

    #[inline]
    unsafe fn read_payload_atomic(&self) -> MaybeUninit<T> {
        let mut dst = Aligned8(MaybeUninit::<T>::uninit());
        let src_base = self.data.0.get().cast::<u8>();
        let dst_base = (&raw mut dst.0).cast::<u8>();
        let total = size_of::<T>();
        let words = total / 8;

        for i in 0..words {
            // SAFETY: Both `self.data` and `dst` are `align(8)` and `i * 8 + 8 <= size_of::<T>()`.
            let src_atom = unsafe { &*src_base.add(i * 8).cast::<AtomicU64>() };
            let word = src_atom.load(Ordering::Relaxed);
            unsafe {
                dst_base.add(i * 8).cast::<u64>().write(word);
            }
        }
        for i in (words * 8)..total {
            // SAFETY: `i < size_of::<T>()`.
            let src_atom = unsafe { &*src_base.add(i).cast::<AtomicU8>() };
            let byte = src_atom.load(Ordering::Relaxed);
            unsafe {
                dst_base.add(i).write(byte);
            }
        }
        dst.0
    }

    /// Publishes a new value atomically with respect to readers.
    pub fn write(&self, val: T) {
        let _guard = self.write_lock.lock();
        let s = self.seq.load(Ordering::Relaxed);
        self.seq.store(s.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        // SAFETY: `write_lock` guarantees exclusive writer access; stores are atomic.
        unsafe {
            self.write_payload_atomic(val);
        }
        self.seq.store(s.wrapping_add(2), Ordering::Release);
    }

    /// Atomically updates the stored value in place under the writer lock.
    pub fn update<F: FnOnce(&mut T)>(&self, f: F) {
        let _guard = self.write_lock.lock();
        // SAFETY: `write_lock` excludes all other writers, so no concurrent mutation exists.
        let mut val = unsafe { self.read_payload_atomic().assume_init() };
        f(&mut val);
        let s = self.seq.load(Ordering::Relaxed);
        self.seq.store(s.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        // SAFETY: `write_lock` guarantees exclusive writer access; stores are atomic.
        unsafe {
            self.write_payload_atomic(val);
        }
        self.seq.store(s.wrapping_add(2), Ordering::Release);
    }

    /// Reads a consistent snapshot without taking any lock.
    #[inline]
    pub fn read(&self) -> T {
        loop {
            let s1 = self.seq.load(Ordering::Acquire);
            if (s1 & 1) != 0 {
                core::hint::spin_loop();
                continue;
            }
            // SAFETY: Atomic relaxed loads into `MaybeUninit<T>`; `assume_init()` is only called
            // after `fence(Acquire)` confirms `s1 == s2`.
            let raw = unsafe { self.read_payload_atomic() };
            fence(Ordering::Acquire);
            let s2 = self.seq.load(Ordering::Relaxed);
            if s1 == s2 {
                // SAFETY: Sequence counter was even and unchanged across the full atomic copy.
                return unsafe { raw.assume_init() };
            }
        }
    }
}
