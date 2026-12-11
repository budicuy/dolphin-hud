use core::ffi::{CStr, c_void};
use core::mem::{size_of, transmute_copy};

/// RAII wrapper around a dynamically loaded shared object (`dlopen(RTLD_NOW | RTLD_LOCAL)`).
///
/// Used lazily for optional libraries (`libnvidia-ml.so.1`, `libX11.so.6`, `libvulkan.so.1`) so
/// none of them appear in `DT_NEEDED`.
pub struct DynLib {
    handle: *mut c_void,
}

// SAFETY: Dynamic loader handles are process-global opaque pointers safe to share across threads.
unsafe impl Send for DynLib {}
// SAFETY: `dlsym` on a loaded handle is thread-safe under glibc.
unsafe impl Sync for DynLib {}

impl DynLib {
    /// Opens a shared library by soname or path using `RTLD_NOW | RTLD_LOCAL`.
    ///
    /// # Safety
    /// Executing the target library's constructors (`DT_INIT`) runs foreign code.
    pub unsafe fn open(soname: &CStr) -> Option<Self> {
        let handle = unsafe { libc::dlopen(soname.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if handle.is_null() {
            None
        } else {
            Some(Self { handle })
        }
    }

    /// Resolves a raw symbol pointer from this library, or null if not found.
    ///
    /// # Safety
    /// Caller must ensure `self.handle` is valid (guaranteed while `self` is alive).
    #[inline]
    pub unsafe fn symbol_raw(&self, name: &CStr) -> *mut c_void {
        unsafe { libc::dlsym(self.handle, name.as_ptr()) }
    }

    /// Resolves a typed symbol (typically an `extern "C" fn(...)` pointer) from this library.
    ///
    /// Returns `None` if the symbol is missing or `size_of::<T>() != size_of::<*mut c_void>()`.
    ///
    /// # Safety
    /// `T` must match the exact ABI signature of the exported symbol.
    #[inline]
    pub unsafe fn symbol<T: Copy>(&self, name: &CStr) -> Option<T> {
        if size_of::<T>() != size_of::<*mut c_void>() {
            return None;
        }
        let ptr = unsafe { self.symbol_raw(name) };
        if ptr.is_null() {
            return None;
        }
        Some(unsafe { transmute_copy::<*mut c_void, T>(&ptr) })
    }
}

impl Drop for DynLib {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: `self.handle` was returned by `dlopen` and is owned uniquely by `self`.
            unsafe {
                let _ = libc::dlclose(self.handle);
            }
            self.handle = core::ptr::null_mut();
        }
    }
}

/// Resolves the next occurrence of a symbol in the dynamic link order (`RTLD_NEXT`),
/// used for intercepting OpenGL GLX/EGL entrypoints without linking `libGL`/`libEGL`.
///
/// # Safety
/// Caller must ensure any returned pointer is cast to its exact ABI signature.
#[inline]
pub unsafe fn dlsym_next(name: &CStr) -> *mut c_void {
    unsafe { libc::dlsym(libc::RTLD_NEXT, name.as_ptr()) }
}
