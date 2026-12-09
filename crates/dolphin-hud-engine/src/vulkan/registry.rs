use crate::vulkan::color::{SwapchainColorMode, classify_swapchain_color_mode};
use ash::vk;
use dolphin_hud_sys::FixedPool;

pub const MAX_INSTANCES: usize = 8;
pub const MAX_DEVICES: usize = 8;
pub const MAX_SURFACES: usize = 16;
pub const MAX_SWAPCHAINS: usize = 16;
pub const MAX_QUEUES: usize = 32;

/// Queue family request extracted from `VkDeviceCreateInfo::p_queue_create_infos`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestedQueue {
    pub family_index: u32,
    pub queue_count: u32,
}

/// Selects the first graphics-capable queue family explicitly requested by the application in
/// `vkCreateDevice`.
///
/// Returns `None` for compute-only or transfer-only devices so the layer never calls
/// `vkGetDeviceQueue` on an unrequested queue family (Vulkan spec violation).
pub fn select_requested_graphics_family(
    requested: &[RequestedQueue],
    family_props: &[vk::QueueFamilyProperties],
) -> Option<u32> {
    for req in requested {
        if req.queue_count == 0 {
            continue;
        }
        let Some(props) = family_props.get(req.family_index as usize) else {
            continue;
        };
        if props.queue_flags.contains(vk::QueueFlags::GRAPHICS) {
            return Some(req.family_index);
        }
    }
    None
}

/// Raw `VkDeviceCreateInfo` variant of [`select_requested_graphics_family`] for use inside
/// `vkCreateDevice`.
///
/// # Safety
/// If `create_info.queue_create_info_count > 0`, `create_info.p_queue_create_infos` must point to
/// that many initialized `VkDeviceQueueCreateInfo` structs.
pub unsafe fn select_requested_graphics_family_raw(
    create_info: &vk::DeviceCreateInfo<'_>,
    family_props: &[vk::QueueFamilyProperties],
) -> Option<u32> {
    let count = create_info.queue_create_info_count as usize;
    if count == 0 || create_info.p_queue_create_infos.is_null() {
        return None;
    }
    // SAFETY: Caller guarantees `p_queue_create_infos` has `count` initialized entries.
    let infos = unsafe { core::slice::from_raw_parts(create_info.p_queue_create_infos, count) };
    for info in infos {
        if info.queue_count == 0 {
            continue;
        }
        let Some(props) = family_props.get(info.queue_family_index as usize) else {
            continue;
        };
        if props.queue_flags.contains(vk::QueueFlags::GRAPHICS) {
            return Some(info.queue_family_index);
        }
    }
    None
}

/// Tracked Vulkan instance metadata.
#[derive(Clone, Copy)]
pub struct InstanceEntry {
    pub instance_key: u64,
    pub get_instance_proc_addr: Option<vk::PFN_vkGetInstanceProcAddr>,
    pub has_x11_surface: bool,
    pub has_wayland_surface: bool,
}

impl InstanceEntry {
    #[inline]
    pub const fn new(instance_key: u64) -> Self {
        Self {
            instance_key,
            get_instance_proc_addr: None,
            has_x11_surface: false,
            has_wayland_surface: false,
        }
    }
}

/// Tracked Vulkan logical device metadata.
#[derive(Clone, Copy)]
pub struct DeviceEntry {
    pub device_key: u64,
    pub instance_key: u64,
    pub physical_device: vk::PhysicalDevice,
    pub graphics_family: Option<u32>,
    pub graphics_queue_key: u64,
    pub get_device_proc_addr: Option<vk::PFN_vkGetDeviceProcAddr>,
}

impl DeviceEntry {
    #[inline]
    pub const fn new(device_key: u64, instance_key: u64, graphics_family: Option<u32>) -> Self {
        Self {
            device_key,
            instance_key,
            physical_device: vk::PhysicalDevice::null(),
            graphics_family,
            graphics_queue_key: 0,
            get_device_proc_addr: None,
        }
    }
}

/// Tracked Vulkan window surface metadata scoped to its owning `VkInstance`.
#[derive(Clone, Copy)]
pub struct SurfaceEntry {
    pub surface_key: u64,
    pub instance_key: u64,
    pub x11_display: usize,
    pub x11_window: u64,
    pub is_wayland: bool,
}

impl SurfaceEntry {
    #[inline]
    pub const fn new(surface_key: u64, instance_key: u64) -> Self {
        Self {
            surface_key,
            instance_key,
            x11_display: 0,
            x11_window: 0,
            is_wayland: false,
        }
    }
}

/// Tracked Vulkan swapchain metadata scoped to its owning `VkDevice` and `VkInstance`.
#[derive(Clone, Copy)]
pub struct SwapchainEntry {
    pub swapchain_key: u64,
    pub device_key: u64,
    pub instance_key: u64,
    pub surface_key: u64,
    pub width: u32,
    pub height: u32,
    pub format: vk::Format,
    pub color_space: vk::ColorSpaceKHR,
    pub color_mode: SwapchainColorMode,
}

impl SwapchainEntry {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        swapchain_key: u64,
        device_key: u64,
        instance_key: u64,
        surface_key: u64,
        width: u32,
        height: u32,
        format: vk::Format,
        color_space: vk::ColorSpaceKHR,
    ) -> Self {
        Self {
            swapchain_key,
            device_key,
            instance_key,
            surface_key,
            width,
            height,
            format,
            color_space,
            color_mode: classify_swapchain_color_mode(format, color_space),
        }
    }
}

/// Tracked Vulkan queue metadata scoped to its owning `VkDevice`.
#[derive(Clone, Copy)]
pub struct QueueEntry {
    pub queue_key: u64,
    pub device_key: u64,
    pub instance_key: u64,
    pub family_index: u32,
}

