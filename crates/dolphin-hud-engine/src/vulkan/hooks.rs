use crate::runtime::{RuntimeHub, is_hud_enabled_by_env};
use crate::vulkan::capture::VulkanCaptureRing;
use crate::vulkan::color::{SwapchainColorMode, classify_swapchain_color_mode};
use crate::vulkan::registry::{
    DeviceEntry, InstanceEntry, MAX_DEVICES, MAX_INSTANCES, MAX_SWAPCHAINS, QueueEntry,
    SurfaceEntry, SwapchainEntry, VulkanRegistry, select_requested_graphics_family_raw,
};
use crate::vulkan::renderer::{MAX_SWAPCHAIN_IMAGES, VkDeviceFns, VulkanHudRenderer};
use ash::vk::{self, Handle};
use core::ffi::{CStr, c_char, c_void};
use core::mem::transmute_copy;
use core::ptr;
use dolphin_hud_core::FontChoice;
use dolphin_hud_sys::ffi::vulkan_abi::{
    CURRENT_LOADER_LAYER_INTERFACE_VERSION, PfnVkSetDeviceLoaderData, VkNegotiateLayerInterface,
    VkNegotiateLayerStructType, find_layer_device_create_info, find_layer_instance_create_info,
    find_set_device_loader_data, init_device_loader_data,
};
use dolphin_hud_sys::{FixedPool, FutexMutex, StackVec};

/// Returns `true` iff `VK_IMAGE_USAGE_SAMPLED_BIT` should be added to a swapchain's `imageUsage`.
///
/// Only HDR swapchains sample the swapchain image in `tonemap.frag`; leaving `SAMPLED` unset on
/// SDR swapchains preserves hardware framebuffer compression (DCC/FBBC) on NVIDIA & AMD GPUs.
#[inline]
pub fn should_request_sampled_usage(
    color_mode: SwapchainColorMode,
    caps: &vk::SurfaceCapabilitiesKHR,
) -> bool {
    color_mode.is_hdr() && caps.supported_usage_flags.contains(vk::ImageUsageFlags::SAMPLED)
}

/// Extracts the Vulkan loader dispatch-table key from any dispatchable handle
/// (`VkInstance`, `VkPhysicalDevice`, `VkDevice`, `VkQueue`, `VkCommandBuffer`).
#[inline]
unsafe fn dispatch_key<H: Handle>(handle: H) -> u64 {
    let raw = handle.as_raw() as usize;
    if raw == 0 {
        return 0;
    }
    // SAFETY: Every Vulkan dispatchable handle begins with a pointer-sized loader dispatch key.
    unsafe { *(raw as *const usize) as u64 }
}

#[inline]
unsafe fn load_inst_fn<T: Copy>(
    instance: vk::Instance,
    gipa: vk::PFN_vkGetInstanceProcAddr,
    name: &CStr,
) -> Option<T> {
    let f = unsafe { gipa(instance, name.as_ptr()) }?;
    Some(unsafe { transmute_copy::<vk::PFN_vkVoidFunction, T>(&Some(f)) })
}

#[inline]
unsafe fn load_dev_fn<T: Copy>(
    device: vk::Device,
    gdpa: vk::PFN_vkGetDeviceProcAddr,
    name: &CStr,
) -> Option<T> {
    let f = unsafe { gdpa(device, name.as_ptr()) }?;
    Some(unsafe { transmute_copy::<vk::PFN_vkVoidFunction, T>(&Some(f)) })
}

#[derive(Clone, Copy)]
struct InstanceDispatch {
    next_gipa: vk::PFN_vkGetInstanceProcAddr,
    destroy_instance: Option<vk::PFN_vkDestroyInstance>,
    enumerate_physical_devices: Option<vk::PFN_vkEnumeratePhysicalDevices>,
    enumerate_physical_device_groups: Option<vk::PFN_vkEnumeratePhysicalDeviceGroups>,
    enumerate_physical_device_groups_khr: Option<vk::PFN_vkEnumeratePhysicalDeviceGroups>,
    get_pd_queue_family_props: Option<vk::PFN_vkGetPhysicalDeviceQueueFamilyProperties>,
    get_pd_mem_props: Option<vk::PFN_vkGetPhysicalDeviceMemoryProperties>,
    get_pd_surface_caps: Option<vk::PFN_vkGetPhysicalDeviceSurfaceCapabilitiesKHR>,
    create_xlib_surface: Option<vk::PFN_vkCreateXlibSurfaceKHR>,
    create_xcb_surface: Option<vk::PFN_vkCreateXcbSurfaceKHR>,
    create_wayland_surface: Option<vk::PFN_vkCreateWaylandSurfaceKHR>,
    destroy_surface: Option<vk::PFN_vkDestroySurfaceKHR>,
}

#[derive(Clone, Copy)]
struct DeviceDispatch {
    instance_key: u64,
    physical_device: vk::PhysicalDevice,
    set_loader_data: Option<PfnVkSetDeviceLoaderData>,
    next_gdpa: vk::PFN_vkGetDeviceProcAddr,
    destroy_device: Option<vk::PFN_vkDestroyDevice>,
    get_device_queue: Option<vk::PFN_vkGetDeviceQueue>,
    get_device_queue2: Option<vk::PFN_vkGetDeviceQueue2>,
    create_swapchain: Option<vk::PFN_vkCreateSwapchainKHR>,
    destroy_swapchain: Option<vk::PFN_vkDestroySwapchainKHR>,
    queue_present: Option<vk::PFN_vkQueuePresentKHR>,
    queue_submit: Option<vk::PFN_vkQueueSubmit>,
    queue_submit2: Option<vk::PFN_vkQueueSubmit2>,
    queue_submit2_khr: Option<vk::PFN_vkQueueSubmit2>,
    graphics_family: Option<u32>,
    graphics_queue: vk::Queue,
    mem_props: vk::PhysicalDeviceMemoryProperties,
    fns: Option<VkDeviceFns>,
}

struct SwapchainRuntime {
    device_key: u64,
    instance_key: u64,
    device: vk::Device,
    fns: VkDeviceFns,
    mem_props: vk::PhysicalDeviceMemoryProperties,
    graphics_family: u32,
    set_loader_data: Option<PfnVkSetDeviceLoaderData>,
    images: [vk::Image; MAX_SWAPCHAIN_IMAGES],
    image_count: usize,
    supports_sampled: bool,
    renderer: Option<VulkanHudRenderer>,
    capture: Option<VulkanCaptureRing>,
}

const MAX_PHYSICAL_DEVICES: usize = 32;

struct VkLayerState {
    registry: VulkanRegistry,
    inst_dispatch: FixedPool<InstanceDispatch, MAX_INSTANCES>,
    dev_dispatch: FixedPool<DeviceDispatch, MAX_DEVICES>,
    pd_to_inst: FixedPool<u64, MAX_PHYSICAL_DEVICES>,
}

