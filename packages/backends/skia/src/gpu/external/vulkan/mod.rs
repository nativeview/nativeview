//! Zero-copy Vulkan external-texture import (`DmaBuf` on Unix/Linux and `AndroidHardwareBuffer`
//! on Android) plus optional external-memory / YCbCr extension probing shared with `vulkan/setup`.
//!
//! Lifetime & drop order (`[INV:gpu-context-loss-drop-order]`):
//! 1. `skia_safe::Image` drops first (releasing Skia's `GrBackendTexture` / `GrVkImageInfo`).
//! 2. [`VulkanTextureHandles`] drops next (`vkDestroyImage` strictly BEFORE `vkFreeMemory`).
//! 3. `ExternalFrameLease` drops last (releasing the producer's DMA-BUF / `AHardwareBuffer`).

#[cfg(target_os = "android")]
mod ahb;
#[cfg(unix)]
mod dmabuf;

use std::ffi::CStr;
use std::sync::Arc;

use ash::vk as ash_vk;
#[cfg(any(unix, target_os = "android"))]
use ash::vk::Handle as AshHandle;
use nativeview_resources::external_frame::{
    ExternalFrame, ExternalFrameLease, FrameBackingKind, FrameColorRange, FrameColorSpace,
};
#[cfg(any(unix, target_os = "android"))]
use skia_safe::gpu::{self, Protected, SurfaceOrigin};
use skia_safe::gpu::{vk, DirectContext};
use skia_safe::Image;
#[cfg(any(unix, target_os = "android"))]
use skia_safe::{AlphaType, ColorType};

#[cfg(any(unix, target_os = "android"))]
use super::resolve_frame_color_space;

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

/// Non-owning Vulkan handles + cached extension function tables cloned from
/// [`super::vulkan::VulkanNativeSwapchain`] for external-texture import.
/// `VulkanDeviceOwner` always outlives `ExternalTextureCache` and retired batches.
#[doc(hidden)]
#[derive(Clone)]
pub struct VulkanExternalContext {
    pub(crate) instance: Arc<ash::Instance>,
    pub(crate) physical_device: ash_vk::PhysicalDevice,
    pub(crate) device: Arc<ash::Device>,
    pub(crate) caps: VulkanExternalCaps,
    #[cfg(unix)]
    pub(crate) fd_loader: Option<Arc<ash::khr::external_memory_fd::Device>>,
    #[cfg(target_os = "android")]
    pub(crate) ahb_loader: Option<Arc<ash::android::external_memory_android_hardware_buffer::Device>>,
}

impl VulkanExternalContext {
    pub(crate) fn new(
        instance: Arc<ash::Instance>,
        physical_device: ash_vk::PhysicalDevice,
        device: Arc<ash::Device>,
        caps: VulkanExternalCaps,
    ) -> Self {
        #[cfg(unix)]
        let fd_loader = (caps.external_memory_fd && caps.external_memory_dma_buf)
            .then(|| Arc::new(ash::khr::external_memory_fd::Device::new(&instance, &device)));
        #[cfg(target_os = "android")]
        let ahb_loader = caps.android_hardware_buffer.then(|| {
            Arc::new(ash::android::external_memory_android_hardware_buffer::Device::new(
                &instance, &device,
            ))
        });
        Self {
            instance,
            physical_device,
            device,
            caps,
            #[cfg(unix)]
            fd_loader,
            #[cfg(target_os = "android")]
            ahb_loader,
        }
    }
}

