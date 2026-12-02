//! Zero-copy Windows Direct3D 12 external-texture import (`FrameBackingKind::D3d11SharedHandle`)
//! via `ID3D12Device::OpenSharedHandle`, bounded handle caching, optional shared `ID3D12Fence`
//! queue wait, and `skia_safe::gpu::backend_textures::make_d3d` -> `borrow_texture_from`.
//!
//! Lifetime & drop order (`[INV:gpu-context-loss-drop-order]`):
//! 1. `skia_safe::Image` drops first (releasing Skia's internal COM ref on `ID3D12Resource`).
//! 2. [`D3d12TextureHandles`] drops next (releasing our `ID3D12Resource` + optional `ID3D12Fence`).
//! 3. `ExternalFrameLease` drops last (releasing the producer's D3D11/MF shared texture handle).
//! 4. [`D3d12ExternalTextureCache::evict_all`] drops every cached `ID3D12Resource` & `ID3D12Fence`
//!    strictly BEFORE `DirectContext::abandon()` or swapchain teardown.

use std::ffi::c_void;

use nve_resources::external_frame::{ExternalFrameLease, FrameBackingKind, FramePixelFormat};
use skia_safe::gpu::{self, d3d, DirectContext, Protected, SurfaceOrigin};
use skia_safe::{AlphaType, ColorType, Image};
use windows::core::Interface;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::{
    ID3D12CommandQueue, ID3D12Device, ID3D12Fence, ID3D12Resource,
    D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_STATE_COMMON,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_STANDARD_MULTISAMPLE_QUALITY_PATTERN,
};

const MAX_OPEN_SHARED_HANDLES: usize = 32;
const MAX_OPEN_SHARED_FENCES: usize = 8;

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

/// Retains opened `ID3D12Resource` (and any waited shared `ID3D12Fence`) until Skia's `Image`
/// drops and the GPU fence ticket completes.
pub(crate) struct D3d12TextureHandles {
    _resource: ID3D12Resource,
    _shared_fence: Option<ID3D12Fence>,
}

const _: () = {
    fn assert_send<T: Send>() {}
    let _ = assert_send::<D3d12TextureHandles>;
};

struct OpenedSharedResource {
    raw_handle: u64,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    last_use_seq: u64,
    resource: ID3D12Resource,
}

struct OpenedSharedFence {
    aux_handle: u64,
    last_use_seq: u64,
    fence: ID3D12Fence,
}

/// Per-presenter bounded cache of opened D3D12 shared handles and shared fences.
pub(crate) struct D3d12ExternalTextureCache {
    // Drop order: opened resources & fences drop strictly BEFORE `queue` and `device`.
    resources: Vec<OpenedSharedResource>,
    fences: Vec<OpenedSharedFence>,
    use_seq: u64,
    context_tag: u32,
    device_ptr: usize,
    queue: ID3D12CommandQueue,
    device: ID3D12Device,
}

impl D3d12ExternalTextureCache {
    pub(crate) fn new(context_tag: u32, handle: D3d12DeviceHandle) -> Option<Self> {
        let device_ptr = handle.raw_device_ptr();
        if device_ptr == 0 {
            return None;
        }
        Some(Self {
            resources: Vec::new(),
            fences: Vec::new(),
            use_seq: 0,
            context_tag,
            device_ptr,
            queue: handle.queue,
            device: handle.device,
        })
    }

    #[inline]
    pub(crate) fn matches(&self, context_tag: u32, handle: &D3d12DeviceHandle) -> bool {
        self.context_tag == context_tag && self.device_ptr == handle.raw_device_ptr()
    }

    /// Drops every cached opened `ID3D12Resource` and `ID3D12Fence` immediately.
    pub(crate) fn evict_all(&mut self) {
        self.resources.clear();
        self.fences.clear();
    }