impl VkLayerState {
    const fn new() -> Self {
        Self {
            registry: VulkanRegistry::new(),
            inst_dispatch: FixedPool::new(),
            dev_dispatch: FixedPool::new(),
            pd_to_inst: FixedPool::new(),
        }
    }
}

unsafe fn destroy_swapchain_runtime(mut rt: SwapchainRuntime) {
    if let Some(mut cap) = rt.capture.take() {
        unsafe { cap.destroy(rt.device, &rt.fns) };
    }
    if let Some(mut ren) = rt.renderer.take() {
        unsafe { ren.destroy(rt.device, &rt.fns) };
    }
}

const QUEUE_LOCK_STRIPES: usize = 32;
static VK_STATE: FutexMutex<VkLayerState> = FutexMutex::new(VkLayerState::new());
static SWAPCHAIN_RT: FutexMutex<FixedPool<SwapchainRuntime, MAX_SWAPCHAINS>> =
    FutexMutex::new(FixedPool::new());
static QUEUE_LOCKS: [FutexMutex<()>; QUEUE_LOCK_STRIPES] =
    [const { FutexMutex::new(()) }; QUEUE_LOCK_STRIPES];

#[inline]
fn queue_lock_for(queue: vk::Queue) -> &'static FutexMutex<()> {
    let h = (queue.as_raw() as usize).wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as usize);
    &QUEUE_LOCKS[(h >> 59) % QUEUE_LOCK_STRIPES]
}

#[inline]
unsafe fn as_void_fn<F: Copy>(f: F) -> vk::PFN_vkVoidFunction {
    let raw: *const c_void = unsafe { transmute_copy(&f) };
    if raw.is_null() {
        None
    } else {
        Some(unsafe { transmute_copy::<*const c_void, unsafe extern "system" fn()>(&raw) })
    }
}