/// Owns an imported `VkImage` + `VkDeviceMemory`, destroying image before freeing memory on drop.
pub(crate) struct VulkanTextureHandles {
    pub(super) device: Arc<ash::Device>,
    pub(super) image: ash_vk::Image,
    pub(super) memory: ash_vk::DeviceMemory,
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

/// Probes optional external-memory & YCbCr device extensions advertised by the physical device,
/// enforcing Vulkan 1.1+ API version and Vulkan extension dependencies
/// (`VK_EXT_external_memory_dma_buf` requires `VK_KHR_external_memory_fd`,
/// `VK_EXT_image_drm_format_modifier` requires `VK_KHR_image_format_list`,
/// `VK_ANDROID_external_memory_android_hardware_buffer` requires `VK_EXT_queue_family_foreign`).
pub(crate) fn probe_external_device_extensions(
    api_version: u32,
    available: &[ash_vk::ExtensionProperties],
) -> (Vec<&'static CStr>, VulkanExternalCaps) {
    probe_external_device_extensions_for_target(
        api_version,
        available,
        cfg!(target_os = "linux"),
        cfg!(target_os = "android"),
    )
}

pub(crate) fn probe_external_device_extensions_for_target(
    api_version: u32,
    available: &[ash_vk::ExtensionProperties],
    enable_linux: bool,
    enable_android: bool,
) -> (Vec<&'static CStr>, VulkanExternalCaps) {
    if api_version < ash_vk::API_VERSION_1_1 {
        return (Vec::new(), VulkanExternalCaps::default());
    }
    let has = |target: &CStr| -> bool {
        available.iter().any(|p| {
            // SAFETY: Vulkan guarantees `extension_name` is a NUL-terminated C string.
            unsafe { CStr::from_ptr(p.extension_name.as_ptr()) == target }
        })
    };
    let mut enabled = Vec::new();
    let mut caps = VulkanExternalCaps::default();

    if (enable_linux || enable_android) && has(ash::ext::queue_family_foreign::NAME) {
        enabled.push(ash::ext::queue_family_foreign::NAME);
        caps.queue_family_foreign = true;
    }
    if enable_linux {
        if has(ash::khr::external_memory_fd::NAME) {
            enabled.push(ash::khr::external_memory_fd::NAME);
            caps.external_memory_fd = true;
            if has(ash::ext::external_memory_dma_buf::NAME) {
                enabled.push(ash::ext::external_memory_dma_buf::NAME);
                caps.external_memory_dma_buf = true;
            }
        }
        if has(ash::khr::image_format_list::NAME) {
            enabled.push(ash::khr::image_format_list::NAME);
            caps.image_format_list = true;
            if has(ash::ext::image_drm_format_modifier::NAME) {
                enabled.push(ash::ext::image_drm_format_modifier::NAME);
                caps.image_drm_format_modifier = true;
            }
        }
    }
    if enable_android
        && caps.queue_family_foreign
        && has(ash::android::external_memory_android_hardware_buffer::NAME)
    {
        enabled.push(ash::android::external_memory_android_hardware_buffer::NAME);
        caps.android_hardware_buffer = true;
    }

    (enabled, caps)
}

/// Queries whether the physical device supports Vulkan 1.1 `samplerYcbcrConversion`.
/// Guards against calling Vulkan 1.1 core `vkGetPhysicalDeviceFeatures2` on Vulkan 1.0 ICDs.
pub(crate) fn query_sampler_ycbcr_conversion(
    instance: &ash::Instance,
    physical_device: ash_vk::PhysicalDevice,
    api_version: u32,
) -> bool {
    if api_version < ash_vk::API_VERSION_1_1 {
        return false;
    }
    let mut ycbcr = ash_vk::PhysicalDeviceSamplerYcbcrConversionFeatures::default();
    let mut features2 = ash_vk::PhysicalDeviceFeatures2::default().push_next(&mut ycbcr);
    // SAFETY: `api_version >= VK_API_VERSION_1_1`; `ycbcr` outlives the call.
    unsafe { instance.get_physical_device_features2(physical_device, &mut features2) };
    ycbcr.sampler_ycbcr_conversion == ash_vk::TRUE
}

#[inline]
pub(crate) fn resolve_vk_ycbcr_model_and_range(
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
pub(crate) fn find_memory_type_index(
    props: &ash_vk::PhysicalDeviceMemoryProperties,
    type_bits: u32,
) -> Option<u32> {
    let count = (props.memory_type_count as usize).min(props.memory_types.len());
    let mut fallback = None;
    for (idx, memory_type) in props.memory_types[..count].iter().enumerate() {
        if (type_bits & (1u32 << idx)) == 0 {
            continue;
        }
        if memory_type
            .property_flags
            .contains(ash_vk::MemoryPropertyFlags::DEVICE_LOCAL)
        {
            return Some(idx as u32);
        }
        fallback.get_or_insert(idx as u32);
    }
    fallback
}

#[cfg(any(unix, target_os = "android"))]
pub(super) fn identity_components() -> vk::ComponentMapping {
    let id = vk::ComponentSwizzle::VK_COMPONENT_SWIZZLE_IDENTITY;
    vk::ComponentMapping { r: id, g: id, b: id, a: id }
}

/// Shared Skia Ganesh `VkImage` borrow helper for DMA-BUF and AHardwareBuffer importers.
///
/// Passes `vk::ImageLayout::GENERAL` (never `UNDEFINED`) so Skia's foreign-queue acquire barrier
/// preserves producer-written pixels and GPU compression metadata (DCC/CCS/AFBC/UBWC).
#[cfg(any(unix, target_os = "android"))]
#[allow(clippy::too_many_arguments)]
pub(super) fn borrow_vk_external_texture(
    ctx: &VulkanExternalContext, dc: &mut DirectContext, frame: &ExternalFrame,
    vk_image: ash_vk::Image, dims: (i32, i32), sk_tiling: vk::ImageTiling, sk_fmt: vk::Format,
    color_type: ColorType, alpha_type: AlphaType, ycbcr: Option<vk::YcbcrConversionInfo>, label: &str,
) -> Option<Image> {
    let qf = if ctx.caps.queue_family_foreign { ash_vk::QUEUE_FAMILY_FOREIGN_EXT } else { ash_vk::QUEUE_FAMILY_EXTERNAL };
    // SAFETY: `vk_image` stays alive in `VulkanTextureHandles` strictly longer than Skia's `Image`.
    let mut sk_img_info = unsafe {
        vk::ImageInfo::new(
            vk_image.as_raw() as _, vk::Alloc::default(), sk_tiling, vk::ImageLayout::GENERAL,
            sk_fmt, 1, qf, ycbcr, Protected::No, vk::SharingMode::EXCLUSIVE,
        )
    };
    sk_img_info.image_usage_flags = ash_vk::ImageUsageFlags::SAMPLED.as_raw();
    // SAFETY: `sk_img_info` describes the valid bound `vk_image`.
    let backend_tex = unsafe { gpu::backend_textures::make_vk(dims, &sk_img_info, label) };
    gpu::images::borrow_texture_from(dc, &backend_tex, SurfaceOrigin::TopLeft, color_type, alpha_type, resolve_frame_color_space(frame))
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
        FrameBackingKind::DmaBuf => dmabuf::import_dmabuf_frame(ctx, dc, frame),
        #[cfg(target_os = "android")]
        FrameBackingKind::AndroidHardwareBuffer => ahb::import_ahb_frame(ctx, dc, frame),
        _ => {
            let _ = (ctx, dc);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_resources::external_frame::{
        FrameColorRange, FrameColorSpace, FramePixelFormat, FrameTransfer, NvFramePlane,
        NV_VIDEO_FRAME_MAX_PLANES, NV_VIDEO_FRAME_VERSION,
    };

    fn make_ext_prop(name: &CStr) -> ash_vk::ExtensionProperties {
        let mut p = ash_vk::ExtensionProperties::default();
        for (dst, &src) in p.extension_name.iter_mut().zip(name.to_bytes_with_nul()) {
            *dst = src as i8;
        }
        p
    }

    #[test]
    fn vk_ycbcr_memory_and_extension_dependency_gates_work() {
        let make = |cs: FrameColorSpace, range: FrameColorRange| ExternalFrame {
            version: NV_VIDEO_FRAME_VERSION, plane_count: 2,
            pixel_format: FramePixelFormat::Nv12 as u8, color_space: cs as u8,
            transfer: FrameTransfer::Srgb as u8, color_range: range as u8, flags: 0, _pad0: 0,
            width: 16, height: 16, rotation_deg: 0, _pad1: 0, source_id: 1, timestamp_ns: 0,
            frame_seq: 1, planes: [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES],
            backing_kind: FrameBackingKind::DmaBuf as u8, _pad2: [0; 3], raw_handle: 0,
            aux_handle: 0, lease_ctx: std::ptr::null_mut(), retain_fn: None, release_fn: None,
            map_cpu_fn: None, unmap_cpu_fn: None, _reserved_ptr: std::ptr::null_mut(),
        };
        assert_eq!(
            resolve_vk_ycbcr_model_and_range(&make(FrameColorSpace::Rec601, FrameColorRange::Video)),
            (vk::SamplerYcbcrModelConversion::YCBCR_601, vk::SamplerYcbcrRange::ITU_NARROW)
        );
        assert_eq!(
            resolve_vk_ycbcr_model_and_range(&make(FrameColorSpace::Rec709, FrameColorRange::Full)),
            (vk::SamplerYcbcrModelConversion::YCBCR_709, vk::SamplerYcbcrRange::ITU_FULL)
        );
        assert_eq!(
            resolve_vk_ycbcr_model_and_range(&make(FrameColorSpace::Bt2020, FrameColorRange::Video)),
            (vk::SamplerYcbcrModelConversion::YCBCR_2020, vk::SamplerYcbcrRange::ITU_NARROW)
        );

        let mut props = ash_vk::PhysicalDeviceMemoryProperties { memory_type_count: 3, ..Default::default() };
        props.memory_types[0].property_flags = ash_vk::MemoryPropertyFlags::HOST_VISIBLE;
        props.memory_types[1].property_flags = ash_vk::MemoryPropertyFlags::DEVICE_LOCAL;
        props.memory_types[2].property_flags = ash_vk::MemoryPropertyFlags::HOST_COHERENT;
        assert_eq!(find_memory_type_index(&props, 0), None);
        assert_eq!(find_memory_type_index(&props, 0b111), Some(1));
        assert_eq!(find_memory_type_index(&props, 0b101), Some(0));

        // 1. Empty extensions or Vulkan 1.0 ICD -> all disabled.
        let (exts, caps) = probe_external_device_extensions_for_target(ash_vk::API_VERSION_1_1, &[], true, true);
        assert!(exts.is_empty());
        assert_eq!(caps, VulkanExternalCaps::default());

        // 2. Linux dependency gates: missing `external_memory_fd` blocks `external_memory_dma_buf`;
        //    missing `image_format_list` blocks `image_drm_format_modifier`.
        let missing_deps = [
            make_ext_prop(ash::ext::external_memory_dma_buf::NAME),
            make_ext_prop(ash::ext::image_drm_format_modifier::NAME),
        ];
        let (exts, caps) = probe_external_device_extensions_for_target(ash_vk::API_VERSION_1_1, &missing_deps, true, false);
        assert!(exts.is_empty());
        assert!(!caps.external_memory_dma_buf && !caps.image_drm_format_modifier);

        // 3. Linux with all dependencies present enables all Linux external-memory extensions on 1.1+,
        //    and stays completely disabled on Vulkan 1.0 ICDs.
        let all_linux = [
            make_ext_prop(ash::khr::external_memory_fd::NAME),
            make_ext_prop(ash::ext::external_memory_dma_buf::NAME),
            make_ext_prop(ash::khr::image_format_list::NAME),
            make_ext_prop(ash::ext::image_drm_format_modifier::NAME),
            make_ext_prop(ash::ext::queue_family_foreign::NAME),
        ];
        let (v10_exts, v10_caps) = probe_external_device_extensions_for_target(ash_vk::API_VERSION_1_0, &all_linux, true, true);
        assert!(v10_exts.is_empty() && v10_caps == VulkanExternalCaps::default());
        let (exts, caps) = probe_external_device_extensions_for_target(ash_vk::API_VERSION_1_1, &all_linux, true, false);
        assert_eq!(exts.len(), 5);
        assert!(caps.external_memory_fd && caps.external_memory_dma_buf);
        assert!(caps.image_format_list && caps.image_drm_format_modifier && caps.queue_family_foreign);

        // 4. Android dependency gate: AHB requires `VK_EXT_queue_family_foreign`.
        let ahb_only = [make_ext_prop(ash::android::external_memory_android_hardware_buffer::NAME)];
        let (exts, caps) = probe_external_device_extensions_for_target(ash_vk::API_VERSION_1_1, &ahb_only, false, true);
        assert!(exts.is_empty() && !caps.android_hardware_buffer);

        let ahb_with_foreign = [
            make_ext_prop(ash::ext::queue_family_foreign::NAME),
            make_ext_prop(ash::android::external_memory_android_hardware_buffer::NAME),
        ];
        let (exts, caps) = probe_external_device_extensions_for_target(ash_vk::API_VERSION_1_1, &ahb_with_foreign, false, true);
        assert_eq!(exts.len(), 2);
        assert!(caps.queue_family_foreign && caps.android_hardware_buffer);
    }

    #[cfg(unix)]
    #[test]
    fn vk_chroma_location_and_owned_fd_guard_work() {
        assert_eq!(
            dmabuf::pick_vk_chroma_offset(ash_vk::FormatFeatureFlags::COSITED_CHROMA_SAMPLES),
            Some(vk::ChromaLocation::COSITED_EVEN)
        );
        assert_eq!(
            dmabuf::pick_vk_chroma_offset(ash_vk::FormatFeatureFlags::MIDPOINT_CHROMA_SAMPLES),
            Some(vk::ChromaLocation::MIDPOINT)
        );
        assert_eq!(
            dmabuf::pick_vk_chroma_offset(
                ash_vk::FormatFeatureFlags::COSITED_CHROMA_SAMPLES
                    | ash_vk::FormatFeatureFlags::MIDPOINT_CHROMA_SAMPLES
            ),
            Some(vk::ChromaLocation::COSITED_EVEN)
        );
        assert_eq!(dmabuf::pick_vk_chroma_offset(ash_vk::FormatFeatureFlags::SAMPLED_IMAGE), None);

        // OwnedFdGuard: rejects negative fds, dup+drop closes only the dup'd fd, take transfers.
        assert!(dmabuf::OwnedFdGuard::duplicate(-1).is_none());
        unsafe extern "C" {
            fn pipe(fds: *mut i32) -> i32;
            fn close(fd: i32) -> i32;
        }
        let mut fds = [-1i32; 2];
        // SAFETY: `fds` is a valid 2-element stack array.
        assert_eq!(unsafe { pipe(fds.as_mut_ptr()) }, 0);
        let orig = fds[0];
        let dup1 = dmabuf::OwnedFdGuard::duplicate(orig).expect("dup pipe read end");
        let dup1_raw = dup1.raw();
        assert_ne!(dup1_raw, orig);
        drop(dup1);
        // SAFETY: `dup1_raw` was already closed by `drop(dup1)`; POSIX `close` returns -1 (EBADF).
        assert_eq!(unsafe { close(dup1_raw) }, -1);
        let dup2 = dmabuf::OwnedFdGuard::duplicate(orig).expect("orig still valid after dup1 drop");
        let transferred = dup2.take();
        // SAFETY: `transferred`, `fds[0]`, and `fds[1]` are live owned pipe descriptors.
        assert_eq!(unsafe { close(transferred) }, 0);
        // SAFETY: closing original pipe read end.
        assert_eq!(unsafe { close(fds[0]) }, 0);
        // SAFETY: closing original pipe write end.
        assert_eq!(unsafe { close(fds[1]) }, 0);
    }
}
