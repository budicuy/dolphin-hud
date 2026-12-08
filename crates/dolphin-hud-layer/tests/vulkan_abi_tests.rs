use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[test]
fn launcher_path_resolution_env_sanitization_and_container_host_bridge() {
    let ui_bin =
        dolphin_hud::launcher::resolve_ui_binary_path(Path::new("/opt/dolphin-hud/libdolphin_hud.so"));
    assert_eq!(ui_bin, Path::new("/opt/dolphin-hud/dolphin-hud-ui"));

    let mut env_map = HashMap::from([
        ("DOLPHIN_HUD".to_string(), "1".to_string()),
        (
            "VK_INSTANCE_LAYERS".to_string(),
            "VK_LAYER_DOLPHIN_HUD_overlay:VK_LAYER_OTHER".to_string(),
        ),
        (
            "LD_PRELOAD".to_string(),
            "/tmp/libdolphin_hud.so:/other.so".to_string(),
        ),
    ]);
    dolphin_hud::launcher::sanitize_ui_child_env(&mut env_map);
    assert_eq!(
        env_map.get("DISABLE_DOLPHIN_HUD").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        env_map.get("VK_INSTANCE_LAYERS").map(String::as_str),
        Some("VK_LAYER_OTHER")
    );
    assert!(!env_map.contains_key("DOLPHIN_HUD"));
    assert!(!env_map.contains_key("LD_PRELOAD"));

    // Uji helper konstruksi LD_LIBRARY_PATH container host bridge
    let paths =
        dolphin_hud::launcher::build_container_host_lib_paths(Path::new("/nonexistent_host_marker"));
    assert!(paths.is_none());
}

#[test]
fn locate_ui_binary_uses_local_share_dolphin_hud_and_ignores_legacy_lib_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().to_path_buf();

    // Legacy .local/lib/dolphin-hud directory must be ignored
    let legacy_lib_ui = home.join(".local/lib/dolphin-hud/dolphin-hud-ui");
    std::fs::create_dir_all(legacy_lib_ui.parent().unwrap()).unwrap();
    std::fs::write(&legacy_lib_ui, b"dummy").unwrap();

    assert_eq!(
        dolphin_hud::launcher::locate_ui_binary_with(None, Some(home.clone())),
        PathBuf::from("dolphin-hud-ui")
    );

    // Canonical .local/share/dolphin-hud/dolphin-hud-ui must be discovered
    let share_ui = home.join(".local/share/dolphin-hud/dolphin-hud-ui");
    std::fs::create_dir_all(share_ui.parent().unwrap()).unwrap();
    std::fs::write(&share_ui, b"dummy").unwrap();

    assert_eq!(
        dolphin_hud::launcher::locate_ui_binary_with(None, Some(home)),
        share_ui
    );
}

#[test]
fn vulkan_layer_negotiation_and_proc_addr_dispatch_tables() {
    // Uji vkGetInstanceProcAddr mengekspor seluruh instance/surface hooks & tolak simbol tak dikenal
    for sym in [
        c"vkCreateInstance",
        c"vkDestroyInstance",
        c"vkGetInstanceProcAddr",
        c"vkCreateXlibSurfaceKHR",
        c"vkCreateXcbSurfaceKHR",
        c"vkCreateWaylandSurfaceKHR",
        c"vkDestroySurfaceKHR",
        c"vkCreateDevice",
        c"vkDestroyDevice",
        c"vkCreateSwapchainKHR",
        c"vkDestroySwapchainKHR",
        c"vkQueuePresentKHR",
    ] {
        assert!(
            unsafe { dolphin_hud::vk_get_instance_proc_addr(std::ptr::null_mut(), sym.as_ptr()) }
                .is_some()
        );
    }
    assert!(
        unsafe {
            dolphin_hud::vk_get_instance_proc_addr(
                std::ptr::null_mut(),
                c"vkNonExistentDolphinHudFn".as_ptr(),
            )
        }
        .is_none()
    );

    // Uji vkGetDeviceProcAddr mengekspor device hooks & TIDAK mengekspor surface instance hooks
    assert!(
        unsafe {
            dolphin_hud::vk_get_device_proc_addr(
                std::ptr::null_mut(),
                c"vkCreateSwapchainKHR".as_ptr(),
            )
        }
        .is_some()
    );
    assert!(
        unsafe {
            dolphin_hud::vk_get_device_proc_addr(
                std::ptr::null_mut(),
                c"vkQueuePresentKHR".as_ptr(),
            )
        }
        .is_some()
    );
    assert!(
        unsafe {
            dolphin_hud::vk_get_device_proc_addr(
                std::ptr::null_mut(),
                c"vkCreateXlibSurfaceKHR".as_ptr(),
            )
        }
        .is_none()
    );
    assert!(
        unsafe {
            dolphin_hud::vk_get_device_proc_addr(
                std::ptr::null_mut(),
                c"vkCreateWaylandSurfaceKHR".as_ptr(),
            )
        }
        .is_none()
    );
}