/// Implements `vkNegotiateLoaderLayerInterfaceVersion` (Vulkan loader interface v2).
///
/// # Safety
/// `p` must point to a valid `VkNegotiateLayerInterface` struct provided by the Vulkan loader.
pub unsafe fn negotiate_loader_layer_interface_version(
    p: *mut VkNegotiateLayerInterface,
) -> vk::Result {
    if p.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let iface = unsafe { &mut *p };
    if iface.s_type != VkNegotiateLayerStructType::LAYER_NEGOTIATE_INTERFACE_STRUCT {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    if iface.loader_layer_interface_version > CURRENT_LOADER_LAYER_INTERFACE_VERSION {
        iface.loader_layer_interface_version = CURRENT_LOADER_LAYER_INTERFACE_VERSION;
    }
    iface.pfn_get_instance_proc_addr = Some(hook_get_instance_proc_addr);
    iface.pfn_get_device_proc_addr = Some(hook_get_device_proc_addr);
    iface.pfn_get_physical_device_proc_addr = None;
    vk::Result::SUCCESS
}

/// Resolves intercepted Vulkan instance entrypoints or forwards to the next layer.
///
/// # Safety
/// `name` must be a valid NUL-terminated C string.
pub unsafe fn lookup_instance_proc(
    instance: vk::Instance,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    if name.is_null() {
        return None;
    }
    let bytes = unsafe { CStr::from_ptr(name) }.to_bytes();
    match bytes {
        b"vkGetInstanceProcAddr" => {
            return unsafe { as_void_fn(hook_get_instance_proc_addr as vk::PFN_vkGetInstanceProcAddr) };
        }
        b"vkCreateInstance" => {
            return unsafe { as_void_fn(hook_create_instance as vk::PFN_vkCreateInstance) };
        }
        b"vkDestroyInstance" => {
            return unsafe { as_void_fn(hook_destroy_instance as vk::PFN_vkDestroyInstance) };
        }
        b"vkEnumeratePhysicalDevices" => {
            return unsafe {
                as_void_fn(hook_enumerate_physical_devices as vk::PFN_vkEnumeratePhysicalDevices)
            };
        }
        b"vkEnumeratePhysicalDeviceGroups" => {
            return unsafe {
                as_void_fn(
                    hook_enumerate_physical_device_groups
                        as vk::PFN_vkEnumeratePhysicalDeviceGroups,
                )
            };
        }
        b"vkEnumeratePhysicalDeviceGroupsKHR" => {
            return unsafe {
                as_void_fn(
                    hook_enumerate_physical_device_groups_khr
                        as vk::PFN_vkEnumeratePhysicalDeviceGroups,
                )
            };
        }
        b"vkCreateDevice" => {
            return unsafe { as_void_fn(hook_create_device as vk::PFN_vkCreateDevice) };
        }
        b"vkCreateXlibSurfaceKHR" => {
            return unsafe { as_void_fn(hook_create_xlib_surface as vk::PFN_vkCreateXlibSurfaceKHR) };
        }
        b"vkCreateXcbSurfaceKHR" => {
            return unsafe { as_void_fn(hook_create_xcb_surface as vk::PFN_vkCreateXcbSurfaceKHR) };
        }
        b"vkCreateWaylandSurfaceKHR" => {
            return unsafe {
                as_void_fn(hook_create_wayland_surface as vk::PFN_vkCreateWaylandSurfaceKHR)
            };
        }
        b"vkDestroySurfaceKHR" => {
            return unsafe { as_void_fn(hook_destroy_surface as vk::PFN_vkDestroySurfaceKHR) };
        }
        _ => {}
    }

    // Device-level functions may also be queried through `vkGetInstanceProcAddr`.
    if let Some(dev_fn) = lookup_device_hook_only(bytes) {
        return Some(dev_fn);
    }

    if instance == vk::Instance::null() {
        return None;
    }
    let key = unsafe { dispatch_key(instance) };
    let next_gipa = {
        let st = VK_STATE.lock();
        st.inst_dispatch.get(key).map(|d| d.next_gipa)
    }?;
    unsafe { next_gipa(instance, name) }
}

fn lookup_device_hook_only(bytes: &[u8]) -> vk::PFN_vkVoidFunction {
    match bytes {
        b"vkGetDeviceProcAddr" => unsafe {
            as_void_fn(hook_get_device_proc_addr as vk::PFN_vkGetDeviceProcAddr)
        },
        b"vkDestroyDevice" => unsafe { as_void_fn(hook_destroy_device as vk::PFN_vkDestroyDevice) },
        b"vkGetDeviceQueue" => unsafe {
            as_void_fn(hook_get_device_queue as vk::PFN_vkGetDeviceQueue)
        },
        b"vkGetDeviceQueue2" => unsafe {
            as_void_fn(hook_get_device_queue2 as vk::PFN_vkGetDeviceQueue2)
        },
        b"vkCreateSwapchainKHR" => unsafe {
            as_void_fn(hook_create_swapchain as vk::PFN_vkCreateSwapchainKHR)
        },
        b"vkDestroySwapchainKHR" => unsafe {
            as_void_fn(hook_destroy_swapchain as vk::PFN_vkDestroySwapchainKHR)
        },
        b"vkQueuePresentKHR" => unsafe {
            as_void_fn(hook_queue_present as vk::PFN_vkQueuePresentKHR)
        },
        b"vkQueueSubmit" => unsafe { as_void_fn(hook_queue_submit as vk::PFN_vkQueueSubmit) },
        b"vkQueueSubmit2" => unsafe { as_void_fn(hook_queue_submit2 as vk::PFN_vkQueueSubmit2) },
        b"vkQueueSubmit2KHR" => unsafe {
            as_void_fn(hook_queue_submit2_khr as vk::PFN_vkQueueSubmit2)
        },
        _ => None,
    }
}

/// Resolves intercepted Vulkan device entrypoints (including `vkQueueSubmit`, `vkQueueSubmit2`,
/// `vkQueueSubmit2KHR`, `vkQueuePresentKHR`, `vkCreateSwapchainKHR`, `vkDestroySwapchainKHR`) or
/// forwards to the next layer.
///
/// # Safety
/// `name` must be a valid NUL-terminated C string.
pub unsafe fn lookup_device_proc(
    device: vk::Device,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    if name.is_null() {
        return None;
    }
    let bytes = unsafe { CStr::from_ptr(name) }.to_bytes();
    if device != vk::Device::null() {
        let key = unsafe { dispatch_key(device) };
        match bytes {
            b"vkQueueSubmit2" => {
                let has = VK_STATE
                    .lock()
                    .dev_dispatch
                    .get(key)
                    .is_some_and(|d| d.queue_submit2.is_some());
                return if has {
                    unsafe { as_void_fn(hook_queue_submit2 as vk::PFN_vkQueueSubmit2) }
                } else {
                    None
                };
            }
            b"vkQueueSubmit2KHR" => {
                let has = VK_STATE
                    .lock()
                    .dev_dispatch
                    .get(key)
                    .is_some_and(|d| d.queue_submit2_khr.is_some());
                return if has {
                    unsafe { as_void_fn(hook_queue_submit2_khr as vk::PFN_vkQueueSubmit2) }
                } else {
                    None
                };
            }
            _ => {}
        }
    }
    if let Some(f) = lookup_device_hook_only(bytes) {
        return Some(f);
    }

    if device == vk::Device::null() {
        return None;
    }
    let key = unsafe { dispatch_key(device) };
    let next_gdpa = {
        let st = VK_STATE.lock();
        st.dev_dispatch.get(key).map(|d| d.next_gdpa)
    }?;
    unsafe { next_gdpa(device, name) }
}

unsafe extern "system" fn hook_get_instance_proc_addr(
    instance: vk::Instance,
    p_name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    unsafe { lookup_instance_proc(instance, p_name) }
}

unsafe extern "system" fn hook_get_device_proc_addr(
    device: vk::Device,
    p_name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    unsafe { lookup_device_proc(device, p_name) }
}

unsafe extern "system" fn hook_create_instance(
    p_create_info: *const vk::InstanceCreateInfo<'_>,
    p_allocator: *const vk::AllocationCallbacks<'_>,
    p_instance: *mut vk::Instance,
) -> vk::Result {
    if p_create_info.is_null() || p_instance.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let layer_info = unsafe { find_layer_instance_create_info((*p_create_info).p_next) };
    if layer_info.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let link = unsafe { (*layer_info).u.p_layer_info };
    if link.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let Some(next_gipa) = (unsafe { (*link).pfn_next_get_instance_proc_addr }) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // Advance layer link chain for downstream layers.
    unsafe {
        (*layer_info).u.p_layer_info = (*link).p_next;
    }

    let Some(next_create): Option<vk::PFN_vkCreateInstance> =
        (unsafe { load_inst_fn(vk::Instance::null(), next_gipa, c"vkCreateInstance") })
    else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };

    let res = unsafe { next_create(p_create_info, p_allocator, p_instance) };
    if res != vk::Result::SUCCESS {
        return res;
    }

    let instance = unsafe { *p_instance };
    let key = unsafe { dispatch_key(instance) };
    let disp = InstanceDispatch {
        next_gipa,
        destroy_instance: unsafe { load_inst_fn(instance, next_gipa, c"vkDestroyInstance") },
        enumerate_physical_devices: unsafe {
            load_inst_fn(instance, next_gipa, c"vkEnumeratePhysicalDevices")
        },
        enumerate_physical_device_groups: unsafe {
            load_inst_fn(instance, next_gipa, c"vkEnumeratePhysicalDeviceGroups")
        },
        enumerate_physical_device_groups_khr: unsafe {
            load_inst_fn(instance, next_gipa, c"vkEnumeratePhysicalDeviceGroupsKHR")
        },
        get_pd_queue_family_props: unsafe {
            load_inst_fn(instance, next_gipa, c"vkGetPhysicalDeviceQueueFamilyProperties")
        },
        get_pd_mem_props: unsafe {
            load_inst_fn(instance, next_gipa, c"vkGetPhysicalDeviceMemoryProperties")
        },
        get_pd_surface_caps: unsafe {
            load_inst_fn(instance, next_gipa, c"vkGetPhysicalDeviceSurfaceCapabilitiesKHR")
        },
        create_xlib_surface: unsafe {
            load_inst_fn(instance, next_gipa, c"vkCreateXlibSurfaceKHR")
        },
        create_xcb_surface: unsafe { load_inst_fn(instance, next_gipa, c"vkCreateXcbSurfaceKHR") },
        create_wayland_surface: unsafe {
            load_inst_fn(instance, next_gipa, c"vkCreateWaylandSurfaceKHR")
        },
        destroy_surface: unsafe { load_inst_fn(instance, next_gipa, c"vkDestroySurfaceKHR") },
    };

    let mut st = VK_STATE.lock();
    let mut entry = InstanceEntry::new(key);
    entry.get_instance_proc_addr = Some(next_gipa);
    let _ = st.registry.register_instance(entry);
    let _ = st.inst_dispatch.insert(key, disp);
    vk::Result::SUCCESS
}

