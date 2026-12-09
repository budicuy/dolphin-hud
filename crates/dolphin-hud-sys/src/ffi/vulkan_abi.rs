use ash::vk::{self, Handle};
use core::ffi::{c_char, c_void};

/// `VK_STRUCTURE_TYPE_LOADER_INSTANCE_CREATE_INFO` (Khronos `vk_layer.h`).
pub const VK_STRUCTURE_TYPE_LOADER_INSTANCE_CREATE_INFO: vk::StructureType =
    vk::StructureType::from_raw(47);

/// `VK_STRUCTURE_TYPE_LOADER_DEVICE_CREATE_INFO` (Khronos `vk_layer.h`).
pub const VK_STRUCTURE_TYPE_LOADER_DEVICE_CREATE_INFO: vk::StructureType =
    vk::StructureType::from_raw(48);

/// Vulkan loader/layer interface version 2 (`vkNegotiateLoaderLayerInterfaceVersion`).
pub const CURRENT_LOADER_LAYER_INTERFACE_VERSION: u32 = 2;

/// Function pointer signature for `vkGetPhysicalDeviceProcAddr` (optional loader interface).
pub type PfnVkGetPhysicalDeviceProcAddr =
    unsafe extern "system" fn(instance: vk::Instance, p_name: *const c_char) -> vk::PFN_vkVoidFunction;

/// Open C-ABI newtype for `VkNegotiateLayerStructType` from Khronos `vk_layer.h`.
///
/// Represented as a transparent `i32` so future/unknown loader discriminants never trigger UB.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VkNegotiateLayerStructType(pub i32);

impl VkNegotiateLayerStructType {
    pub const UNINITIALIZED: Self = Self(0);
    pub const LAYER_NEGOTIATE_INTERFACE_STRUCT: Self = Self(1);
}

/// `VkNegotiateLayerInterface` from Khronos `vk_layer.h` (48 bytes on x86_64).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkNegotiateLayerInterface {
    pub s_type: VkNegotiateLayerStructType,
    pub p_next: *mut c_void,
    pub loader_layer_interface_version: u32,
    pub pfn_get_instance_proc_addr: Option<vk::PFN_vkGetInstanceProcAddr>,
    pub pfn_get_device_proc_addr: Option<vk::PFN_vkGetDeviceProcAddr>,
    pub pfn_get_physical_device_proc_addr: Option<PfnVkGetPhysicalDeviceProcAddr>,
}

/// Open C-ABI newtype for `VkLayerFunction` from Khronos `vk_layer.h`.
///
/// Exact Khronos discriminants: `VK_LAYER_LINK_INFO = 0`, `VK_LOADER_DATA_CALLBACK = 1`,
/// `VK_LOADER_LAYER_CREATE_DEVICE_CALLBACK = 2`, `VK_LOADER_FEATURES = 3`.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VkLayerFunction(pub i32);

impl VkLayerFunction {
    pub const VK_LAYER_LINK_INFO: Self = Self(0);
    pub const VK_LOADER_DATA_CALLBACK: Self = Self(1);
    pub const VK_LOADER_LAYER_CREATE_DEVICE_CALLBACK: Self = Self(2);
    pub const VK_LOADER_FEATURES: Self = Self(3);
}

/// `VkLayerInstanceLink` from Khronos `vk_layer.h` (24 bytes on x86_64).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkLayerInstanceLink {
    pub p_next: *mut VkLayerInstanceLink,
    pub pfn_next_get_instance_proc_addr: Option<vk::PFN_vkGetInstanceProcAddr>,
    pub pfn_next_get_physical_device_proc_addr: Option<PfnVkGetPhysicalDeviceProcAddr>,
}

/// `VkLayerDeviceLink` from Khronos `vk_layer.h` (24 bytes on x86_64).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkLayerDeviceLink {
    pub p_next: *mut VkLayerDeviceLink,
    pub pfn_next_get_instance_proc_addr: Option<vk::PFN_vkGetInstanceProcAddr>,
    pub pfn_next_get_device_proc_addr: Option<vk::PFN_vkGetDeviceProcAddr>,
}

/// Inner `layerDevice` union member of `VkLayerInstanceCreateInfo` (16 bytes on x86_64).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkLayerInstanceCreateInfoLayerDevice {
    pub pfn_layer_create_device: *mut c_void,
    pub pfn_layer_destroy_device: *mut c_void,
}

/// Union field `u` of `VkLayerInstanceCreateInfo` (16 bytes on x86_64).
#[repr(C)]
#[derive(Clone, Copy)]
pub union VkLayerInstanceCreateInfoUnion {
    pub p_layer_info: *mut VkLayerInstanceLink,
    pub pfn_set_instance_loader_data: *mut c_void,
    pub layer_device: VkLayerInstanceCreateInfoLayerDevice,
    pub loader_features: u32,
}

/// `VkLayerInstanceCreateInfo` from Khronos `vk_layer.h` (40 bytes on x86_64).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkLayerInstanceCreateInfo {
    pub s_type: vk::StructureType,
    pub p_next: *const c_void,
    pub function: VkLayerFunction,
    pub u: VkLayerInstanceCreateInfoUnion,
}

/// Union field `u` of `VkLayerDeviceCreateInfo` (8 bytes on x86_64).
#[repr(C)]
#[derive(Clone, Copy)]
pub union VkLayerDeviceCreateInfoUnion {
    pub p_layer_info: *mut VkLayerDeviceLink,
    pub pfn_set_device_loader_data: *mut c_void,
}

