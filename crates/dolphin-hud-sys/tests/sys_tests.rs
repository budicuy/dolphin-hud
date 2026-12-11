use core::ffi::c_void;
use core::fmt::Write;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use dolphin_hud_sys::{
    DynLib, FixedPool, FutexMutex, MmapBuf, Seqlock, StackString, StackVec, evdev, ffi, os, proc,
    thread,
};
use std::sync::Arc;

#[test]
fn test_stack_string_utf8_truncation_and_nul() {
    let mut s = StackString::<8>::new();
    s.push_str("68°C_extra");
    assert!(s.as_str().len() <= 7); // reserve 1 byte for NUL
    assert!(core::str::from_utf8(s.as_bytes()).is_ok());
    assert_eq!(unsafe { *s.as_c_str().add(s.len()) }, 0);
    assert_eq!(s.as_str(), "68°C_e");

    // Multi-byte boundary truncation test: '°' is 2 bytes (0xC2, 0xB0).
    // Capacity is 3 bytes (N=4). "68°" is 4 bytes, so it must truncate to "68" (2 bytes), not split '°'.
    let s2 = StackString::<4>::from_str_trunc("68°C");
    assert_eq!(s2.as_str(), "68");
    assert_eq!(unsafe { *s2.as_c_str().add(s2.len()) }, 0);

    // core::fmt::Write support
    let mut fmt_s = StackString::<32>::new();
    write!(fmt_s, "GPU {}°C {}%", 68, 94).unwrap();
    assert_eq!(fmt_s.as_str(), "GPU 68°C 94%");
    assert_eq!(fmt_s.as_cstr().to_str().unwrap(), "GPU 68°C 94%");
}

#[test]
fn test_stack_vec_push_pop_retain_and_drop() {
    let mut v = StackVec::<u32, 4>::new();
    assert!(v.is_empty());
    assert!(v.push(10));
    assert!(v.push(20));
    assert!(v.push(30));
    assert!(v.push(40));
    assert!(!v.push(50)); // full
    assert_eq!(v.as_slice(), &[10, 20, 30, 40]);
    v.retain(|x| *x % 20 == 0);
    assert_eq!(v.as_slice(), &[20, 40]);
    assert_eq!(v.pop(), Some(40));
    v.clear();
    assert!(v.is_empty());

    // Verify Drop runs for non-Copy items
    static DROPS: AtomicU32 = AtomicU32::new(0);
    struct DropCounter;
    impl Drop for DropCounter {
        fn drop(&mut self) {
            DROPS.fetch_add(1, Ordering::Relaxed);
        }
    }
    DROPS.store(0, Ordering::Relaxed);
    {
        let mut dv = StackVec::<DropCounter, 3>::new();
        assert!(dv.push(DropCounter));
        assert!(dv.push(DropCounter));
        assert!(dv.push(DropCounter));
        assert!(!dv.push(DropCounter)); // dropped immediately on failed push
        assert_eq!(DROPS.load(Ordering::Relaxed), 1);
    }
    assert_eq!(DROPS.load(Ordering::Relaxed), 4);
}

#[test]
fn test_seqlock_concurrent_no_torn_reads() {
    #[derive(Clone, Copy)]
    struct Payload {
        a: u64,
        b: u64,
        c: u64,
    }

    let lock = Arc::new(Seqlock::new(Payload {
        a: 0,
        b: 0,
        c: 0xA5A5,
    }));
    let done = Arc::new(AtomicBool::new(false));

    let mut readers = Vec::new();
    for _ in 0..2 {
        let l = Arc::clone(&lock);
        let d = Arc::clone(&done);
        readers.push(std::thread::spawn(move || {
            let mut reads = 0u64;
            while !d.load(Ordering::Acquire) || reads < 100 {
                let p = l.read();
                assert_eq!(p.b, p.a.wrapping_mul(3), "torn read on b");
                assert_eq!(p.c, p.a ^ 0xA5A5, "torn read on c");
                reads += 1;
            }
        }));
    }

    for i in 1u64..=50_000 {
        lock.write(Payload {
            a: i,
            b: i.wrapping_mul(3),
            c: i ^ 0xA5A5,
        });
    }
    done.store(true, Ordering::Release);

    for r in readers {
        r.join().unwrap();
    }

    let final_val = lock.read();
    assert_eq!(final_val.a, 50_000);
    assert_eq!(final_val.b, 150_000);
    assert_eq!(final_val.c, 50_000 ^ 0xA5A5);
}