unsafe extern "system" fn hook_destroy_instance(
    instance: vk::Instance,
    p_allocator: *const vk::AllocationCallbacks<'_>,
) {
    if instance == vk::Instance::null() {
        return;
    }
    let key = unsafe { dispatch_key(instance) };

    // Extract swapchain runtimes owned by this instance FIRST, then destroy them AFTER releasing
    // `SWAPCHAIN_RT` so no mutex is ever held across GPU fence waits.
    let mut to_destroy = StackVec::<SwapchainRuntime, MAX_SWAPCHAINS>::new();
    {
        let mut rts = SWAPCHAIN_RT.lock();
        let mut keys = StackVec::<u64, MAX_SWAPCHAINS>::new();
        for (sc_key, rt) in rts.iter() {
            if rt.instance_key == key {
                let _ = keys.push(sc_key);
            }
        }
        for &sc_key in keys.as_slice() {
            if let Some(rt) = rts.remove(sc_key) {
                let _ = to_destroy.push(rt);
            }
        }
    }
    while let Some(rt) = to_destroy.pop() {
        unsafe { destroy_swapchain_runtime(rt) };
    }

    let (destroy_fn, outcome, no_instances_left) = {
        let mut st = VK_STATE.lock();
        let outcome = st.registry.destroy_instance(key);
        st.dev_dispatch.retain(|_, d| d.instance_key != key);
        st.pd_to_inst.retain(|_, inst| *inst != key);
        let disp = st.inst_dispatch.remove(key);
        (
            disp.and_then(|d| d.destroy_instance),
            outcome,
            st.registry.instance_count() == 0,
        )
    };

    if no_instances_left {
        // Stop & join background threads (`dhud_sensors`, `dhud_rec`, `dhud_shot`) BEFORE the
        // Vulkan loader can `dlclose(libdolphin_hud.so)` after the final instance is destroyed.
        RuntimeHub::shutdown_all();
    } else if outcome.should_stop_recorders {
        RuntimeHub::flush_and_stop_recorders();
    }

    if let Some(f) = destroy_fn {
        unsafe { f(instance, p_allocator) };
    }
}

unsafe extern "system" fn hook_enumerate_physical_devices(
    instance: vk::Instance,
    p_count: *mut u32,
    p_devices: *mut vk::PhysicalDevice,
) -> vk::Result {
    let key = unsafe { dispatch_key(instance) };
    let next_fn = {
        let st = VK_STATE.lock();
        st.inst_dispatch
            .get(key)
            .and_then(|d| d.enumerate_physical_devices)
    };
    let Some(f) = next_fn else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let res = unsafe { f(instance, p_count, p_devices) };
    if (res == vk::Result::SUCCESS || res == vk::Result::INCOMPLETE)
        && !p_devices.is_null()
        && !p_count.is_null()
    {
        let count = (unsafe { *p_count } as usize).min(MAX_PHYSICAL_DEVICES);
        if count > 0 {
            let slice = unsafe { core::slice::from_raw_parts(p_devices, count) };
            let mut st = VK_STATE.lock();
            for &pd in slice {
                if pd != vk::PhysicalDevice::null() {
                    let pd_key = unsafe { dispatch_key(pd) };
                    let _ = st.pd_to_inst.insert(pd_key, key);
                }
            }
        }
    }
    res
}

unsafe fn enumerate_physical_device_groups_impl(
    instance: vk::Instance,
    p_count: *mut u32,
    p_props: *mut vk::PhysicalDeviceGroupProperties<'_>,
    prefer_khr: bool,
) -> vk::Result {
    let key = unsafe { dispatch_key(instance) };
    let next_fn = {
        let st = VK_STATE.lock();
        st.inst_dispatch.get(key).and_then(|d| {
            if prefer_khr {
                d.enumerate_physical_device_groups_khr
                    .or(d.enumerate_physical_device_groups)
            } else {
                d.enumerate_physical_device_groups
                    .or(d.enumerate_physical_device_groups_khr)
            }
        })
    };
    let Some(f) = next_fn else {
        return vk::Result::ERROR_EXTENSION_NOT_PRESENT;
    };
    let res = unsafe { f(instance, p_count, p_props) };
    if (res == vk::Result::SUCCESS || res == vk::Result::INCOMPLETE)
        && !p_props.is_null()
        && !p_count.is_null()
    {
        let count = (unsafe { *p_count } as usize).min(MAX_PHYSICAL_DEVICES);
        if count > 0 {
            let slice = unsafe { core::slice::from_raw_parts(p_props, count) };
            let mut st = VK_STATE.lock();
            for grp in slice {
                let n = (grp.physical_device_count as usize).min(grp.physical_devices.len());
                for &pd in &grp.physical_devices[..n] {
                    if pd != vk::PhysicalDevice::null() {
                        let pd_key = unsafe { dispatch_key(pd) };
                        let _ = st.pd_to_inst.insert(pd_key, key);
                    }
                }
            }
        }
    }
    res
}

unsafe extern "system" fn hook_enumerate_physical_device_groups(
    instance: vk::Instance,
    p_count: *mut u32,
    p_props: *mut vk::PhysicalDeviceGroupProperties<'_>,
) -> vk::Result {
    unsafe { enumerate_physical_device_groups_impl(instance, p_count, p_props, false) }
}

unsafe extern "system" fn hook_enumerate_physical_device_groups_khr(
    instance: vk::Instance,
    p_count: *mut u32,
    p_props: *mut vk::PhysicalDeviceGroupProperties<'_>,
) -> vk::Result {
    unsafe { enumerate_physical_device_groups_impl(instance, p_count, p_props, true) }
}

unsafe extern "system" fn hook_create_xlib_surface(
    instance: vk::Instance,
    p_create_info: *const vk::XlibSurfaceCreateInfoKHR<'_>,
    p_allocator: *const vk::AllocationCallbacks<'_>,
    p_surface: *mut vk::SurfaceKHR,
) -> vk::Result {
    let key = unsafe { dispatch_key(instance) };
    let next_fn = {
        let st = VK_STATE.lock();
        st.inst_dispatch.get(key).and_then(|d| d.create_xlib_surface)
    };
    let Some(f) = next_fn else {
        return vk::Result::ERROR_EXTENSION_NOT_PRESENT;
    };
    let res = unsafe { f(instance, p_create_info, p_allocator, p_surface) };
    if res == vk::Result::SUCCESS && !p_surface.is_null() && !p_create_info.is_null() {
        let surf = unsafe { *p_surface };
        let ci = unsafe { &*p_create_info };
        let mut entry = SurfaceEntry::new(surf.as_raw(), key);
        entry.x11_display = ci.dpy as usize;
        entry.x11_window = ci.window;
        let mut st = VK_STATE.lock();
        let _ = st.registry.register_surface(entry);
        if let Some(inst) = st.registry.get_instance_mut(key) {
            inst.has_x11_surface = true;
        }
    }
    res
}

