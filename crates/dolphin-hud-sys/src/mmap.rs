use core::ptr::NonNull;
use rustix::mm::{MapFlags, ProtFlags, mmap_anonymous, munmap};

/// RAII anonymous `mmap` byte buffer for large transient allocations (screenshots, recorder rings,
/// PNG deflate scratch windows) that returns pages directly to the OS on drop.
pub struct MmapBuf {
    ptr: NonNull<u8>,
    len: usize,
}

// SAFETY: `MmapBuf` owns its private anonymous mapping exclusively.
unsafe impl Send for MmapBuf {}
// SAFETY: Shared references only expose immutable `&[u8]` slices.
unsafe impl Sync for MmapBuf {}

impl MmapBuf {
    /// Allocates `len` zero-initialized bytes via `mmap(MAP_PRIVATE | MAP_ANONYMOUS)`.
    /// Returns `None` if `len == 0` or the kernel rejects the mapping.
    pub fn alloc_zeroed(len: usize) -> Option<Self> {
        if len == 0 || len > isize::MAX as usize {
            return None;
        }
        // SAFETY: Null hint address with MAP_PRIVATE | MAP_ANONYMOUS creates a fresh zeroed mapping.
        let raw = unsafe {
            mmap_anonymous(
                core::ptr::null_mut(),
                len,
                ProtFlags::READ | ProtFlags::WRITE,
                MapFlags::PRIVATE,
            )
            .ok()?
        };
        let ptr = NonNull::new(raw.cast::<u8>())?;
        Some(Self { ptr, len })
    }

    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn as_ptr(&self) -> *const u8 {
        self.ptr.as_ptr()
    }

    #[inline]
    pub fn as_mut_ptr(&mut self) -> *mut u8 {
        self.ptr.as_ptr()
    }

    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: `ptr` points to `len` readable initialized bytes for the lifetime of `self`.
        unsafe { core::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: `ptr` points to `len` writable bytes exclusively owned by `self`.
        unsafe { core::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for MmapBuf {
    fn drop(&mut self) {
        // SAFETY: `ptr` and `len` were returned by `mmap_anonymous` and have not been unmapped.
        unsafe {
            let _ = munmap(self.ptr.as_ptr().cast(), self.len);
        }
    }
}
