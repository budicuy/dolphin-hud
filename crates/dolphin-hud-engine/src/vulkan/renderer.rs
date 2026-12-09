use crate::vulkan::color::{
    HUD_FRAG_SPV, HUD_VERT_SPV, HudPushConstants, SwapchainColorMode,
};
use ash::vk;
use core::ffi::{CStr, c_void};
use core::mem::{size_of, transmute_copy};
use core::ptr;
use dolphin_hud_core::FontChoice;
use dolphin_hud_sys::FutexMutex;
use dolphin_hud_sys::ffi::vulkan_abi::{PfnVkSetDeviceLoaderData, init_device_loader_data};
use dolphin_hud_ui::{DrawList, HudVertex, MAX_INDICES, MAX_VERTICES, font_atlas_r8};

pub const MAX_FRAMES_IN_FLIGHT: usize = 3;
pub const MAX_SWAPCHAIN_IMAGES: usize = 16;

/// Raw Vulkan device function dispatch table loaded per `VkDevice` via `vkGetDeviceProcAddr`.
#[derive(Clone, Copy)]
pub struct VkDeviceFns {
    pub create_shader_module: vk::PFN_vkCreateShaderModule,
    pub destroy_shader_module: vk::PFN_vkDestroyShaderModule,
    pub create_pipeline_layout: vk::PFN_vkCreatePipelineLayout,
    pub destroy_pipeline_layout: vk::PFN_vkDestroyPipelineLayout,
    pub create_graphics_pipelines: vk::PFN_vkCreateGraphicsPipelines,
    pub destroy_pipeline: vk::PFN_vkDestroyPipeline,
    pub create_render_pass: vk::PFN_vkCreateRenderPass,
    pub destroy_render_pass: vk::PFN_vkDestroyRenderPass,
    pub create_framebuffer: vk::PFN_vkCreateFramebuffer,
    pub destroy_framebuffer: vk::PFN_vkDestroyFramebuffer,
    pub create_image: vk::PFN_vkCreateImage,
    pub destroy_image: vk::PFN_vkDestroyImage,
    pub create_image_view: vk::PFN_vkCreateImageView,
    pub destroy_image_view: vk::PFN_vkDestroyImageView,
    pub create_sampler: vk::PFN_vkCreateSampler,
    pub destroy_sampler: vk::PFN_vkDestroySampler,
    pub create_buffer: vk::PFN_vkCreateBuffer,
    pub destroy_buffer: vk::PFN_vkDestroyBuffer,
    pub allocate_memory: vk::PFN_vkAllocateMemory,
    pub free_memory: vk::PFN_vkFreeMemory,
    pub bind_buffer_memory: vk::PFN_vkBindBufferMemory,
    pub bind_image_memory: vk::PFN_vkBindImageMemory,
    pub get_buffer_memory_requirements: vk::PFN_vkGetBufferMemoryRequirements,
    pub get_image_memory_requirements: vk::PFN_vkGetImageMemoryRequirements,
    pub map_memory: vk::PFN_vkMapMemory,
    pub unmap_memory: vk::PFN_vkUnmapMemory,
    pub create_descriptor_set_layout: vk::PFN_vkCreateDescriptorSetLayout,
    pub destroy_descriptor_set_layout: vk::PFN_vkDestroyDescriptorSetLayout,
    pub create_descriptor_pool: vk::PFN_vkCreateDescriptorPool,
    pub destroy_descriptor_pool: vk::PFN_vkDestroyDescriptorPool,
    pub allocate_descriptor_sets: vk::PFN_vkAllocateDescriptorSets,
    pub update_descriptor_sets: vk::PFN_vkUpdateDescriptorSets,
    pub create_command_pool: vk::PFN_vkCreateCommandPool,
    pub destroy_command_pool: vk::PFN_vkDestroyCommandPool,
    pub allocate_command_buffers: vk::PFN_vkAllocateCommandBuffers,
    pub begin_command_buffer: vk::PFN_vkBeginCommandBuffer,
    pub end_command_buffer: vk::PFN_vkEndCommandBuffer,
    pub reset_command_buffer: vk::PFN_vkResetCommandBuffer,
    pub create_fence: vk::PFN_vkCreateFence,
    pub destroy_fence: vk::PFN_vkDestroyFence,
    pub wait_for_fences: vk::PFN_vkWaitForFences,
    pub reset_fences: vk::PFN_vkResetFences,
    pub create_semaphore: vk::PFN_vkCreateSemaphore,
    pub destroy_semaphore: vk::PFN_vkDestroySemaphore,
    pub cmd_begin_render_pass: vk::PFN_vkCmdBeginRenderPass,
    pub cmd_end_render_pass: vk::PFN_vkCmdEndRenderPass,
    pub cmd_bind_pipeline: vk::PFN_vkCmdBindPipeline,
    pub cmd_bind_descriptor_sets: vk::PFN_vkCmdBindDescriptorSets,
    pub cmd_bind_vertex_buffers: vk::PFN_vkCmdBindVertexBuffers,
    pub cmd_bind_index_buffer: vk::PFN_vkCmdBindIndexBuffer,
    pub cmd_push_constants: vk::PFN_vkCmdPushConstants,
    pub cmd_set_viewport: vk::PFN_vkCmdSetViewport,
    pub cmd_set_scissor: vk::PFN_vkCmdSetScissor,
    pub cmd_draw_indexed: vk::PFN_vkCmdDrawIndexed,
    pub cmd_draw: vk::PFN_vkCmdDraw,
    pub cmd_pipeline_barrier: vk::PFN_vkCmdPipelineBarrier,
    pub cmd_copy_buffer_to_image: vk::PFN_vkCmdCopyBufferToImage,
    pub cmd_copy_image_to_buffer: vk::PFN_vkCmdCopyImageToBuffer,
    pub cmd_blit_image: vk::PFN_vkCmdBlitImage,
    pub queue_submit: vk::PFN_vkQueueSubmit,
    pub device_wait_idle: vk::PFN_vkDeviceWaitIdle,
    pub get_swapchain_images_khr: vk::PFN_vkGetSwapchainImagesKHR,
    pub invalidate_mapped_memory_ranges: vk::PFN_vkInvalidateMappedMemoryRanges,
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

impl VkDeviceFns {
    /// Loads all required Vulkan device entrypoints from `gdpa`.
    ///
    /// # Safety
    /// `device` and `gdpa` must be valid Vulkan handles/pointers from the next layer/ICD.
    pub unsafe fn load(device: vk::Device, gdpa: vk::PFN_vkGetDeviceProcAddr) -> Option<Self> {
        unsafe {
            Some(Self {
                create_shader_module: load_dev_fn(device, gdpa, c"vkCreateShaderModule")?,
                destroy_shader_module: load_dev_fn(device, gdpa, c"vkDestroyShaderModule")?,
                create_pipeline_layout: load_dev_fn(device, gdpa, c"vkCreatePipelineLayout")?,
                destroy_pipeline_layout: load_dev_fn(device, gdpa, c"vkDestroyPipelineLayout")?,
                create_graphics_pipelines: load_dev_fn(device, gdpa, c"vkCreateGraphicsPipelines")?,
                destroy_pipeline: load_dev_fn(device, gdpa, c"vkDestroyPipeline")?,
                create_render_pass: load_dev_fn(device, gdpa, c"vkCreateRenderPass")?,
                destroy_render_pass: load_dev_fn(device, gdpa, c"vkDestroyRenderPass")?,
                create_framebuffer: load_dev_fn(device, gdpa, c"vkCreateFramebuffer")?,
                destroy_framebuffer: load_dev_fn(device, gdpa, c"vkDestroyFramebuffer")?,
                create_image: load_dev_fn(device, gdpa, c"vkCreateImage")?,
                destroy_image: load_dev_fn(device, gdpa, c"vkDestroyImage")?,
                create_image_view: load_dev_fn(device, gdpa, c"vkCreateImageView")?,
                destroy_image_view: load_dev_fn(device, gdpa, c"vkDestroyImageView")?,
                create_sampler: load_dev_fn(device, gdpa, c"vkCreateSampler")?,
                destroy_sampler: load_dev_fn(device, gdpa, c"vkDestroySampler")?,
                create_buffer: load_dev_fn(device, gdpa, c"vkCreateBuffer")?,
                destroy_buffer: load_dev_fn(device, gdpa, c"vkDestroyBuffer")?,
                allocate_memory: load_dev_fn(device, gdpa, c"vkAllocateMemory")?,
                free_memory: load_dev_fn(device, gdpa, c"vkFreeMemory")?,
                bind_buffer_memory: load_dev_fn(device, gdpa, c"vkBindBufferMemory")?,
                bind_image_memory: load_dev_fn(device, gdpa, c"vkBindImageMemory")?,
                get_buffer_memory_requirements: load_dev_fn(
                    device,
                    gdpa,
                    c"vkGetBufferMemoryRequirements",
                )?,
                get_image_memory_requirements: load_dev_fn(
                    device,
                    gdpa,
                    c"vkGetImageMemoryRequirements",
                )?,
                map_memory: load_dev_fn(device, gdpa, c"vkMapMemory")?,
                unmap_memory: load_dev_fn(device, gdpa, c"vkUnmapMemory")?,
                create_descriptor_set_layout: load_dev_fn(
                    device,
                    gdpa,
                    c"vkCreateDescriptorSetLayout",
                )?,
                destroy_descriptor_set_layout: load_dev_fn(
                    device,
                    gdpa,
                    c"vkDestroyDescriptorSetLayout",
                )?,
                create_descriptor_pool: load_dev_fn(device, gdpa, c"vkCreateDescriptorPool")?,
                destroy_descriptor_pool: load_dev_fn(device, gdpa, c"vkDestroyDescriptorPool")?,
                allocate_descriptor_sets: load_dev_fn(device, gdpa, c"vkAllocateDescriptorSets")?,
                update_descriptor_sets: load_dev_fn(device, gdpa, c"vkUpdateDescriptorSets")?,
                create_command_pool: load_dev_fn(device, gdpa, c"vkCreateCommandPool")?,
                destroy_command_pool: load_dev_fn(device, gdpa, c"vkDestroyCommandPool")?,
                allocate_command_buffers: load_dev_fn(device, gdpa, c"vkAllocateCommandBuffers")?,
                begin_command_buffer: load_dev_fn(device, gdpa, c"vkBeginCommandBuffer")?,
                end_command_buffer: load_dev_fn(device, gdpa, c"vkEndCommandBuffer")?,
                reset_command_buffer: load_dev_fn(device, gdpa, c"vkResetCommandBuffer")?,
                create_fence: load_dev_fn(device, gdpa, c"vkCreateFence")?,
                destroy_fence: load_dev_fn(device, gdpa, c"vkDestroyFence")?,
                wait_for_fences: load_dev_fn(device, gdpa, c"vkWaitForFences")?,
                reset_fences: load_dev_fn(device, gdpa, c"vkResetFences")?,
                create_semaphore: load_dev_fn(device, gdpa, c"vkCreateSemaphore")?,
                destroy_semaphore: load_dev_fn(device, gdpa, c"vkDestroySemaphore")?,
                cmd_begin_render_pass: load_dev_fn(device, gdpa, c"vkCmdBeginRenderPass")?,
                cmd_end_render_pass: load_dev_fn(device, gdpa, c"vkCmdEndRenderPass")?,
                cmd_bind_pipeline: load_dev_fn(device, gdpa, c"vkCmdBindPipeline")?,
                cmd_bind_descriptor_sets: load_dev_fn(device, gdpa, c"vkCmdBindDescriptorSets")?,
                cmd_bind_vertex_buffers: load_dev_fn(device, gdpa, c"vkCmdBindVertexBuffers")?,
                cmd_bind_index_buffer: load_dev_fn(device, gdpa, c"vkCmdBindIndexBuffer")?,
                cmd_push_constants: load_dev_fn(device, gdpa, c"vkCmdPushConstants")?,
                cmd_set_viewport: load_dev_fn(device, gdpa, c"vkCmdSetViewport")?,
                cmd_set_scissor: load_dev_fn(device, gdpa, c"vkCmdSetScissor")?,
                cmd_draw_indexed: load_dev_fn(device, gdpa, c"vkCmdDrawIndexed")?,
                cmd_draw: load_dev_fn(device, gdpa, c"vkCmdDraw")?,
                cmd_pipeline_barrier: load_dev_fn(device, gdpa, c"vkCmdPipelineBarrier")?,
                cmd_copy_buffer_to_image: load_dev_fn(device, gdpa, c"vkCmdCopyBufferToImage")?,
                cmd_copy_image_to_buffer: load_dev_fn(device, gdpa, c"vkCmdCopyImageToBuffer")?,
                cmd_blit_image: load_dev_fn(device, gdpa, c"vkCmdBlitImage")?,
                queue_submit: load_dev_fn(device, gdpa, c"vkQueueSubmit")?,
                device_wait_idle: load_dev_fn(device, gdpa, c"vkDeviceWaitIdle")?,
                get_swapchain_images_khr: load_dev_fn(device, gdpa, c"vkGetSwapchainImagesKHR")?,
                invalidate_mapped_memory_ranges: load_dev_fn(
                    device,
                    gdpa,
                    c"vkInvalidateMappedMemoryRanges",
                )?,
            })
        }
    }
}

/// Finds a Vulkan memory type index matching `type_bits` and required `flags`.
pub fn find_memory_type(
    mem_props: &vk::PhysicalDeviceMemoryProperties,
    type_bits: u32,
    required: vk::MemoryPropertyFlags,
) -> Option<u32> {
    let count = (mem_props.memory_type_count as usize).min(mem_props.memory_types.len());
    for (i, mt) in mem_props.memory_types[..count].iter().enumerate() {
        if (type_bits & (1u32 << i)) != 0 && mt.property_flags.contains(required) {
            return Some(i as u32);
        }
    }
    None
}

#[derive(Clone, Copy)]
struct FrameRingSlot {
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    vbo: vk::Buffer,
    vbo_mem: vk::DeviceMemory,
    vbo_ptr: *mut HudVertex,
    ibo: vk::Buffer,
    ibo_mem: vk::DeviceMemory,
    ibo_ptr: *mut u32,
}

impl FrameRingSlot {
    const EMPTY: Self = Self {
        cmd: vk::CommandBuffer::null(),
        fence: vk::Fence::null(),
        vbo: vk::Buffer::null(),
        vbo_mem: vk::DeviceMemory::null(),
        vbo_ptr: ptr::null_mut(),
        ibo: vk::Buffer::null(),
        ibo_mem: vk::DeviceMemory::null(),
        ibo_ptr: ptr::null_mut(),
    };
}

/// Single-pipeline, zero-allocation Vulkan HUD & 5-tab menu renderer per swapchain.
pub struct VulkanHudRenderer {
    pub extent: vk::Extent2D,
    pub format: vk::Format,
    pub color_mode: SwapchainColorMode,
    image_count: usize,
    image_views: [vk::ImageView; MAX_SWAPCHAIN_IMAGES],
    framebuffers: [vk::Framebuffer; MAX_SWAPCHAIN_IMAGES],
    /// Per-swapchain-image render-complete semaphores indexed strictly by `image_index` so a
    /// binary semaphore is never re-signaled while `vkQueuePresentKHR` is still waiting on it
    /// (required for 5+ image DXVK/Wayland swapchains where `image_count > MAX_FRAMES_IN_FLIGHT`).
    present_sems: [vk::Semaphore; MAX_SWAPCHAIN_IMAGES],
    render_pass: vk::RenderPass,
    desc_set_layout: vk::DescriptorSetLayout,
    desc_pool: vk::DescriptorPool,
    desc_set: vk::DescriptorSet,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    cmd_pool: vk::CommandPool,
    frames: [FrameRingSlot; MAX_FRAMES_IN_FLIGHT],
    frame_cursor: usize,
    // R8 font atlas GPU resources
    atlas_font: FontChoice,
    atlas_width: u32,
    atlas_height: u32,
    atlas_image: vk::Image,
    atlas_mem: vk::DeviceMemory,
    atlas_view: vk::ImageView,
    atlas_sampler: vk::Sampler,
    atlas_staging_buf: vk::Buffer,
    atlas_staging_mem: vk::DeviceMemory,
    atlas_staging_ptr: *mut u8,
    atlas_staging_cap: usize,
    atlas_dirty: bool,
    atlas_initialized: bool,
}

// SAFETY: Synchronized externally by the Vulkan layer's per-swapchain / per-queue mutexes.
unsafe impl Send for VulkanHudRenderer {}

impl VulkanHudRenderer {
    /// Creates all swapchain-scoped Vulkan HUD rendering resources (single pipeline, single R8
    /// font atlas, and persistent-mapped vertex/index rings).
    ///
    /// # Safety
    /// All Vulkan handles (`device`, `fns`, `swapchain_images`) must be valid and alive.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn create(
        device: vk::Device,
        fns: &VkDeviceFns,
        mem_props: &vk::PhysicalDeviceMemoryProperties,
        graphics_family: u32,
        swapchain_images: &[vk::Image],
        extent: vk::Extent2D,
        format: vk::Format,
        color_mode: SwapchainColorMode,
        initial_font: FontChoice,
        set_loader_data: Option<PfnVkSetDeviceLoaderData>,
    ) -> Option<Self> {
        if swapchain_images.is_empty() || extent.width == 0 || extent.height == 0 {
            return None;
        }
        let image_count = swapchain_images.len().min(MAX_SWAPCHAIN_IMAGES);

        let mut this = Self {
            extent,
            format,
            color_mode,
            image_count,
            image_views: [vk::ImageView::null(); MAX_SWAPCHAIN_IMAGES],
            framebuffers: [vk::Framebuffer::null(); MAX_SWAPCHAIN_IMAGES],
            present_sems: [vk::Semaphore::null(); MAX_SWAPCHAIN_IMAGES],
            render_pass: vk::RenderPass::null(),
            desc_set_layout: vk::DescriptorSetLayout::null(),
            desc_pool: vk::DescriptorPool::null(),
            desc_set: vk::DescriptorSet::null(),
            pipeline_layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            cmd_pool: vk::CommandPool::null(),
            frames: [FrameRingSlot::EMPTY; MAX_FRAMES_IN_FLIGHT],
            frame_cursor: 0,
            atlas_font: initial_font,
            atlas_width: 0,
            atlas_height: 0,
            atlas_image: vk::Image::null(),
            atlas_mem: vk::DeviceMemory::null(),
            atlas_view: vk::ImageView::null(),
            atlas_sampler: vk::Sampler::null(),
            atlas_staging_buf: vk::Buffer::null(),
            atlas_staging_mem: vk::DeviceMemory::null(),
            atlas_staging_ptr: ptr::null_mut(),
            atlas_staging_cap: 0,
            atlas_dirty: true,
            atlas_initialized: false,
        };

        if unsafe {
            this.init_resources(
                device,
                fns,
                mem_props,
                graphics_family,
                &swapchain_images[..image_count],
                set_loader_data,
            )
        } {
            Some(this)
        } else {
            unsafe { this.destroy(device, fns) };
            None
        }
    }