unsafe extern "system" fn hook_create_xcb_surface(
    instance: vk::Instance,
    p_create_info: *const vk::XcbSurfaceCreateInfoKHR<'_>,
    p_allocator: *const vk::AllocationCallbacks<'_>,
    p_surface: *mut vk::SurfaceKHR,
) -> vk::Result {
    let key = unsafe { dispatch_key(instance) };
    let next_fn = {
        let st = VK_STATE.lock();
        st.inst_dispatch.get(key).and_then(|d| d.create_xcb_surface)
    };
    let Some(f) = next_fn else {
        return vk::Result::ERROR_EXTENSION_NOT_PRESENT;
    };
    let res = unsafe { f(instance, p_create_info, p_allocator, p_surface) };
    if res == vk::Result::SUCCESS && !p_surface.is_null() && !p_create_info.is_null() {
        let surf = unsafe { *p_surface };
        let ci = unsafe { &*p_create_info };
        let mut entry = SurfaceEntry::new(surf.as_raw(), key);
        entry.x11_window = u64::from(ci.window);
        let mut st = VK_STATE.lock();
        let _ = st.registry.register_surface(entry);
        if let Some(inst) = st.registry.get_instance_mut(key) {
            inst.has_x11_surface = true;
        }
    }
    res
}

unsafe extern "system" fn hook_create_wayland_surface(
    instance: vk::Instance,
    p_create_info: *const vk::WaylandSurfaceCreateInfoKHR<'_>,
    p_allocator: *const vk::AllocationCallbacks<'_>,
    p_surface: *mut vk::SurfaceKHR,
) -> vk::Result {
    let key = unsafe { dispatch_key(instance) };
    let next_fn = {
        let st = VK_STATE.lock();
        st.inst_dispatch
            .get(key)
            .and_then(|d| d.create_wayland_surface)
    };
    let Some(f) = next_fn else {
        return vk::Result::ERROR_EXTENSION_NOT_PRESENT;
    };
    let res = unsafe { f(instance, p_create_info, p_allocator, p_surface) };
    if res == vk::Result::SUCCESS && !p_surface.is_null() {
        let surf = unsafe { *p_surface };
        let mut entry = SurfaceEntry::new(surf.as_raw(), key);
        entry.is_wayland = true;
        let mut st = VK_STATE.lock();
        let _ = st.registry.register_surface(entry);
        if let Some(inst) = st.registry.get_instance_mut(key) {
            inst.has_wayland_surface = true;
        }
    }
    res
}

unsafe extern "system" fn hook_destroy_surface(
    instance: vk::Instance,
    surface: vk::SurfaceKHR,
    p_allocator: *const vk::AllocationCallbacks<'_>,
) {
    let key = unsafe { dispatch_key(instance) };
    let (next_fn, destroyed_x11_window) = {
        let mut st = VK_STATE.lock();
        let x11_win = st
            .registry
            .get_surface(surface.as_raw())
            .map(|sf| sf.x11_window)
            .unwrap_or(0);
        st.registry.destroy_surface(surface.as_raw());
        (
            st.inst_dispatch.get(key).and_then(|d| d.destroy_surface),
            x11_win,
        )
    };
    if destroyed_x11_window != 0 {
        RuntimeHub::clear_x11_window_if_matches(destroyed_x11_window);
    }
    if let Some(f) = next_fn {
        unsafe { f(instance, surface, p_allocator) };
    }
}

unsafe extern "system" fn hook_create_device(
    physical_device: vk::PhysicalDevice,
    p_create_info: *const vk::DeviceCreateInfo<'_>,
    p_allocator: *const vk::AllocationCallbacks<'_>,
    p_device: *mut vk::Device,
) -> vk::Result {
    if p_create_info.is_null() || p_device.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let set_loader_data = unsafe { find_set_device_loader_data((*p_create_info).p_next) };
    let layer_info = unsafe { find_layer_device_create_info((*p_create_info).p_next) };
    if layer_info.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let link = unsafe { (*layer_info).u.p_layer_info };
    if link.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let Some(next_gipa) = (unsafe { (*link).pfn_next_get_instance_proc_addr }) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let Some(next_gdpa) = (unsafe { (*link).pfn_next_get_device_proc_addr }) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    unsafe {
        (*layer_info).u.p_layer_info = (*link).p_next;
    }

    let pd_key = unsafe { dispatch_key(physical_device) };
    let (inst_key, get_qf_props, get_mem_props) = {
        let st = VK_STATE.lock();
        let resolved_inst = st.pd_to_inst.get(pd_key).copied().unwrap_or(pd_key);
        let d = st.inst_dispatch.get(resolved_inst);
        (
            resolved_inst,
            d.and_then(|x| x.get_pd_queue_family_props),
            d.and_then(|x| x.get_pd_mem_props),
        )
    };

    // Review Focus #2: inspect physical device queue families & validate p_queue_create_infos
    // BEFORE calling vkGetDeviceQueue so compute-only devices skip graphics queue lookup cleanly.
    let mut graphics_family = None;
    if let Some(get_qf) = get_qf_props {
        let mut count = 0u32;
        unsafe { get_qf(physical_device, &mut count, ptr::null_mut()) };
        let capped = (count as usize).min(32);
        if capped > 0 {
            let mut props = [vk::QueueFamilyProperties::default(); 32];
            let mut query_count = capped as u32;
            unsafe { get_qf(physical_device, &mut query_count, props.as_mut_ptr()) };
            let valid = (query_count as usize).min(capped);
            graphics_family = unsafe {
                select_requested_graphics_family_raw(&*p_create_info, &props[..valid])
            };
        }
    }

    let mut mem_props = vk::PhysicalDeviceMemoryProperties::default();
    if let Some(get_mp) = get_mem_props {
        unsafe { get_mp(physical_device, &mut mem_props) };
    }

    let Some(next_create_dev): Option<vk::PFN_vkCreateDevice> =
        (unsafe { load_inst_fn(vk::Instance::null(), next_gipa, c"vkCreateDevice") })
    else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };

    let res = unsafe { next_create_dev(physical_device, p_create_info, p_allocator, p_device) };
    if res != vk::Result::SUCCESS {
        return res;
    }

    let device = unsafe { *p_device };
    let dev_key = unsafe { dispatch_key(device) };
    let get_device_queue: Option<vk::PFN_vkGetDeviceQueue> =
        unsafe { load_dev_fn(device, next_gdpa, c"vkGetDeviceQueue") };

    // Only call vkGetDeviceQueue if the application explicitly requested a graphics queue family!
    let mut graphics_queue = vk::Queue::null();
    if let (Some(gf), Some(gdq)) = (graphics_family, get_device_queue) {
        unsafe {
            gdq(device, gf, 0, &mut graphics_queue);
            if graphics_queue != vk::Queue::null() {
                init_device_loader_data(device, graphics_queue, set_loader_data);
            }
        }
    }

    let disp = DeviceDispatch {
        instance_key: inst_key,
        physical_device,
        set_loader_data,
        next_gdpa,
        destroy_device: unsafe { load_dev_fn(device, next_gdpa, c"vkDestroyDevice") },
        get_device_queue,
        get_device_queue2: unsafe { load_dev_fn(device, next_gdpa, c"vkGetDeviceQueue2") },
        create_swapchain: unsafe { load_dev_fn(device, next_gdpa, c"vkCreateSwapchainKHR") },
        destroy_swapchain: unsafe { load_dev_fn(device, next_gdpa, c"vkDestroySwapchainKHR") },
        queue_present: unsafe { load_dev_fn(device, next_gdpa, c"vkQueuePresentKHR") },
        queue_submit: unsafe { load_dev_fn(device, next_gdpa, c"vkQueueSubmit") },
        queue_submit2: unsafe { load_dev_fn(device, next_gdpa, c"vkQueueSubmit2") },
        queue_submit2_khr: unsafe { load_dev_fn(device, next_gdpa, c"vkQueueSubmit2KHR") },
        graphics_family,
        graphics_queue,
        mem_props,
        fns: unsafe { VkDeviceFns::load(device, next_gdpa) },
    };

    let mut st = VK_STATE.lock();
    let _ = st.dev_dispatch.insert(dev_key, disp);

    let mut dev_entry = DeviceEntry::new(dev_key, inst_key, graphics_family);
    dev_entry.physical_device = physical_device;
    dev_entry.get_device_proc_addr = Some(next_gdpa);
    dev_entry.graphics_queue_key = graphics_queue.as_raw();
    let _ = st.registry.register_device(dev_entry);
    if graphics_queue != vk::Queue::null()
        && let Some(gf) = graphics_family
    {
        let _ = st.registry.register_queue(QueueEntry {
            queue_key: graphics_queue.as_raw(),
            device_key: dev_key,
            instance_key: inst_key,
            family_index: gf,
        });
    }

    vk::Result::SUCCESS
}