#[test]
fn test_futex_mutex_mutual_exclusion() {
    let mutex = Arc::new(FutexMutex::new(0u64));
    let mut handles = Vec::new();
    for _ in 0..4 {
        let m = Arc::clone(&mutex);
        handles.push(std::thread::spawn(move || {
            for _ in 0..10_000 {
                let mut g = m.lock();
                *g += 1;
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(*mutex.lock(), 40_000);
}

#[test]
fn test_fixed_pool_capacity_and_retain() {
    let mut pool = FixedPool::<&'static str, 4>::new();
    assert!(pool.is_empty());
    assert!(pool.insert(10, "a").is_some());
    assert!(pool.insert(20, "b").is_some());
    assert!(pool.insert(30, "c").is_some());
    assert!(pool.insert(40, "d").is_some());
    assert!(pool.insert(50, "e").is_none()); // full
    assert_eq!(pool.len(), 4);

    // Updating existing key succeeds even when full
    assert!(pool.insert(20, "b2").is_some());
    assert_eq!(pool.get(20), Some(&"b2"));

    pool.retain(|k, _v| k == 10 || k == 30);
    assert_eq!(pool.len(), 2);
    assert_eq!(pool.get(10), Some(&"a"));
    assert_eq!(pool.get(20), None);
    assert_eq!(pool.get(30), Some(&"c"));
    assert_eq!(pool.get(40), None);

    // Re-insert succeeds into freed slots
    assert!(pool.insert(50, "e").is_some());
    assert_eq!(pool.remove(30), Some("c"));
    assert_eq!(pool.len(), 2);
}

#[test]
fn test_mmap_buf_zeroed_and_rw() {
    let mut buf = MmapBuf::alloc_zeroed(65536).expect("mmap");
    assert_eq!(buf.len(), 65536);
    assert!(buf.as_slice().iter().all(|&b| b == 0));
    buf.as_mut_slice()[65535] = 0xAB;
    assert_eq!(buf.as_slice()[65535], 0xAB);
    assert!(MmapBuf::alloc_zeroed(0).is_none());
}

#[test]
fn test_dynlib_missing_library_returns_none() {
    assert!(unsafe { DynLib::open(c"libnonexistent_dolphin_999.so.0") }.is_none());
}

#[test]
fn test_os_file_dir_time_and_env_ops() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let nested = tmp.path().join("a/b/c");
    let nested_str = nested.to_str().unwrap();
    assert!(os::mkdir_p(nested_str));
    assert!(os::stat_is_dir(nested_str));

    let file_tmp = nested.join("data.tmp");
    let file_final = nested.join("data.txt");
    let fd = os::open_create_trunc(file_tmp.to_str().unwrap(), 0o644).expect("create");
    assert!(os::pwrite_all(fd, b"hello dolphin", 0));
    os::close_fd(fd);

    assert!(os::rename_path(
        file_tmp.to_str().unwrap(),
        file_final.to_str().unwrap()
    ));
    assert_eq!(os::stat_size(file_final.to_str().unwrap()), Some(13));
    assert!(os::access_r(file_final.to_str().unwrap()));

    let rfd = os::open_ro(file_final.to_str().unwrap()).expect("open_ro");
    let mut buf = [0u8; 32];
    let n = os::pread_at(rfd, &mut buf, 6).expect("pread_at");
    assert_eq!(&buf[..n], b"dolphin");
    os::close_fd(rfd);

    let mut found = false;
    assert!(os::list_dir(nested_str, |name| {
        if name == "data.txt" {
            found = true;
        }
    }));
    assert!(found);

    assert!(os::unlink_path(file_final.to_str().unwrap()));
    assert!(!os::access_r(file_final.to_str().unwrap()));

    // Time & PID & env
    let t1 = os::monotonic_ns();
    thread::sleep_ms(5);
    let t2 = os::monotonic_ns();
    assert!(t2 > t1);
    assert!(os::realtime_sec() > 1_700_000_000);
    assert_eq!(os::getpid() as u32, std::process::id());
    assert!(os::get_env(b"PATH").is_some());
    assert!(os::get_env(b"DOLPHIN_NONEXISTENT_VAR_987654").is_none());
}

#[test]
fn test_thread_spawn_named_sets_comm() {
    struct Ctx {
        name: [u8; 16],
        len: usize,
        ran: AtomicBool,
    }

    extern "C" fn worker(arg: *mut c_void) -> *mut c_void {
        let ctx = unsafe { &mut *(arg as *mut Ctx) };
        if let Some(fd) = os::open_ro("/proc/thread-self/comm") {
            if let Some(n) = os::pread_at(fd, &mut ctx.name, 0) {
                ctx.len = n;
            }
            os::close_fd(fd);
        }
        ctx.ran.store(true, Ordering::Release);
        core::ptr::null_mut()
    }

    let mut ctx = Ctx {
        name: [0; 16],
        len: 0,
        ran: AtomicBool::new(false),
    };
    let handle = thread::spawn_named(
        b"dhud_test",
        worker,
        (&mut ctx as *mut Ctx).cast::<c_void>(),
    )
    .expect("spawn_named");
    let _ = handle.join();
    assert!(ctx.ran.load(Ordering::Acquire));
    let comm = core::str::from_utf8(&ctx.name[..ctx.len])
        .unwrap()
        .trim();
    assert_eq!(comm, "dhud_test");
}

#[test]
fn test_proc_spawn_piped_stdout_and_stdin() {
    let prog = c"/bin/cat";
    let argv = [prog.as_ptr().cast::<u8>(), core::ptr::null()];
    let envp = [core::ptr::null()];
    let mut child =
        unsafe { proc::spawn_piped(&argv, &envp, true, true, true) }.expect("spawn /bin/cat");
    assert!(child.pid() > 0);

    let stdin_fd = child.stdin_fd.expect("stdin");
    assert!(os::write_all_fd(stdin_fd, b"ping-dolphin"));
    child.close_stdin();

    let stdout_fd = child.stdout_fd.expect("stdout");
    let mut out = [0u8; 64];
    let mut total = 0usize;
    while let Some(n) = os::read_fd(stdout_fd, &mut out[total..]) {
        if n == 0 {
            break;
        }
        total += n;
    }
    assert_eq!(&out[..total], b"ping-dolphin");
    assert_eq!(child.wait(), Some(0));
}

#[test]
fn test_ffi_abi_struct_sizes_and_layouts() {
    // Vulkan loader layer ABI on x86_64 Linux (Khronos vk_layer.h)
    assert_eq!(size_of::<ffi::vulkan_abi::VkNegotiateLayerInterface>(), 48);
    assert_eq!(size_of::<ffi::vulkan_abi::VkLayerInstanceLink>(), 24);
    assert_eq!(size_of::<ffi::vulkan_abi::VkLayerDeviceLink>(), 24);
    assert_eq!(size_of::<ffi::vulkan_abi::VkLayerInstanceCreateInfo>(), 40);
    assert_eq!(size_of::<ffi::vulkan_abi::VkLayerDeviceCreateInfo>(), 32);
    assert_eq!(
        ffi::vulkan_abi::VK_STRUCTURE_TYPE_LOADER_INSTANCE_CREATE_INFO.as_raw(),
        47
    );
    assert_eq!(
        ffi::vulkan_abi::VK_STRUCTURE_TYPE_LOADER_DEVICE_CREATE_INFO.as_raw(),
        48
    );

    // Linux input_event on x86_64 is 24 bytes
    assert_eq!(size_of::<evdev::InputEventRaw>(), 24);

    // Xlib XEvent on x86_64 is 192 bytes (24 * c_long)
    assert_eq!(size_of::<ffi::x11::XEvent>(), 192);

    // NVML structs
    assert_eq!(size_of::<ffi::nvml::NvmlUtilization>(), 8);
    assert_eq!(size_of::<ffi::nvml::NvmlMemory>(), 24);
}

#[test]
fn test_seqlock_enum_bool_and_padding_concurrent() {
    #[repr(u8)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Mode {
        Alpha = 0,
        Beta = 1,
        Gamma = 2,
    }

    // Odd size (not a multiple of 8) with bool + enum + internal padding.
    #[derive(Clone, Copy)]
    struct OddSnap {
        active: bool,
        mode: Mode,
        seq_id: u64,
        tail: u8,
    }

    let lock = Arc::new(Seqlock::new(OddSnap {
        active: false,
        mode: Mode::Alpha,
        seq_id: 0,
        tail: 0,
    }));
    let done = Arc::new(AtomicBool::new(false));

    let mut readers = Vec::new();
    for _ in 0..2 {
        let l = Arc::clone(&lock);
        let d = Arc::clone(&done);
        readers.push(std::thread::spawn(move || {
            let mut count = 0u64;
            while !d.load(Ordering::Acquire) || count < 100 {
                let s = l.read();
                let expected_active = (s.seq_id & 1) == 1;
                let expected_mode = match s.seq_id % 3 {
                    0 => Mode::Alpha,
                    1 => Mode::Beta,
                    _ => Mode::Gamma,
                };
                assert_eq!(s.active, expected_active);
                assert_eq!(s.mode, expected_mode);
                assert_eq!(s.tail, (s.seq_id & 0xFF) as u8);
                count += 1;
            }
        }));
    }

    for i in 1u64..=40_000 {
        let mode = match i % 3 {
            0 => Mode::Alpha,
            1 => Mode::Beta,
            _ => Mode::Gamma,
        };
        lock.write(OddSnap {
            active: (i & 1) == 1,
            mode,
            seq_id: i,
            tail: (i & 0xFF) as u8,
        });
    }
    done.store(true, Ordering::Release);
    for r in readers {
        r.join().unwrap();
    }
    assert_eq!(lock.read().seq_id, 40_000);
}

#[test]
fn test_vulkan_abi_constants_and_pnext_walk() {
    use ffi::vulkan_abi::{
        VK_STRUCTURE_TYPE_LOADER_DEVICE_CREATE_INFO, VK_STRUCTURE_TYPE_LOADER_INSTANCE_CREATE_INFO,
        VkLayerDeviceCreateInfo, VkLayerDeviceCreateInfoUnion, VkLayerFunction,
        VkLayerInstanceCreateInfo, VkLayerInstanceCreateInfoUnion, VkNegotiateLayerStructType,
        find_layer_device_create_info, find_layer_instance_create_info,
    };

    assert_eq!(VkNegotiateLayerStructType::UNINITIALIZED.0, 0);
    assert_eq!(
        VkNegotiateLayerStructType::LAYER_NEGOTIATE_INTERFACE_STRUCT.0,
        1
    );
    assert_eq!(VkLayerFunction::VK_LAYER_LINK_INFO.0, 0);
    assert_eq!(VkLayerFunction::VK_LOADER_DATA_CALLBACK.0, 1);
    assert_eq!(
        VkLayerFunction::VK_LOADER_LAYER_CREATE_DEVICE_CALLBACK.0,
        2
    );
    assert_eq!(VkLayerFunction::VK_LOADER_FEATURES.0, 3);

    // Unknown/future loader function value must be skipped safely without UB.
    let target_inst = VkLayerInstanceCreateInfo {
        s_type: VK_STRUCTURE_TYPE_LOADER_INSTANCE_CREATE_INFO,
        p_next: core::ptr::null(),
        function: VkLayerFunction::VK_LAYER_LINK_INFO,
        u: VkLayerInstanceCreateInfoUnion {
            p_layer_info: core::ptr::null_mut(),
        },
    };
    let unknown_inst = VkLayerInstanceCreateInfo {
        s_type: VK_STRUCTURE_TYPE_LOADER_INSTANCE_CREATE_INFO,
        p_next: (&raw const target_inst).cast::<c_void>(),
        function: VkLayerFunction(99),
        u: VkLayerInstanceCreateInfoUnion { loader_features: 0 },
    };
    let found_inst =
        unsafe { find_layer_instance_create_info((&raw const unknown_inst).cast::<c_void>()) };
    assert_eq!(found_inst.cast_const(), &raw const target_inst);

    let target_dev = VkLayerDeviceCreateInfo {
        s_type: VK_STRUCTURE_TYPE_LOADER_DEVICE_CREATE_INFO,
        p_next: core::ptr::null(),
        function: VkLayerFunction::VK_LAYER_LINK_INFO,
        u: VkLayerDeviceCreateInfoUnion {
            p_layer_info: core::ptr::null_mut(),
        },
    };
    let other_dev = VkLayerDeviceCreateInfo {
        s_type: VK_STRUCTURE_TYPE_LOADER_DEVICE_CREATE_INFO,
        p_next: (&raw const target_dev).cast::<c_void>(),
        function: VkLayerFunction::VK_LOADER_DATA_CALLBACK,
        u: VkLayerDeviceCreateInfoUnion {
            pfn_set_device_loader_data: core::ptr::null_mut(),
        },
    };
    let found_dev =
        unsafe { find_layer_device_create_info((&raw const other_dev).cast::<c_void>()) };
    assert_eq!(found_dev.cast_const(), &raw const target_dev);
}

#[test]
fn test_thread_spawn_named_concurrent_burst() {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    extern "C" fn inc(_arg: *mut c_void) -> *mut c_void {
        COUNTER.fetch_add(1, Ordering::Relaxed);
        core::ptr::null_mut()
    }

    COUNTER.store(0, Ordering::Relaxed);
    let mut spawners = Vec::new();
    for _ in 0..8 {
        spawners.push(std::thread::spawn(|| {
            let h = thread::spawn_named(b"dhud_burst", inc, core::ptr::null_mut())
                .expect("spawn_named");
            let _ = h.join();
        }));
    }
    for s in spawners {
        s.join().unwrap();
    }
    assert_eq!(COUNTER.load(Ordering::Relaxed), 8);
}

#[test]
fn test_child_process_kill_wait_and_evdev_empty() {
    let prog = c"/bin/cat";
    let argv = [prog.as_ptr().cast::<u8>(), core::ptr::null()];
    let envp = [core::ptr::null()];
    let mut child =
        unsafe { proc::spawn_piped(&argv, &envp, true, false, false) }.expect("spawn /bin/cat");
    assert!(child.pid() > 0);
    assert!(child.try_wait().is_none());
    let code = child.kill_wait();
    assert!(code.is_some());
    assert!(child.try_wait().is_none());

    // Empty EvdevHub poll returns 0 cleanly, and probe does not panic.
    let mut hub = evdev::EvdevHub::empty();
    let mut evs = [evdev::EvdevEvent::default(); 4];
    assert_eq!(hub.poll_events(&mut evs), 0);
    let _ = evdev::EvdevHub::probe_readable_count();

    // Truncated multi-byte UTF-8 tail produces a single '?' replacement.
    let lossy = StackString::<16>::from_c_bytes_lossy(b"ok\xE2\x82");
    assert_eq!(lossy.as_str(), "ok?");
}