    unsafe fn init_resources(
        &mut self,
        device: vk::Device,
        fns: &VkDeviceFns,
        mem_props: &vk::PhysicalDeviceMemoryProperties,
        graphics_family: u32,
        swapchain_images: &[vk::Image],
        set_loader_data: Option<PfnVkSetDeviceLoaderData>,
    ) -> bool {
        // 1. RenderPass: LOAD existing game frame in PRESENT_SRC_KHR, blend HUD, STORE PRESENT_SRC_KHR.
        let color_att = vk::AttachmentDescription {
            format: self.format,
            samples: vk::SampleCountFlags::TYPE_1,
            load_op: vk::AttachmentLoadOp::LOAD,
            store_op: vk::AttachmentStoreOp::STORE,
            stencil_load_op: vk::AttachmentLoadOp::DONT_CARE,
            stencil_store_op: vk::AttachmentStoreOp::DONT_CARE,
            initial_layout: vk::ImageLayout::PRESENT_SRC_KHR,
            final_layout: vk::ImageLayout::PRESENT_SRC_KHR,
            ..Default::default()
        };
        let color_ref = vk::AttachmentReference {
            attachment: 0,
            layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        };
        let subpass = vk::SubpassDescription {
            pipeline_bind_point: vk::PipelineBindPoint::GRAPHICS,
            color_attachment_count: 1,
            p_color_attachments: &color_ref,
            ..Default::default()
        };
        let dep = vk::SubpassDependency {
            src_subpass: vk::SUBPASS_EXTERNAL,
            dst_subpass: 0,
            src_stage_mask: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
            dst_stage_mask: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
            src_access_mask: vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            dst_access_mask: vk::AccessFlags::COLOR_ATTACHMENT_READ
                | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            ..Default::default()
        };
        let rp_ci = vk::RenderPassCreateInfo {
            attachment_count: 1,
            p_attachments: &color_att,
            subpass_count: 1,
            p_subpasses: &subpass,
            dependency_count: 1,
            p_dependencies: &dep,
            ..Default::default()
        };
        if unsafe { (fns.create_render_pass)(device, &rp_ci, ptr::null(), &mut self.render_pass) }
            != vk::Result::SUCCESS
        {
            return false;
        }

        // 2. Swapchain image views + framebuffers.
        for (i, &img) in swapchain_images.iter().enumerate() {
            let view_ci = vk::ImageViewCreateInfo {
                image: img,
                view_type: vk::ImageViewType::TYPE_2D,
                format: self.format,
                subresource_range: vk::ImageSubresourceRange {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                },
                ..Default::default()
            };
            if unsafe {
                (fns.create_image_view)(device, &view_ci, ptr::null(), &mut self.image_views[i])
            } != vk::Result::SUCCESS
            {
                return false;
            }
            let fb_ci = vk::FramebufferCreateInfo {
                render_pass: self.render_pass,
                attachment_count: 1,
                p_attachments: &self.image_views[i],
                width: self.extent.width,
                height: self.extent.height,
                layers: 1,
                ..Default::default()
            };
            if unsafe {
                (fns.create_framebuffer)(device, &fb_ci, ptr::null(), &mut self.framebuffers[i])
            } != vk::Result::SUCCESS
            {
                return false;
            }
            let sem_ci = vk::SemaphoreCreateInfo::default();
            if unsafe {
                (fns.create_semaphore)(device, &sem_ci, ptr::null(), &mut self.present_sems[i])
            } != vk::Result::SUCCESS
            {
                return false;
            }
        }

        // 3. Descriptor set layout + pool + set (1 combined image sampler for R8 atlas).
        let binding = vk::DescriptorSetLayoutBinding {
            binding: 0,
            descriptor_type: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            descriptor_count: 1,
            stage_flags: vk::ShaderStageFlags::FRAGMENT,
            ..Default::default()
        };
        let dsl_ci = vk::DescriptorSetLayoutCreateInfo {
            binding_count: 1,
            p_bindings: &binding,
            ..Default::default()
        };
        if unsafe {
            (fns.create_descriptor_set_layout)(
                device,
                &dsl_ci,
                ptr::null(),
                &mut self.desc_set_layout,
            )
        } != vk::Result::SUCCESS
        {
            return false;
        }

        let pool_size = vk::DescriptorPoolSize {
            ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            descriptor_count: 1,
        };
        let dp_ci = vk::DescriptorPoolCreateInfo {
            max_sets: 1,
            pool_size_count: 1,
            p_pool_sizes: &pool_size,
            ..Default::default()
        };
        if unsafe { (fns.create_descriptor_pool)(device, &dp_ci, ptr::null(), &mut self.desc_pool) }
            != vk::Result::SUCCESS
        {
            return false;
        }

        let ds_ai = vk::DescriptorSetAllocateInfo {
            descriptor_pool: self.desc_pool,
            descriptor_set_count: 1,
            p_set_layouts: &self.desc_set_layout,
            ..Default::default()
        };
        if unsafe { (fns.allocate_descriptor_sets)(device, &ds_ai, &mut self.desc_set) }
            != vk::Result::SUCCESS
        {
            return false;
        }

        // 4. Sampler + R8 font atlas image & staging buffer.
        let samp_ci = vk::SamplerCreateInfo {
            mag_filter: vk::Filter::LINEAR,
            min_filter: vk::Filter::LINEAR,
            mipmap_mode: vk::SamplerMipmapMode::NEAREST,
            address_mode_u: vk::SamplerAddressMode::CLAMP_TO_EDGE,
            address_mode_v: vk::SamplerAddressMode::CLAMP_TO_EDGE,
            address_mode_w: vk::SamplerAddressMode::CLAMP_TO_EDGE,
            ..Default::default()
        };
        if unsafe { (fns.create_sampler)(device, &samp_ci, ptr::null(), &mut self.atlas_sampler) }
            != vk::Result::SUCCESS
        {
            return false;
        }

        if !unsafe { self.rebuild_atlas_resources(device, fns, mem_props) } {
            return false;
        }

        // 5. Pipeline layout (16B push constants) + single graphics pipeline.
        let pc_range = vk::PushConstantRange {
            stage_flags: vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
            offset: 0,
            size: size_of::<HudPushConstants>() as u32,
        };
        let pl_ci = vk::PipelineLayoutCreateInfo {
            set_layout_count: 1,
            p_set_layouts: &self.desc_set_layout,
            push_constant_range_count: 1,
            p_push_constant_ranges: &pc_range,
            ..Default::default()
        };
        if unsafe {
            (fns.create_pipeline_layout)(device, &pl_ci, ptr::null(), &mut self.pipeline_layout)
        } != vk::Result::SUCCESS
        {
            return false;
        }

        if !unsafe { self.create_hud_pipeline(device, fns) } {
            return false;
        }

        // 6. Command pool + 3 frame-in-flight slots (persistent-mapped VBO + IBO).
        let cp_ci = vk::CommandPoolCreateInfo {
            flags: vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER,
            queue_family_index: graphics_family,
            ..Default::default()
        };
        if unsafe { (fns.create_command_pool)(device, &cp_ci, ptr::null(), &mut self.cmd_pool) }
            != vk::Result::SUCCESS
        {
            return false;
        }

        let mut cmds = [vk::CommandBuffer::null(); MAX_FRAMES_IN_FLIGHT];
        let cb_ai = vk::CommandBufferAllocateInfo {
            command_pool: self.cmd_pool,
            level: vk::CommandBufferLevel::PRIMARY,
            command_buffer_count: MAX_FRAMES_IN_FLIGHT as u32,
            ..Default::default()
        };
        if unsafe { (fns.allocate_command_buffers)(device, &cb_ai, cmds.as_mut_ptr()) }
            != vk::Result::SUCCESS
        {
            return false;
        }
        for &cmd in &cmds {
            unsafe { init_device_loader_data(device, cmd, set_loader_data) };
        }

        let vbo_bytes = (MAX_VERTICES * size_of::<HudVertex>()) as vk::DeviceSize;
        let ibo_bytes = (MAX_INDICES * size_of::<u32>()) as vk::DeviceSize;

        for (i, &cmd) in cmds.iter().enumerate() {
            let mut fence = vk::Fence::null();
            let fence_ci = vk::FenceCreateInfo {
                flags: vk::FenceCreateFlags::SIGNALED,
                ..Default::default()
            };
            if unsafe { (fns.create_fence)(device, &fence_ci, ptr::null(), &mut fence) }
                != vk::Result::SUCCESS
            {
                return false;
            }

            let Some((vbo, vbo_mem, vbo_raw)) = (unsafe {
                create_mapped_host_buffer(
                    device,
                    fns,
                    mem_props,
                    vbo_bytes,
                    vk::BufferUsageFlags::VERTEX_BUFFER,
                )
            }) else {
                unsafe {
                    (fns.destroy_fence)(device, fence, ptr::null());
                }
                return false;
            };

            let Some((ibo, ibo_mem, ibo_raw)) = (unsafe {
                create_mapped_host_buffer(
                    device,
                    fns,
                    mem_props,
                    ibo_bytes,
                    vk::BufferUsageFlags::INDEX_BUFFER,
                )
            }) else {
                unsafe {
                    (fns.unmap_memory)(device, vbo_mem);
                    (fns.destroy_buffer)(device, vbo, ptr::null());
                    (fns.free_memory)(device, vbo_mem, ptr::null());
                    (fns.destroy_fence)(device, fence, ptr::null());
                }
                return false;
            };

            self.frames[i] = FrameRingSlot {
                cmd,
                fence,
                vbo,
                vbo_mem,
                vbo_ptr: vbo_raw.cast::<HudVertex>(),
                ibo,
                ibo_mem,
                ibo_ptr: ibo_raw.cast::<u32>(),
            };
        }

        true
    }

