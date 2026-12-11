use crate::runtime::RuntimeHub;
use crate::vulkan::color::{
    SwapchainColorMode, TONEMAP_FRAG_SPV, TONEMAP_VERT_SPV, TonemapPushConstants,
};
use crate::vulkan::renderer::{
    MAX_SWAPCHAIN_IMAGES, VkDeviceFns, create_shader_module, find_memory_type,
};
use ash::vk;
use core::ffi::c_void;
use core::mem::size_of;
use core::ptr;
use dolphin_hud_core::ScreenshotQuality;
use dolphin_hud_sys::FutexMutex;
use dolphin_hud_sys::ffi::vulkan_abi::{PfnVkSetDeviceLoaderData, init_device_loader_data};

const CAPTURE_SLOTS: usize = 3;

#[derive(Clone, Copy)]
struct CaptureSlot {
    buf: vk::Buffer,
    mem: vk::DeviceMemory,
    ptr: *mut u8,
    coherent: bool,
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    in_flight: bool,
    for_screenshot: bool,
    for_record: bool,
    quality: ScreenshotQuality,
}

impl CaptureSlot {
    const EMPTY: Self = Self {
        buf: vk::Buffer::null(),
        mem: vk::DeviceMemory::null(),
        ptr: ptr::null_mut(),
        coherent: true,
        cmd: vk::CommandBuffer::null(),
        fence: vk::Fence::null(),
        in_flight: false,
        for_screenshot: false,
        for_record: false,
        quality: ScreenshotQuality::Balanced,
    };
}

/// Lazy 3-slot `HOST_CACHED` Vulkan readback ring supporting both SDR blit/downscale and HDR10
/// PQ / scRGB GPU tone-mapping to `B8G8R8A8_UNORM`.
///
/// Allocates zero VRAM while idle.
pub struct VulkanCaptureRing {
    pub target_w: u32,
    pub target_h: u32,
    pub src_extent: vk::Extent2D,
    pub color_mode: SwapchainColorMode,
    cmd_pool: vk::CommandPool,
    slots: [CaptureSlot; CAPTURE_SLOTS],
    /// Per-swapchain-image completion semaphores indexed by `image_index` so `vkQueuePresentKHR`
    /// never observes a binary semaphore re-signaled while a prior present is still pending on it.
    done_sems: [vk::Semaphore; MAX_SWAPCHAIN_IMAGES],
    done_sem_count: usize,
    cursor: usize,
    // Intermediate SDR `B8G8R8A8_UNORM` image for blit / HDR tone-map output
    dst_image: vk::Image,
    dst_mem: vk::DeviceMemory,
    dst_view: vk::ImageView,
    dst_fb: vk::Framebuffer,
    // Optional GPU HDR -> SDR tone-mapping pass resources (created only when HDR + SAMPLED)
    hdr_enabled: bool,
    src_views: [vk::ImageView; MAX_SWAPCHAIN_IMAGES],
    src_view_count: usize,
    tm_render_pass: vk::RenderPass,
    tm_sampler: vk::Sampler,
    tm_desc_layout: vk::DescriptorSetLayout,
    tm_desc_pool: vk::DescriptorPool,
    tm_desc_sets: [vk::DescriptorSet; MAX_SWAPCHAIN_IMAGES],
    tm_pipe_layout: vk::PipelineLayout,
    tm_pipeline: vk::Pipeline,
}

// SAFETY: Synchronized externally by swapchain/queue mutexes.
unsafe impl Send for VulkanCaptureRing {}