#[test]
fn spirv_magic_runtime_actions_resize_generation_and_capture_format_mapping() {
    // 1. Verifikasi embedded SPIR-V quad shaders memiliki magic word little-endian 0x07230203
    assert!(dolphin_hud::vulkan::blit::verify_spirv_shaders_valid());

    // 2. Uji vkNegotiateLoaderLayerInterfaceVersion (struct v2 diterima, v1/null ditolak)
    //    & mapping VkFormat capture ke PixelFormat
    assert!(dolphin_hud::vulkan::hooks::verify_loader_negotiation_contract());
    assert!(
        dolphin_hud::vulkan::capture::map_vk_format_to_pixel_format(44 /* B8G8R8A8_UNORM */)
            .is_some()
    );
    assert!(
        dolphin_hud::vulkan::capture::map_vk_format_to_pixel_format(37 /* R8G8B8A8_UNORM */)
            .is_some()
    );
    assert!(dolphin_hud::vulkan::capture::map_vk_format_to_pixel_format(0).is_none());

    // 3. Uji LayerRuntime memproses ke-4 InputAction & menolak frame slot stale generation saat resize (Review Focus #5)
    let mut rt = dolphin_hud::runtime::LayerRuntime::new_for_test();
    assert!(rt.test_actions_and_generation_resize_guard());
}

#[test]
fn runtime_config_sync_only_on_real_change_and_vulkan_slot_isolation() {
    let mut rt = dolphin_hud::runtime::LayerRuntime::new_for_test();
    // Simulate IPC pair so LayerToUiMsg emission can be inspected directly
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("layer_sync.sock");
    let server = dolphin_hud_ipc::IpcServer::bind(&sock).unwrap();
    let mut client = dolphin_hud_ipc::IpcClient::connect(&sock).unwrap();
    client.set_nonblocking(true).unwrap();
    let conn = server.accept_verified().unwrap();
    conn.set_nonblocking(true).unwrap();
    rt.attach_ipc_for_test(conn);

    // Pump initial frame -> sends Init (1 msg), no extra ConfigSync even if grabbed/stationary
    rt.pump_frame(1280, 720, "VULKAN");
    let mut buf = vec![0_u8; 65_600];
    let mut kinds = Vec::new();
    while let Ok((n, _)) = client.recv_msg(&mut buf) {
        if n == 0 {
            break;
        }
        kinds.push(dolphin_hud_ipc::LayerToUiMsg::decode(&buf[..n]).unwrap());
    }
    assert!(matches!(
        kinds.first(),
        Some(dolphin_hud_ipc::LayerToUiMsg::Init { .. })
    ));
    assert!(
        !kinds
            .iter()
            .any(|m| matches!(m, dolphin_hud_ipc::LayerToUiMsg::ConfigSync(_)))
    );

    // Simulate hotkey toggle inside input manager (grabbed == false!) -> MUST emit ConfigSync once
    assert!(rt.test_key_event_triggers_config_sync_once(88 /* KEY_F12 */));
    let mut synced = 0usize;
    while let Ok((n, _)) = client.recv_msg(&mut buf) {
        if n == 0 {
            break;
        }
        if matches!(
            dolphin_hud_ipc::LayerToUiMsg::decode(&buf[..n]).unwrap(),
            dolphin_hud_ipc::LayerToUiMsg::ConfigSync(_)
        ) {
            synced += 1;
        }
    }
    assert_eq!(synced, 1);

    // Per-swapchain-slot overlay upload tracker must keep slot 0/1/2 isolated cleanly
    let mut tracker = dolphin_hud::vulkan::blit::OverlaySlotSyncTracker::new(3);
    assert!(tracker.needs_upload(0, 1280, 720, 1));
    tracker.mark_uploaded(0, 1280, 720, 1);
    assert!(!tracker.needs_upload(0, 1280, 720, 1));
    // Slot 1 still hasn't received gen=1 on the GPU!
    assert!(tracker.needs_upload(1, 1280, 720, 1));
    assert!(tracker.needs_upload(2, 1280, 720, 1));
}