    unsafe fn create_hud_pipeline(&mut self, device: vk::Device, fns: &VkDeviceFns) -> bool {
        let Some(vs) = (unsafe { create_shader_module(device, fns, HUD_VERT_SPV) }) else {
            return false;
        };
        let Some(fs) = (unsafe { create_shader_module(device, fns, HUD_FRAG_SPV) }) else {
            unsafe { (fns.destroy_shader_module)(device, vs, ptr::null()) };
            return false;
        };

        let entry = c"main";
        let stages = [
            vk::PipelineShaderStageCreateInfo {
                stage: vk::ShaderStageFlags::VERTEX,
                module: vs,
                p_name: entry.as_ptr(),
                ..Default::default()
            },
            vk::PipelineShaderStageCreateInfo {
                stage: vk::ShaderStageFlags::FRAGMENT,
                module: fs,
                p_name: entry.as_ptr(),
                ..Default::default()
            },
        ];

        let binding = vk::VertexInputBindingDescription {
            binding: 0,
            stride: size_of::<HudVertex>() as u32,
            input_rate: vk::VertexInputRate::VERTEX,
        };
        let attrs = [
            vk::VertexInputAttributeDescription {
                location: 0,
                binding: 0,
                format: vk::Format::R32G32_SFLOAT,
                offset: 0,
            },
            vk::VertexInputAttributeDescription {
                location: 1,
                binding: 0,
                format: vk::Format::R32G32_SFLOAT,
                offset: 8,
            },
            vk::VertexInputAttributeDescription {
                location: 2,
                binding: 0,
                format: vk::Format::R32_UINT,
                offset: 16,
            },
        ];
        let vi = vk::PipelineVertexInputStateCreateInfo {
            vertex_binding_description_count: 1,
            p_vertex_binding_descriptions: &binding,
            vertex_attribute_description_count: attrs.len() as u32,
            p_vertex_attribute_descriptions: attrs.as_ptr(),
            ..Default::default()
        };
        let ia = vk::PipelineInputAssemblyStateCreateInfo {
            topology: vk::PrimitiveTopology::TRIANGLE_LIST,
            ..Default::default()
        };
        let vp = vk::PipelineViewportStateCreateInfo {
            viewport_count: 1,
            scissor_count: 1,
            ..Default::default()
        };
        let rast = vk::PipelineRasterizationStateCreateInfo {
            polygon_mode: vk::PolygonMode::FILL,
            cull_mode: vk::CullModeFlags::NONE,
            front_face: vk::FrontFace::CLOCKWISE,
            line_width: 1.0,
            ..Default::default()
        };
        let ms = vk::PipelineMultisampleStateCreateInfo {
            rasterization_samples: vk::SampleCountFlags::TYPE_1,
            ..Default::default()
        };
        let blend_att = vk::PipelineColorBlendAttachmentState {
            blend_enable: vk::TRUE,
            src_color_blend_factor: vk::BlendFactor::SRC_ALPHA,
            dst_color_blend_factor: vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
            color_blend_op: vk::BlendOp::ADD,
            src_alpha_blend_factor: vk::BlendFactor::ONE,
            dst_alpha_blend_factor: vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
            alpha_blend_op: vk::BlendOp::ADD,
            color_write_mask: vk::ColorComponentFlags::RGBA,
        };
        let cb = vk::PipelineColorBlendStateCreateInfo {
            attachment_count: 1,
            p_attachments: &blend_att,
            ..Default::default()
        };
        let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let ds = vk::PipelineDynamicStateCreateInfo {
            dynamic_state_count: dyn_states.len() as u32,
            p_dynamic_states: dyn_states.as_ptr(),
            ..Default::default()
        };

        let gp_ci = vk::GraphicsPipelineCreateInfo {
            stage_count: stages.len() as u32,
            p_stages: stages.as_ptr(),
            p_vertex_input_state: &vi,
            p_input_assembly_state: &ia,
            p_viewport_state: &vp,
            p_rasterization_state: &rast,
            p_multisample_state: &ms,
            p_color_blend_state: &cb,
            p_dynamic_state: &ds,
            layout: self.pipeline_layout,
            render_pass: self.render_pass,
            subpass: 0,
            ..Default::default()
        };

        let rc = unsafe {
            (fns.create_graphics_pipelines)(
                device,
                vk::PipelineCache::null(),
                1,
                &gp_ci,
                ptr::null(),
                &mut self.pipeline,
            )
        };
        unsafe {
            (fns.destroy_shader_module)(device, fs, ptr::null());
            (fns.destroy_shader_module)(device, vs, ptr::null());
        }
        rc == vk::Result::SUCCESS
    }

