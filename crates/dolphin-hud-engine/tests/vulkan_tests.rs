use ash::vk;
use dolphin_hud_engine::vulkan::color::{
    HUD_FRAG_SPV, HUD_VERT_SPV, HudPushConstants, SwapchainColorMode, TONEMAP_FRAG_SPV,
    TONEMAP_VERT_SPV, TonemapPushConstants, classify_swapchain_color_mode, is_valid_spirv,
};
use dolphin_hud_engine::vulkan::registry::{
    DeviceEntry, InstanceEntry, QueueEntry, RequestedQueue, SurfaceEntry, SwapchainEntry,
    VulkanRegistry, select_requested_graphics_family, select_requested_graphics_family_raw,
};

#[test]
fn test_classify_swapchain_color_mode_sdr_and_hdr() {
    assert_eq!(
        classify_swapchain_color_mode(
            vk::Format::B8G8R8A8_SRGB,
            vk::ColorSpaceKHR::SRGB_NONLINEAR
        ),
        SwapchainColorMode::SrgbSwapchain
    );
    assert_eq!(
        classify_swapchain_color_mode(
            vk::Format::R8G8B8A8_SRGB,
            vk::ColorSpaceKHR::SRGB_NONLINEAR
        ),
        SwapchainColorMode::SrgbSwapchain
    );
    assert_eq!(
        classify_swapchain_color_mode(
            vk::Format::B8G8R8A8_UNORM,
            vk::ColorSpaceKHR::SRGB_NONLINEAR
        ),
        SwapchainColorMode::UnormSdr
    );
    assert_eq!(
        classify_swapchain_color_mode(
            vk::Format::A2B10G10R10_UNORM_PACK32,
            vk::ColorSpaceKHR::HDR10_ST2084_EXT
        ),
        SwapchainColorMode::Hdr10PqBt2020
    );
    assert_eq!(
        classify_swapchain_color_mode(
            vk::Format::R16G16B16A16_SFLOAT,
            vk::ColorSpaceKHR::EXTENDED_SRGB_LINEAR_EXT
        ),
        SwapchainColorMode::ScRgbLinear
    );
    assert!(!SwapchainColorMode::SrgbSwapchain.is_hdr());
    assert!(!SwapchainColorMode::UnormSdr.is_hdr());
    assert!(SwapchainColorMode::Hdr10PqBt2020.is_hdr());
    assert!(SwapchainColorMode::ScRgbLinear.is_hdr());
}

#[test]
fn test_compute_only_device_skips_graphics_queue() {
    let family_props = [
        vk::QueueFamilyProperties {
            queue_flags: vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE,
            queue_count: 16,
            ..Default::default()
        },
        vk::QueueFamilyProperties {
            queue_flags: vk::QueueFlags::COMPUTE | vk::QueueFlags::TRANSFER,
            queue_count: 8,
            ..Default::default()
        },
    ];

    // App requests ONLY compute family 1 -> must NOT pick family 0.
    let compute_only = [RequestedQueue {
        family_index: 1,
        queue_count: 1,
    }];
    assert_eq!(
        select_requested_graphics_family(&compute_only, &family_props),
        None
    );

    // Zero queue_count on graphics family 0 must also be ignored.
    let zero_count = [RequestedQueue {
        family_index: 0,
        queue_count: 0,
    }];
    assert_eq!(
        select_requested_graphics_family(&zero_count, &family_props),
        None
    );

    // Requesting family 1 + family 0 selects family 0.
    let with_gfx = [
        RequestedQueue {
            family_index: 1,
            queue_count: 1,
        },
        RequestedQueue {
            family_index: 0,
            queue_count: 1,
        },
    ];
    assert_eq!(
        select_requested_graphics_family(&with_gfx, &family_props),
        Some(0)
    );

    // Raw VkDeviceCreateInfo check for compute-only device.
    let prio = [1.0f32];
    let qcis = [vk::DeviceQueueCreateInfo {
        queue_family_index: 1,
        queue_count: 1,
        p_queue_priorities: prio.as_ptr(),
        ..Default::default()
    }];
    let dci = vk::DeviceCreateInfo {
        queue_create_info_count: qcis.len() as u32,
        p_queue_create_infos: qcis.as_ptr(),
        ..Default::default()
    };
    assert_eq!(
        unsafe { select_requested_graphics_family_raw(&dci, &family_props) },
        None
    );
}

