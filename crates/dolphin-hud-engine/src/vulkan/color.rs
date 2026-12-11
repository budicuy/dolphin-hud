use ash::vk;

/// Pre-compiled SPIR-V bytecode for `shaders/hud.vert`.
pub const HUD_VERT_SPV: &[u8] = include_bytes!("../../../../shaders/hud.vert.spv");
/// Pre-compiled SPIR-V bytecode for `shaders/hud.frag`.
pub const HUD_FRAG_SPV: &[u8] = include_bytes!("../../../../shaders/hud.frag.spv");
/// Pre-compiled SPIR-V bytecode for `shaders/tonemap.vert`.
pub const TONEMAP_VERT_SPV: &[u8] = include_bytes!("../../../../shaders/tonemap.vert.spv");
/// Pre-compiled SPIR-V bytecode for `shaders/tonemap.frag`.
pub const TONEMAP_FRAG_SPV: &[u8] = include_bytes!("../../../../shaders/tonemap.frag.spv");

/// SPIR-V binary magic word (`0x07230203` in little-endian).
pub const SPIRV_MAGIC: u32 = 0x0723_0203;

/// Color encoding mode passed to `hud.frag` and `tonemap.frag` push constants.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwapchainColorMode {
    /// Hardware sRGB swapchain (`*_SRGB` + `SRGB_NONLINEAR`); shader outputs linear Rec.709.
    SrgbSwapchain = 0,
    /// Unorm SDR swapchain (`*_UNORM` + `SRGB_NONLINEAR`); shader outputs sRGB directly.
    UnormSdr = 1,
    /// HDR10 ST.2084 PQ with Rec.2020 primaries (`VK_COLOR_SPACE_HDR10_ST2084_EXT`).
    Hdr10PqBt2020 = 2,
    /// Extended linear sRGB / scRGB (`VK_COLOR_SPACE_EXTENDED_SRGB_LINEAR_EXT`).
    ScRgbLinear = 3,
}

impl SwapchainColorMode {
    #[inline]
    pub const fn as_u32(self) -> u32 {
        self as u32
    }

    #[inline]
    pub const fn is_hdr(self) -> bool {
        matches!(self, Self::Hdr10PqBt2020 | Self::ScRgbLinear)
    }
}

/// Classifies a Vulkan swapchain's `(VkFormat, VkColorSpaceKHR)` into the matching shader color mode.
pub fn classify_swapchain_color_mode(
    format: vk::Format,
    color_space: vk::ColorSpaceKHR,
) -> SwapchainColorMode {
    if color_space == vk::ColorSpaceKHR::HDR10_ST2084_EXT {
        return SwapchainColorMode::Hdr10PqBt2020;
    }
    if color_space == vk::ColorSpaceKHR::EXTENDED_SRGB_LINEAR_EXT {
        return SwapchainColorMode::ScRgbLinear;
    }

    match format {
        vk::Format::B8G8R8A8_SRGB
        | vk::Format::R8G8B8A8_SRGB
        | vk::Format::A8B8G8R8_SRGB_PACK32
        | vk::Format::R8G8B8_SRGB
        | vk::Format::B8G8R8_SRGB => SwapchainColorMode::SrgbSwapchain,
        _ => SwapchainColorMode::UnormSdr,
    }
}

/// Push constant layout matching `shaders/hud.vert` and `shaders/hud.frag` (16 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HudPushConstants {
    pub inv_viewport: [f32; 2],
    pub color_mode: u32,
    pub paper_white_nits: f32,
}

/// Push constant layout matching `shaders/tonemap.frag` (8 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TonemapPushConstants {
    pub color_mode: u32,
    pub paper_white_nits: f32,
}

/// Validates that a SPIR-V byte slice has a valid 5-word header, 4-byte alignment, and magic number.
#[inline]
pub fn is_valid_spirv(bytes: &[u8]) -> bool {
    if bytes.len() < 20 || !bytes.len().is_multiple_of(4) {
        return false;
    }
    let magic = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    magic == SPIRV_MAGIC
}