    unsafe fn rebuild_atlas_resources(
        &mut self,
        device: vk::Device,
        fns: &VkDeviceFns,
        mem_props: &vk::PhysicalDeviceMemoryProperties,
    ) -> bool {
        let atlas = font_atlas_r8(self.atlas_font);
        let needed_bytes = atlas.pixels_r8.len();
        if needed_bytes == 0 {
            return false;
        }

        // Destroy prior image/view if dimensions changed.
        if self.atlas_width != atlas.width || self.atlas_height != atlas.height {
            if self.atlas_view != vk::ImageView::null() {
                unsafe { (fns.destroy_image_view)(device, self.atlas_view, ptr::null()) };
                self.atlas_view = vk::ImageView::null();
            }
            if self.atlas_image != vk::Image::null() {
                unsafe { (fns.destroy_image)(device, self.atlas_image, ptr::null()) };
                self.atlas_image = vk::Image::null();
            }
            if self.atlas_mem != vk::DeviceMemory::null() {
                unsafe { (fns.free_memory)(device, self.atlas_mem, ptr::null()) };
                self.atlas_mem = vk::DeviceMemory::null();
            }

            let img_ci = vk::ImageCreateInfo {
                image_type: vk::ImageType::TYPE_2D,
                format: vk::Format::R8_UNORM,
                extent: vk::Extent3D {
                    width: atlas.width,
                    height: atlas.height,
                    depth: 1,
                },
                mip_levels: 1,
                array_layers: 1,
                samples: vk::SampleCountFlags::TYPE_1,
                tiling: vk::ImageTiling::OPTIMAL,
                usage: vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED,
                sharing_mode: vk::SharingMode::EXCLUSIVE,
                initial_layout: vk::ImageLayout::UNDEFINED,
                ..Default::default()
            };
            if unsafe { (fns.create_image)(device, &img_ci, ptr::null(), &mut self.atlas_image) }
                != vk::Result::SUCCESS
            {
                return false;
            }
            let mut req = vk::MemoryRequirements::default();
            unsafe { (fns.get_image_memory_requirements)(device, self.atlas_image, &mut req) };
            let Some(mt) = find_memory_type(
                mem_props,
                req.memory_type_bits,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
            )
            .or_else(|| find_memory_type(mem_props, req.memory_type_bits, vk::MemoryPropertyFlags::empty()))
            else {
                return false;
            };
            let ai = vk::MemoryAllocateInfo {
                allocation_size: req.size,
                memory_type_index: mt,
                ..Default::default()
            };
            if unsafe { (fns.allocate_memory)(device, &ai, ptr::null(), &mut self.atlas_mem) }
                != vk::Result::SUCCESS
            {
                return false;
            }
            if unsafe { (fns.bind_image_memory)(device, self.atlas_image, self.atlas_mem, 0) }
                != vk::Result::SUCCESS
            {
                return false;
            }
            let view_ci = vk::ImageViewCreateInfo {
                image: self.atlas_image,
                view_type: vk::ImageViewType::TYPE_2D,
                format: vk::Format::R8_UNORM,
                subresource_range: vk::ImageSubresourceRange {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                },
                ..Default::default()
            };
            if unsafe { (fns.create_image_view)(device, &view_ci, ptr::null(), &mut self.atlas_view) }
                != vk::Result::SUCCESS
            {
                return false;
            }

            let img_info = vk::DescriptorImageInfo {
                sampler: self.atlas_sampler,
                image_view: self.atlas_view,
                image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            };
            let write = vk::WriteDescriptorSet {
                dst_set: self.desc_set,
                dst_binding: 0,
                descriptor_count: 1,
                descriptor_type: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                p_image_info: &img_info,
                ..Default::default()
            };
            unsafe { (fns.update_descriptor_sets)(device, 1, &write, 0, ptr::null()) };

            self.atlas_width = atlas.width;
            self.atlas_height = atlas.height;
            self.atlas_initialized = false;
        }

        // Grow staging buffer only if needed.
        if self.atlas_staging_cap < needed_bytes {
            if !self.atlas_staging_ptr.is_null() {
                unsafe { (fns.unmap_memory)(device, self.atlas_staging_mem) };
                self.atlas_staging_ptr = ptr::null_mut();
            }
            if self.atlas_staging_buf != vk::Buffer::null() {
                unsafe { (fns.destroy_buffer)(device, self.atlas_staging_buf, ptr::null()) };
                self.atlas_staging_buf = vk::Buffer::null();
            }
            if self.atlas_staging_mem != vk::DeviceMemory::null() {
                unsafe { (fns.free_memory)(device, self.atlas_staging_mem, ptr::null()) };
                self.atlas_staging_mem = vk::DeviceMemory::null();
            }
            let Some((buf, mem, raw)) = (unsafe {
                create_mapped_host_buffer(
                    device,
                    fns,
                    mem_props,
                    needed_bytes as vk::DeviceSize,
                    vk::BufferUsageFlags::TRANSFER_SRC,
                )
            }) else {
                return false;
            };
            self.atlas_staging_buf = buf;
            self.atlas_staging_mem = mem;
            self.atlas_staging_ptr = raw.cast::<u8>();
            self.atlas_staging_cap = needed_bytes;
        }

        // Copy R8 pixels into staging memory.
        // SAFETY: `atlas_staging_cap >= needed_bytes` and `atlas_staging_ptr` is mapped.
        unsafe {
            ptr::copy_nonoverlapping(atlas.pixels_r8.as_ptr(), self.atlas_staging_ptr, needed_bytes);
        }
        self.atlas_dirty = true;
        true
    }

