//! Zero-copy Windows D3D12/DXGI shared NT handle render target (`DxgiSharedTarget`) and 3-slot
//! (cap 4) [`DxgiSharedPool`] bridging `wgpu` (DX12) -> native D3D11/DirectComposition hosts via
//! [`ExternalFrameLease`] (`FrameBackingKind::D3d11SharedHandle`).

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{fence, AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::external_frame::{
    NvFramePlane, NV_FRAME_FLAG_GPU_BACKED, NV_VIDEO_FRAME_MAX_PLANES, NV_VIDEO_FRAME_VERSION,
};
use nativeview_resources::external_frame::{
    ExternalFrame, ExternalFrameLease, FrameBackingKind, FrameColorRange, FrameColorSpace,
    FramePixelFormat, FrameTransfer,
};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS, GENERIC_ALL, HANDLE,
};
use windows::Win32::Graphics::Direct3D12::{
    ID3D12Resource, D3D12_HEAP_FLAG_SHARED, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT,
    D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
    D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS, D3D12_RESOURCE_STATE_COMMON,
    D3D12_TEXTURE_LAYOUT_UNKNOWN,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::System::Threading::GetCurrentProcess;

use crate::pool::{RingAcquirePlan, SurfaceRingState};

struct OwnedWinHandle(HANDLE);

impl OwnedWinHandle {
    #[inline]
    fn raw_u64(&self) -> u64 {
        self.0 .0 as usize as u64
    }

    fn duplicate(&self) -> Option<HANDLE> {
        let mut dup = HANDLE::default();
        // SAFETY: `self.0` is a live NT shared handle; duplicating into the current process with
        // `DUPLICATE_SAME_ACCESS` yields an independent handle owned by the caller.
        let proc = unsafe { GetCurrentProcess() };
        unsafe { DuplicateHandle(proc, self.0, proc, &mut dup, 0, false, DUPLICATE_SAME_ACCESS) }
            .ok()?;
        if dup.is_invalid() {
            return None;
        }
        Some(dup)
    }
}

impl Drop for OwnedWinHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` is owned exclusively by this wrapper.
            let _ = unsafe { CloseHandle(self.0) };
            self.0 = HANDLE::default();
        }
    }
}

struct DxgiLeaseCtx {
    handle: HANDLE,
    refs: AtomicUsize,
    slot_active: Arc<AtomicUsize>,
}

unsafe extern "C" fn dxgi_retain(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is a live `Box::into_raw(Box<DxgiLeaseCtx>)`.
    let st = unsafe { &*(ctx as *const DxgiLeaseCtx) };
    if st.refs.fetch_add(1, Ordering::Relaxed) > isize::MAX as usize {
        std::process::abort();
    }
}

unsafe extern "C" fn dxgi_release(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is a live `Box::into_raw(Box<DxgiLeaseCtx>)`.
    let st = unsafe { &*(ctx as *const DxgiLeaseCtx) };
    if st.refs.fetch_sub(1, Ordering::Release) == 1 {
        fence(Ordering::Acquire);
        // SAFETY: last reference dropped; close duplicated NT handle, mark slot lease released, and reclaim box.
        let boxed = unsafe { Box::from_raw(ctx as *mut DxgiLeaseCtx) };
        if !boxed.handle.is_invalid() {
            let _ = unsafe { CloseHandle(boxed.handle) };
        }
        boxed.slot_active.fetch_sub(1, Ordering::Release);
    }
}

/// Zero-copy D3D12/DXGI shared NT handle `wgpu::Texture` (`BGRA8Unorm`).
pub struct DxgiSharedTarget {
    // Drop order is strictly declaration order: `view` -> `_texture` -> `shared_handle`.
    view: wgpu::TextureView,
    _texture: wgpu::Texture,
    width: u32,
    height: u32,
    stride_bytes: u32,
    shared_handle: OwnedWinHandle,
    active_leases: Arc<AtomicUsize>,
}

// SAFETY: NT `HANDLE` and `wgpu::Texture`/`TextureView` are thread-safe across threads.
unsafe impl Send for DxgiSharedTarget {}
// SAFETY: Shared read-only access only reads immutable metadata or duplicates the NT handle.
unsafe impl Sync for DxgiSharedTarget {}

impl DxgiSharedTarget {
    /// Allocates a `D3D12_HEAP_FLAG_SHARED` `BGRA8Unorm` texture and NT shared handle on `device`.
    ///
    /// Returns `None` if `device` is not backed by DX12 or resource/handle creation fails.
    pub fn try_new(device: &wgpu::Device, width: u32, height: u32) -> Option<Self> {
        let w = width.max(1);
        let h = height.max(1);
        let stride_bytes = w.checked_mul(4)?;
        let _total = (stride_bytes as usize).checked_mul(h as usize)?;

        // SAFETY: Obtain wgpu's underlying `ID3D12Device`; returns `None` if non-DX12.
        let d3d_dev = unsafe { device.as_hal::<wgpu::hal::api::Dx12>() }
            .map(|hal_dev| hal_dev.raw_device().clone())?;

        let heap_props = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let res_desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Alignment: 0,
            Width: u64::from(w),
            Height: h,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET
                | D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
        };

        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: Valid D3D12 device, descriptors, and output slot.
        unsafe {
            d3d_dev.CreateCommittedResource(
                &heap_props,
                D3D12_HEAP_FLAG_SHARED,
                &res_desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut resource,
            )
        }
        .ok()?;
        let resource = resource?;

        // SAFETY: `resource` was allocated with `D3D12_HEAP_FLAG_SHARED`.
        let handle = unsafe {
            d3d_dev.CreateSharedHandle(&resource, None, GENERIC_ALL.0, PCWSTR::null())
        }
        .ok()?;
        if handle.is_invalid() {
            return None;
        }
        let shared_handle = OwnedWinHandle(handle);

        let extent = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let wgpu_desc = wgpu::TextureDescriptor {
            label: Some("nv_gpu_canvas_dxgi_shared"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        };
        // SAFETY: `resource` was created on `device`'s `ID3D12Device` with exact matching format,
        // dimensions, and render-target/shader-read compatibility.
        let texture = unsafe {
            let hal_tex = wgpu::hal::dx12::Device::texture_from_raw(
                resource,
                wgpu::TextureFormat::Bgra8Unorm,
                wgpu::TextureDimension::D2,
                extent,
                1,
                1,
                None,
            );
            device.create_texture_from_hal::<wgpu::hal::api::Dx12>(
                hal_tex,
                &wgpu_desc,
                wgpu::TextureUses::UNINITIALIZED,
                false,
            )
        };
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Some(Self {
            view,
            _texture: texture,
            width: w,
            height: h,
            stride_bytes,
            shared_handle,
            active_leases: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// Returns `true` while at least one exported [`ExternalFrameLease`] for this target is still alive.
    #[must_use]
    #[inline]
    pub fn is_in_use(&self) -> bool {
        self.active_leases.load(Ordering::Acquire) > 0
    }

    /// Returns the render target width in physical pixels.
    #[must_use]
    #[inline]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Returns the render target height in physical pixels.
    #[must_use]
    #[inline]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Returns the raw NT shared `HANDLE` as a `u64`.
    #[must_use]
    #[inline]
    pub fn shared_handle_raw(&self) -> u64 {
        self.shared_handle.raw_u64()
    }

    /// Returns the `wgpu::TextureView` to attach as a render-pass color target.
    #[must_use]
    #[inline]
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Creates a retained zero-copy [`ExternalFrameLease`] owning a duplicated NT handle to this
    /// shared DXGI texture.
    pub fn to_external_frame_lease(
        &self,
        surface_id: u32,
        frame_seq: u64,
    ) -> Result<ExternalFrameLease, String> {
        let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        planes[0] = NvFramePlane {
            offset: 0,
            stride_bytes: self.stride_bytes,
            pixel_stride: 4,
            _pad: 0,
        };
        let mut frame = ExternalFrame {
            version: NV_VIDEO_FRAME_VERSION,
            plane_count: 1,
            pixel_format: FramePixelFormat::Bgra8 as u8,
            color_space: FrameColorSpace::Srgb as u8,
            transfer: FrameTransfer::Srgb as u8,
            color_range: FrameColorRange::Full as u8,
            flags: NV_FRAME_FLAG_GPU_BACKED,
            _pad0: 0,
            width: self.width,
            height: self.height,
            rotation_deg: 0,
            _pad1: 0,
            source_id: surface_id,
            timestamp_ns: frame_seq.saturating_mul(16_666_667),
            frame_seq,
            planes,
            backing_kind: FrameBackingKind::D3d11SharedHandle as u8,
            _pad2: [0; 3],
            raw_handle: self.shared_handle.raw_u64(),
            aux_handle: 0,
            lease_ctx: ptr::null_mut(),
            retain_fn: Some(dxgi_retain),
            release_fn: Some(dxgi_release),
            map_cpu_fn: None,
            unmap_cpu_fn: None,
            _reserved_ptr: ptr::null_mut(),
        };
        frame
            .validate()
            .map_err(|e| format!("ExternalFrame::validate(DXGI) failed: {e:?}"))?;

        let dup = self
            .shared_handle
            .duplicate()
            .ok_or_else(|| "DuplicateHandle failed for DXGI shared surface".to_owned())?;
        self.active_leases.fetch_add(1, Ordering::AcqRel);
        frame.raw_handle = dup.0 as usize as u64;
        frame.lease_ctx = Box::into_raw(Box::new(DxgiLeaseCtx {
            handle: dup,
            refs: AtomicUsize::new(1),
            slot_active: Arc::clone(&self.active_leases),
        })) as *mut c_void;

        // SAFETY: `frame` transfers one live duplicated NT handle with symmetric callbacks.
        unsafe { ExternalFrameLease::from_raw_owned(frame) }
            .map_err(|e| format!("ExternalFrameLease::from_raw_owned(DXGI) failed: {e:?}"))
    }
}

/// 3-slot (cap 4) ring pool of [`DxgiSharedTarget`] render targets for Windows DX12/DirectComposition.
pub struct DxgiSharedPool {
    slots: Vec<DxgiSharedTarget>,
    ring: SurfaceRingState,
}

impl Default for DxgiSharedPool {
    fn default() -> Self {
        Self::new()
    }
}

impl DxgiSharedPool {
    /// Creates an empty pool configured for 3 steady-state slots (cap 4).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slots: Vec::new(),
            ring: SurfaceRingState::new(),
        }
    }

    /// Returns the number of currently allocated shared DXGI targets.
    #[must_use]
    #[inline]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Returns `true` when no targets are allocated.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Clears all pooled targets and resets dimensions.
    pub fn clear(&mut self) {
        self.slots.clear();
        self.ring.reset();
    }

    /// Acquires the next [`DxgiSharedTarget`] in the 3-slot ring for `(width, height)`.
    pub fn acquire(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> Option<&DxgiSharedTarget> {
        let w = width.max(1);
        let h = height.max(1);
        if self.ring.prepare_dimensions(w, h) {
            self.slots.clear();
        }
        match self
            .ring
            .plan_acquire(self.slots.len(), |idx| self.slots[idx].is_in_use())
        {
            RingAcquirePlan::AllocateNew => {
                let target = DxgiSharedTarget::try_new(device, w, h)?;
                let idx = self.slots.len();
                self.slots.push(target);
                self.ring.record_allocated(self.slots.len());
                self.slots.get(idx)
            }
            RingAcquirePlan::Reuse(idx) => self.slots.get(idx),
        }
    }
}