impl VulkanCaptureRing {
    /// Lazily creates the 3-slot staging ring and optional GPU HDR tone-mapping pass.
    ///
    /// # Safety
    /// All Vulkan handles must belong to the same live `VkDevice`.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn create(
        device: vk::Device,
        fns: &VkDeviceFns,
        mem_props: &vk::PhysicalDeviceMemoryProperties,
        graphics_family: u32,
        swapchain_images: &[vk::Image],
        src_extent: vk::Extent2D,
        src_format: vk::Format,
        color_mode: SwapchainColorMode,
        swapchain_supports_sampled: bool,
        target_w: u32,
        target_h: u32,
        set_loader_data: Option<PfnVkSetDeviceLoaderData>,
    ) -> Option<Self> {
        if target_w == 0 || target_h == 0 || src_extent.width == 0 || src_extent.height == 0 {
            return None;
        }

        let mut this = Self {
            target_w,
            target_h,
            src_extent,
            color_mode,
            cmd_pool: vk::CommandPool::null(),
            slots: [CaptureSlot::EMPTY; CAPTURE_SLOTS],
            done_sems: [vk::Semaphore::null(); MAX_SWAPCHAIN_IMAGES],
            done_sem_count: 0,
            cursor: 0,
            dst_image: vk::Image::null(),
            dst_mem: vk::DeviceMemory::null(),
            dst_view: vk::ImageView::null(),
            dst_fb: vk::Framebuffer::null(),
            hdr_enabled: color_mode.is_hdr() && swapchain_supports_sampled,
            src_views: [vk::ImageView::null(); MAX_SWAPCHAIN_IMAGES],
            src_view_count: 0,
            tm_render_pass: vk::RenderPass::null(),
            tm_sampler: vk::Sampler::null(),
            tm_desc_layout: vk::DescriptorSetLayout::null(),
            tm_desc_pool: vk::DescriptorPool::null(),
            tm_desc_sets: [vk::DescriptorSet::null(); MAX_SWAPCHAIN_IMAGES],
            tm_pipe_layout: vk::PipelineLayout::null(),
            tm_pipeline: vk::Pipeline::null(),
        };

        if unsafe {
            this.init(
                device,
                fns,
                mem_props,
                graphics_family,
                swapchain_images,
                src_format,
                set_loader_data,
            )
        } {
            Some(this)
        } else {
            unsafe { this.destroy(device, fns) };
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn init(
        &mut self,
        device: vk::Device,
        fns: &VkDeviceFns,
        mem_props: &vk::PhysicalDeviceMemoryProperties,
        graphics_family: u32,
        swapchain_images: &[vk::Image],
        src_format: vk::Format,
        set_loader_data: Option<PfnVkSetDeviceLoaderData>,
    ) -> bool {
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

        let mut cmds = [vk::CommandBuffer::null(); CAPTURE_SLOTS];
        let cb_ai = vk::CommandBufferAllocateInfo {
            command_pool: self.cmd_pool,
            level: vk::CommandBufferLevel::PRIMARY,
            command_buffer_count: CAPTURE_SLOTS as u32,
            ..Default::default()
        };
        if unsafe { (fns.allocate_command_buffers)(device, &cb_ai, cmds.as_mut_ptr()) }
            != vk::Result::SUCCESS
        {
            return false;
        }

        let frame_bytes = (self.target_w as u64)
            .saturating_mul(self.target_h as u64)
            .saturating_mul(4);
        if frame_bytes == 0 {
            return false;
        }

        for (i, &cmd) in cmds.iter().enumerate() {
            unsafe { init_device_loader_data(device, cmd, set_loader_data) };
            let Some((buf, mem, mapped, coherent)) = (unsafe {
                create_host_cached_staging_buffer(device, fns, mem_props, frame_bytes)
            }) else {
                return false;
            };
            let mut fence = vk::Fence::null();
            let fence_ci = vk::FenceCreateInfo {
                flags: vk::FenceCreateFlags::SIGNALED,
                ..Default::default()
            };
            if unsafe { (fns.create_fence)(device, &fence_ci, ptr::null(), &mut fence) }
                != vk::Result::SUCCESS
            {
                unsafe {
                    (fns.unmap_memory)(device, mem);
                    (fns.destroy_buffer)(device, buf, ptr::null());
                    (fns.free_memory)(device, mem, ptr::null());
                }
                return false;
            }
            self.slots[i] = CaptureSlot {
                buf,
                mem,
                ptr: mapped,
                coherent,
                cmd,
                fence,
                in_flight: false,
                for_screenshot: false,
                for_record: false,
                quality: ScreenshotQuality::Balanced,
            };
        }

        let sem_count = swapchain_images.len().clamp(1, MAX_SWAPCHAIN_IMAGES);
        for i in 0..sem_count {
            let sem_ci = vk::SemaphoreCreateInfo::default();
            if unsafe { (fns.create_semaphore)(device, &sem_ci, ptr::null(), &mut self.done_sems[i]) }
                != vk::Result::SUCCESS
            {
                return false;
            }
            self.done_sem_count = i + 1;
        }

        // Intermediate SDR `B8G8R8A8_UNORM` image (blit target for SDR, render target for HDR tonemap).
        let img_ci = vk::ImageCreateInfo {
            image_type: vk::ImageType::TYPE_2D,
            format: vk::Format::B8G8R8A8_UNORM,
            extent: vk::Extent3D {
                width: self.target_w,
                height: self.target_h,
                depth: 1,
            },
            mip_levels: 1,
            array_layers: 1,
            samples: vk::SampleCountFlags::TYPE_1,
            tiling: vk::ImageTiling::OPTIMAL,
            usage: vk::ImageUsageFlags::TRANSFER_DST
                | vk::ImageUsageFlags::TRANSFER_SRC
                | vk::ImageUsageFlags::COLOR_ATTACHMENT,
            sharing_mode: vk::SharingMode::EXCLUSIVE,
            initial_layout: vk::ImageLayout::UNDEFINED,
            ..Default::default()
        };
        if unsafe { (fns.create_image)(device, &img_ci, ptr::null(), &mut self.dst_image) }
            != vk::Result::SUCCESS
        {
            return false;
        }
        let mut req = vk::MemoryRequirements::default();
        unsafe { (fns.get_image_memory_requirements)(device, self.dst_image, &mut req) };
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
        if unsafe { (fns.allocate_memory)(device, &ai, ptr::null(), &mut self.dst_mem) }
            != vk::Result::SUCCESS
        {
            return false;
        }
        if unsafe { (fns.bind_image_memory)(device, self.dst_image, self.dst_mem, 0) }
            != vk::Result::SUCCESS
        {
            return false;
        }

        if self.hdr_enabled
            && !unsafe { self.init_hdr_tonemap(device, fns, swapchain_images, src_format) }
        {
            // Fall back gracefully to blit if tonemap pipeline creation failed.
            self.hdr_enabled = false;
        }

        true
    }

    unsafe fn init_hdr_tonemap(
        &mut self,
        device: vk::Device,
        fns: &VkDeviceFns,
        swapchain_images: &[vk::Image],
        src_format: vk::Format,
    ) -> bool {
        let count = swapchain_images.len().min(MAX_SWAPCHAIN_IMAGES);
        if count == 0 {
            return false;
        }

        // Destination view for `dst_image`
        let dv_ci = vk::ImageViewCreateInfo {
            image: self.dst_image,
            view_type: vk::ImageViewType::TYPE_2D,
            format: vk::Format::B8G8R8A8_UNORM,
            subresource_range: vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            },
            ..Default::default()
        };
        if unsafe { (fns.create_image_view)(device, &dv_ci, ptr::null(), &mut self.dst_view) }
            != vk::Result::SUCCESS
        {
            return false;
        }

        // RenderPass writing tonemapped SDR directly to `TRANSFER_SRC_OPTIMAL`.
        let att = vk::AttachmentDescription {
            format: vk::Format::B8G8R8A8_UNORM,
            samples: vk::SampleCountFlags::TYPE_1,
            load_op: vk::AttachmentLoadOp::DONT_CARE,
            store_op: vk::AttachmentStoreOp::STORE,
            stencil_load_op: vk::AttachmentLoadOp::DONT_CARE,
            stencil_store_op: vk::AttachmentStoreOp::DONT_CARE,
            initial_layout: vk::ImageLayout::UNDEFINED,
            final_layout: vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            ..Default::default()
        };
        let att_ref = vk::AttachmentReference {
            attachment: 0,
            layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        };
        let subpass = vk::SubpassDescription {
            pipeline_bind_point: vk::PipelineBindPoint::GRAPHICS,
            color_attachment_count: 1,
            p_color_attachments: &att_ref,
            ..Default::default()
        };
        let rp_ci = vk::RenderPassCreateInfo {
            attachment_count: 1,
            p_attachments: &att,
            subpass_count: 1,
            p_subpasses: &subpass,
            ..Default::default()
        };
        if unsafe { (fns.create_render_pass)(device, &rp_ci, ptr::null(), &mut self.tm_render_pass) }
            != vk::Result::SUCCESS
        {
            return false;
        }

        let fb_ci = vk::FramebufferCreateInfo {
            render_pass: self.tm_render_pass,
            attachment_count: 1,
            p_attachments: &self.dst_view,
            width: self.target_w,
            height: self.target_h,
            layers: 1,
            ..Default::default()
        };
        if unsafe { (fns.create_framebuffer)(device, &fb_ci, ptr::null(), &mut self.dst_fb) }
            != vk::Result::SUCCESS
        {
            return false;
        }

        let samp_ci = vk::SamplerCreateInfo {
            mag_filter: vk::Filter::LINEAR,
            min_filter: vk::Filter::LINEAR,
            address_mode_u: vk::SamplerAddressMode::CLAMP_TO_EDGE,
            address_mode_v: vk::SamplerAddressMode::CLAMP_TO_EDGE,
            address_mode_w: vk::SamplerAddressMode::CLAMP_TO_EDGE,
            ..Default::default()
        };
        if unsafe { (fns.create_sampler)(device, &samp_ci, ptr::null(), &mut self.tm_sampler) }
            != vk::Result::SUCCESS
        {
            return false;
        }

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
                &mut self.tm_desc_layout,
            )
        } != vk::Result::SUCCESS
        {
            return false;
        }

        let pool_size = vk::DescriptorPoolSize {
            ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            descriptor_count: count as u32,
        };
        let dp_ci = vk::DescriptorPoolCreateInfo {
            max_sets: count as u32,
            pool_size_count: 1,
            p_pool_sizes: &pool_size,
            ..Default::default()
        };
        if unsafe { (fns.create_descriptor_pool)(device, &dp_ci, ptr::null(), &mut self.tm_desc_pool) }
            != vk::Result::SUCCESS
        {
            return false;
        }

        let layouts = [self.tm_desc_layout; MAX_SWAPCHAIN_IMAGES];
        let ds_ai = vk::DescriptorSetAllocateInfo {
            descriptor_pool: self.tm_desc_pool,
            descriptor_set_count: count as u32,
            p_set_layouts: layouts.as_ptr(),
            ..Default::default()
        };
        if unsafe { (fns.allocate_descriptor_sets)(device, &ds_ai, self.tm_desc_sets.as_mut_ptr()) }
            != vk::Result::SUCCESS
        {
            return false;
        }

        for (i, &img) in swapchain_images[..count].iter().enumerate() {
            let sv_ci = vk::ImageViewCreateInfo {
                image: img,
                view_type: vk::ImageViewType::TYPE_2D,
                format: src_format,
                subresource_range: dv_ci.subresource_range,
                ..Default::default()
            };
            if unsafe { (fns.create_image_view)(device, &sv_ci, ptr::null(), &mut self.src_views[i]) }
                != vk::Result::SUCCESS
            {
                return false;
            }
            let info = vk::DescriptorImageInfo {
                sampler: self.tm_sampler,
                image_view: self.src_views[i],
                image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            };
            let w = vk::WriteDescriptorSet {
                dst_set: self.tm_desc_sets[i],
                dst_binding: 0,
                descriptor_count: 1,
                descriptor_type: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                p_image_info: &info,
                ..Default::default()
            };
            unsafe { (fns.update_descriptor_sets)(device, 1, &w, 0, ptr::null()) };
        }
        self.src_view_count = count;

        let pc_range = vk::PushConstantRange {
            stage_flags: vk::ShaderStageFlags::FRAGMENT,
            offset: 0,
            size: size_of::<TonemapPushConstants>() as u32,
        };
        let pl_ci = vk::PipelineLayoutCreateInfo {
            set_layout_count: 1,
            p_set_layouts: &self.tm_desc_layout,
            push_constant_range_count: 1,
            p_push_constant_ranges: &pc_range,
            ..Default::default()
        };
        if unsafe {
            (fns.create_pipeline_layout)(device, &pl_ci, ptr::null(), &mut self.tm_pipe_layout)
        } != vk::Result::SUCCESS
        {
            return false;
        }

        let Some(vs) = (unsafe { create_shader_module(device, fns, TONEMAP_VERT_SPV) }) else {
            return false;
        };
        let Some(fs) = (unsafe { create_shader_module(device, fns, TONEMAP_FRAG_SPV) }) else {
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
        let vi = vk::PipelineVertexInputStateCreateInfo::default();
        let ia = vk::PipelineInputAssemblyStateCreateInfo {
            topology: vk::PrimitiveTopology::TRIANGLE_LIST,
            ..Default::default()
        };
        let vp = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: self.target_w as f32,
            height: self.target_h as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let sc = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: vk::Extent2D {
                width: self.target_w,
                height: self.target_h,
            },
        };
        let vp_st = vk::PipelineViewportStateCreateInfo {
            viewport_count: 1,
            p_viewports: &vp,
            scissor_count: 1,
            p_scissors: &sc,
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
            blend_enable: vk::FALSE,
            color_write_mask: vk::ColorComponentFlags::RGBA,
            ..Default::default()
        };
        let cb = vk::PipelineColorBlendStateCreateInfo {
            attachment_count: 1,
            p_attachments: &blend_att,
            ..Default::default()
        };
        let gp_ci = vk::GraphicsPipelineCreateInfo {
            stage_count: stages.len() as u32,
            p_stages: stages.as_ptr(),
            p_vertex_input_state: &vi,
            p_input_assembly_state: &ia,
            p_viewport_state: &vp_st,
            p_rasterization_state: &rast,
            p_multisample_state: &ms,
            p_color_blend_state: &cb,
            layout: self.tm_pipe_layout,
            render_pass: self.tm_render_pass,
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
                &mut self.tm_pipeline,
            )
        };
        unsafe {
            (fns.destroy_shader_module)(device, fs, ptr::null());
            (fns.destroy_shader_module)(device, vs, ptr::null());
        }
        rc == vk::Result::SUCCESS
    }

    /// Returns `true` if any staging slot still has pending GPU readback work.
    #[inline]
    pub fn has_in_flight(&self) -> bool {
        self.slots.iter().any(|s| s.in_flight)
    }

    /// Reaps any completed staging ring slots and delivers pixels to `RuntimeHub`.
    ///
    /// # Safety
    /// `device` and `fns` must match the device that created `self`.
    pub unsafe fn reap_completed(&mut self, device: vk::Device, fns: &VkDeviceFns, block_all: bool) {
        let frame_bytes = (self.target_w as usize)
            .saturating_mul(self.target_h as usize)
            .saturating_mul(4);
        for slot in &mut self.slots {
            if !slot.in_flight {
                continue;
            }
            const BLOCK_TIMEOUT_NS: u64 = 2_000_000_000;
            let timeout = if block_all { BLOCK_TIMEOUT_NS } else { 0 };
            let rc = unsafe { (fns.wait_for_fences)(device, 1, &slot.fence, vk::TRUE, timeout) };
            if rc != vk::Result::SUCCESS {
                continue;
            }
            slot.in_flight = false;
            if !slot.coherent {
                let range = vk::MappedMemoryRange {
                    memory: slot.mem,
                    offset: 0,
                    size: vk::WHOLE_SIZE,
                    ..Default::default()
                };
                unsafe {
                    let _ = (fns.invalidate_mapped_memory_ranges)(device, 1, &range);
                }
            }
            // SAFETY: Fence signaled completion; staging buffer is mapped for `frame_bytes`.
            let pixels = unsafe { core::slice::from_raw_parts(slot.ptr, frame_bytes) };
            RuntimeHub::deliver_captured_frame(
                pixels,
                self.target_w,
                self.target_h,
                true,
                false,
                slot.for_screenshot,
                slot.for_record,
                slot.quality,
            );
        }
    }

    /// Records and submits a GPU capture (SDR blit or HDR tone-map pass) of `src_image` into the
    /// next free staging ring slot.
    ///
    /// # Safety
    /// Caller must hold the per-queue `FutexMutex` for `queue`.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn capture_frame(
        &mut self,
        device: vk::Device,
        fns: &VkDeviceFns,
        queue: vk::Queue,
        queue_lock: &FutexMutex<()>,
        src_image: vk::Image,
        image_index: u32,
        paper_white_nits: f32,
        wait_semaphores: &[vk::Semaphore],
        for_screenshot: bool,
        for_record: bool,
        quality: ScreenshotQuality,
    ) -> Option<vk::Semaphore> {
        unsafe { self.reap_completed(device, fns, false) };

        let sem_idx = image_index as usize;
        if sem_idx >= self.done_sem_count || self.done_sems[sem_idx] == vk::Semaphore::null() {
            return None;
        }
        let signal_sem = self.done_sems[sem_idx];

        let slot_idx = self.cursor;
        if self.slots[slot_idx].in_flight {
            if !for_screenshot {
                // Non-blocking: drop recording frame if GPU readback ring is saturated.
                return None;
            }
            unsafe { self.reap_completed(device, fns, true) };
        }
        self.cursor = (self.cursor + 1) % CAPTURE_SLOTS;
        let slot = &mut self.slots[slot_idx];
        if slot.fence == vk::Fence::null() || slot.cmd == vk::CommandBuffer::null() {
            return None;
        }

        if unsafe { (fns.reset_fences)(device, 1, &slot.fence) } != vk::Result::SUCCESS {
            return None;
        }
        let recover_fence = |slot: &mut CaptureSlot| unsafe {
            (fns.destroy_fence)(device, slot.fence, ptr::null());
            slot.fence = vk::Fence::null();
            let mut new_fence = vk::Fence::null();
            let fci = vk::FenceCreateInfo {
                flags: vk::FenceCreateFlags::SIGNALED,
                ..Default::default()
            };
            if (fns.create_fence)(device, &fci, ptr::null(), &mut new_fence) == vk::Result::SUCCESS
            {
                slot.fence = new_fence;
            }
        };
        if unsafe { (fns.reset_command_buffer)(slot.cmd, vk::CommandBufferResetFlags::empty()) }
            != vk::Result::SUCCESS
        {
            recover_fence(slot);
            return None;
        }
        let begin_ci = vk::CommandBufferBeginInfo {
            flags: vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT,
            ..Default::default()
        };
        if unsafe { (fns.begin_command_buffer)(slot.cmd, &begin_ci) } != vk::Result::SUCCESS {
            recover_fence(slot);
            return None;
        }

        let subrange = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };

        let use_hdr_tm = self.hdr_enabled && (image_index as usize) < self.src_view_count;
        if use_hdr_tm {
            let to_sampled = vk::ImageMemoryBarrier {
                src_access_mask: vk::AccessFlags::MEMORY_WRITE,
                dst_access_mask: vk::AccessFlags::SHADER_READ,
                old_layout: vk::ImageLayout::PRESENT_SRC_KHR,
                new_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                image: src_image,
                subresource_range: subrange,
                ..Default::default()
            };
            unsafe {
                (fns.cmd_pipeline_barrier)(
                    slot.cmd,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::DependencyFlags::empty(),
                    0,
                    ptr::null(),
                    0,
                    ptr::null(),
                    1,
                    &to_sampled,
                );
            }

            let rp_bi = vk::RenderPassBeginInfo {
                render_pass: self.tm_render_pass,
                framebuffer: self.dst_fb,
                render_area: vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: vk::Extent2D {
                        width: self.target_w,
                        height: self.target_h,
                    },
                },
                ..Default::default()
            };
            let pc = TonemapPushConstants {
                color_mode: self.color_mode.as_u32(),
                paper_white_nits,
            };
            unsafe {
                (fns.cmd_begin_render_pass)(slot.cmd, &rp_bi, vk::SubpassContents::INLINE);
                (fns.cmd_bind_pipeline)(
                    slot.cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.tm_pipeline,
                );
                (fns.cmd_bind_descriptor_sets)(
                    slot.cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.tm_pipe_layout,
                    0,
                    1,
                    &self.tm_desc_sets[image_index as usize],
                    0,
                    ptr::null(),
                );
                (fns.cmd_push_constants)(
                    slot.cmd,
                    self.tm_pipe_layout,
                    vk::ShaderStageFlags::FRAGMENT,
                    0,
                    size_of::<TonemapPushConstants>() as u32,
                    (&raw const pc).cast::<c_void>(),
                );
                (fns.cmd_draw)(slot.cmd, 3, 1, 0, 0);
                (fns.cmd_end_render_pass)(slot.cmd);
            }

            // Transition swapchain image back to PRESENT_SRC_KHR.
            let back_present = vk::ImageMemoryBarrier {
                src_access_mask: vk::AccessFlags::SHADER_READ,
                dst_access_mask: vk::AccessFlags::empty(),
                old_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                new_layout: vk::ImageLayout::PRESENT_SRC_KHR,
                src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                image: src_image,
                subresource_range: subrange,
                ..Default::default()
            };
            unsafe {
                (fns.cmd_pipeline_barrier)(
                    slot.cmd,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    vk::DependencyFlags::empty(),
                    0,
                    ptr::null(),
                    0,
                    ptr::null(),
                    1,
                    &back_present,
                );
            }
        } else {
            // SDR blit path (supports GPU downscale & format conversion to B8G8R8A8_UNORM).
            let barriers = [
                vk::ImageMemoryBarrier {
                    src_access_mask: vk::AccessFlags::MEMORY_WRITE,
                    dst_access_mask: vk::AccessFlags::TRANSFER_READ,
                    old_layout: vk::ImageLayout::PRESENT_SRC_KHR,
                    new_layout: vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                    dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                    image: src_image,
                    subresource_range: subrange,
                    ..Default::default()
                },
                vk::ImageMemoryBarrier {
                    src_access_mask: vk::AccessFlags::empty(),
                    dst_access_mask: vk::AccessFlags::TRANSFER_WRITE,
                    old_layout: vk::ImageLayout::UNDEFINED,
                    new_layout: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                    dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                    image: self.dst_image,
                    subresource_range: subrange,
                    ..Default::default()
                },
            ];
            unsafe {
                (fns.cmd_pipeline_barrier)(
                    slot.cmd,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    0,
                    ptr::null(),
                    0,
                    ptr::null(),
                    barriers.len() as u32,
                    barriers.as_ptr(),
                );
            }

            let blit = vk::ImageBlit {
                src_subresource: vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                },
                src_offsets: [
                    vk::Offset3D { x: 0, y: 0, z: 0 },
                    vk::Offset3D {
                        x: self.src_extent.width as i32,
                        y: self.src_extent.height as i32,
                        z: 1,
                    },
                ],
                dst_subresource: vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                },
                dst_offsets: [
                    vk::Offset3D { x: 0, y: 0, z: 0 },
                    vk::Offset3D {
                        x: self.target_w as i32,
                        y: self.target_h as i32,
                        z: 1,
                    },
                ],
            };
            unsafe {
                (fns.cmd_blit_image)(
                    slot.cmd,
                    src_image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    self.dst_image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    1,
                    &blit,
                    vk::Filter::LINEAR,
                );
            }

            let after_blit = [
                vk::ImageMemoryBarrier {
                    src_access_mask: vk::AccessFlags::TRANSFER_READ,
                    dst_access_mask: vk::AccessFlags::empty(),
                    old_layout: vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    new_layout: vk::ImageLayout::PRESENT_SRC_KHR,
                    src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                    dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                    image: src_image,
                    subresource_range: subrange,
                    ..Default::default()
                },
                vk::ImageMemoryBarrier {
                    src_access_mask: vk::AccessFlags::TRANSFER_WRITE,
                    dst_access_mask: vk::AccessFlags::TRANSFER_READ,
                    old_layout: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    new_layout: vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                    dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                    image: self.dst_image,
                    subresource_range: subrange,
                    ..Default::default()
                },
            ];
            unsafe {
                (fns.cmd_pipeline_barrier)(
                    slot.cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    0,
                    ptr::null(),
                    0,
                    ptr::null(),
                    after_blit.len() as u32,
                    after_blit.as_ptr(),
                );
            }
        }

        // Copy intermediate `B8G8R8A8_UNORM` image to `HOST_CACHED` staging buffer.
        let copy_region = vk::BufferImageCopy {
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
                width: self.target_w,
                height: self.target_h,
                depth: 1,
            },
        };
        unsafe {
            (fns.cmd_copy_image_to_buffer)(
                slot.cmd,
                self.dst_image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                slot.buf,
                1,
                &copy_region,
            );
        }

        if unsafe { (fns.end_command_buffer)(slot.cmd) } != vk::Result::SUCCESS {
            recover_fence(slot);
            return None;
        }

        let wait_stage = if use_hdr_tm {
            vk::PipelineStageFlags::FRAGMENT_SHADER
                | vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                | vk::PipelineStageFlags::TRANSFER
        } else {
            vk::PipelineStageFlags::TRANSFER
        };
        let mut wait_stages = [wait_stage; 16];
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
        let submit_rc = {
            let _qguard = queue_lock.lock();
            unsafe { (fns.queue_submit)(queue, 1, &submit, slot.fence) }
        };
        if submit_rc != vk::Result::SUCCESS {
            recover_fence(slot);
            return None;
        }

        slot.in_flight = true;
        slot.for_screenshot = for_screenshot;
        slot.for_record = for_record;
        slot.quality = quality;
        Some(signal_sem)
    }

    /// Drains any pending capture slots and destroys all VRAM/host buffers cleanly without calling
    /// `vkDeviceWaitIdle`.
    ///
    /// # Safety
    /// `device` and `fns` must match the device that created `self`.
    pub unsafe fn destroy(&mut self, device: vk::Device, fns: &VkDeviceFns) {
        unsafe {
            self.reap_completed(device, fns, true);

            for slot in &mut self.slots {
                if !slot.ptr.is_null() {
                    (fns.unmap_memory)(device, slot.mem);
                    slot.ptr = ptr::null_mut();
                }
                if slot.buf != vk::Buffer::null() {
                    (fns.destroy_buffer)(device, slot.buf, ptr::null());
                }
                if slot.mem != vk::DeviceMemory::null() {
                    (fns.free_memory)(device, slot.mem, ptr::null());
                }
                if slot.fence != vk::Fence::null() {
                    (fns.destroy_fence)(device, slot.fence, ptr::null());
                }
                *slot = CaptureSlot::EMPTY;
            }
            for i in 0..self.done_sem_count {
                if self.done_sems[i] != vk::Semaphore::null() {
                    (fns.destroy_semaphore)(device, self.done_sems[i], ptr::null());
                    self.done_sems[i] = vk::Semaphore::null();
                }
            }
            self.done_sem_count = 0;

            if self.tm_pipeline != vk::Pipeline::null() {
                (fns.destroy_pipeline)(device, self.tm_pipeline, ptr::null());
                self.tm_pipeline = vk::Pipeline::null();
            }
            if self.tm_pipe_layout != vk::PipelineLayout::null() {
                (fns.destroy_pipeline_layout)(device, self.tm_pipe_layout, ptr::null());
                self.tm_pipe_layout = vk::PipelineLayout::null();
            }
            for i in 0..self.src_view_count {
                if self.src_views[i] != vk::ImageView::null() {
                    (fns.destroy_image_view)(device, self.src_views[i], ptr::null());
                    self.src_views[i] = vk::ImageView::null();
                }
            }
            self.src_view_count = 0;
            if self.tm_desc_pool != vk::DescriptorPool::null() {
                (fns.destroy_descriptor_pool)(device, self.tm_desc_pool, ptr::null());
                self.tm_desc_pool = vk::DescriptorPool::null();
            }
            if self.tm_desc_layout != vk::DescriptorSetLayout::null() {
                (fns.destroy_descriptor_set_layout)(device, self.tm_desc_layout, ptr::null());
                self.tm_desc_layout = vk::DescriptorSetLayout::null();
            }
            if self.tm_sampler != vk::Sampler::null() {
                (fns.destroy_sampler)(device, self.tm_sampler, ptr::null());
                self.tm_sampler = vk::Sampler::null();
            }
            if self.dst_fb != vk::Framebuffer::null() {
                (fns.destroy_framebuffer)(device, self.dst_fb, ptr::null());
                self.dst_fb = vk::Framebuffer::null();
            }
            if self.tm_render_pass != vk::RenderPass::null() {
                (fns.destroy_render_pass)(device, self.tm_render_pass, ptr::null());
                self.tm_render_pass = vk::RenderPass::null();
            }
            if self.dst_view != vk::ImageView::null() {
                (fns.destroy_image_view)(device, self.dst_view, ptr::null());
                self.dst_view = vk::ImageView::null();
            }
            if self.dst_image != vk::Image::null() {
                (fns.destroy_image)(device, self.dst_image, ptr::null());
                self.dst_image = vk::Image::null();
            }
            if self.dst_mem != vk::DeviceMemory::null() {
                (fns.free_memory)(device, self.dst_mem, ptr::null());
                self.dst_mem = vk::DeviceMemory::null();
            }
            if self.cmd_pool != vk::CommandPool::null() {
                (fns.destroy_command_pool)(device, self.cmd_pool, ptr::null());
                self.cmd_pool = vk::CommandPool::null();
            }
        }
    }
}