    /// Waits ONLY on this renderer's own in-flight frame fences (bounded 2s timeout) without
    /// calling `vkDeviceWaitIdle` so concurrent game queues never violate Vulkan external sync.
    unsafe fn wait_own_fences(&self, device: vk::Device, fns: &VkDeviceFns) {
        let mut fences = [vk::Fence::null(); MAX_FRAMES_IN_FLIGHT];
        let mut count = 0u32;
        for slot in &self.frames {
            if slot.fence != vk::Fence::null() {
                fences[count as usize] = slot.fence;
                count += 1;
            }
        }
        if count > 0 {
            const DESTROY_WAIT_NS: u64 = 2_000_000_000;
            unsafe {
                let _ = (fns.wait_for_fences)(
                    device,
                    count,
                    fences.as_ptr(),
                    vk::TRUE,
                    DESTROY_WAIT_NS,
                );
            }
        }
    }

    /// Marks the font atlas dirty if the user switched fonts in the menu.
    ///
    /// # Safety
    /// Waits on this renderer's own in-flight fences before rebuilding the atlas image so no
    /// in-flight HUD command buffer samples the old atlas while never calling `vkDeviceWaitIdle`.
    pub unsafe fn ensure_font(
        &mut self,
        device: vk::Device,
        fns: &VkDeviceFns,
        mem_props: &vk::PhysicalDeviceMemoryProperties,
        font: FontChoice,
    ) {
        if font == self.atlas_font && !self.atlas_dirty {
            return;
        }
        if font != self.atlas_font {
            unsafe { self.wait_own_fences(device, fns) };
        }
        self.atlas_font = font;
        let _ = unsafe { self.rebuild_atlas_resources(device, fns, mem_props) };
    }

