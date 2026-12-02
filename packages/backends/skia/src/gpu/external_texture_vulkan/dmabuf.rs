//! Unix/Linux DMA-BUF zero-copy Vulkan external-texture importer (`BGRA8`, `RGBA8`, `NV12`, `P010`).

use std::sync::Arc;

use ash::vk as ash_vk;
use nve_resources::external_frame::{ExternalFrame, FramePixelFormat};
use skia_safe::gpu::{vk, DirectContext};
use skia_safe::{AlphaType, ColorType, Image};

use super::{
    borrow_vk_image_texture, identity_components, select_memory_type_index,
    select_vk_ycbcr_model_and_range, VulkanExternalContext, VulkanTextureHandles,
};

const DRM_FORMAT_MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;

unsafe extern "C" {
    fn dup(fd: i32) -> i32;
    fn close(fd: i32) -> i32;
}

/// RAII wrapper owning a `dup()`-ed file descriptor until transferred into Vulkan `allocate_memory`.
pub(super) struct OwnedFdGuard(i32);

impl OwnedFdGuard {
    pub(super) fn duplicate(raw_fd: i32) -> Option<Self> {
        if raw_fd < 0 {
            return None;
        }
        // SAFETY: POSIX `dup` returns a fresh owned fd >= 0 or -1 on invalid fd.
        let fd = unsafe { dup(raw_fd) };
        (fd >= 0).then_some(Self(fd))
    }

    pub(super) fn raw(&self) -> i32 {
        self.0
    }

    pub(super) fn take(mut self) -> i32 {
        let fd = self.0;
        self.0 = -1;
        fd
    }
}

impl Drop for OwnedFdGuard {
    fn drop(&mut self) {
        if self.0 >= 0 {
            // SAFETY: `self.0` is an owned duplicated fd not transferred to Vulkan.
            unsafe { close(self.0) };
            self.0 = -1;
        }
    }
}

/// Picks a valid YCbCr chroma sample location advertised by `feats`, returning `None` if neither
/// cosited nor midpoint sampling is supported for this format/modifier.
#[inline]
pub(super) fn select_vk_chroma_location(
    feats: ash_vk::FormatFeatureFlags,
) -> Option<vk::ChromaLocation> {
    if feats.contains(ash_vk::FormatFeatureFlags::COSITED_CHROMA_SAMPLES) {
        Some(vk::ChromaLocation::COSITED_EVEN)
    } else if feats.contains(ash_vk::FormatFeatureFlags::MIDPOINT_CHROMA_SAMPLES) {
        Some(vk::ChromaLocation::MIDPOINT)
    } else {
        None
    }
}

/// Queries `vkGetPhysicalDeviceFormatProperties2` + `VkDrmFormatModifierPropertiesListEXT` to
/// validate `modifier`, its required plane count, and `SAMPLED_IMAGE` support.
fn query_drm_modifier_features(
    ctx: &VulkanExternalContext,
    ash_fmt: ash_vk::Format,
    modifier: u64,
    expected_planes: u32,
) -> Option<ash_vk::FormatFeatureFlags> {
    // SAFETY: `ctx.instance` and `ctx.physical_device` are live Vulkan 1.1+ handles (DRM modifier
    // requires Vulkan 1.1 / `VK_KHR_get_physical_device_properties2`).
    let api_ver = unsafe {
        ctx.instance
            .get_physical_device_properties(ctx.physical_device)
            .api_version
    };
    if api_ver < ash_vk::API_VERSION_1_1 {
        return None;
    }
    let mut mod_list_count = ash_vk::DrmFormatModifierPropertiesListEXT::default();
    let mut fmt_props2 = ash_vk::FormatProperties2::default().push_next(&mut mod_list_count);
    // SAFETY: `mod_list_count` lives on the stack across the query.
    unsafe {
        ctx.instance.get_physical_device_format_properties2(
            ctx.physical_device,
            ash_fmt,
            &mut fmt_props2,
        );
    }
    let count = mod_list_count.drm_format_modifier_count as usize;
    if count == 0 {
        return None;
    }
    let mut stack_buf = [ash_vk::DrmFormatModifierPropertiesEXT::default(); 32];
    let mut heap_buf = Vec::new();
    let slice: &mut [ash_vk::DrmFormatModifierPropertiesEXT] = if count <= stack_buf.len() {
        &mut stack_buf[..count]
    } else {
        heap_buf.resize(count, ash_vk::DrmFormatModifierPropertiesEXT::default());
        &mut heap_buf
    };
    let mut mod_list = ash_vk::DrmFormatModifierPropertiesListEXT::default()
        .drm_format_modifier_properties(slice);
    let mut fmt_props2 = ash_vk::FormatProperties2::default().push_next(&mut mod_list);
    // SAFETY: `slice` and `mod_list` remain live for the duration of the call.
    unsafe {
        ctx.instance.get_physical_device_format_properties2(
            ctx.physical_device,
            ash_fmt,
            &mut fmt_props2,
        );
    }
    let matched = slice
        .iter()
        .find(|p| p.drm_format_modifier == modifier)?;
    if matched.drm_format_modifier_plane_count != expected_planes
        || !matched
            .drm_format_modifier_tiling_features
            .contains(ash_vk::FormatFeatureFlags::SAMPLED_IMAGE)
    {
        return None;
    }
    Some(matched.drm_format_modifier_tiling_features)
}