unsafe extern "system" fn hook_destroy_device(
    device: vk::Device,
    p_allocator: *const vk::AllocationCallbacks<'_>,
) {
    if device == vk::Device::null() {
        return;
    }
    let dev_key = unsafe { dispatch_key(device) };

    // Extract swapchain runtimes owned by this device FIRST, then destroy them AFTER releasing
    // `SWAPCHAIN_RT` so no mutex is held across GPU fence waits.
    let mut to_destroy = StackVec::<SwapchainRuntime, MAX_SWAPCHAINS>::new();
    {
        let mut rts = SWAPCHAIN_RT.lock();
        let mut keys = StackVec::<u64, MAX_SWAPCHAINS>::new();
        for (sc_key, rt) in rts.iter() {
            if rt.device_key == dev_key {
                let _ = keys.push(sc_key);
            }
        }
        for &sc_key in keys.as_slice() {
            if let Some(rt) = rts.remove(sc_key) {
                let _ = to_destroy.push(rt);
            }
        }
    }
    while let Some(rt) = to_destroy.pop() {
        unsafe { destroy_swapchain_runtime(rt) };
    }

    let (destroy_fn, outcome) = {
        let mut st = VK_STATE.lock();
        let outcome = st.registry.destroy_device(dev_key);
        let disp = st.dev_dispatch.remove(dev_key);
        (disp.and_then(|d| d.destroy_device), outcome)
    };

    if outcome.should_stop_recorders {
        RuntimeHub::flush_and_stop_recorders();
    }

    if let Some(f) = destroy_fn {
        unsafe { f(device, p_allocator) };
    }
}

unsafe extern "system" fn hook_get_device_queue(
    device: vk::Device,
    queue_family_index: u32,
    queue_index: u32,
    p_queue: *mut vk::Queue,
) {
    let dev_key = unsafe { dispatch_key(device) };
    let (next_fn, inst_key) = {
        let st = VK_STATE.lock();
        let d = st.dev_dispatch.get(dev_key);
        (
            d.and_then(|x| x.get_device_queue),
            d.map(|x| x.instance_key).unwrap_or(0),
        )
    };
    if let Some(f) = next_fn {
        unsafe { f(device, queue_family_index, queue_index, p_queue) };
        if !p_queue.is_null() {
            let q = unsafe { *p_queue };
            let mut st = VK_STATE.lock();
            let _ = st.registry.register_queue(QueueEntry {
                queue_key: q.as_raw(),
                device_key: dev_key,
                instance_key: inst_key,
                family_index: queue_family_index,
            });
        }
    }
}

unsafe extern "system" fn hook_get_device_queue2(
    device: vk::Device,
    p_queue_info: *const vk::DeviceQueueInfo2<'_>,
    p_queue: *mut vk::Queue,
) {
    let dev_key = unsafe { dispatch_key(device) };
    let (next_fn, inst_key) = {
        let st = VK_STATE.lock();
        let d = st.dev_dispatch.get(dev_key);
        (
            d.and_then(|x| x.get_device_queue2),
            d.map(|x| x.instance_key).unwrap_or(0),
        )
    };
    if let Some(f) = next_fn {
        unsafe { f(device, p_queue_info, p_queue) };
        if !p_queue.is_null() && !p_queue_info.is_null() {
            let q = unsafe { *p_queue };
            let family = unsafe { (*p_queue_info).queue_family_index };
            let mut st = VK_STATE.lock();
            let _ = st.registry.register_queue(QueueEntry {
                queue_key: q.as_raw(),
                device_key: dev_key,
                instance_key: inst_key,
                family_index: family,
            });
        }
    }
}