#[test]
fn test_scoped_destroy_instance_preserves_active_recorder() {
    let mut reg = VulkanRegistry::new();

    let inst_a = 0x1000u64;
    let inst_b = 0x2000u64;
    let dev_a = 0xA000u64;
    let surf_a = 0xA100u64;
    let surf_b = 0xB100u64;
    let sc_a = 0xA200u64;

    assert!(reg.register_instance(InstanceEntry::new(inst_a)));
    assert!(reg.register_instance(InstanceEntry::new(inst_b)));
    assert!(reg.register_device(DeviceEntry::new(dev_a, inst_a, Some(0))));
    assert!(reg.register_surface(SurfaceEntry::new(surf_a, inst_a)));
    assert!(reg.register_surface(SurfaceEntry::new(surf_b, inst_b)));
    assert!(reg.register_swapchain(SwapchainEntry::new(
        sc_a,
        dev_a,
        inst_a,
        surf_a,
        1920,
        1080,
        vk::Format::B8G8R8A8_SRGB,
        vk::ColorSpaceKHR::SRGB_NONLINEAR,
    )));

    // Destroying temporary instance B clears only B's surface; A's surface & swapchain stay intact
    // and active recorders must NOT be stopped.
    let out_b = reg.destroy_instance(inst_b);
    assert!(!out_b.should_stop_recorders);
    assert_eq!(out_b.remaining_swapchains, 1);
    assert!(!reg.has_surface(surf_b));
    assert!(reg.has_surface(surf_a));
    assert!(reg.has_swapchain(sc_a));

    // Destroying A's last active swapchain signals recorders to stop.
    let out_sc = reg.destroy_swapchain(sc_a);
    assert!(out_sc.should_stop_recorders);
    assert_eq!(out_sc.remaining_swapchains, 0);
    assert!(!reg.has_swapchain(sc_a));

    // Destroying A afterwards has 0 removed swapchains -> should_stop_recorders == false.
    let out_a = reg.destroy_instance(inst_a);
    assert!(!out_a.should_stop_recorders);
    assert_eq!(reg.surface_count(), 0);
    assert_eq!(reg.device_count(), 0);
    assert_eq!(reg.instance_count(), 0);
}

#[test]
fn test_spirv_shaders_valid_magic_and_push_constant_sizes() {
    assert!(is_valid_spirv(HUD_VERT_SPV));
    assert!(is_valid_spirv(HUD_FRAG_SPV));
    assert!(is_valid_spirv(TONEMAP_VERT_SPV));
    assert!(is_valid_spirv(TONEMAP_FRAG_SPV));
    assert_eq!(core::mem::size_of::<HudPushConstants>(), 16);
    assert_eq!(core::mem::size_of::<TonemapPushConstants>(), 8);
}

#[test]
fn test_scoped_destroy_device_preserves_other_devices() {
    let mut reg = VulkanRegistry::new();
    let inst = 0x100u64;
    let dev_gfx = 0x200u64;
    let dev_compute = 0x201u64;
    let surf = 0x300u64;
    let sc = 0x400u64;

    assert!(reg.register_instance(InstanceEntry::new(inst)));
    assert!(reg.register_device(DeviceEntry::new(dev_gfx, inst, Some(0))));
    assert!(reg.register_device(DeviceEntry::new(dev_compute, inst, None)));
    assert!(reg.register_queue(QueueEntry {
        queue_key: 0x500,
        device_key: dev_gfx,
        instance_key: inst,
        family_index: 0,
    }));
    assert!(reg.register_queue(QueueEntry {
        queue_key: 0x501,
        device_key: dev_compute,
        instance_key: inst,
        family_index: 1,
    }));
    assert!(reg.register_surface(SurfaceEntry::new(surf, inst)));
    assert!(reg.register_swapchain(SwapchainEntry::new(
        sc,
        dev_gfx,
        inst,
        surf,
        2560,
        1440,
        vk::Format::A2B10G10R10_UNORM_PACK32,
        vk::ColorSpaceKHR::HDR10_ST2084_EXT,
    )));

    // Destroying compute-only device leaves graphics device, queue, and swapchain intact.
    let out_c = reg.destroy_device(dev_compute);
    assert!(!out_c.should_stop_recorders);
    assert_eq!(out_c.remaining_swapchains, 1);
    assert!(reg.get_queue(0x501).is_none());
    assert!(reg.get_queue(0x500).is_some());
    assert!(reg.has_swapchain(sc));

    // Destroying graphics device owning the last swapchain stops recorders and clears its queue.
    let out_g = reg.destroy_device(dev_gfx);
    assert!(out_g.should_stop_recorders);
    assert_eq!(out_g.removed_swapchains, 1);
    assert_eq!(out_g.remaining_swapchains, 0);
    assert!(reg.get_queue(0x500).is_none());
}