fn build_dmabuf_ycbcr_info(
    frame: &ExternalFrame,
    sk_fmt: vk::Format,
    feats: ash_vk::FormatFeatureFlags,
) -> Option<vk::YcbcrConversionInfo> {
    let chroma_loc = select_vk_chroma_location(feats)?;
    let (model, range) = select_vk_ycbcr_model_and_range(frame);
    let chroma_filter =
        if feats.contains(ash_vk::FormatFeatureFlags::SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER) {
            vk::Filter::LINEAR
        } else {
            vk::Filter::NEAREST
        };
    Some(vk::YcbcrConversionInfo::new_with_format(
        sk_fmt,
        model,
        range,
        chroma_loc,
        chroma_loc,
        chroma_filter,
        0,
        identity_components(),
        feats.as_raw(),
    ))
}

pub(super) fn import_dmabuf_frame(
    ctx: &VulkanExternalContext,
    dc: &mut DirectContext,
    frame: &ExternalFrame,
) -> Option<(Image, VulkanTextureHandles)> {
    if !ctx.caps.external_memory_fd || !ctx.caps.external_memory_dma_buf {
        return None;
    }
    let fd_loader = ctx.fd_loader.as_ref()?;
    let raw_fd = i32::try_from(frame.raw_handle).ok()?;
    let (w_i32, h_i32) = (i32::try_from(frame.width).ok()?, i32::try_from(frame.height).ok()?);
    let (ash_fmt, sk_fmt, ct, at, is_yuv) = match frame.pixel_format_enum()? {
        FramePixelFormat::Bgra8 => (
            ash_vk::Format::B8G8R8A8_UNORM,
            vk::Format::B8G8R8A8_UNORM,
            ColorType::BGRA8888,
            AlphaType::Premul,
            false,
        ),
        FramePixelFormat::Rgba8 => (
            ash_vk::Format::R8G8B8A8_UNORM,
            vk::Format::R8G8B8A8_UNORM,
            ColorType::RGBA8888,
            AlphaType::Premul,
            false,
        ),
        FramePixelFormat::Nv12 => (
            ash_vk::Format::G8_B8R8_2PLANE_420_UNORM,
            vk::Format::G8_B8R8_2PLANE_420_UNORM,
            ColorType::RGBA8888,
            AlphaType::Opaque,
            true,
        ),
        FramePixelFormat::P010 => (
            ash_vk::Format::G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16,
            vk::Format::G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16,
            ColorType::RGBA8888,
            AlphaType::Opaque,
            true,
        ),
        FramePixelFormat::Yuv420_888 => return None,
    };
    if is_yuv && !ctx.caps.sampler_ycbcr_conversion {
        return None;
    }

    let plane_count = usize::from(frame.plane_count).clamp(1, 2);
    let mut plane_layouts = [ash_vk::SubresourceLayout::default(); 2];
    for (i, layout) in plane_layouts.iter_mut().enumerate().take(plane_count) {
        layout.offset = u64::from(frame.planes[i].offset);
        layout.row_pitch = u64::from(frame.planes[i].stride_bytes);
    }

    let use_drm_mod =
        ctx.caps.image_drm_format_modifier && frame.aux_handle != DRM_FORMAT_MOD_INVALID;
    let (ash_tiling, sk_tiling, format_features) = if use_drm_mod {
        let feats = query_drm_modifier_features(ctx, ash_fmt, frame.aux_handle, plane_count as u32)?;
        (
            ash_vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT,
            vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT,
            feats,
        )
    } else if !is_yuv && frame.planes[0].offset == 0 {
        // Without DRM format modifier explicit plane layouts, only tightly-packed strides can be
        // safely imported; fall back cleanly to CPU if the producer supplied a padded row stride.
        let min_row = frame.width.checked_mul(4)?;
        let stride = frame.planes[0].stride_bytes;
        if stride != 0 && stride != min_row {
            return None;
        }
        // SAFETY: `ctx.instance` and `ctx.physical_device` are live Vulkan handles.
        let props = unsafe {
            ctx.instance
                .get_physical_device_format_properties(ctx.physical_device, ash_fmt)
        };
        if !props
            .optimal_tiling_features
            .contains(ash_vk::FormatFeatureFlags::SAMPLED_IMAGE)
        {
            return None;
        }
        (ash_vk::ImageTiling::OPTIMAL, vk::ImageTiling::OPTIMAL, props.optimal_tiling_features)
    } else {
        return None;
    };

    let ycbcr = if is_yuv {
        Some(build_dmabuf_ycbcr_info(frame, sk_fmt, format_features)?)
    } else {
        None
    };

    let dup_fd = OwnedFdGuard::duplicate(raw_fd)?;
    let mut fd_props = ash_vk::MemoryFdPropertiesKHR::default();
    // SAFETY: `dup_fd.raw()` is a live duplicated DMA-BUF fd and `fd_loader` belongs to `ctx.device`.
    unsafe {
        fd_loader.get_memory_fd_properties(
            ash_vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT,
            dup_fd.raw(),
            &mut fd_props,
        )
    }
    .ok()?;

    let mut ext_mem_info = ash_vk::ExternalMemoryImageCreateInfo::default()
        .handle_types(ash_vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let mut drm_mod_info = ash_vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
        .drm_format_modifier(frame.aux_handle)
        .plane_layouts(&plane_layouts[..plane_count]);
    let mut img_info = ash_vk::ImageCreateInfo::default()
        .image_type(ash_vk::ImageType::TYPE_2D)
        .format(ash_fmt)
        .extent(ash_vk::Extent3D { width: frame.width, height: frame.height, depth: 1 })
        .mip_levels(1)
        .array_layers(1)
        .samples(ash_vk::SampleCountFlags::TYPE_1)
        .tiling(ash_tiling)
        .usage(ash_vk::ImageUsageFlags::SAMPLED)
        .sharing_mode(ash_vk::SharingMode::EXCLUSIVE)
        .initial_layout(ash_vk::ImageLayout::UNDEFINED)
        .push_next(&mut ext_mem_info);
    if use_drm_mod {
        img_info = img_info.push_next(&mut drm_mod_info);
    }
    // SAFETY: `ctx.device` is live and `img_info`'s `pNext` structs live on the stack.
    let vk_image = unsafe { ctx.device.create_image(&img_info, None) }.ok()?;
    let mut handles = VulkanTextureHandles {
        device: Arc::clone(&ctx.device),
        image: vk_image,
        memory: ash_vk::DeviceMemory::null(),
    };

    // SAFETY: `vk_image` is a live `VkImage` created on `ctx.device`.
    let mem_req = unsafe { ctx.device.get_image_memory_requirements(vk_image) };
    // SAFETY: `ctx.instance` and `ctx.physical_device` are live Vulkan handles.
    let mem_props = unsafe {
        ctx.instance
            .get_physical_device_memory_properties(ctx.physical_device)
    };
    let mem_type = select_memory_type_index(&mem_props, mem_req.memory_type_bits & fd_props.memory_type_bits)?;

    let raw_import_fd = dup_fd.raw();
    let mut import_fd_info = ash_vk::ImportMemoryFdInfoKHR::default()
        .handle_type(ash_vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT)
        .fd(raw_import_fd);
    let mut dedicated_info = ash_vk::MemoryDedicatedAllocateInfo::default().image(vk_image);
    let alloc_info = ash_vk::MemoryAllocateInfo::default()
        .allocation_size(mem_req.size)
        .memory_type_index(mem_type)
        .push_next(&mut import_fd_info)
        .push_next(&mut dedicated_info);
    // SAFETY: `raw_import_fd` is a live duplicated DMA-BUF fd; Vulkan takes ownership only on `Ok`.
    let vk_mem = unsafe { ctx.device.allocate_memory(&alloc_info, None) }.ok()?;
    let _ = dup_fd.take();
    handles.memory = vk_mem;

    // SAFETY: `vk_image` and `vk_mem` are freshly created on `ctx.device`.
    unsafe { ctx.device.bind_image_memory(vk_image, vk_mem, 0) }.ok()?;

    let img = borrow_vk_image_texture(
        ctx, dc, vk_image, (w_i32, h_i32), sk_tiling, sk_fmt, ct, at, ycbcr, "nve_ext_vk_dmabuf",
    )?;
    Some((img, handles))
}
