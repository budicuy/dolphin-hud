#![cfg_attr(not(any(test, debug_assertions)), no_std)]
#![cfg_attr(not(any(test, debug_assertions)), no_main)]

#[cfg(not(any(test, debug_assertions)))]
struct NoAlloc;

#[cfg(not(any(test, debug_assertions)))]
unsafe impl core::alloc::GlobalAlloc for NoAlloc {
    unsafe fn alloc(&self, _layout: core::alloc::Layout) -> *mut u8 {
        core::ptr::null_mut()
    }

    unsafe fn dealloc(&self, _ptr: *mut u8, _layout: core::alloc::Layout) {}
}

#[cfg(not(any(test, debug_assertions)))]
#[global_allocator]
static ALLOC: NoAlloc = NoAlloc;

#[cfg(not(any(test, debug_assertions)))]
#[unsafe(no_mangle)]
extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    const MAX_ARGS: usize = 128;
    if argc > MAX_ARGS as i32 {
        let _ = dolphin_hud_sys::os::write_all_fd(
            2,
            b"error: too many arguments (maximum 128)\n",
        );
        return 2;
    }

    let mut slices = [""; MAX_ARGS];
    let mut count = 0usize;

    if argc > 0 && !argv.is_null() {
        let n = argc as usize;
        for slot in slices.iter_mut().take(n) {
            // SAFETY: `argv` contains `argc` valid NUL-terminated C string pointers provided by crt0.
            let ptr = unsafe { *argv.add(count) };
            if ptr.is_null() {
                break;
            }
            // SAFETY: Each `argv[i]` is a NUL-terminated C string.
            let cstr = unsafe { core::ffi::CStr::from_ptr(ptr.cast::<core::ffi::c_char>()) };
            *slot = cstr.to_str().unwrap_or("");
            count += 1;
        }
    }

    dolphin_hud_cli::run_cli(&slices[..count])
}

#[cfg(not(any(test, debug_assertions)))]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    dolphin_hud_sys::os::abort()
}

#[cfg(not(any(test, debug_assertions)))]
#[unsafe(no_mangle)]
extern "C" fn rust_eh_personality() {}

#[cfg(any(test, debug_assertions))]
fn main() {
    let raw: std::vec::Vec<std::string::String> = std::env::args().collect();
    let refs: std::vec::Vec<&str> = raw.iter().map(std::string::String::as_str).collect();
    let code = dolphin_hud_cli::run_cli(&refs);
    if code != 0 {
        std::process::exit(code);
    }
}
