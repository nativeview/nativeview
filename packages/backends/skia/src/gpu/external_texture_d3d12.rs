//! Zero-copy Windows Direct3D 12 external-texture import (`FrameBackingKind::D3d11SharedHandle`)
//! via per-lease `ID3D12Device::OpenSharedHandle`, strict `D3D12_RESOURCE_DESC` validation,
//! optional shared `ID3D12Fence` queue wait, and `backend_textures::make_d3d` ->
//! `borrow_texture_from`.
//!
//! Never caches opened resources/fences across leases keyed by raw Win32 `HANDLE`: Windows
//! immediately recycles NT handle values after `CloseHandle`, so cross-lease caching would alias
//! unrelated textures or deadlock `ID3D12CommandQueue::Wait` on a recycled fence handle.
//!
//! Lifetime & drop order (`[INV:gpu-context-loss-drop-order]`):
//! 1. `skia_safe::Image` drops first (releasing Skia's internal COM ref on `ID3D12Resource`).
//! 2. [`D3d12TextureHandles`] drops next (releasing our `ID3D12Resource` + optional `ID3D12Fence`).
//! 3. `ExternalFrameLease` drops last (releasing the producer's D3D11/MF shared texture handle).

use std::ffi::c_void;

use nve_resources::external_frame::{ExternalFrameLease, FrameBackingKind, FramePixelFormat};
use skia_safe::gpu::{self, d3d, DirectContext, Protected, SurfaceOrigin};
use skia_safe::{AlphaType, ColorType, Image};
use windows::core::Interface;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::{
    ID3D12CommandQueue, ID3D12Device, ID3D12Fence, ID3D12Resource,
    D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE,
    D3D12_RESOURCE_STATE_COMMON,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_STANDARD_MULTISAMPLE_QUALITY_PATTERN,
};

use super::external_texture::select_frame_color_space;

/// Cloned COM `ID3D12Device` + `ID3D12CommandQueue` handles shared between `D3D12NativeSwapchain`
/// and [`super::external_texture::ExternalTextureCache`].
#[doc(hidden)]
#[derive(Clone)]
pub struct D3d12DeviceHandle {
    pub(crate) device: ID3D12Device,
    pub(crate) queue: ID3D12CommandQueue,
}

impl D3d12DeviceHandle {
    #[inline]
    pub(crate) fn raw_device_ptr(&self) -> usize {
        self.device.as_raw() as usize
    }
}

/// Retains per-lease opened `ID3D12Resource` (and any waited shared `ID3D12Fence`) strictly until
/// Skia's `Image` drops and the GPU fence ticket completes.
pub(crate) struct D3d12TextureHandles {
    _resource: ID3D12Resource,
    _shared_fence: Option<ID3D12Fence>,
}

const _: () = {
    fn assert_send<T: Send>() {}
    let _ = assert_send::<D3d12TextureHandles>;
};

#[inline]
fn dxgi_format_compatible(actual: DXGI_FORMAT, expected: DXGI_FORMAT) -> bool {
    if actual == expected {
        return true;
    }
    match expected {
        DXGI_FORMAT_B8G8R8A8_UNORM => {
            actual == DXGI_FORMAT_B8G8R8A8_TYPELESS || actual == DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
        }
        DXGI_FORMAT_R8G8B8A8_UNORM => {
            actual == DXGI_FORMAT_R8G8B8A8_TYPELESS || actual == DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
        }
        _ => false,
    }
}

