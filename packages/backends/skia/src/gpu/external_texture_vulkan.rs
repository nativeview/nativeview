//! Zero-copy Vulkan external-texture import (`DmaBuf` on Unix/Linux and `AndroidHardwareBuffer`
//! on Android) plus optional external-memory / YCbCr extension probing shared with `vulkan/setup`.
//!
//! Lifetime & drop order (`[INV:gpu-context-loss-drop-order]`):
//! 1. `skia_safe::Image` drops first (releasing Skia's `GrBackendTexture` / `GrVkImageInfo`).
//! 2. [`VulkanTextureHandles`] drops next (`vkDestroyImage` strictly BEFORE `vkFreeMemory`).
//! 3. `ExternalFrameLease` drops last (releasing the producer's DMA-BUF / `AHardwareBuffer`).

use std::ffi::CStr;
use std::sync::Arc;

use ash::vk as ash_vk;
#[cfg(any(unix, target_os = "android"))]
use ash::vk::Handle as AshHandle;
use nve_resources::external_frame::{
    ExternalFrame, ExternalFrameLease, FrameBackingKind, FrameColorRange, FrameColorSpace,
};
#[cfg(any(unix, target_os = "android"))]
use nve_resources::external_frame::FramePixelFormat;
use skia_safe::gpu::{vk, DirectContext};
#[cfg(any(unix, target_os = "android"))]
use skia_safe::gpu::{self, Protected, SurfaceOrigin};
use skia_safe::Image;
#[cfg(any(unix, target_os = "android"))]
use skia_safe::{AlphaType, ColorType};

/// Optional external-memory & YCbCr device capabilities discovered during Vulkan device creation.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VulkanExternalCaps {
    pub(crate) external_memory_fd: bool,
    pub(crate) external_memory_dma_buf: bool,
    pub(crate) image_drm_format_modifier: bool,
    pub(crate) image_format_list: bool,
    pub(crate) android_hardware_buffer: bool,
    pub(crate) queue_family_foreign: bool,
    pub(crate) sampler_ycbcr_conversion: bool,
}

/// Non-owning Vulkan handles cloned from [`super::vulkan::VulkanNativeSwapchain`] for external
/// texture import. `VulkanDeviceOwner` always outlives `ExternalTextureCache` and retired batches.
#[doc(hidden)]
#[derive(Clone)]
pub struct VulkanExternalContext {
    pub(crate) instance: Arc<ash::Instance>,
    pub(crate) physical_device: ash_vk::PhysicalDevice,
    pub(crate) device: Arc<ash::Device>,
    pub(crate) caps: VulkanExternalCaps,
}

/// Owns an imported `VkImage` + `VkDeviceMemory`, destroying image before freeing memory on drop.
pub(crate) struct VulkanTextureHandles {
    device: Arc<ash::Device>,
    image: ash_vk::Image,
    memory: ash_vk::DeviceMemory,
}

const _: () = {
    fn assert_send<T: Send>() {}
    let _ = assert_send::<VulkanTextureHandles>;
    assert!(std::mem::size_of::<VulkanTextureHandles>() <= 32);
};

impl Drop for VulkanTextureHandles {
    fn drop(&mut self) {
        // SAFETY: `skia_safe::Image` drops strictly before `VulkanTextureHandles`
        // (`[INV:gpu-context-loss-drop-order]`); destroy `VkImage` strictly before `VkDeviceMemory`.
        unsafe {
            if self.image != ash_vk::Image::null() {
                self.device.destroy_image(self.image, None);
                self.image = ash_vk::Image::null();
            }
            if self.memory != ash_vk::DeviceMemory::null() {
                self.device.free_memory(self.memory, None);
                self.memory = ash_vk::DeviceMemory::null();
            }
        }
    }
}