unsafe extern "system" fn hook_create_swapchain(
    device: vk::Device,
    p_create_info: *const vk::SwapchainCreateInfoKHR<'_>,
    p_allocator: *const vk::AllocationCallbacks<'_>,
    p_swapchain: *mut vk::SwapchainKHR,
) -> vk::Result {
    if p_create_info.is_null() || p_swapchain.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let dev_key = unsafe { dispatch_key(device) };
    let (disp_opt, get_surf_caps) = {
        let st = VK_STATE.lock();
        let d = st.dev_dispatch.get(dev_key).copied();
        let caps_fn = d
            .and_then(|x| st.inst_dispatch.get(x.instance_key))
            .and_then(|i| i.get_pd_surface_caps);
        (d, caps_fn)
    };
    let Some(disp) = disp_opt else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let Some(next_create) = disp.create_swapchain else {
        return vk::Result::ERROR_EXTENSION_NOT_PRESENT;
    };

    let mut modified_ci = unsafe { *p_create_info };
    let color_mode =
        classify_swapchain_color_mode(modified_ci.image_format, modified_ci.image_color_space);
    let mut supports_sampled = false;
    if is_hud_enabled_by_env() {
        // Query surface capabilities before augmenting imageUsage so we never violate VUIDs.
        let mut caps = vk::SurfaceCapabilitiesKHR::default();
        let got_caps = if let Some(get_caps) = get_surf_caps {
            let rc = unsafe { get_caps(disp.physical_device, modified_ci.surface, &mut caps) };
            rc == vk::Result::SUCCESS
        } else {
            false
        };
        if got_caps {
            if caps
                .supported_usage_flags
                .contains(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            {
                modified_ci.image_usage |= vk::ImageUsageFlags::COLOR_ATTACHMENT;
            }
            if caps
                .supported_usage_flags
                .contains(vk::ImageUsageFlags::TRANSFER_SRC)
            {
                modified_ci.image_usage |= vk::ImageUsageFlags::TRANSFER_SRC;
            }
            if should_request_sampled_usage(color_mode, &caps) {
                modified_ci.image_usage |= vk::ImageUsageFlags::SAMPLED;
                supports_sampled = true;
            }
        } else {
            modified_ci.image_usage |= vk::ImageUsageFlags::COLOR_ATTACHMENT;
        }
    }

    let res = unsafe { next_create(device, &modified_ci, p_allocator, p_swapchain) };
    if res != vk::Result::SUCCESS {
        return res;
    }

    let swapchain = unsafe { *p_swapchain };
    let sc_key = swapchain.as_raw();

    {
        let mut st = VK_STATE.lock();
        let _ = st.registry.register_swapchain(SwapchainEntry::new(
            sc_key,
            dev_key,
            disp.instance_key,
            modified_ci.surface.as_raw(),
            modified_ci.image_extent.width,
            modified_ci.image_extent.height,
            modified_ci.image_format,
            modified_ci.image_color_space,
        ));
    }

    if is_hud_enabled_by_env()
        && let (Some(gf), Some(fns)) = (disp.graphics_family, disp.fns)
    {
        let mut img_count = 0u32;
        if unsafe {
            (fns.get_swapchain_images_khr)(device, swapchain, &mut img_count, ptr::null_mut())
        } == vk::Result::SUCCESS
            && img_count > 0
        {
            let capped = (img_count as usize).min(MAX_SWAPCHAIN_IMAGES);
            let mut images = [vk::Image::null(); MAX_SWAPCHAIN_IMAGES];
            let mut fetch = capped as u32;
            let rc = unsafe {
                (fns.get_swapchain_images_khr)(device, swapchain, &mut fetch, images.as_mut_ptr())
            };
            if rc == vk::Result::SUCCESS || rc == vk::Result::INCOMPLETE {
                let valid = (fetch as usize).min(capped);
                let renderer = unsafe {
                    VulkanHudRenderer::create(
                        device,
                        &fns,
                        &disp.mem_props,
                        gf,
                        &images[..valid],
                        modified_ci.image_extent,
                        modified_ci.image_format,
                        color_mode,
                        FontChoice::JetBrainsMono,
                        disp.set_loader_data,
                    )
                };
                let rt = SwapchainRuntime {
                    device_key: dev_key,
                    instance_key: disp.instance_key,
                    device,
                    fns,
                    mem_props: disp.mem_props,
                    graphics_family: gf,
                    set_loader_data: disp.set_loader_data,
                    images,
                    image_count: valid,
                    supports_sampled,
                    renderer,
                    capture: None,
                };
                let replaced = {
                    let mut rts = SWAPCHAIN_RT.lock();
                    let old = rts.remove(sc_key);
                    let _ = rts.insert(sc_key, rt);
                    old
                };
                if let Some(old) = replaced {
                    unsafe { destroy_swapchain_runtime(old) };
                }
            }
        }
    }

    vk::Result::SUCCESS
}

unsafe extern "system" fn hook_destroy_swapchain(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    p_allocator: *const vk::AllocationCallbacks<'_>,
) {
    let dev_key = unsafe { dispatch_key(device) };
    let sc_key = swapchain.as_raw();

    let removed = { SWAPCHAIN_RT.lock().remove(sc_key) };
    if let Some(rt) = removed {
        unsafe { destroy_swapchain_runtime(rt) };
    }

    let (next_destroy, outcome) = {
        let mut st = VK_STATE.lock();
        let outcome = st.registry.destroy_swapchain(sc_key);
        let f = st.dev_dispatch.get(dev_key).and_then(|d| d.destroy_swapchain);
        (f, outcome)
    };

    if outcome.should_stop_recorders {
        RuntimeHub::flush_and_stop_recorders();
    }

    if let Some(f) = next_destroy {
        unsafe { f(device, swapchain, p_allocator) };
    }
}

unsafe extern "system" fn hook_queue_submit(
    queue: vk::Queue,
    submit_count: u32,
    p_submits: *const vk::SubmitInfo<'_>,
    fence: vk::Fence,
) -> vk::Result {
    let dev_key = unsafe { dispatch_key(queue) };
    let next_fn = {
        let st = VK_STATE.lock();
        st.dev_dispatch.get(dev_key).and_then(|d| d.queue_submit)
    };
    let Some(f) = next_fn else {
        return vk::Result::ERROR_DEVICE_LOST;
    };
    let _qguard = queue_lock_for(queue).lock();
    unsafe { f(queue, submit_count, p_submits, fence) }
}

unsafe extern "system" fn hook_queue_submit2(
    queue: vk::Queue,
    submit_count: u32,
    p_submits: *const vk::SubmitInfo2<'_>,
    fence: vk::Fence,
) -> vk::Result {
    let dev_key = unsafe { dispatch_key(queue) };
    let next_fn = {
        let st = VK_STATE.lock();
        st.dev_dispatch.get(dev_key).and_then(|d| d.queue_submit2)
    };
    let Some(f) = next_fn else {
        return vk::Result::ERROR_DEVICE_LOST;
    };
    let _qguard = queue_lock_for(queue).lock();
    unsafe { f(queue, submit_count, p_submits, fence) }
}

unsafe extern "system" fn hook_queue_submit2_khr(
    queue: vk::Queue,
    submit_count: u32,
    p_submits: *const vk::SubmitInfo2<'_>,
    fence: vk::Fence,
) -> vk::Result {
    let dev_key = unsafe { dispatch_key(queue) };
    let next_fn = {
        let st = VK_STATE.lock();
        st.dev_dispatch
            .get(dev_key)
            .and_then(|d| d.queue_submit2_khr.or(d.queue_submit2))
    };
    let Some(f) = next_fn else {
        return vk::Result::ERROR_DEVICE_LOST;
    };
    let _qguard = queue_lock_for(queue).lock();
    unsafe { f(queue, submit_count, p_submits, fence) }
}

unsafe extern "system" fn hook_queue_present(
    queue: vk::Queue,
    p_present_info: *const vk::PresentInfoKHR<'_>,
) -> vk::Result {
    let dev_key = unsafe { dispatch_key(queue) };
    let disp_opt = {
        let st = VK_STATE.lock();
        st.dev_dispatch.get(dev_key).copied()
    };
    let Some(disp) = disp_opt else {
        return vk::Result::ERROR_DEVICE_LOST;
    };
    let Some(next_present) = disp.queue_present else {
        return vk::Result::ERROR_DEVICE_LOST;
    };

    if p_present_info.is_null() || !is_hud_enabled_by_env() {
        return unsafe { next_present(queue, p_present_info) };
    }

    let present_info = unsafe { *p_present_info };
    if present_info.swapchain_count == 0
        || present_info.p_swapchains.is_null()
        || present_info.p_image_indices.is_null()
    {
        return unsafe { next_present(queue, p_present_info) };
    }

    let first_sc = unsafe { *present_info.p_swapchains };
    let image_index = unsafe { *present_info.p_image_indices };
    let sc_key = first_sc.as_raw();

    // Lookup swapchain dimensions and X11 window hint.
    let (sc_meta, x11_window) = {
        let st = VK_STATE.lock();
        let sc = st.registry.get_swapchain(sc_key).copied();
        let win = sc
            .and_then(|s| st.registry.get_surface(s.surface_key))
            .map(|sf| sf.x11_window)
            .unwrap_or(0);
        (sc, win)
    };
    let Some(sc_meta) = sc_meta else {
        return unsafe { next_present(queue, p_present_info) };
    };

    let plan = RuntimeHub::prepare_frame("VULKAN", sc_meta.width, sc_meta.height, false, x11_window);

    let submit_queue = if disp.graphics_queue != vk::Queue::null() {
        disp.graphics_queue
    } else {
        queue
    };
    let submit_qlock = queue_lock_for(submit_queue);

    let app_waits: &[vk::Semaphore] = if present_info.wait_semaphore_count > 0
        && !present_info.p_wait_semaphores.is_null()
    {
        unsafe {
            core::slice::from_raw_parts(
                present_info.p_wait_semaphores,
                present_info.wait_semaphore_count as usize,
            )
        }
    } else {
        &[]
    };

    let mut current_sem: Option<vk::Semaphore> = None;
    {
        let mut rts = SWAPCHAIN_RT.lock();
        if let Some(rt) = rts.get_mut(sc_key) {
            let src_img = if (image_index as usize) < rt.image_count {
                rt.images[image_index as usize]
            } else {
                vk::Image::null()
            };

            // Lazily allocate or destroy the 3-slot capture ring based on active capture state.
            if plan.any_capture_active() {
                let (tw, th) = if plan.capture_record_before || plan.capture_record_after {
                    plan.record_target_dims
                } else {
                    (sc_meta.width, sc_meta.height)
                };
                let need_rebuild = match rt.capture.as_ref() {
                    Some(c) => c.target_w != tw || c.target_h != th,
                    None => true,
                };
                if need_rebuild {
                    if let Some(mut old) = rt.capture.take() {
                        unsafe { old.destroy(rt.device, &rt.fns) };
                    }
                    rt.capture = unsafe {
                        VulkanCaptureRing::create(
                            rt.device,
                            &rt.fns,
                            &rt.mem_props,
                            rt.graphics_family,
                            &rt.images[..rt.image_count],
                            vk::Extent2D {
                                width: sc_meta.width,
                                height: sc_meta.height,
                            },
                            sc_meta.format,
                            sc_meta.color_mode,
                            rt.supports_sampled,
                            tw,
                            th,
                            rt.set_loader_data,
                        )
                    };
                }
            } else if let Some(ref mut cap) = rt.capture {
                unsafe { cap.reap_completed(rt.device, &rt.fns, false) };
                if !cap.has_in_flight()
                    && let Some(mut old) = rt.capture.take()
                {
                    unsafe { old.destroy(rt.device, &rt.fns) };
                }
            }

            // 1. Optional Clean-Game capture BEFORE HUD draw.
            if plan.need_capture_before_hud()
                && src_img != vk::Image::null()
                && let Some(ref mut cap) = rt.capture
            {
                let waits = match current_sem {
                    Some(ref s) => core::slice::from_ref(s),
                    None => app_waits,
                };
                if let Some(sem) = unsafe {
                    cap.capture_frame(
                        rt.device,
                        &rt.fns,
                        submit_queue,
                        submit_qlock,
                        src_img,
                        image_index,
                        plan.paper_white_nits,
                        waits,
                        plan.capture_screenshot_before,
                        plan.capture_record_before,
                        plan.screenshot_quality,
                    )
                } {
                    current_sem = Some(sem);
                }
            }

            // 2. Render HUD + optional 5-tab in-game menu.
            if plan.draw_hud
                && let Some(ref mut ren) = rt.renderer
            {
                unsafe { ren.ensure_font(rt.device, &rt.fns, &rt.mem_props, plan.font) };
                let waits = match current_sem {
                    Some(ref s) => core::slice::from_ref(s),
                    None => app_waits,
                };
                let hud_sem = RuntimeHub::with_draw_list(|dl| unsafe {
                    ren.record_and_submit(
                        rt.device,
                        &rt.fns,
                        submit_queue,
                        submit_qlock,
                        image_index,
                        dl,
                        plan.paper_white_nits,
                        waits,
                    )
                })
                .flatten();
                if let Some(sem) = hud_sem {
                    current_sem = Some(sem);
                }
            }

            // 3. Optional With-HUD capture AFTER HUD draw.
            if plan.need_capture_after_hud()
                && src_img != vk::Image::null()
                && let Some(ref mut cap) = rt.capture
            {
                let waits = match current_sem {
                    Some(ref s) => core::slice::from_ref(s),
                    None => app_waits,
                };
                if let Some(sem) = unsafe {
                    cap.capture_frame(
                        rt.device,
                        &rt.fns,
                        submit_queue,
                        submit_qlock,
                        src_img,
                        image_index,
                        plan.paper_white_nits,
                        waits,
                        plan.capture_screenshot_after,
                        plan.capture_record_after,
                        plan.screenshot_quality,
                    )
                } {
                    current_sem = Some(sem);
                }
            }
        }
    }

    // Serialize `vkQueuePresentKHR` against concurrent `vkQueueSubmit` on the same `VkQueue`
    // (Vulkan spec requires external synchronization on `queue`) AFTER `SWAPCHAIN_RT` is dropped.
    let _present_qguard = queue_lock_for(queue).lock();
    if let Some(final_sem) = current_sem {
        let mut modified = present_info;
        modified.wait_semaphore_count = 1;
        modified.p_wait_semaphores = &final_sem;
        unsafe { next_present(queue, &modified) }
    } else {
        unsafe { next_present(queue, p_present_info) }
    }
}