    /// Records the HUD draw pass onto `image_index` and submits it to `queue` (zero heap allocs).
    ///
    /// Acquires `queue_lock` ONLY around the `vkQueueSubmit` call itself (never across
    /// `vkWaitForFences` or command recording) to prevent AB-BA deadlocks with multithreaded
    /// DXVK/VKD3D submit threads.
    ///
    /// # Safety
    /// `device`, `fns`, and `queue` must be valid Vulkan handles for this swapchain.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn record_and_submit(
        &mut self,
        device: vk::Device,
        fns: &VkDeviceFns,
        queue: vk::Queue,
        queue_lock: &FutexMutex<()>,
        image_index: u32,
        draw_list: &DrawList,
        paper_white_nits: f32,
        wait_semaphores: &[vk::Semaphore],
    ) -> Option<vk::Semaphore> {
        let fb_idx = image_index as usize;
        if fb_idx >= self.image_count || draw_list.indices().is_empty() || draw_list.cmds().is_empty() {
            return None;
        }
        let signal_sem = self.present_sems[fb_idx];
        if signal_sem == vk::Semaphore::null() {
            return None;
        }

        let slot_idx = self.frame_cursor;
        let slot = self.frames[slot_idx];
        self.frame_cursor = (self.frame_cursor + 1) % MAX_FRAMES_IN_FLIGHT;
        if slot.fence == vk::Fence::null() || slot.cmd == vk::CommandBuffer::null() {
            return None;
        }

        // Wait on previous frame fence OUTSIDE `queue_lock` with a bounded 2s timeout so HUD can
        // never permanently deadlock a game thread.
        const FENCE_TIMEOUT_NS: u64 = 2_000_000_000;
        if unsafe { (fns.wait_for_fences)(device, 1, &slot.fence, vk::TRUE, FENCE_TIMEOUT_NS) }
            != vk::Result::SUCCESS
        {
            return None;
        }
        if unsafe { (fns.reset_fences)(device, 1, &slot.fence) } != vk::Result::SUCCESS {
            return None;
        }
        let recover_fence = |frames: &mut [FrameRingSlot; MAX_FRAMES_IN_FLIGHT]| unsafe {
            (fns.destroy_fence)(device, frames[slot_idx].fence, ptr::null());
            frames[slot_idx].fence = vk::Fence::null();
            let mut new_fence = vk::Fence::null();
            let fci = vk::FenceCreateInfo {
                flags: vk::FenceCreateFlags::SIGNALED,
                ..Default::default()
            };
            if (fns.create_fence)(device, &fci, ptr::null(), &mut new_fence) == vk::Result::SUCCESS
            {
                frames[slot_idx].fence = new_fence;
            }
        };
        if unsafe { (fns.reset_command_buffer)(slot.cmd, vk::CommandBufferResetFlags::empty()) }
            != vk::Result::SUCCESS
        {
            recover_fence(&mut self.frames);
            return None;
        }

        // Upload vertices & indices into persistent-mapped buffers (zero alloc, zero staging).
        let verts = draw_list.vertices();
        let inds = draw_list.indices();
        let v_count = verts.len().min(MAX_VERTICES);
        let i_count = inds.len().min(MAX_INDICES);
        unsafe {
            ptr::copy_nonoverlapping(verts.as_ptr(), slot.vbo_ptr, v_count);
            ptr::copy_nonoverlapping(inds.as_ptr(), slot.ibo_ptr, i_count);
        }

        let begin_ci = vk::CommandBufferBeginInfo {
            flags: vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT,
            ..Default::default()
        };
        if unsafe { (fns.begin_command_buffer)(slot.cmd, &begin_ci) } != vk::Result::SUCCESS {
            recover_fence(&mut self.frames);
            return None;
        }

        // Upload R8 font atlas if newly created or font switched.
        if self.atlas_dirty {
            let old_layout = if self.atlas_initialized {
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
            } else {
                vk::ImageLayout::UNDEFINED
            };
            let to_dst = vk::ImageMemoryBarrier {
                src_access_mask: if self.atlas_initialized {
                    vk::AccessFlags::SHADER_READ
                } else {
                    vk::AccessFlags::empty()
                },
                dst_access_mask: vk::AccessFlags::TRANSFER_WRITE,
                old_layout,
                new_layout: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                image: self.atlas_image,
                subresource_range: vk::ImageSubresourceRange {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                },
                ..Default::default()
            };
            unsafe {
                (fns.cmd_pipeline_barrier)(
                    slot.cmd,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    0,
                    ptr::null(),
                    0,
                    ptr::null(),
                    1,
                    &to_dst,
                );
            }

            let region = vk::BufferImageCopy {
                buffer_offset: 0,
                buffer_row_length: 0,
                buffer_image_height: 0,
                image_subresource: vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                },
                image_offset: vk::Offset3D { x: 0, y: 0, z: 0 },
                image_extent: vk::Extent3D {
                    width: self.atlas_width,
                    height: self.atlas_height,
                    depth: 1,
                },
            };
            unsafe {
                (fns.cmd_copy_buffer_to_image)(
                    slot.cmd,
                    self.atlas_staging_buf,
                    self.atlas_image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    1,
                    &region,
                );
            }

            let to_read = vk::ImageMemoryBarrier {
                src_access_mask: vk::AccessFlags::TRANSFER_WRITE,
                dst_access_mask: vk::AccessFlags::SHADER_READ,
                old_layout: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                new_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                image: self.atlas_image,
                subresource_range: to_dst.subresource_range,
                ..Default::default()
            };
            unsafe {
                (fns.cmd_pipeline_barrier)(
                    slot.cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::DependencyFlags::empty(),
                    0,
                    ptr::null(),
                    0,
                    ptr::null(),
                    1,
                    &to_read,
                );
            }
            self.atlas_dirty = false;
            self.atlas_initialized = true;
        }

        let rp_bi = vk::RenderPassBeginInfo {
            render_pass: self.render_pass,
            framebuffer: self.framebuffers[fb_idx],
            render_area: vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: self.extent,
            },
            ..Default::default()
        };
        unsafe {
            (fns.cmd_begin_render_pass)(slot.cmd, &rp_bi, vk::SubpassContents::INLINE);
            (fns.cmd_bind_pipeline)(slot.cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
            (fns.cmd_bind_descriptor_sets)(
                slot.cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                1,
                &self.desc_set,
                0,
                ptr::null(),
            );
            let zero_offset: vk::DeviceSize = 0;
            (fns.cmd_bind_vertex_buffers)(slot.cmd, 0, 1, &slot.vbo, &zero_offset);
            (fns.cmd_bind_index_buffer)(slot.cmd, slot.ibo, 0, vk::IndexType::UINT32);

            let vp = vk::Viewport {
                x: 0.0,
                y: 0.0,
                width: self.extent.width as f32,
                height: self.extent.height as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };
            (fns.cmd_set_viewport)(slot.cmd, 0, 1, &vp);

            let pc = HudPushConstants {
                inv_viewport: [1.0 / (self.extent.width as f32), 1.0 / (self.extent.height as f32)],
                color_mode: self.color_mode.as_u32(),
                paper_white_nits,
            };
            (fns.cmd_push_constants)(
                slot.cmd,
                self.pipeline_layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                size_of::<HudPushConstants>() as u32,
                (&raw const pc).cast::<c_void>(),
            );

            for cmd in draw_list.cmds() {
                if cmd.index_count == 0 {
                    continue;
                }
                let x = cmd.scissor[0].clamp(0, self.extent.width as i32);
                let y = cmd.scissor[1].clamp(0, self.extent.height as i32);
                let max_w = (self.extent.width as i32 - x).max(0);
                let max_h = (self.extent.height as i32 - y).max(0);
                let w = cmd.scissor[2].clamp(0, max_w) as u32;
                let h = cmd.scissor[3].clamp(0, max_h) as u32;
                if w == 0 || h == 0 {
                    continue;
                }
                let sc = vk::Rect2D {
                    offset: vk::Offset2D { x, y },
                    extent: vk::Extent2D {
                        width: w,
                        height: h,
                    },
                };
                (fns.cmd_set_scissor)(slot.cmd, 0, 1, &sc);
                (fns.cmd_draw_indexed)(slot.cmd, cmd.index_count, 1, cmd.index_offset, 0, 0);
            }

            (fns.cmd_end_render_pass)(slot.cmd);
        }

        if unsafe { (fns.end_command_buffer)(slot.cmd) } != vk::Result::SUCCESS {
            recover_fence(&mut self.frames);
            return None;
        }

        let mut wait_stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT; 16];
        let wait_count = wait_semaphores.len().min(wait_stages.len());
        let submit = vk::SubmitInfo {
            wait_semaphore_count: wait_count as u32,
            p_wait_semaphores: if wait_count > 0 {
                wait_semaphores.as_ptr()
            } else {
                ptr::null()
            },
            p_wait_dst_stage_mask: if wait_count > 0 {
                wait_stages.as_mut_ptr()
            } else {
                ptr::null()
            },
            command_buffer_count: 1,
            p_command_buffers: &slot.cmd,
            signal_semaphore_count: 1,
            p_signal_semaphores: &signal_sem,
            ..Default::default()
        };

        let rc = {
            let _qguard = queue_lock.lock();
            unsafe { (fns.queue_submit)(queue, 1, &submit, slot.fence) }
        };
        if rc == vk::Result::SUCCESS {
            Some(signal_sem)
        } else {
            recover_fence(&mut self.frames);
            None
        }
    }

    /// Destroys all Vulkan objects owned by this renderer cleanly without calling
    /// `vkDeviceWaitIdle` (waits only on this renderer's own frame fences).
    ///
    /// # Safety
    /// Caller must ensure no new submits will be recorded on this renderer concurrently.
    pub unsafe fn destroy(&mut self, device: vk::Device, fns: &VkDeviceFns) {
        unsafe {
            self.wait_own_fences(device, fns);

            for slot in &mut self.frames {
                if !slot.vbo_ptr.is_null() {
                    (fns.unmap_memory)(device, slot.vbo_mem);
                    slot.vbo_ptr = ptr::null_mut();
                }
                if slot.vbo != vk::Buffer::null() {
                    (fns.destroy_buffer)(device, slot.vbo, ptr::null());
                }
                if slot.vbo_mem != vk::DeviceMemory::null() {
                    (fns.free_memory)(device, slot.vbo_mem, ptr::null());
                }
                if !slot.ibo_ptr.is_null() {
                    (fns.unmap_memory)(device, slot.ibo_mem);
                    slot.ibo_ptr = ptr::null_mut();
                }
                if slot.ibo != vk::Buffer::null() {
                    (fns.destroy_buffer)(device, slot.ibo, ptr::null());
                }
                if slot.ibo_mem != vk::DeviceMemory::null() {
                    (fns.free_memory)(device, slot.ibo_mem, ptr::null());
                }
                if slot.fence != vk::Fence::null() {
                    (fns.destroy_fence)(device, slot.fence, ptr::null());
                }
                *slot = FrameRingSlot::EMPTY;
            }

            if self.cmd_pool != vk::CommandPool::null() {
                (fns.destroy_command_pool)(device, self.cmd_pool, ptr::null());
                self.cmd_pool = vk::CommandPool::null();
            }
            if self.pipeline != vk::Pipeline::null() {
                (fns.destroy_pipeline)(device, self.pipeline, ptr::null());
                self.pipeline = vk::Pipeline::null();
            }
            if self.pipeline_layout != vk::PipelineLayout::null() {
                (fns.destroy_pipeline_layout)(device, self.pipeline_layout, ptr::null());
                self.pipeline_layout = vk::PipelineLayout::null();
            }
            if !self.atlas_staging_ptr.is_null() {
                (fns.unmap_memory)(device, self.atlas_staging_mem);
                self.atlas_staging_ptr = ptr::null_mut();
            }
            if self.atlas_staging_buf != vk::Buffer::null() {
                (fns.destroy_buffer)(device, self.atlas_staging_buf, ptr::null());
                self.atlas_staging_buf = vk::Buffer::null();
            }
            if self.atlas_staging_mem != vk::DeviceMemory::null() {
                (fns.free_memory)(device, self.atlas_staging_mem, ptr::null());
                self.atlas_staging_mem = vk::DeviceMemory::null();
            }
            if self.atlas_view != vk::ImageView::null() {
                (fns.destroy_image_view)(device, self.atlas_view, ptr::null());
                self.atlas_view = vk::ImageView::null();
            }
            if self.atlas_image != vk::Image::null() {
                (fns.destroy_image)(device, self.atlas_image, ptr::null());
                self.atlas_image = vk::Image::null();
            }
            if self.atlas_mem != vk::DeviceMemory::null() {
                (fns.free_memory)(device, self.atlas_mem, ptr::null());
                self.atlas_mem = vk::DeviceMemory::null();
            }
            if self.atlas_sampler != vk::Sampler::null() {
                (fns.destroy_sampler)(device, self.atlas_sampler, ptr::null());
                self.atlas_sampler = vk::Sampler::null();
            }
            if self.desc_pool != vk::DescriptorPool::null() {
                (fns.destroy_descriptor_pool)(device, self.desc_pool, ptr::null());
                self.desc_pool = vk::DescriptorPool::null();
            }
            if self.desc_set_layout != vk::DescriptorSetLayout::null() {
                (fns.destroy_descriptor_set_layout)(device, self.desc_set_layout, ptr::null());
                self.desc_set_layout = vk::DescriptorSetLayout::null();
            }
            for i in 0..self.image_count {
                if self.present_sems[i] != vk::Semaphore::null() {
                    (fns.destroy_semaphore)(device, self.present_sems[i], ptr::null());
                    self.present_sems[i] = vk::Semaphore::null();
                }
                if self.framebuffers[i] != vk::Framebuffer::null() {
                    (fns.destroy_framebuffer)(device, self.framebuffers[i], ptr::null());
                    self.framebuffers[i] = vk::Framebuffer::null();
                }
                if self.image_views[i] != vk::ImageView::null() {
                    (fns.destroy_image_view)(device, self.image_views[i], ptr::null());
                    self.image_views[i] = vk::ImageView::null();
                }
            }
            if self.render_pass != vk::RenderPass::null() {
                (fns.destroy_render_pass)(device, self.render_pass, ptr::null());
                self.render_pass = vk::RenderPass::null();
            }
        }
    }
}