/// Imports a `D3d11SharedHandle`-backed [`ExternalFrameLease`] (`Bgra8` / `Rgba8`) zero-copy into
/// Skia Ganesh Direct3D 12.
///
/// ### Shared producer fence wait contract (`aux_handle != 0`)
/// When `frame.aux_handle != 0`, `aux_handle` MUST be a live shared NT `HANDLE` to a producer
/// `ID3D12Fence` that the producer signals to the exact non-zero monotonic value `frame.frame_seq`
/// upon completing writes to `frame.raw_handle`. `frame.frame_seq == 0` is explicitly rejected
/// (falling back to CPU) because `0` is the initial unsignaled fence state and cannot represent a
/// completed producer write — never synthesize `frame_seq.max(1)`.
pub(crate) fn import_d3d12_frame(
    device_handle: &D3d12DeviceHandle,
    dc: &mut DirectContext,
    lease: &ExternalFrameLease,
) -> Option<(Image, D3d12TextureHandles)> {
    let frame = lease.frame();
    if frame.raw_handle == 0 || frame.width == 0 || frame.height == 0 {
        return None;
    }
    if frame.backing_kind_enum()? != FrameBackingKind::D3d11SharedHandle {
        return None;
    }
    let (dxgi_fmt, color_type) = match frame.pixel_format_enum()? {
        FramePixelFormat::Bgra8 => (DXGI_FORMAT_B8G8R8A8_UNORM, ColorType::BGRA8888),
        FramePixelFormat::Rgba8 => (DXGI_FORMAT_R8G8B8A8_UNORM, ColorType::RGBA8888),
        _ => return None,
    };
    let (w_i32, h_i32) = (i32::try_from(frame.width).ok()?, i32::try_from(frame.height).ok()?);

    // Reject invalid fence wait value before opening any kernel handles.
    if frame.aux_handle != 0 && frame.frame_seq == 0 {
        return None;
    }

    let mut opened_res: Option<ID3D12Resource> = None;
    // SAFETY: `frame.raw_handle` is a live NT shared handle retained by `lease` during import.
    unsafe {
        device_handle.device.OpenSharedHandle(
            HANDLE(frame.raw_handle as usize as *mut c_void),
            &mut opened_res,
        )
    }
    .ok()?;
    let resource = opened_res?;

    // SAFETY: `resource` is a valid live `ID3D12Resource` opened on `device_handle.device`.
    let desc = unsafe { resource.GetDesc() };
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.Width != u64::from(frame.width)
        || desc.Height != frame.height
        || desc.DepthOrArraySize != 1
        || desc.SampleDesc.Count != 1
        || desc.MipLevels < 1
        || (desc.Flags & D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE).0 != 0
        || !dxgi_format_compatible(desc.Format, dxgi_fmt)
    {
        return None;
    }

    let tex_info = d3d::TextureResourceInfo {
        resource: resource.clone(),
        alloc: None,
        resource_state: D3D12_RESOURCE_STATE_COMMON,
        format: dxgi_fmt,
        sample_count: 1,
        level_count: u32::from(desc.MipLevels),
        sample_quality_pattern: DXGI_STANDARD_MULTISAMPLE_QUALITY_PATTERN,
        protected: Protected::No,
    };
    let backend_tex = gpu::backend_textures::make_d3d((w_i32, h_i32), &tex_info, "nve_ext_d3d12");
    let img = gpu::images::borrow_texture_from(
        dc,
        &backend_tex,
        SurfaceOrigin::TopLeft,
        color_type,
        AlphaType::Premul,
        select_frame_color_space(frame),
    )?;

    // Open and enqueue the producer fence wait strictly AFTER `borrow_texture_from` succeeds so a
    // failed Skia wrap never stalls the command queue on an unused fence.
    let shared_fence = if frame.aux_handle != 0 {
        let mut opened_fence: Option<ID3D12Fence> = None;
        // SAFETY: `frame.aux_handle` is a live shared NT fence handle retained by `lease`.
        unsafe {
            device_handle.device.OpenSharedHandle(
                HANDLE(frame.aux_handle as usize as *mut c_void),
                &mut opened_fence,
            )
        }
        .ok()?;
        let fence = opened_fence?;
        // SAFETY: `queue` and `fence` belong to `device_handle.device`; GPU waits for `frame_seq`.
        unsafe { device_handle.queue.Wait(&fence, frame.frame_seq) }.ok()?;
        Some(fence)
    } else {
        None
    };

    Some((
        img,
        D3d12TextureHandles {
            _resource: resource,
            _shared_fence: shared_fence,
        },
    ))
}