#[test]
fn proc_self_maps_parser_handles_spaces_anon_and_resolves_self() {
    let sample = "\
00400000-00401000 r-xp 00000000 08:01 123 /tmp/my game/libdolphin_hud.so\n\
00500000-00502000 rw-p 00000000 00:00 0 [heap]\n\
00600000-00604000 r-xp 00000000 08:01 456 /opt/deleted/libx.so (deleted)\n";
    assert_eq!(
        dolphin_hud::launcher::parse_maps_path_for_addr(sample, 0x0040_0500),
        Some(PathBuf::from("/tmp/my game/libdolphin_hud.so"))
    );
    assert_eq!(
        dolphin_hud::launcher::parse_maps_path_for_addr(sample, 0x0050_0100),
        None
    );
    assert_eq!(
        dolphin_hud::launcher::parse_maps_path_for_addr(sample, 0x0060_0100),
        Some(PathBuf::from("/opt/deleted/libx.so"))
    );
    let resolved =
        dolphin_hud::launcher::resolve_self_so_path().expect("resolve self executable/so path");
    assert!(resolved.exists());
}

#[test]
fn runtime_chunks_ui_input_events_above_256_without_dropping() {
    let mut rt = dolphin_hud::runtime::LayerRuntime::new_for_test();
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("chunk_events.sock");
    let server = dolphin_hud_ipc::IpcServer::bind(&sock).unwrap();
    let mut client = dolphin_hud_ipc::IpcClient::connect(&sock).unwrap();
    client.set_nonblocking(true).unwrap();
    let conn = server.accept_verified().unwrap();
    conn.set_nonblocking(true).unwrap();
    rt.attach_ipc_for_test(conn);

    let burst: Vec<dolphin_hud_input::UiInputEvent> = (0..300)
        .map(|i| dolphin_hud_input::UiInputEvent::MouseMove {
            x: i as f32,
            y: i as f32,
        })
        .collect();
    let sent = rt.push_ui_events(&burst);
    assert_eq!(sent, 300);

    let mut buf = vec![0_u8; 65_600];
    let mut chunk_sizes = Vec::new();
    while let Ok((n, _)) = client.recv_msg(&mut buf) {
        if n == 0 {
            break;
        }
        if let dolphin_hud_ipc::LayerToUiMsg::InputEvents(evs) =
            dolphin_hud_ipc::LayerToUiMsg::decode(&buf[..n]).unwrap()
        {
            chunk_sizes.push(evs.len());
        }
    }
    assert_eq!(chunk_sizes, vec![256, 44]);
}