/// Outcome returned from scoped destroy operations indicating whether active recorders must stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DestroyOutcome {
    pub removed_swapchains: usize,
    pub remaining_swapchains: usize,
    pub should_stop_recorders: bool,
}

/// Fixed-capacity, zero-allocation registry of live Vulkan instances, devices, surfaces,
/// swapchains, and queues.
///
/// Guarantees scoped cleanup: destroying a temporary enumeration `VkInstance` or unrelated
/// `VkDevice` never removes resources belonging to another instance/device and never stops an
/// active recorder while at least one active swapchain remains.
pub struct VulkanRegistry {
    instances: FixedPool<InstanceEntry, MAX_INSTANCES>,
    devices: FixedPool<DeviceEntry, MAX_DEVICES>,
    surfaces: FixedPool<SurfaceEntry, MAX_SURFACES>,
    swapchains: FixedPool<SwapchainEntry, MAX_SWAPCHAINS>,
    queues: FixedPool<QueueEntry, MAX_QUEUES>,
}

impl VulkanRegistry {
    #[inline]
    pub const fn new() -> Self {
        Self {
            instances: FixedPool::new(),
            devices: FixedPool::new(),
            surfaces: FixedPool::new(),
            swapchains: FixedPool::new(),
            queues: FixedPool::new(),
        }
    }

    pub fn register_instance(&mut self, entry: InstanceEntry) -> bool {
        self.instances.insert(entry.instance_key, entry).is_some()
    }

    pub fn register_device(&mut self, entry: DeviceEntry) -> bool {
        self.devices.insert(entry.device_key, entry).is_some()
    }

    pub fn register_surface(&mut self, entry: SurfaceEntry) -> bool {
        self.surfaces.insert(entry.surface_key, entry).is_some()
    }

    pub fn register_swapchain(&mut self, entry: SwapchainEntry) -> bool {
        self.swapchains.insert(entry.swapchain_key, entry).is_some()
    }

    pub fn register_queue(&mut self, entry: QueueEntry) -> bool {
        self.queues.insert(entry.queue_key, entry).is_some()
    }

    pub fn get_instance(&self, key: u64) -> Option<&InstanceEntry> {
        self.instances.get(key)
    }

    pub fn get_instance_mut(&mut self, key: u64) -> Option<&mut InstanceEntry> {
        self.instances.get_mut(key)
    }

    pub fn get_device(&self, key: u64) -> Option<&DeviceEntry> {
        self.devices.get(key)
    }

    pub fn get_device_mut(&mut self, key: u64) -> Option<&mut DeviceEntry> {
        self.devices.get_mut(key)
    }

    pub fn get_surface(&self, key: u64) -> Option<&SurfaceEntry> {
        self.surfaces.get(key)
    }

    pub fn get_swapchain(&self, key: u64) -> Option<&SwapchainEntry> {
        self.swapchains.get(key)
    }

    pub fn get_queue(&self, key: u64) -> Option<&QueueEntry> {
        self.queues.get(key)
    }

    #[inline]
    pub fn has_surface(&self, key: u64) -> bool {
        self.surfaces.get(key).is_some()
    }

    #[inline]
    pub fn has_swapchain(&self, key: u64) -> bool {
        self.swapchains.get(key).is_some()
    }

    #[inline]
    pub const fn instance_count(&self) -> usize {
        self.instances.len()
    }

    #[inline]
    pub const fn device_count(&self) -> usize {
        self.devices.len()
    }

    #[inline]
    pub const fn surface_count(&self) -> usize {
        self.surfaces.len()
    }

    #[inline]
    pub const fn swapchain_count(&self) -> usize {
        self.swapchains.len()
    }

    pub fn destroy_surface(&mut self, surface_key: u64) {
        let _ = self.surfaces.remove(surface_key);
    }

    /// Removes a single swapchain and reports whether it was the last active swapchain.
    pub fn destroy_swapchain(&mut self, swapchain_key: u64) -> DestroyOutcome {
        let removed = usize::from(self.swapchains.remove(swapchain_key).is_some());
        let remaining = self.swapchains.len();
        DestroyOutcome {
            removed_swapchains: removed,
            remaining_swapchains: remaining,
            should_stop_recorders: removed > 0 && remaining == 0,
        }
    }

    /// Removes ONLY queues, swapchains, and device entry owned by `device_key`.
    pub fn destroy_device(&mut self, device_key: u64) -> DestroyOutcome {
        let before = self.swapchains.len();
        self.swapchains.retain(|_, sc| sc.device_key != device_key);
        let remaining = self.swapchains.len();
        let removed = before.saturating_sub(remaining);

        self.queues.retain(|_, q| q.device_key != device_key);
        let _ = self.devices.remove(device_key);

        DestroyOutcome {
            removed_swapchains: removed,
            remaining_swapchains: remaining,
            should_stop_recorders: removed > 0 && remaining == 0,
        }
    }

    /// Removes ONLY surfaces, devices, queues, and swapchains owned by `instance_key`.
    pub fn destroy_instance(&mut self, instance_key: u64) -> DestroyOutcome {
        let before = self.swapchains.len();
        self.swapchains
            .retain(|_, sc| sc.instance_key != instance_key);
        let remaining = self.swapchains.len();
        let removed = before.saturating_sub(remaining);

        self.surfaces
            .retain(|_, s| s.instance_key != instance_key);
        self.queues.retain(|_, q| q.instance_key != instance_key);
        self.devices
            .retain(|_, d| d.instance_key != instance_key);
        let _ = self.instances.remove(instance_key);

        DestroyOutcome {
            removed_swapchains: removed,
            remaining_swapchains: remaining,
            should_stop_recorders: removed > 0 && remaining == 0,
        }
    }
}

impl Default for VulkanRegistry {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}