unsafe fn create_host_cached_staging_buffer(
    device: vk::Device,
    fns: &VkDeviceFns,
    mem_props: &vk::PhysicalDeviceMemoryProperties,
    size: vk::DeviceSize,
) -> Option<(vk::Buffer, vk::DeviceMemory, *mut u8, bool)> {
    let mut buf = vk::Buffer::null();
    let buf_ci = vk::BufferCreateInfo {
        size,
        usage: vk::BufferUsageFlags::TRANSFER_DST,
        sharing_mode: vk::SharingMode::EXCLUSIVE,
        ..Default::default()
    };
    if unsafe { (fns.create_buffer)(device, &buf_ci, ptr::null(), &mut buf) } != vk::Result::SUCCESS {
        return None;
    }

    let mut req = vk::MemoryRequirements::default();
    unsafe { (fns.get_buffer_memory_requirements)(device, buf, &mut req) };

    // Prefer HOST_VISIBLE | HOST_CACHED (fast CPU readback); fall back to HOST_COHERENT.
    let preferred = find_memory_type(
        mem_props,
        req.memory_type_bits,
        vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_CACHED,
    )
    .or_else(|| {
        find_memory_type(
            mem_props,
            req.memory_type_bits,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )
    });
    let Some(mt) = preferred else {
        unsafe { (fns.destroy_buffer)(device, buf, ptr::null()) };
        return None;
    };
    let coherent = mem_props.memory_types[mt as usize]
        .property_flags
        .contains(vk::MemoryPropertyFlags::HOST_COHERENT);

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

    Some((buf, mem, mapped.cast::<u8>(), coherent))
}