#[test]
fn external_overlay_ipc_disables_grabs_and_debounces_f12_reopen() {
    let mut rt = dolphin_hud::runtime::LayerRuntime::new_for_test();
    rt.notify_surface_swapchain(dolphin_hud_input::SurfaceBackendType::X11, 0x1234);
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("ext_overlay.sock");
    let server = dolphin_hud_ipc::IpcServer::bind(&sock).unwrap();
    let mut client = dolphin_hud_ipc::IpcClient::connect(&sock).unwrap();
    client.set_nonblocking(true).unwrap();
    let conn = server.accept_verified().unwrap();
    conn.set_nonblocking(true).unwrap();
    rt.attach_ipc_for_test(conn);

    // Open GUI via F12
    assert!(rt.test_key_event_triggers_config_sync_once(88 /* KEY_F12 */));
    assert!(rt.config.gui_open);
    assert!(rt.input.should_use_x11_grab(true));

    // UI daemon activates external Wayland overlay -> Layer must disable in-process grabs
    let on_msg = dolphin_hud_ipc::UiToLayerMsg::ExternalOverlayActive(true)
        .encode()
        .unwrap();
    client.send_msg(&on_msg, &[]).unwrap();
    rt.pump_frame(1280, 720, "VULKAN");
    assert!(rt.input.is_external_overlay_active());
    assert!(!rt.input.should_use_x11_grab(true));

    // UI daemon closes GUI & releases external overlay -> Layer closes GUI and arms debounce
    let mut closed_cfg = rt.config.clone();
    closed_cfg.gui_open = false;
    let off_msg = dolphin_hud_ipc::UiToLayerMsg::ExternalOverlayActive(false)
        .encode()
        .unwrap();
    let cfg_msg = dolphin_hud_ipc::UiToLayerMsg::ConfigUpdated(closed_cfg)
        .encode()
        .unwrap();
    client.send_msg(&off_msg, &[]).unwrap();
    client.send_msg(&cfg_msg, &[]).unwrap();
    rt.pump_frame(1280, 720, "VULKAN");
    assert!(!rt.input.is_external_overlay_active());
    assert!(!rt.config.gui_open);
    assert!(rt.is_gui_reopen_debounced());

    // Phantom F12-still-held edge right after focus return must be suppressed by debounce!
    assert!(!rt.test_key_event_triggers_config_sync_once(88));
    assert!(!rt.config.gui_open);

    // After debounce expires, intentional F12 re-opens GUI cleanly
    rt.clear_gui_reopen_debounce_for_test();
    assert!(!rt.is_gui_reopen_debounced());
    assert!(rt.test_key_event_triggers_config_sync_once(88));
    assert!(rt.config.gui_open);
}

#[test]
fn vulkan_hooks_clamp_group_count_and_guard_null_dispatch_key() {
    use dolphin_hud::vulkan::hooks::clamp_device_group_count;
    use dolphin_hud::vulkan::swapchain::dispatch_key_from_raw;

    assert_eq!(clamp_device_group_count(2, 32), 2);
    assert_eq!(clamp_device_group_count(99, 32), 32);
    assert_eq!(unsafe { dispatch_key_from_raw(0) }, 0);
}

#[test]
fn vulkan_positioned_overlay_viewport_and_subrect_shm_sync() {
    use ash::vk;
    use dolphin_hud::runtime::OverlayFrameSync;
    use dolphin_hud::vulkan::blit::compute_vk_overlay_viewport;
    use dolphin_hud_ipc::protocol::{FrameBackendKind, ShmSlotMeta};

    let (vp, scissor) = compute_vk_overlay_viewport(
        vk::Extent2D {
            width: 1280,
            height: 720,
        },
        16,
        20,
        320,
        140,
    );
    assert_eq!(
        (vp.x, vp.y, vp.width, vp.height),
        (16.0, 20.0, 320.0, 140.0)
    );
    assert_eq!(
        (
            scissor.offset.x,
            scissor.offset.y,
            scissor.extent.width,
            scissor.extent.height
        ),
        (16, 20, 320, 140)
    );

    let mut sync = OverlayFrameSync::default();
    sync.reset_for_resize(1280, 720);
    let meta = ShmSlotMeta {
        modifier: 0,
        generation: 1,
        slot_index: 0,
        dst_x: 16,
        dst_y: 20,
        width: 4,
        height: 4,
        stride: 16,
        fourcc: 0x3432_5241,
        byte_len: 64,
        backend: FrameBackendKind::MemfdRgba,
    };
    assert!(sync.accept_metadata_only(&meta, &[255_u8; 64]));
    assert_eq!(
        (
            sync.latest.dst_x,
            sync.latest.dst_y,
            sync.latest.width,
            sync.latest.height
        ),
        (16, 20, 4, 4)
    );

    // Regression: switching presets (e.g. Minimal -> Advance) can reallocate SHM FD;
    // reset_generation() ensures generation=1 from the new ring is accepted immediately.
    let mut high_meta = meta;
    high_meta.generation = 42;
    assert!(sync.accept_metadata_only(&high_meta, &[255_u8; 64]));
    assert!(!sync.accept_metadata_only(&meta, &[255_u8; 64]));
    sync.reset_generation();
    let mut resized_meta = meta;
    resized_meta.dst_x = 500;
    resized_meta.generation = 1;
    assert!(sync.accept_metadata_only(&resized_meta, &[255_u8; 64]));
    assert_eq!(sync.latest.dst_x, 500);
}
