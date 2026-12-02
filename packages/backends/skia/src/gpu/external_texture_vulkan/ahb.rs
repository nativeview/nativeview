//! Android `AHardwareBuffer` zero-copy Vulkan external-texture importer
//! (`VK_ANDROID_external_memory_android_hardware_buffer`).

use std::sync::Arc;

use ash::vk as ash_vk;
use nve_resources::external_frame::ExternalFrame;
use skia_safe::gpu::{vk, DirectContext};
use skia_safe::{AlphaType, ColorType, Image};

use super::{
    borrow_vk_image_texture, identity_components, select_memory_type_index, VulkanExternalContext,
    VulkanTextureHandles,
};

fn map_ash_ycbcr_model(m: ash_vk::SamplerYcbcrModelConversion) -> vk::SamplerYcbcrModelConversion {
    match m {
        ash_vk::SamplerYcbcrModelConversion::YCBCR_709 => vk::SamplerYcbcrModelConversion::YCBCR_709,
        ash_vk::SamplerYcbcrModelConversion::YCBCR_2020 => {
            vk::SamplerYcbcrModelConversion::YCBCR_2020
        }
        ash_vk::SamplerYcbcrModelConversion::YCBCR_601 => vk::SamplerYcbcrModelConversion::YCBCR_601,
        ash_vk::SamplerYcbcrModelConversion::YCBCR_IDENTITY => {
            vk::SamplerYcbcrModelConversion::YCBCR_IDENTITY
        }
        _ => vk::SamplerYcbcrModelConversion::RGB_IDENTITY,
    }
}

fn map_ash_chroma_loc(loc: ash_vk::ChromaLocation) -> vk::ChromaLocation {
    if loc == ash_vk::ChromaLocation::MIDPOINT {
        vk::ChromaLocation::MIDPOINT
    } else {
        vk::ChromaLocation::COSITED_EVEN
    }
}

pub(super) fn import_ahb_frame(
    ctx: &VulkanExternalContext,
    dc: &mut DirectContext,
    frame: &ExternalFrame,
) -> Option<(Image, VulkanTextureHandles)> {
    if !ctx.caps.android_hardware_buffer {
        return None;
    }
    let ahb_loader = ctx.ahb_loader.as_ref()?;
    let ahb_ptr = frame.raw_handle as usize as *const ash_vk::AHardwareBuffer;
    if ahb_ptr.is_null() {
        return None;
    }
    let (w_i32, h_i32) = (i32::try_from(frame.width).ok()?, i32::try_from(frame.height).ok()?);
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

    let img = borrow_vk_image_texture(
        ctx, dc, vk_image, (w_i32, h_i32), vk::ImageTiling::OPTIMAL, sk_fmt, ct, at, ycbcr,
        "nve_ext_vk_ahb",
    )?;
    Some((img, handles))
}