/// Probes optional external-memory & YCbCr device extensions advertised by the physical device.
pub(crate) fn probe_external_device_extensions(
    available: &[ash_vk::ExtensionProperties],
) -> (Vec<&'static CStr>, VulkanExternalCaps) {
    let has = |target: &CStr| -> bool {
        available.iter().any(|p| {
            // SAFETY: Vulkan guarantees `extension_name` is a NUL-terminated C string.
            unsafe { CStr::from_ptr(p.extension_name.as_ptr()) == target }
        })
    };
    #[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(unused_mut))]
    let mut enabled = Vec::new();
    #[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(unused_mut))]
    let mut caps = VulkanExternalCaps::default();

    #[cfg(target_os = "linux")]
    {
        if has(ash::khr::external_memory_fd::NAME) {
            enabled.push(ash::khr::external_memory_fd::NAME);
            caps.external_memory_fd = true;
        }
        if has(ash::ext::external_memory_dma_buf::NAME) {
            enabled.push(ash::ext::external_memory_dma_buf::NAME);
            caps.external_memory_dma_buf = true;
        }
        if has(ash::ext::image_drm_format_modifier::NAME) {
            enabled.push(ash::ext::image_drm_format_modifier::NAME);
            caps.image_drm_format_modifier = true;
        }
        if has(ash::khr::image_format_list::NAME) {
            enabled.push(ash::khr::image_format_list::NAME);
            caps.image_format_list = true;
        }
    }
    #[cfg(target_os = "android")]
    {
        if has(ash::android::external_memory_android_hardware_buffer::NAME) {
            enabled.push(ash::android::external_memory_android_hardware_buffer::NAME);
            caps.android_hardware_buffer = true;
        }
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    if has(ash::ext::queue_family_foreign::NAME) {
        enabled.push(ash::ext::queue_family_foreign::NAME);
        caps.queue_family_foreign = true;
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let _ = has;

    (enabled, caps)
}

/// Queries whether the physical device supports Vulkan 1.1 `samplerYcbcrConversion`.
pub(crate) fn query_sampler_ycbcr_conversion(
    instance: &ash::Instance,
    physical_device: ash_vk::PhysicalDevice,
) -> bool {
    let mut ycbcr = ash_vk::PhysicalDeviceSamplerYcbcrConversionFeatures::default();
    let mut features2 = ash_vk::PhysicalDeviceFeatures2::default().push_next(&mut ycbcr);
    // SAFETY: `instance` and `physical_device` are live Vulkan 1.1 handles; `ycbcr` outlives the call.
    unsafe { instance.get_physical_device_features2(physical_device, &mut features2) };
    ycbcr.sampler_ycbcr_conversion == ash_vk::TRUE
}

#[inline]
pub(crate) fn select_vk_ycbcr_model_and_range(
    frame: &ExternalFrame,
) -> (vk::SamplerYcbcrModelConversion, vk::SamplerYcbcrRange) {
    let model = match frame.color_space_enum().unwrap_or(FrameColorSpace::Rec601) {
        FrameColorSpace::Rec709 => vk::SamplerYcbcrModelConversion::YCBCR_709,
        FrameColorSpace::Bt2020 => vk::SamplerYcbcrModelConversion::YCBCR_2020,
        _ => vk::SamplerYcbcrModelConversion::YCBCR_601,
    };
    let range = if matches!(frame.color_range_enum(), Some(FrameColorRange::Full)) {
        vk::SamplerYcbcrRange::ITU_FULL
    } else {
        vk::SamplerYcbcrRange::ITU_NARROW
    };
    (model, range)
}

#[cfg(any(test, unix, target_os = "android"))]
pub(crate) fn select_memory_type_index(
    props: &ash_vk::PhysicalDeviceMemoryProperties,
    type_bits: u32,
) -> Option<u32> {
    let count = (props.memory_type_count as usize).min(props.memory_types.len());
    let mut fallback = None;
    for idx in 0..count {
        if (type_bits & (1u32 << idx)) == 0 {
            continue;
        }
        if props.memory_types[idx]
            .property_flags
            .contains(ash_vk::MemoryPropertyFlags::DEVICE_LOCAL)
        {
            return Some(idx as u32);
        }
        fallback.get_or_insert(idx as u32);
    }
    fallback
}

#[cfg(unix)]
unsafe extern "C" {
    fn dup(fd: i32) -> i32;
    fn close(fd: i32) -> i32;
}

#[cfg(unix)]
struct OwnedFdGuard(i32);

#[cfg(unix)]
impl OwnedFdGuard {
    fn duplicate(raw_fd: i32) -> Option<Self> {
        if raw_fd < 0 {
            return None;
        }
        // SAFETY: `dup` is POSIX-safe on any file descriptor; negative result signals error.
        let fd = unsafe { dup(raw_fd) };
        (fd >= 0).then_some(Self(fd))
    }

    fn take(mut self) -> i32 {
        let fd = self.0;
        self.0 = -1;
        fd
    }
}

#[cfg(unix)]
impl Drop for OwnedFdGuard {
    fn drop(&mut self) {
        if self.0 >= 0 {
            // SAFETY: `self.0` is an owned duplicated fd not transferred to Vulkan.
            unsafe { close(self.0) };
            self.0 = -1;
        }
    }
}

#[cfg(any(unix, target_os = "android"))]
fn identity_components() -> vk::ComponentMapping {
    vk::ComponentMapping {
        r: vk::ComponentSwizzle::VK_COMPONENT_SWIZZLE_IDENTITY,
        g: vk::ComponentSwizzle::VK_COMPONENT_SWIZZLE_IDENTITY,
        b: vk::ComponentSwizzle::VK_COMPONENT_SWIZZLE_IDENTITY,
        a: vk::ComponentSwizzle::VK_COMPONENT_SWIZZLE_IDENTITY,
    }
}

#[cfg(unix)]
fn build_dmabuf_ycbcr_info(
    ctx: &VulkanExternalContext,
    frame: &ExternalFrame,
    ash_fmt: ash_vk::Format,
    sk_fmt: vk::Format,
    is_linear: bool,
) -> vk::YcbcrConversionInfo {
    // SAFETY: `instance` and `physical_device` are live Vulkan handles.
    let props = unsafe {
        ctx.instance
            .get_physical_device_format_properties(ctx.physical_device, ash_fmt)
    };
    let feats = if is_linear {
        props.linear_tiling_features
    } else {
        props.optimal_tiling_features
    };
    let (model, range) = select_vk_ycbcr_model_and_range(frame);
    let chroma_filter = if feats.contains(ash_vk::FormatFeatureFlags::SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER) {
        vk::Filter::LINEAR
    } else {
        vk::Filter::NEAREST
    };
    vk::YcbcrConversionInfo::new_with_format(
        sk_fmt,
        model,
        range,
        vk::ChromaLocation::COSITED_EVEN,
        vk::ChromaLocation::COSITED_EVEN,
        chroma_filter,
        0,
        identity_components(),
        feats.as_raw(),
    )
}

#[cfg(unix)]
fn import_dmabuf_frame(
    ctx: &VulkanExternalContext,
    dc: &mut DirectContext,
    frame: &ExternalFrame,
) -> Option<(Image, VulkanTextureHandles)> {
    const DRM_FORMAT_MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;
    if !ctx.caps.external_memory_fd || !ctx.caps.external_memory_dma_buf {
        return None;
    }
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

    let dup_fd = OwnedFdGuard::duplicate(raw_fd)?;
    let fd_loader = ash::khr::external_memory_fd::Device::new(&ctx.instance, &ctx.device);
    let mut fd_props = ash_vk::MemoryFdPropertiesKHR::default();
    // SAFETY: `dup_fd.0` is a live duplicated DMA-BUF fd and `fd_loader` belongs to `ctx.device`.
    unsafe {
        fd_loader.get_memory_fd_properties(
            ash_vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT,
            dup_fd.0,
            &mut fd_props,
        )
    }
    .ok()?;

    let plane_count = usize::from(frame.plane_count).clamp(1, 2);
    let mut plane_layouts = [ash_vk::SubresourceLayout::default(); 2];
    for (i, layout) in plane_layouts.iter_mut().enumerate().take(plane_count) {
        layout.offset = u64::from(frame.planes[i].offset);
        layout.row_pitch = u64::from(frame.planes[i].stride_bytes);
    }
    let use_drm_mod = ctx.caps.image_drm_format_modifier && frame.aux_handle != DRM_FORMAT_MOD_INVALID;
    let mut ext_mem_info = ash_vk::ExternalMemoryImageCreateInfo::default()
        .handle_types(ash_vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let mut drm_mod_info = ash_vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
        .drm_format_modifier(frame.aux_handle)
        .plane_layouts(&plane_layouts[..plane_count]);
    let (ash_tiling, sk_tiling) = if use_drm_mod {
        (ash_vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT, vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
    } else if !is_yuv && frame.planes[0].offset == 0 {
        (ash_vk::ImageTiling::OPTIMAL, vk::ImageTiling::OPTIMAL)
    } else {
        return None;
    };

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

    let raw_import_fd = dup_fd.0;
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

    let ycbcr = is_yuv.then(|| build_dmabuf_ycbcr_info(ctx, frame, ash_fmt, sk_fmt, frame.aux_handle == 0));
    let queue_family = if ctx.caps.queue_family_foreign {
        ash_vk::QUEUE_FAMILY_FOREIGN_EXT
    } else {
        ash_vk::QUEUE_FAMILY_EXTERNAL
    };
    // SAFETY: `vk_image` is kept alive inside `handles` strictly longer than the Skia `Image`.
    let mut sk_img_info = unsafe {
        vk::ImageInfo::new(
            vk_image.as_raw() as _,
            vk::Alloc::default(),
            sk_tiling,
            vk::ImageLayout::UNDEFINED,
            sk_fmt,
            1,
            queue_family,
            ycbcr,
            Protected::No,
            vk::SharingMode::EXCLUSIVE,
        )
    };
    sk_img_info.image_usage_flags = ash_vk::ImageUsageFlags::SAMPLED.as_raw();
    // SAFETY: `sk_img_info` describes the valid bound `vk_image`.
    let backend_tex = unsafe { gpu::backend_textures::make_vk((w_i32, h_i32), &sk_img_info, "nve_ext_vk_dmabuf") };
    let img = gpu::images::borrow_texture_from(dc, &backend_tex, SurfaceOrigin::TopLeft, ct, at, None)?;
    Some((img, handles))
}

#[cfg(target_os = "android")]
fn map_ash_ycbcr_model(m: ash_vk::SamplerYcbcrModelConversion) -> vk::SamplerYcbcrModelConversion {
    match m {
        ash_vk::SamplerYcbcrModelConversion::YCBCR_709 => vk::SamplerYcbcrModelConversion::YCBCR_709,
        ash_vk::SamplerYcbcrModelConversion::YCBCR_2020 => vk::SamplerYcbcrModelConversion::YCBCR_2020,
        ash_vk::SamplerYcbcrModelConversion::YCBCR_601 => vk::SamplerYcbcrModelConversion::YCBCR_601,
        ash_vk::SamplerYcbcrModelConversion::YCBCR_IDENTITY => vk::SamplerYcbcrModelConversion::YCBCR_IDENTITY,
        _ => vk::SamplerYcbcrModelConversion::RGB_IDENTITY,
    }
}

#[cfg(target_os = "android")]
fn map_ash_chroma_loc(loc: ash_vk::ChromaLocation) -> vk::ChromaLocation {
    if loc == ash_vk::ChromaLocation::MIDPOINT {
        vk::ChromaLocation::MIDPOINT
    } else {
        vk::ChromaLocation::COSITED_EVEN
    }
}

#[cfg(target_os = "android")]
fn import_ahb_frame(
    ctx: &VulkanExternalContext,
    dc: &mut DirectContext,
    frame: &ExternalFrame,
) -> Option<(Image, VulkanTextureHandles)> {
    if !ctx.caps.android_hardware_buffer {
        return None;
    }
    let ahb_ptr = frame.raw_handle as usize as *const ash_vk::AHardwareBuffer;
    if ahb_ptr.is_null() {
        return None;
    }
    let (w_i32, h_i32) = (i32::try_from(frame.width).ok()?, i32::try_from(frame.height).ok()?);
    let ahb_loader =
        ash::android::external_memory_android_hardware_buffer::Device::new(&ctx.instance, &ctx.device);
    let mut fmt_props = ash_vk::AndroidHardwareBufferFormatPropertiesANDROID::default();
    let mut ahb_props =
        ash_vk::AndroidHardwareBufferPropertiesANDROID::default().push_next(&mut fmt_props);
    // SAFETY: `ahb_ptr` is a live `AHardwareBuffer*` retained by `lease`.
    unsafe { ahb_loader.get_android_hardware_buffer_properties(ahb_ptr, &mut ahb_props) }.ok()?;

    let uses_external_fmt = fmt_props.format == ash_vk::Format::UNDEFINED;
    if uses_external_fmt && (fmt_props.external_format == 0 || !ctx.caps.sampler_ycbcr_conversion) {
        return None;
    }
    let mut ext_mem_info = ash_vk::ExternalMemoryImageCreateInfo::default()
        .handle_types(ash_vk::ExternalMemoryHandleTypeFlags::ANDROID_HARDWARE_BUFFER_ANDROID);
    let mut ext_fmt_info = ash_vk::ExternalFormatANDROID::default()
        .external_format(if uses_external_fmt { fmt_props.external_format } else { 0 });
    let mut img_info = ash_vk::ImageCreateInfo::default()
        .image_type(ash_vk::ImageType::TYPE_2D)
        .format(fmt_props.format)
        .extent(ash_vk::Extent3D { width: frame.width, height: frame.height, depth: 1 })
        .mip_levels(1)
        .array_layers(1)
        .samples(ash_vk::SampleCountFlags::TYPE_1)
        .tiling(ash_vk::ImageTiling::OPTIMAL)
        .usage(ash_vk::ImageUsageFlags::SAMPLED)
        .sharing_mode(ash_vk::SharingMode::EXCLUSIVE)
        .initial_layout(ash_vk::ImageLayout::UNDEFINED)
        .push_next(&mut ext_mem_info);
    if uses_external_fmt {
        img_info = img_info.push_next(&mut ext_fmt_info);
    }
    // SAFETY: `ctx.device` is live and `pNext` structs live on stack.
    let vk_image = unsafe { ctx.device.create_image(&img_info, None) }.ok()?;
    let mut handles = VulkanTextureHandles {
        device: Arc::clone(&ctx.device),
        image: vk_image,
        memory: ash_vk::DeviceMemory::null(),
    };

    // SAFETY: `ctx.instance` and `ctx.physical_device` are live Vulkan handles.
    let mem_props = unsafe {
        ctx.instance
            .get_physical_device_memory_properties(ctx.physical_device)
    };
    let mem_type = select_memory_type_index(&mem_props, ahb_props.memory_type_bits)?;
    let mut import_ahb = ash_vk::ImportAndroidHardwareBufferInfoANDROID::default().buffer(ahb_ptr);
    let mut dedicated = ash_vk::MemoryDedicatedAllocateInfo::default().image(vk_image);
    let alloc_info = ash_vk::MemoryAllocateInfo::default()
        .allocation_size(ahb_props.allocation_size)
        .memory_type_index(mem_type)
        .push_next(&mut import_ahb)
        .push_next(&mut dedicated);
    // SAFETY: `ahb_ptr` is live and retained by `lease` while Vulkan imports & retains it.
    let vk_mem = unsafe { ctx.device.allocate_memory(&alloc_info, None) }.ok()?;
    handles.memory = vk_mem;
    // SAFETY: `vk_image` and `vk_mem` belong to `ctx.device`.
    unsafe { ctx.device.bind_image_memory(vk_image, vk_mem, 0) }.ok()?;

    let (sk_fmt, ct, at, ycbcr) = if uses_external_fmt {
        let range = if fmt_props.suggested_ycbcr_range == ash_vk::SamplerYcbcrRange::ITU_FULL {
            vk::SamplerYcbcrRange::ITU_FULL
        } else {
            vk::SamplerYcbcrRange::ITU_NARROW
        };
        let filter = if fmt_props
            .format_features
            .contains(ash_vk::FormatFeatureFlags::SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER)
        {
            vk::Filter::LINEAR
        } else {
            vk::Filter::NEAREST
        };
        let info = vk::YcbcrConversionInfo::new_with_external_format(
            fmt_props.external_format,
            map_ash_ycbcr_model(fmt_props.suggested_ycbcr_model),
            range,
            map_ash_chroma_loc(fmt_props.suggested_x_chroma_offset),
            map_ash_chroma_loc(fmt_props.suggested_y_chroma_offset),
            filter,
            0,
            identity_components(),
            fmt_props.format_features.as_raw(),
        );
        (vk::Format::UNDEFINED, ColorType::RGBA8888, AlphaType::Opaque, Some(info))
    } else if fmt_props.format == ash_vk::Format::B8G8R8A8_UNORM {
        (vk::Format::B8G8R8A8_UNORM, ColorType::BGRA8888, AlphaType::Premul, None)
    } else if fmt_props.format == ash_vk::Format::R8G8B8A8_UNORM {
        (vk::Format::R8G8B8A8_UNORM, ColorType::RGBA8888, AlphaType::Premul, None)
    } else {
        return None;
    };

    let queue_family = if ctx.caps.queue_family_foreign {
        ash_vk::QUEUE_FAMILY_FOREIGN_EXT
    } else {
        ash_vk::QUEUE_FAMILY_EXTERNAL
    };
    // SAFETY: `vk_image` stays alive in `handles` strictly longer than Skia's `Image`.
    let mut sk_img_info = unsafe {
        vk::ImageInfo::new(
            vk_image.as_raw() as _,
            vk::Alloc::default(),
            vk::ImageTiling::OPTIMAL,
            vk::ImageLayout::UNDEFINED,
            sk_fmt,
            1,
            queue_family,
            ycbcr,
            Protected::No,
            vk::SharingMode::EXCLUSIVE,
        )
    };
    sk_img_info.image_usage_flags = ash_vk::ImageUsageFlags::SAMPLED.as_raw();
    // SAFETY: `sk_img_info` describes the valid bound `vk_image`.
    let backend_tex = unsafe { gpu::backend_textures::make_vk((w_i32, h_i32), &sk_img_info, "nve_ext_vk_ahb") };
    let img = gpu::images::borrow_texture_from(dc, &backend_tex, SurfaceOrigin::TopLeft, ct, at, None)?;
    Some((img, handles))
}

/// Imports a `DmaBuf` or `AndroidHardwareBuffer`-backed [`ExternalFrameLease`] zero-copy into
/// Skia Ganesh Vulkan.
pub(crate) fn import_vulkan_frame(
    ctx: &VulkanExternalContext,
    dc: &mut DirectContext,
    lease: &ExternalFrameLease,
) -> Option<(Image, VulkanTextureHandles)> {
    let frame = lease.frame();
    if frame.width == 0 || frame.height == 0 {
        return None;
    }
    match frame.backing_kind_enum()? {
        #[cfg(unix)]
        FrameBackingKind::DmaBuf => import_dmabuf_frame(ctx, dc, frame),
        #[cfg(target_os = "android")]
        FrameBackingKind::AndroidHardwareBuffer => import_ahb_frame(ctx, dc, frame),
        _ => {
            let _ = (ctx, dc);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_resources::external_frame::{
        FrameColorRange, FrameColorSpace, FramePixelFormat, FrameTransfer, NveFramePlane,
        NVE_VIDEO_FRAME_MAX_PLANES, NVE_VIDEO_FRAME_VERSION,
    };

    #[test]
    fn vk_ycbcr_memory_and_extension_helpers_work() {
        let make = |cs: FrameColorSpace, range: FrameColorRange| ExternalFrame {
            version: NVE_VIDEO_FRAME_VERSION, plane_count: 2,
            pixel_format: FramePixelFormat::Nv12 as u8, color_space: cs as u8,
            transfer: FrameTransfer::Srgb as u8, color_range: range as u8, flags: 0, _pad0: 0,
            width: 16, height: 16, rotation_deg: 0, _pad1: 0, source_id: 1, timestamp_ns: 0,
            frame_seq: 1, planes: [NveFramePlane::default(); NVE_VIDEO_FRAME_MAX_PLANES],
            backing_kind: FrameBackingKind::DmaBuf as u8, _pad2: [0; 3], raw_handle: 0,
            aux_handle: 0, lease_ctx: std::ptr::null_mut(), retain_fn: None, release_fn: None,
            map_cpu_fn: None, unmap_cpu_fn: None, _reserved_ptr: std::ptr::null_mut(),
        };
        assert_eq!(
            select_vk_ycbcr_model_and_range(&make(FrameColorSpace::Rec601, FrameColorRange::Video)),
            (vk::SamplerYcbcrModelConversion::YCBCR_601, vk::SamplerYcbcrRange::ITU_NARROW)
        );
        assert_eq!(
            select_vk_ycbcr_model_and_range(&make(FrameColorSpace::Rec709, FrameColorRange::Full)),
            (vk::SamplerYcbcrModelConversion::YCBCR_709, vk::SamplerYcbcrRange::ITU_FULL)
        );
        assert_eq!(
            select_vk_ycbcr_model_and_range(&make(FrameColorSpace::Bt2020, FrameColorRange::Video)),
            (vk::SamplerYcbcrModelConversion::YCBCR_2020, vk::SamplerYcbcrRange::ITU_NARROW)
        );

        let mut props = ash_vk::PhysicalDeviceMemoryProperties { memory_type_count: 3, ..Default::default() };
        props.memory_types[0].property_flags = ash_vk::MemoryPropertyFlags::HOST_VISIBLE;
        props.memory_types[1].property_flags = ash_vk::MemoryPropertyFlags::DEVICE_LOCAL;
        props.memory_types[2].property_flags = ash_vk::MemoryPropertyFlags::HOST_COHERENT;
        assert_eq!(select_memory_type_index(&props, 0), None);
        assert_eq!(select_memory_type_index(&props, 0b111), Some(1));
        assert_eq!(select_memory_type_index(&props, 0b101), Some(0));

        let (exts, caps) = probe_external_device_extensions(&[]);
        assert!(exts.is_empty());
        assert_eq!(caps, VulkanExternalCaps::default());
    }
}