/// Creates a `HOST_VISIBLE | HOST_COHERENT` Vulkan buffer and maps it persistently.
///
/// # Safety
/// `device`, `fns`, and `mem_props` must be valid for the same Vulkan device.
pub unsafe fn create_mapped_host_buffer(
    device: vk::Device,
    fns: &VkDeviceFns,
    mem_props: &vk::PhysicalDeviceMemoryProperties,
    size: vk::DeviceSize,
    usage: vk::BufferUsageFlags,
) -> Option<(vk::Buffer, vk::DeviceMemory, *mut c_void)> {
    let mut buf = vk::Buffer::null();
    let buf_ci = vk::BufferCreateInfo {
        size,
        usage,
        sharing_mode: vk::SharingMode::EXCLUSIVE,
        ..Default::default()
    };
    if unsafe { (fns.create_buffer)(device, &buf_ci, ptr::null(), &mut buf) } != vk::Result::SUCCESS {
        return None;
    }

    let mut req = vk::MemoryRequirements::default();
    unsafe { (fns.get_buffer_memory_requirements)(device, buf, &mut req) };
    let mt = find_memory_type(
        mem_props,
        req.memory_type_bits,
        vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
    )?;

    let mut mem = vk::DeviceMemory::null();
    let ai = vk::MemoryAllocateInfo {
        allocation_size: req.size,
        memory_type_index: mt,
        ..Default::default()
    };
    if unsafe { (fns.allocate_memory)(device, &ai, ptr::null(), &mut mem) } != vk::Result::SUCCESS {
        unsafe { (fns.destroy_buffer)(device, buf, ptr::null()) };
        return None;
    }

    if unsafe { (fns.bind_buffer_memory)(device, buf, mem, 0) } != vk::Result::SUCCESS {
        unsafe {
            (fns.destroy_buffer)(device, buf, ptr::null());
            (fns.free_memory)(device, mem, ptr::null());
        }
        return None;
    }

    let mut mapped: *mut c_void = ptr::null_mut();
    if unsafe {
        (fns.map_memory)(device, mem, 0, size, vk::MemoryMapFlags::empty(), &mut mapped)
    } != vk::Result::SUCCESS
        || mapped.is_null()
    {
        unsafe {
            (fns.destroy_buffer)(device, buf, ptr::null());
            (fns.free_memory)(device, mem, ptr::null());
        }
        return None;
    }

    Some((buf, mem, mapped))
}

/// Creates a `vk::ShaderModule` from SPIR-V bytes without heap allocation (copying to a stack
/// aligned `u32` buffer so unaligned byte slices are always safe).
///
/// # Safety
/// `device` and `fns` must be valid Vulkan handles.
pub unsafe fn create_shader_module(
    device: vk::Device,
    fns: &VkDeviceFns,
    spv_bytes: &[u8],
) -> Option<vk::ShaderModule> {
    if spv_bytes.len() < 20 || !spv_bytes.len().is_multiple_of(4) {
        return None;
    }
    let word_count = spv_bytes.len() / 4;
    if word_count > 2048 {
        return None;
    }
    let mut words = [0u32; 2048];
    for (i, &chunk) in spv_bytes.as_chunks::<4>().0.iter().enumerate() {
        words[i] = u32::from_le_bytes(chunk);
    }
    let ci = vk::ShaderModuleCreateInfo {
        code_size: spv_bytes.len(),
        p_code: words.as_ptr(),
        ..Default::default()
    };
    let mut module = vk::ShaderModule::null();
    let rc = unsafe { (fns.create_shader_module)(device, &ci, ptr::null(), &mut module) };
    (rc == vk::Result::SUCCESS).then_some(module)
}