#[test]
fn test_device_proc_lookup_exposes_queue_submit_hooks() {
    use dolphin_hud_engine::vulkan::hooks::{
        lookup_device_proc, lookup_instance_proc, negotiate_loader_layer_interface_version,
    };
    use dolphin_hud_sys::ffi::vulkan_abi::{
        CURRENT_LOADER_LAYER_INTERFACE_VERSION, VkNegotiateLayerInterface,
        VkNegotiateLayerStructType,
    };

    for name in [
        c"vkQueueSubmit",
        c"vkQueueSubmit2",
        c"vkQueueSubmit2KHR",
        c"vkQueuePresentKHR",
        c"vkCreateSwapchainKHR",
        c"vkDestroySwapchainKHR",
        c"vkDestroyDevice",
        c"vkGetDeviceQueue",
        c"vkGetDeviceQueue2",
        c"vkGetDeviceProcAddr",
    ] {
        assert!(
            unsafe { lookup_device_proc(vk::Device::null(), name.as_ptr()) }.is_some(),
            "missing device hook for {:?}",
            name
        );
    }

    for name in [
        c"vkCreateInstance",
        c"vkDestroyInstance",
        c"vkEnumeratePhysicalDevices",
        c"vkEnumeratePhysicalDeviceGroups",
        c"vkEnumeratePhysicalDeviceGroupsKHR",
        c"vkCreateDevice",
        c"vkCreateXlibSurfaceKHR",
        c"vkCreateXcbSurfaceKHR",
        c"vkCreateWaylandSurfaceKHR",
        c"vkDestroySurfaceKHR",
        c"vkGetInstanceProcAddr",
    ] {
        assert!(
            unsafe { lookup_instance_proc(vk::Instance::null(), name.as_ptr()) }.is_some(),
            "missing instance hook for {:?}",
            name
        );
    }

    let mut iface = VkNegotiateLayerInterface {
        s_type: VkNegotiateLayerStructType::LAYER_NEGOTIATE_INTERFACE_STRUCT,
        p_next: core::ptr::null_mut(),
        loader_layer_interface_version: 2,
        pfn_get_instance_proc_addr: None,
        pfn_get_device_proc_addr: None,
        pfn_get_physical_device_proc_addr: None,
    };
    assert_eq!(
        unsafe { negotiate_loader_layer_interface_version(&mut iface) },
        vk::Result::SUCCESS
    );
    assert_eq!(
        iface.loader_layer_interface_version,
        CURRENT_LOADER_LAYER_INTERFACE_VERSION
    );
    assert!(iface.pfn_get_instance_proc_addr.is_some());
    assert!(iface.pfn_get_device_proc_addr.is_some());
}

#[test]
fn test_compute_capture_dims_even_alignment() {
    use dolphin_hud_core::RecordResolution;
    use dolphin_hud_engine::compute_capture_dims;

    assert_eq!(
        compute_capture_dims(RecordResolution::Native, 1921, 1081),
        (1920, 1080)
    );
    assert_eq!(
        compute_capture_dims(RecordResolution::P1080, 2560, 1440),
        (1920, 1080)
    );
    assert_eq!(
        compute_capture_dims(RecordResolution::P720, 1920, 1080),
        (1280, 720)
    );
}

#[test]
fn test_max_swapchain_images_supports_high_image_count_swapchains() {
    use dolphin_hud_engine::vulkan::renderer::{MAX_FRAMES_IN_FLIGHT, MAX_SWAPCHAIN_IMAGES};
    const {
        assert!(
            MAX_SWAPCHAIN_IMAGES >= 16,
            "MAX_SWAPCHAIN_IMAGES must accommodate 5+ image DXVK/Wayland swapchains"
        );
        assert!(MAX_SWAPCHAIN_IMAGES > MAX_FRAMES_IN_FLIGHT);
    }
}

#[test]
fn test_swapchain_sampled_usage_only_requested_for_hdr() {
    use dolphin_hud_engine::vulkan::hooks::should_request_sampled_usage;

    let caps_all = vk::SurfaceCapabilitiesKHR {
        supported_usage_flags: vk::ImageUsageFlags::COLOR_ATTACHMENT
            | vk::ImageUsageFlags::TRANSFER_SRC
            | vk::ImageUsageFlags::SAMPLED,
        ..Default::default()
    };
    assert!(!should_request_sampled_usage(
        SwapchainColorMode::UnormSdr,
        &caps_all
    ));
    assert!(!should_request_sampled_usage(
        SwapchainColorMode::SrgbSwapchain,
        &caps_all
    ));
    assert!(should_request_sampled_usage(
        SwapchainColorMode::Hdr10PqBt2020,
        &caps_all
    ));
    assert!(should_request_sampled_usage(
        SwapchainColorMode::ScRgbLinear,
        &caps_all
    ));
}