/// `VkLayerDeviceCreateInfo` from Khronos `vk_layer.h` (32 bytes on x86_64).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkLayerDeviceCreateInfo {
    pub s_type: vk::StructureType,
    pub p_next: *const c_void,
    pub function: VkLayerFunction,
    pub u: VkLayerDeviceCreateInfoUnion,
}

/// Walks a `VkInstanceCreateInfo::p_next` chain via `vk::BaseInStructure` to locate the
/// `VK_LAYER_LINK_INFO` node.
///
/// # Safety
/// `p_next` must be null or point to a valid Vulkan `pNext` structure chain.
pub unsafe fn find_layer_instance_create_info(
    mut p_next: *const c_void,
) -> *mut VkLayerInstanceCreateInfo {
    while !p_next.is_null() {
        let base = p_next.cast::<vk::BaseInStructure<'_>>();
        // SAFETY: Every Vulkan `pNext` struct begins with `BaseInStructure` (`s_type`, `p_next`).
        let s_type = unsafe { (*base).s_type };
        if s_type == VK_STRUCTURE_TYPE_LOADER_INSTANCE_CREATE_INFO {
            let info = p_next.cast::<VkLayerInstanceCreateInfo>();
            // SAFETY: `s_type` identifies this node as `VkLayerInstanceCreateInfo`.
            if unsafe { (*info).function } == VkLayerFunction::VK_LAYER_LINK_INFO {
                return info.cast_mut();
            }
        }
        p_next = unsafe { (*base).p_next.cast::<c_void>() };
    }
    core::ptr::null_mut()
}

/// Callback supplied by the Vulkan loader via `VK_LOADER_DATA_CALLBACK` to initialize the
/// dispatch table pointer on layer-created dispatchable handles (`VkCommandBuffer`, `VkQueue`).
pub type PfnVkSetDeviceLoaderData =
    unsafe extern "system" fn(device: vk::Device, object: *mut c_void) -> vk::Result;

/// Walks a `VkDeviceCreateInfo::p_next` chain to locate `VK_LOADER_DATA_CALLBACK`
/// (`pfnSetDeviceLoaderData`).
///
/// # Safety
/// `p_next` must be null or point to a valid Vulkan `pNext` structure chain.
pub unsafe fn find_set_device_loader_data(p_next: *const c_void) -> Option<PfnVkSetDeviceLoaderData> {
    let mut cur = p_next;
    while !cur.is_null() {
        let base = cur.cast::<vk::BaseInStructure<'_>>();
        let s_type = unsafe { (*base).s_type };
        if s_type == VK_STRUCTURE_TYPE_LOADER_DEVICE_CREATE_INFO {
            let info = cur.cast::<VkLayerDeviceCreateInfo>();
            if unsafe { (*info).function } == VkLayerFunction::VK_LOADER_DATA_CALLBACK {
                let raw = unsafe { (*info).u.pfn_set_device_loader_data };
                if !raw.is_null() {
                    let f: PfnVkSetDeviceLoaderData = unsafe { core::mem::transmute_copy(&raw) };
                    return Some(f);
                }
            }
        }
        cur = unsafe { (*base).p_next.cast::<c_void>() };
    }
    None
}

/// Initializes the Vulkan loader dispatch table pointer on a layer-allocated dispatchable child
/// handle (`VkCommandBuffer` or `VkQueue`) using `pfnSetDeviceLoaderData`, falling back to
/// copying the parent `VkDevice`'s loader dispatch key.
///
/// # Safety
/// `device` and `object` must be valid dispatchable Vulkan handles belonging to the same device.
pub unsafe fn init_device_loader_data<H: vk::Handle>(
    device: vk::Device,
    object: H,
    set_loader_data: Option<PfnVkSetDeviceLoaderData>,
) {
    let raw = object.as_raw() as usize;
    if raw == 0 {
        return;
    }
    if let Some(set_fn) = set_loader_data {
        let _ = unsafe { set_fn(device, raw as *mut c_void) };
    } else {
        let dev_raw = device.as_raw() as usize;
        if dev_raw != 0 {
            unsafe {
                let key = *(dev_raw as *const usize);
                *(raw as *mut usize) = key;
            }
        }
    }
}

/// Walks a `VkDeviceCreateInfo::p_next` chain via `vk::BaseInStructure` to locate the
/// `VK_LAYER_LINK_INFO` node.
///
/// # Safety
/// `p_next` must be null or point to a valid Vulkan `pNext` structure chain.
pub unsafe fn find_layer_device_create_info(
    mut p_next: *const c_void,
) -> *mut VkLayerDeviceCreateInfo {
    while !p_next.is_null() {
        let base = p_next.cast::<vk::BaseInStructure<'_>>();
        // SAFETY: Every Vulkan `pNext` struct begins with `BaseInStructure` (`s_type`, `p_next`).
        let s_type = unsafe { (*base).s_type };
        if s_type == VK_STRUCTURE_TYPE_LOADER_DEVICE_CREATE_INFO {
            let info = p_next.cast::<VkLayerDeviceCreateInfo>();
            // SAFETY: `s_type` identifies this node as `VkLayerDeviceCreateInfo`.
            if unsafe { (*info).function } == VkLayerFunction::VK_LAYER_LINK_INFO {
                return info.cast_mut();
            }
        }
        p_next = unsafe { (*base).p_next.cast::<c_void>() };
    }
    core::ptr::null_mut()
}