    fn open_or_get_resource(
        &mut self,
        raw_handle: u64,
        width: u32,
        height: u32,
        expected_fmt: DXGI_FORMAT,
    ) -> Option<ID3D12Resource> {
        self.use_seq = self.use_seq.saturating_add(1);
        let seq = self.use_seq;
        if let Some(pos) = self.resources.iter().position(|e| e.raw_handle == raw_handle) {
            let e = &mut self.resources[pos];
            if e.width == width && e.height == height && e.format == expected_fmt {
                e.last_use_seq = seq;
                return Some(e.resource.clone());
            }
            self.resources.swap_remove(pos);
        }

        let mut opened: Option<ID3D12Resource> = None;
        // SAFETY: `raw_handle` is a live NT shared handle owned by `lease` for the duration of import.
        unsafe {
            self.device
                .OpenSharedHandle(HANDLE(raw_handle as usize as *mut c_void), &mut opened)
        }
        .ok()?;
        let resource = opened?;
        // SAFETY: `resource` is a valid live `ID3D12Resource` opened on `self.device`.
        let desc = unsafe { resource.GetDesc() };
        if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
            || desc.Width != u64::from(width)
            || desc.Height != height
            || !dxgi_format_compatible(desc.Format, expected_fmt)
        {
            return None;
        }
        if self.resources.len() >= MAX_OPEN_SHARED_HANDLES
            && let Some((oldest, _)) = self.resources.iter().enumerate().min_by_key(|(_, e)| e.last_use_seq)
        {
            self.resources.swap_remove(oldest);
        }
        self.resources.push(OpenedSharedResource {
            raw_handle,
            width,
            height,
            format: expected_fmt,
            last_use_seq: seq,
            resource: resource.clone(),
        });
        Some(resource)
    }

    fn open_or_get_fence(&mut self, aux_handle: u64) -> Option<ID3D12Fence> {
        self.use_seq = self.use_seq.saturating_add(1);
        let seq = self.use_seq;
        if let Some(hit) = self.fences.iter_mut().find(|e| e.aux_handle == aux_handle) {
            hit.last_use_seq = seq;
            return Some(hit.fence.clone());
        }
        let mut opened: Option<ID3D12Fence> = None;
        // SAFETY: `aux_handle` is a live shared NT fence handle provided by the frame producer.
        unsafe {
            self.device
                .OpenSharedHandle(HANDLE(aux_handle as usize as *mut c_void), &mut opened)
        }
        .ok()?;
        let fence = opened?;
        if self.fences.len() >= MAX_OPEN_SHARED_FENCES
            && let Some((oldest, _)) = self.fences.iter().enumerate().min_by_key(|(_, e)| e.last_use_seq)
        {
            self.fences.swap_remove(oldest);
        }
        self.fences.push(OpenedSharedFence {
            aux_handle,
            last_use_seq: seq,
            fence: fence.clone(),
        });
        Some(fence)
    }
}

impl Drop for D3d12ExternalTextureCache {
    fn drop(&mut self) {
        self.evict_all();
    }
}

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
/// Skia Ganesh Direct3D 12, waiting on an optional shared fence (`aux_handle != 0`) before Skia
/// samples the texture.
pub(crate) fn import_d3d12_frame(
    cache: &mut D3d12ExternalTextureCache,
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
    let resource = cache.open_or_get_resource(frame.raw_handle, frame.width, frame.height, dxgi_fmt)?;

    let shared_fence = if frame.aux_handle != 0 {
        let fence = cache.open_or_get_fence(frame.aux_handle)?;
        let wait_val = frame.frame_seq.max(1);
        // SAFETY: `cache.queue` and `fence` belong to `cache.device`; GPU waits before sampling.
        unsafe { cache.queue.Wait(&fence, wait_val) }.ok()?;
        Some(fence)
    } else {
        None
    };

    let tex_info = d3d::TextureResourceInfo {
        resource: resource.clone(),
        alloc: None,
        resource_state: D3D12_RESOURCE_STATE_COMMON,
        format: dxgi_fmt,
        sample_count: 1,
        level_count: 1,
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
        None,
    )?;
    Some((
        img,
        D3d12TextureHandles {
            _resource: resource,
            _shared_fence: shared_fence,
        },
    ))
}
